//! The desktop app: one window on the engine the command line runs, linked
//! in process.
//!
//! What `main` does is the order things start in: where the data is, the
//! log, what the app records of its use, the one instance, the engine's
//! runtime and its start, and then the window. **A
//! `testing` build never uses the real data directory or the real keyring**,
//! whatever it is started with.

// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::cell::RefCell;
use std::ffi::OsString;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::QuitMode;
use snob_desktop::backend::engine::EngineBackend;
use snob_desktop::instance::{self, Instance};
use snob_desktop::runtime::Runtime;
use snob_desktop::state::prefs::{Placement, Prefs};
use snob_desktop::system::native::Native;
use snob_desktop::system::{Event, Settings, System};
use snob_desktop::ui::assets::Assets;
use snob_desktop::{backend, front, ui};
use snob_engine::Engine;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::log;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

/// Where this run keeps its files and its secrets.
struct Wiring {
    paths: AppPaths,
    secrets: SecretStore,
    /// What every `snob` the engine starts for the app is started with
    /// first: a test build's sandbox, nothing in a release.
    globals: Vec<OsString>,
    /// A test build says so in its band.
    testing: bool,
}

#[cfg(not(feature = "testing"))]
fn wiring(_: &[String]) -> anyhow::Result<Wiring> {
    let paths = AppPaths::discover()?;
    Ok(Wiring {
        secrets: SecretStore::new(paths.clone(), false),
        paths,
        globals: Vec::new(),
        testing: false,
    })
}

/// The value after `name` among `args`.
#[cfg(feature = "testing")]
fn value_of<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == name)?;
    args.get(at + 1).map(String::as_str)
}

/// A test build's wiring: everything under `--test-root`, or a directory of
/// this run's own when none is given, and every client pointed at
/// `--instagram` when that is.
#[cfg(feature = "testing")]
fn wiring(args: &[String]) -> anyhow::Result<Wiring> {
    let root = match value_of(args, "--test-root") {
        Some(root) => std::path::PathBuf::from(root),
        None => std::env::temp_dir().join(format!("snob-desktop-test-{}", std::process::id())),
    };
    std::fs::create_dir_all(&root)?;
    // One absolute root for the app and every snob the engine starts for
    // it, whose keyring service is a hash of the root's bytes.
    let root = std::path::absolute(&root)?;
    let address = value_of(args, "--instagram");
    let instagram = address.map(str::parse).transpose()?;
    let mut globals = vec!["--sandbox-root".into(), root.clone().into_os_string()];
    if let Some(address) = address {
        globals.extend(["--ig-base-url".into(), address.into()]);
    }
    let through_the_browser = args.iter().any(|arg| arg == "--through-the-browser");
    if through_the_browser {
        globals.push("--through-the-browser".into());
    }
    let sandbox = snob_engine::sandbox::Sandbox::under(&root, instagram, through_the_browser)?;
    Ok(Wiring {
        secrets: sandbox.secrets(),
        paths: sandbox.paths,
        globals,
        testing: true,
    })
}

/// The system a test speaks for, when the run was started with
/// `--simulate-system`: set up as the arguments say, and following nothing
/// of the real one. With `--hidden-window` too, its windows stay off the
/// screen; that flag alone is refused, so a window is hidden only from a
/// test that speaks for everything a hidden window cannot be told.
#[cfg(feature = "testing")]
fn simulated(args: &[String]) -> anyhow::Result<Option<(Settings, bool)>> {
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let hidden = has("--hidden-window");
    anyhow::ensure!(
        !hidden || has("--simulate-system"),
        "--hidden-window is only for a run started with --simulate-system"
    );
    Ok(has("--simulate-system").then(|| {
        let settings = Settings {
            dark: has("--dark"),
            more_contrast: has("--more-contrast"),
            reduce_motion: has("--reduce-motion"),
            reduce_transparency: has("--reduce-transparency"),
            text_scale: value_of(args, "--text-scale")
                .and_then(|scale| scale.parse().ok())
                .unwrap_or(1.0),
            locale: value_of(args, "--locale").unwrap_or("en").to_string(),
        };
        (settings, hidden)
    }))
}

#[cfg(not(feature = "testing"))]
fn simulated(_: &[String]) -> anyhow::Result<Option<(Settings, bool)>> {
    Ok(None)
}

/// The system the app asks, and what brings its window to the front when it
/// is started a second time.
type Wired = (Rc<dyn System>, Box<dyn Fn() + Send>);

/// The system a test speaks for, when the app was started on one.
#[cfg(feature = "testing")]
type Spoken = Option<snob_desktop::system::simulated::Simulated>;
#[cfg(not(feature = "testing"))]
type Spoken = ();

