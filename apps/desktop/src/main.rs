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

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::QuitMode;
use snob_desktop::backend::engine::EngineBackend;
use snob_desktop::backend::{AutomationsBackend as _, StorageBackend as _};
use snob_desktop::background::{self, Asks, Closed};
use snob_desktop::instance::{self, Instance};
use snob_desktop::runtime::Runtime;
use snob_desktop::state::prefs::{Placement, Prefs};
use snob_desktop::system::native::Native;
use snob_desktop::system::notices::Identity;
use snob_desktop::system::tray::{self, Asked, Tray};
use snob_desktop::system::{Act, Event, Settings, System};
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
            saving_battery: has("--saving-battery"),
            text_scale: value_of(args, "--text-scale")
                .and_then(|scale| scale.parse().ok())
                .unwrap_or(1.0),
            locale: value_of(args, "--locale").unwrap_or("en").to_string(),
            // No picture can see it, so a simulated system never offers it.
            material: false,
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
fn native(
    engine: &Engine,
    identity: Option<Identity>,
    cx: &mut gpui_kit::App,
) -> (Wired, Rc<Native>) {
    let native = Rc::new(Native::new(engine.clone(), identity, cx));
    let says = native.says();
    let activate = Box::new(move || says.say(Event::Activate));
    ((native.clone(), activate), native)
}

#[cfg(feature = "testing")]
fn system(
    simulated: Option<(Settings, bool)>,
    engine: &Engine,
    identity: Option<Identity>,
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
            let (wired, native) = native(engine, identity, cx);
            (wired, Some(native), None)
        }
    }
}

#[cfg(not(feature = "testing"))]
fn system(
    _: Option<(Settings, bool)>,
    engine: &Engine,
    identity: Option<Identity>,
    cx: &mut gpui_kit::App,
) -> (Wired, Option<Rc<Native>>, Spoken) {
    let (wired, native) = native(engine, identity, cx);
    (wired, Some(native), ())
}

/// Lets a test drive this app: read its window, act on it, speak for its
/// system (`snob_desktop::control`).
#[cfg(feature = "testing")]
fn be_driven(
    paths: &AppPaths,
    runtime: &Runtime,
    first: gpui_kit::AnyWindowHandle,
    shown: background::Shown,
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
        first,
        shown,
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
    _: background::Shown,
    _: Spoken,
    _: &mut gpui_kit::App,
) {
}

/// Leaves the Dock and the app switcher on macOS while no window is open:
/// the app is its menu bar icon alone.
fn in_the_background(cx: &mut gpui_kit::App) {
    #[cfg(target_os = "macos")]
    cx.set_activation_policy(gpui_kit::ActivationPolicy::Accessory);
    let _ = cx;
}

