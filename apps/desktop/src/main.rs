#![cfg_attr(windows, windows_subsystem = "windows")]

use std::cell::RefCell;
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
use snob_desktop::system::memory;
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

struct Wiring {
    paths: AppPaths,
    secrets: SecretStore,
    globals: Vec<OsString>,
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

#[cfg(feature = "testing")]
fn value_of<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == name)?;
    args.get(at + 1).map(String::as_str)
}

#[cfg(feature = "testing")]
fn wiring(args: &[String]) -> anyhow::Result<Wiring> {
    let root = match value_of(args, "--test-root") {
        Some(root) => std::path::PathBuf::from(root),
        None => std::env::temp_dir().join(format!("snob-desktop-test-{}", std::process::id())),
    };
    std::fs::create_dir_all(&root)?;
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
            plugged_in: has("--plugged-in"),
            text_scale: value_of(args, "--text-scale")
                .and_then(|scale| scale.parse().ok())
                .unwrap_or(1.0),
            locale: value_of(args, "--locale").unwrap_or("en").to_string(),
            material: false,
        };
        (settings, hidden)
    }))
}

#[cfg(not(feature = "testing"))]
fn simulated(_: &[String]) -> anyhow::Result<Option<(Settings, bool)>> {
    Ok(None)
}

type Wired = (Rc<dyn System>, Box<dyn Fn() + Send>);

#[cfg(feature = "testing")]
type Spoken = Option<snob_desktop::system::simulated::Simulated>;
#[cfg(not(feature = "testing"))]
type Spoken = ();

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

fn in_the_background(cx: &mut gpui_kit::App) {
    #[cfg(target_os = "macos")]
    cx.set_activation_policy(gpui_kit::ActivationPolicy::Accessory);
    let _ = cx;
}

fn in_the_foreground(cx: &mut gpui_kit::App) {
    #[cfg(target_os = "macos")]
    cx.set_activation_policy(gpui_kit::ActivationPolicy::Regular);
    let _ = cx;
}

type Opens = Box<dyn Fn(&mut gpui_kit::App)>;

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
    let hidden = !testing && snob_engine::platform::system::autostart::starts_hidden(&args);

    let started = log::start(&paths, std::env::var("SNOB_LOG").ok().as_deref())?;
    let (detail, files) = (started.detail, started.layer.files());
    tracing_subscriber::registry().with(started.layer).init();
    log::keep_crashes(&log::dir(&paths), about());
    snob_engine::telemetry::begin(&paths, snob_desktop::state::telemetry::APP);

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
    if !testing {
        memory::start_gpu_log();
    }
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
    let chosen = backend::engine::chosen_at_start(&runtime, &engine);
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
    #[cfg(feature = "testing")]
    let fixed_now = value_of(&args, "--fixed-now").and_then(|at| at.parse::<i64>().ok());
    #[cfg(feature = "testing")]
    let still_reels = args.iter().any(|arg| arg == "--still-reels");
    #[cfg(feature = "testing")]
    let feed_fixtures = args.iter().any(|arg| arg == "--feed-fixtures");
    let prefs = Prefs::load(&paths);
    let simulated = simulated(&args)?;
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
    let (asked, mut heard) = tokio::sync::mpsc::unbounded_channel::<Asked>();
    app.run(move |cx| {
        cx.set_quit_mode(QuitMode::Explicit);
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
            plugged_in = settings.plugged_in,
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
            let shown = Rc::clone(&asking_shown);
            let changed = Rc::new(move |cx: &mut gpui_kit::App| {
                background::automations_changed(&shown, cx);
            });
            ui::notices::follow_runs(
                Rc::clone(&system),
                backend.clone(),
                looking,
                resting,
                changed,
                cx,
            )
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
        let tray_up = match (tray.flatten(), tray_host) {
            (Some(tray), Some(host)) => {
                host.set_tray(tray);
                true
            }
            _ => false,
        };
        let driven_shown = Rc::clone(&asking_shown);
        let trim_task: Rc<RefCell<Option<gpui_kit::Task<()>>>> = Rc::default();
        let open = {
            let asking_shown = Rc::clone(&asking_shown);
            let trim_task = Rc::clone(&trim_task);
            move |placement: Option<Placement>, cx: &mut gpui_kit::App| {
                *trim_task.borrow_mut() = None;
                let opened = ui::window::open(backend.clone(), system.clone(), placement, cx);
                let (window, shell) = match opened {
                    Ok(opened) => opened,
                    Err(e) => {
                        tracing::error!(error = %e, "the window could not be opened");
                        return None;
                    }
                };
                system.attended(true);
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
            ui::window::opens_again_with(
                move |cx| {
                    if let Some(open) = &*reopen.borrow() {
                        open(cx);
                        cx.activate(true);
                    }
                },
                cx,
            );
        }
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
            unattended.attended(false);
            let seen = tray_up && tray::is_seen();
            let keeps = asking.keeps_in_tray();
            let trim_task = Rc::clone(&trim_task);
            cx.spawn(async move |cx| {
                let keeps = keeps.await.unwrap_or(background::KEEPS_IN_TRAY);
                cx.update(|cx| {
                    if !cx.windows().is_empty() {
                        return;
                    }
                    match background::when_closed(seen, keeps, cfg!(target_os = "macos")) {
                        Closed::Quit => cx.quit(),
                        Closed::InTray => {
                            tracing::info!("the window closed: snob stays next to the clock");
                            in_the_background(cx);
                            memory::log_gpu("window closed to tray");
                            let task = cx.spawn(async move |cx| {
                                cx.background_executor().timer(background::TRIM_AFTER).await;
                                let still_empty = cx.update(|cx| cx.windows().is_empty());
                                if still_empty {
                                    cx.background_executor()
                                        .spawn(async {
                                            memory::trim_working_set();
                                            memory::log_gpu("trimmed in tray");
                                        })
                                        .await;
                                }
                            });
                            *trim_task.borrow_mut() = Some(task);
                        }
                        Closed::InDock => {
                            tracing::info!("the window closed: snob stays in the Dock");
                        }
                    }
                });
            })
            .detach();
        })
        .detach();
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
        cx.on_app_quit(move |cx| {
            telling.leave(cx);
            let shutting_down = leaving_backend.prepare_shutdown();
            async move {
                let _ = shutting_down.await;
            }
        })
        .detach();
    });
    tracing::info!("the app ended");
    Ok(())
}