/// The real system, which also follows the theme the window is drawn in and
/// tells `engine` whether somebody waits.
fn native(engine: &Engine, cx: &mut gpui_kit::App) -> (Wired, Rc<Native>) {
    let native = Rc::new(Native::new(engine.clone(), cx));
    let says = native.says();
    let activate = Box::new(move || says.say(Event::Activate));
    ((native.clone(), activate), native)
}

#[cfg(feature = "testing")]
fn system(
    simulated: Option<(Settings, bool)>,
    engine: &Engine,
    cx: &mut gpui_kit::App,
) -> (Wired, Option<Rc<Native>>, Spoken) {
    use snob_desktop::system::simulated::Simulated;
    match simulated {
        Some((settings, hidden)) => {
            let system = Simulated::new(settings);
            let system = if hidden {
                if cfg!(not(windows)) {
                    tracing::info!("a hidden window is Windows' alone: this one is shown");
                }
                system.hiding_windows()
            } else {
                system
            };
            let says = system.clone();
            let activate = Box::new(move || says.say(Event::Activate));
            ((Rc::new(system.clone()), activate), None, Some(system))
        }
        None => {
            let (wired, native) = native(engine, cx);
            (wired, Some(native), None)
        }
    }
}

#[cfg(not(feature = "testing"))]
fn system(
    _: Option<(Settings, bool)>,
    engine: &Engine,
    cx: &mut gpui_kit::App,
) -> (Wired, Option<Rc<Native>>, Spoken) {
    let (wired, native) = native(engine, cx);
    (wired, Some(native), ())
}

/// Lets a test drive this app: read its window, act on it, speak for its
/// system (`snob_desktop::control`).
#[cfg(feature = "testing")]
fn be_driven(
    paths: &AppPaths,
    runtime: &Runtime,
    window: gpui_kit::AnyWindowHandle,
    shell: gpui_kit::Entity<ui::shell::Shell>,
    system: Spoken,
    cx: &mut gpui_kit::App,
) {
    use snob_desktop::control;
    // A listener is made on the runtime it is listened on.
    let _on_the_runtime = runtime.handle().enter();
    let listener = match control::bind(paths) {
        Ok(Some(listener)) => listener,
        Ok(None) => return,
        Err(e) => {
            tracing::warn!(error = %e, "no test can drive this app");
            return;
        }
    };
    let (asked, heard) = tokio::sync::mpsc::unbounded_channel();
    runtime.handle().spawn(control::serve(listener, asked));
    let driven = control::Driven {
        window,
        shell,
        system,
    };
    cx.spawn(async move |cx| driven.answer(heard, cx).await)
        .detach();
}

#[cfg(not(feature = "testing"))]
fn be_driven(
    _: &AppPaths,
    _: &Runtime,
    _: gpui_kit::AnyWindowHandle,
    _: gpui_kit::Entity<ui::shell::Shell>,
    _: Spoken,
    _: &mut gpui_kit::App,
) {
}

/// What opens the window: at the start, and again from the Dock.
type Opens = Box<dyn Fn(&mut gpui_kit::App)>;