/// Back in the Dock on macOS, before a window opens.
fn in_the_foreground(cx: &mut gpui_kit::App) {
    #[cfg(target_os = "macos")]
    cx.set_activation_policy(gpui_kit::ActivationPolicy::Regular);
    let _ = cx;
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
    if !testing {
        snob_desktop::system::set_app_id(ui::window::APP_ID);
    }
    // Started with the system (`snob_engine::platform::system::autostart`):
    // no window, the icon alone. A test build always opens its window.
    let hidden = !testing && snob_engine::platform::system::autostart::starts_hidden(&args);

    let started = log::start(&paths, std::env::var("SNOB_LOG").ok().as_deref())?;
    let (detail, files) = (started.detail, started.layer.files());
    tracing_subscriber::registry().with(started.layer).init();
    log::keep_crashes(&log::dir(&paths), about());
    // What the app records of its own use, from here on: a panic too.
    snob_engine::telemetry::begin(&paths, snob_desktop::state::telemetry::APP);

    // A version fetched earlier goes in place before the one instance is
    // claimed, so the version started next finds no earlier one holding it.
    if let Some(app) = snob_engine::platform::update::app::apply_at_start(&paths, testing) {
        tracing::info!("an update was put in place: starting it");
        match snob_engine::platform::update::app::start_again(&app) {
            Ok(()) => return Ok(()),
            Err(e) => tracing::warn!(error = %e, "the updated app could not be started"),
        }
    }

    let runtime = Arc::new(Runtime::start()?);
    let listener = match runtime.block_on(instance::claim(&paths))? {
        Instance::First(listener) => listener,
        Instance::Second => {
            tracing::info!("another start of the app is running: handed over to it");
            return Ok(());
        }
    };
    let helper = front::helper(globals.clone());
    let snob_found = helper.is_some();
    tracing::info!(
        about = about(),
        testing,
        snob_found,
        hidden,
        "the app started"
    );
    let engine = backend::engine::open_finding(
        &runtime,
        paths.clone(),
        secrets,
        helper,
        Some(front::find_helper(globals)),
    )?;
    // Read once, before the window opens: it is drawn in the theme chosen
    // from its first frame. Reading them notes where the app runs, and has
    // an entry that starts it with the system name this copy.
    let chosen = backend::engine::chosen_at_start(&runtime, &engine);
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
    // Home's tray and feed answered with invented ones, which the engine
    // cannot read yet.
    #[cfg(feature = "testing")]
    let feed_fixtures = args.iter().any(|arg| arg == "--feed-fixtures");
    // Where the window was.
    let prefs = Prefs::load(&paths);
    let simulated = simulated(&args)?;
    // Shown or hidden, a test's window is drawn at the approved pictures'
    // scale, so the two runs test the same thing.
    #[cfg(all(feature = "testing", windows))]
    if simulated.is_some() {
        snob_desktop::system::hidden::at_one_scale();
    }
    #[cfg(all(feature = "testing", target_os = "macos"))]
    if simulated.is_some() {
        snob_desktop::system::unconstrained::any_size();
    }
    let reopen: Rc<RefCell<Option<Opens>>> = Rc::default();
    let app = gpui_kit::application().with_assets(Assets);
    {
        let reopen = Rc::clone(&reopen);
        app.on_reopen(move |cx| {
            if cx.windows().is_empty()
                && let Some(open) = &*reopen.borrow()
            {
                tracing::info!("the window is opened again from the Dock");
                open(cx);
            }
        });
    }
    // What the icon and a later start of the app ask, heard on the
    // window's thread.
    let (asked, mut heard) = tokio::sync::mpsc::unbounded_channel::<Asked>();
    app.run(move |cx| {
        // Whether closing the window leaves is decided below, when it
        // closes (`background::when_closed`).
        cx.set_quit_mode(QuitMode::Explicit);
        // Whose notifications the system shows: nobody's in a test build,
        // which shows none.
        let identity = (!testing).then(|| Identity {
            id: ui::window::APP_ID.to_string(),
            name: "snob".to_string(),
            kept: paths.data_dir().join("notices"),
        });
        let ((system, activate), native, spoken) = system(simulated, &engine, identity, cx);
        let to_open = asked.clone();
        runtime.handle().spawn(instance::serve(listener, move || {
            let _ = to_open.send(Asked::Open);
        }));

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
            saving_battery = settings.saving_battery,
            text_scale = settings.text_scale,
            locale = settings.locale,
            material = settings.material,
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
        #[cfg(feature = "testing")]
        let backend = if feed_fixtures {
            backend.feed_fixtures()
        } else {
            backend
        };
        let backend = Arc::new(backend);
        let ticking = Arc::clone(&backend);
        let leaving_backend = Arc::clone(&backend);
        let asking = Arc::clone(&backend);
        background::follow_sessions_ending(Rc::clone(&system), backend.clone(), cx);
        let asking_shown: background::Shown = Rc::default();
        background::follow_clients_asking(
            Rc::clone(&system),
            backend.clone(),
            Rc::clone(&asking_shown),
            cx,
        );
        let telling = {
            let shown = Rc::clone(&asking_shown);
            let looking =
                Rc::new(move |cx: &mut gpui_kit::App| background::looks_at_automations(&shown, cx));
            let shown = Rc::clone(&asking_shown);
            let resting = Rc::new(move |cx: &mut gpui_kit::App| background::rests(&shown, cx));
            ui::notices::follow_runs(Rc::clone(&system), backend.clone(), looking, resting, cx)
        };
        let pressed = native.as_ref().map(|native| native.pressed());
        let (reveals, says) = (
            Rc::clone(&system),
            native.as_ref().map(|native| native.says()),
        );
        let real_system = native.is_some();
        let unattended = Rc::clone(&system);
        let tray_host = native.clone();
        let woke = native.as_ref().map(|native| native.woke());
        // The real system's icon next to the clock; none for a system a
        // test speaks for.
        let tray = real_system.then(|| {
            let look = ui::look::Look::now(cx);
            let words = tray::Words {
                tooltip: look.tr("tray-tooltip"),
                open: look.tr("tray-open"),
                quit: look.tr("tray-quit"),
            };
            Tray::show(words, asked.clone())
                .inspect_err(|e| tracing::warn!(error = %e, "no icon next to the clock"))
                .ok()
        });
        // Up for as long as the process, held on `Native` so DPI/display
        // changes can refresh the icon on Windows.
        let tray_up = match (tray.flatten(), tray_host) {
            (Some(tray), Some(host)) => {
                host.set_tray(tray);
                true
            }
            _ => false,
        };
        let driven_shown = Rc::clone(&asking_shown);
        let closing = Arc::clone(&backend);
        let open = {
            let asking_shown = Rc::clone(&asking_shown);
            // Whether the window is hidden beside the clock.
            let in_tray = Rc::new(Cell::new(false));
            move |placement: Option<Placement>, cx: &mut gpui_kit::App| {
                let opened = ui::window::open(backend.clone(), system.clone(), placement, cx);
                let (window, shell) = match opened {
                    Ok(opened) => opened,
                    Err(e) => {
                        tracing::error!(error = %e, "the window could not be opened");
                        return None;
                    }
                };
                // Somebody looks at what the app reads again (`state::rest`).
                system.attended(true);
                if let Some(native) = native.clone() {
                    let vis = native.clone();
                    let (back, attends) = (Rc::clone(&in_tray), Rc::clone(&system));
                    let (hides, unattended) = (Rc::clone(&system), Rc::clone(&system));
                    let (away, closing) = (Rc::clone(&in_tray), Arc::clone(&closing));
                    let followed = window.update(cx, |_, window, cx| {
                        window
                            .observe_window_appearance(move |window, _| {
                                native.appearance_changed(window.appearance());
                            })
                            .detach();
                        window
                            .observe_window_visibility(move |visibility, _, _| {
                                let visible = visibility.is_visible();
                                if visible && back.replace(false) {
                                    tracing::info!("the window is shown again, as it was");
                                    attends.attended(true);
                                }
                                vis.visibility_changed(visible);
                            })
                            .detach();
                        if !tray_up {
                            return;
                        }
                        // Beside the clock the window is hidden where the
                        // system can show it again, so it comes back as it
                        // was left; whether the person keeps the app there is
                        // read as the settings say now, and closes it if not.
                        window.on_window_should_close(cx, move |window, cx| {
                            if !tray::is_seen() || !hides.hide(window) {
                                return true;
                            }
                            away.set(true);
                            unattended.attended(false);
                            let keeps = closing.keeps_in_tray();
                            let handle = window.window_handle();
                            cx.spawn(async move |cx| {
                                if keeps.await.unwrap_or(true) {
                                    tracing::info!(
                                        "the window is hidden: snob stays next to the clock"
                                    );
                                    return;
                                }
                                cx.update(|cx| {
                                    let _ =
                                        handle.update(cx, |_, window, _| window.remove_window());
                                });
                            })
                            .detach();
                            false
                        });
                    });
                    if let Err(e) = followed {
                        tracing::warn!(error = %e, "the system's theme is not followed");
                    }
                }
                *asking_shown.borrow_mut() = Some((window, shell.downgrade()));
                Some((window, shell))
            }
        };
        if hidden {
            tracing::info!(tray_up, "started with the system: no window until asked");
            unattended.attended(false);
            in_the_background(cx);
        } else {
            let Some((window, _)) = open(prefs.window, cx) else {
                cx.quit();
                return;
            };
            // A person's start goes through Launch Services, which brings the
            // app forward; a test's starts the binary itself, which macOS
            // leaves behind, so no window of it would ever be looked at.
            #[cfg(all(feature = "testing", target_os = "macos"))]
            if !real_system {
                cx.activate(true);
            }
            be_driven(&paths, &runtime, window, driven_shown, spoken, cx);
        }
        let kept = paths.clone();
        *reopen.borrow_mut() = Some(Box::new(move |cx| {
            in_the_foreground(cx);
            open(Prefs::load(&kept).window, cx);
        }));
        {
            let reopen = Rc::clone(&reopen);
            cx.spawn(async move |cx| {
                while let Some(ask) = heard.recv().await {
                    cx.update(|cx| match ask {
                        Asked::Open if cx.windows().is_empty() => {
                            tracing::info!("the window is opened again");
                            if let Some(open) = &*reopen.borrow() {
                                open(cx);
                            }
                            cx.activate(true);
                        }
                        Asked::Open => activate(),
                        Asked::Quit => {
                            tracing::info!("asked to quit from the icon");
                            cx.quit();
                        }
                    });
                }
            })
            .detach();
        }
        // A notification pressed, or a button of one: heard here and not
        // by the window, which may be closed with the app next to the
        // clock. "Open" opens it again first; a file is shown in its folder
        // with no window at all.
        if let (Some(mut pressed), Some(says)) = (pressed, says) {
            let reopen = Rc::clone(&reopen);
            cx.spawn(async move |cx| {
                while let Some((about, act)) = pressed.recv().await {
                    cx.update(|cx| match act {
                        Act::Reveal(path) => reveals.reveal(&path, cx),
                        Act::Open => {
                            if cx.windows().is_empty()
                                && let Some(open) = &*reopen.borrow()
                            {
                                tracing::info!("the window is opened again by a notification");
                                open(cx);
                            }
                            says.say(Event::Opened {
                                about,
                                act: Act::Open,
                            });
                        }
                    });
                }
            })
            .detach();
        }
        cx.on_window_closed(move |cx, _| {
            if !cx.windows().is_empty() {
                return;
            }
            // No window is left to look at what the app reads: the browsers
            // it keeps open rest until one opens (`state::rest`).
            unattended.attended(false);
            let seen = tray_up && tray::is_seen();
            // Read as the settings say now: the command line or an agent may
            // have changed it while the window was open.
            let keeps = asking.keeps_in_tray();
            cx.spawn(async move |cx| {
                let keeps = keeps.await.unwrap_or(true);
                cx.update(|cx| {
                    if !cx.windows().is_empty() {
                        return;
                    }
                    match background::when_closed(seen, keeps, cfg!(target_os = "macos")) {
                        Closed::Quit => cx.quit(),
                        Closed::InTray => {
                            tracing::info!("the window closed: snob stays next to the clock");
                            in_the_background(cx);
                        }
                        Closed::InDock => {}
                    }
                });
            })
            .detach();
        })
        .detach();
        // The schedules, run whether a window is open or not, and poked
        // immediately on wake so overdue schedules do not wait out a minute.
        let sched_runtime = Arc::clone(&runtime);
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(background::FIRST_ASK_AFTER)
                .await;
            let mut asks = Asks::default();
            loop {
                if asks.due(std::time::SystemTime::now()) {
                    ticking.run_due_automations();
                }
                let tick = cx.background_executor().timer(background::LOOKED_EVERY);
                match &woke {
                    Some(woke) => {
                        let woke = Arc::clone(woke);
                        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
                        let waiter = sched_runtime.handle().spawn(async move {
                            woke.notified().await;
                            let _ = done_tx.send(());
                        });
                        let mut tick = std::pin::pin!(tick);
                        let mut done_rx = std::pin::pin!(done_rx);
                        std::future::poll_fn(|cx| {
                            if tick.as_mut().poll(cx).is_ready()
                                || done_rx.as_mut().poll(cx).is_ready()
                            {
                                std::task::Poll::Ready(())
                            } else {
                                std::task::Poll::Pending
                            }
                        })
                        .await;
                        waiter.abort();
                    }
                    None => tick.await,
                }
            }
        })
        .detach();
        // The browsers kept each session current while the app ran: the stored
        // copy learns what they kept before the process goes
        // (`headless::write_back`), and what still runs on the engine stops.
        cx.on_app_quit(move |cx| {
            telling.leave(cx);
            let shutting_down = leaving_backend.prepare_shutdown();
            async move {
                let _ = shutting_down.await;
            }
        })
        .detach();
    });
    Ok(())
}