/// What this program is, for a crash report and a diagnostic one.
fn about() -> String {
    format!(
        "snob desktop {} on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Wiring {
        paths,
        secrets,
        globals,
        testing,
    } = wiring(&args)?;
    paths.ensure_dirs()?;

    let started = log::start(&paths, std::env::var("SNOB_LOG").ok().as_deref())?;
    let (detail, files) = (started.detail, started.layer.files());
    tracing_subscriber::registry().with(started.layer).init();
    log::keep_crashes(&log::dir(&paths), about());
    // What the app records of its own use, from here on: a panic too.
    snob_engine::telemetry::begin(&paths, snob_desktop::state::telemetry::APP);

    let runtime = Arc::new(Runtime::start()?);
    let listener = match runtime.block_on(instance::claim(&paths))? {
        Instance::First(listener) => listener,
        Instance::Second => {
            tracing::info!("another start of the app is running: handed over to it");
            return Ok(());
        }
    };
    let helper = front::helper(globals);
    let snob_found = helper.is_some();
    tracing::info!(about = about(), testing, snob_found, "the app started");
    let engine = backend::engine::open(&runtime, paths.clone(), secrets, helper)?;
    // Held until the process ends: while the app is open no command applies
    // an update under it, and the app and the `snob` beside it stay one
    // version (`snob_engine::platform::update::edition`).
    let _running = snob_engine::platform::update::at_start(
        &paths,
        testing,
        snob_engine::platform::update::Role::Counted,
        &[],
    );

    #[cfg(feature = "testing")]
    let listed = value_of(&args, "--browsers").and_then(|count| count.parse().ok());
    #[cfg(feature = "testing")]
    let fixed_storage = args.iter().any(|arg| arg == "--fixed-storage");
    // The moment every screen's words are said against, in seconds since
    // the epoch, so a picture does not change with the calendar.
    #[cfg(feature = "testing")]
    let fixed_now = value_of(&args, "--fixed-now").and_then(|at| at.parse::<i64>().ok());
    // Deterministic Reels frames without spawning ffmpeg, for visual tests.
    #[cfg(feature = "testing")]
    let still_reels = args.iter().any(|arg| arg == "--still-reels");
    // Read once, before the window opens: it is drawn in the theme chosen
    // from its first frame.
    let prefs = Prefs::load(&paths);
    let simulated = simulated(&args)?;
    // Shown or hidden, a test's window is drawn at the approved pictures'
    // scale, so the two runs test the same thing.
    #[cfg(all(feature = "testing", windows))]
    if simulated.is_some() {
        snob_desktop::system::hidden::at_one_scale();
    }
    let reopen: Rc<RefCell<Option<Opens>>> = Rc::default();
    let app = gpui_kit::application().with_assets(Assets);
    {
        let reopen = Rc::clone(&reopen);
        app.on_reopen(move |cx| {
            if cx.windows().is_empty()
                && let Some(open) = &*reopen.borrow()
            {
                tracing::info!("the window is opened again");
                open(cx);
            }
        });
    }
    app.run(move |cx| {
        // On macOS an app whose window was closed stays in the Dock, where a
        // click opens it again; everywhere else closing the window is
        // leaving.
        cx.set_quit_mode(QuitMode::Default);
        let ((system, activate), native, spoken) = system(simulated, &engine, cx);
        runtime.handle().spawn(instance::serve(listener, activate));

        let chosen = prefs.appearance();
        tracing::info!(
            theme = ?chosen.theme,
            language = chosen.language.as_deref().unwrap_or("system"),
            "what was chosen over the system"
        );
        ui::window::init(&*system, chosen, testing, cx);
        #[cfg(feature = "testing")]
        if let Some(at) = fixed_now {
            ui::now::fix_now(snob_core::Epoch::new(at), cx);
        }
        let settings = system.settings();
        tracing::info!(
            dark = settings.dark,
            more_contrast = settings.more_contrast,
            reduce_motion = settings.reduce_motion,
            reduce_transparency = settings.reduce_transparency,
            text_scale = settings.text_scale,
            locale = settings.locale,
            "the system's settings"
        );
        let backend = EngineBackend::new(
            engine.clone(),
            Arc::clone(&runtime),
            (detail, files),
            about(),
        );
        #[cfg(feature = "testing")]
        let backend = match listed {
            Some(count) => backend.listing_browsers(count),
            None => backend,
        };
        #[cfg(feature = "testing")]
        let backend = if fixed_storage {
            backend.fixing_storage()
        } else {
            backend
        };
        #[cfg(feature = "testing")]
        let backend = if still_reels {
            backend.still_reels()
        } else {
            backend
        };
        let backend = Arc::new(backend);
        let open = {
            move |placement: Option<Placement>, cx: &mut gpui_kit::App| {
                let opened = ui::window::open(backend.clone(), system.clone(), placement, cx);
                let (window, shell) = match opened {
                    Ok(opened) => opened,
                    Err(e) => {
                        tracing::error!(error = %e, "the window could not be opened");
                        return None;
                    }
                };
                if let Some(native) = native.clone() {
                    let vis = native.clone();
                    let followed = window.update(cx, |_, window, _| {
                        window
                            .observe_window_appearance(move |window, _| {
                                native.appearance_changed(window.appearance());
                            })
                            .detach();
                        window
                            .observe_window_visibility(move |visibility, _, _| {
                                vis.visibility_changed(visibility.is_visible());
                            })
                            .detach();
                    });
                    if let Err(e) = followed {
                        tracing::warn!(error = %e, "the system's theme is not followed");
                    }
                }
                Some((window, shell))
            }
        };
        let Some((window, shell)) = open(prefs.window, cx) else {
            cx.quit();
            return;
        };
        be_driven(&paths, &runtime, window, shell, spoken, cx);
        let kept = paths.clone();
        *reopen.borrow_mut() = Some(Box::new(move |cx| {
            open(Prefs::load(&kept).window, cx);
        }));
        // The browsers kept each session current while the app ran: the stored
        // copy learns what they kept before the process goes
        // (`headless::write_back`), and what still runs on the engine stops.
        let leaving = (Arc::clone(&runtime), engine.clone());
        cx.on_app_quit(move |_| {
            let (runtime, engine) = leaving.clone();
            async move {
                let finished = runtime.handle().spawn(async move { engine.close().await });
                let _ = finished.await;
                // What was recorded is written as it leaves, half a second
                // at most, off the window's thread.
                let written = runtime.handle().spawn_blocking(|| {
                    snob_engine::telemetry::record(snob_core::telemetry::Event::Window {
                        what: snob_core::telemetry::WindowEvent::Closed,
                    });
                    snob_engine::telemetry::finish(snob_core::outcome::Outcome::Ok);
                });
                let _ = written.await;
                tracing::info!("the app stopped");
            }
        })
        .detach();
    });
    Ok(())
}
