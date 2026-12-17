//! `app_settings`: the desktop app's settings, shown or changed. Sends
//! nothing and acts as nobody, but **an agent's change that acts on the
//! system or lets more of the person's use be handed over needs a yes**,
//! bound to the account its front resolved and recorded as its act
//! (docs/mcp.md, "Configuration"): starting with the system, on or off,
//! and a deeper diagnostic level. How the app looks and speaks, whether
//! it stays in the notification area, and Incognito, go without one:
//! Incognito changes only what the app sends of its person's own viewing
//! (`crate::looked`), which no front's call ever sends.
//!
//! - **A change is refused where the app is not installed**
//!   (`app_not_installed`), before anything is kept: there is nothing for
//!   it to change.
//! - **The app is noted as it runs**: a call from the app's own process
//!   keeps where it was started from, which is how another `snob` tells it
//!   is installed, and has its entry with the system name it
//!   (`app_settings::started_as`).

use serde::Serialize;
use snob_core::doc::app::{AppSettings, Done, LANGUAGES, Theme};
use snob_core::doc::mcp::Permission;
use snob_core::outcome::Outcome;
use snob_core::telemetry::Depth;

use crate::api::{
    About, Ahead, AskAt, Before, By, Cx, Failure, Fronts, Question, Run, Sends, Spec, UseCase,
    WhenHeld, Who,
};
use crate::foundations::exit::ExitError;
use crate::local::app_settings::{self, Stored};
use crate::store::paths::AppPaths;

pub struct Settings;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Show,
    Change(Change),
}

/// The settings a change names, each left out as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Change {
    pub theme: Option<Theme>,
    /// A tag of `LANGUAGES`, or `Some(None)`: the system's.
    pub language: Option<Option<String>>,
    pub keep_in_tray: Option<bool>,
    pub start_with_system: Option<bool>,
    pub diagnostics: Option<Depth>,
    pub incognito: Option<bool>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl UseCase for Settings {
    const SPEC: Spec = Spec {
        name: "app_settings",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = AppSettings;

    /// It reads no account's files: nobody, but the account a front
    /// resolved for an agent's yes to be bound to.
    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Pk(pk) => Who::Pk(pk),
            _ => Who::Nobody,
        }
    }

    /// A change is checked whole before anybody is asked: a language the
    /// app does not speak, or no app here, is refused; an agent's change is
    /// asked about when it acts on the system or hands over more.
    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<AppSettings>, Failure> {
        let Request::Change(change) = request else {
            return Ok(Ahead::Go);
        };
        if let Some(Some(tag)) = &change.language
            && !LANGUAGES.contains(&tag.as_str())
        {
            return Err(refused(format!(
                "the app speaks {}; {tag:?} is none of them, and nothing was changed",
                LANGUAGES.join(", ")
            )));
        }
        let paths = before.engine().paths();
        let stored = app_settings::read(paths);
        let program = installed(&stored)?;
        if change.start_with_system.is_some() && app_settings::autostart(paths, program).is_none() {
            return Err(refused(
                "this system has no place to start the app from at sign-in; nothing was changed",
            ));
        }
        if before.by() != By::Agent {
            return Ok(Ahead::Go);
        }
        let mut asked = asked_of_an_agent(paths, &stored, change);
        if change.incognito == Some(false) {
            let action = snob_core::doc::mcp::AgentAction::IncognitoOff;
            match crate::agents::mcp_server::permission(paths, action) {
                Permission::Block => return Err(crate::api::run::blocked(action)),
                Permission::Ask if stored.incognito() => asked.push(
                    "Turn the desktop app's Incognito off, so the people whose stories it shows \
                     are told they were seen"
                        .to_string(),
                ),
                Permission::Ask => {}
                Permission::Allow => {}
            }
        }
        if asked.is_empty() {
            return Ok(Ahead::Go);
        }
        Ok(Ahead::Ask {
            question: Question {
                text: format!("{}?", asked.join(", and ")),
                warning: None,
                about: About::Settings,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<AppSettings> {
        let paths = cx.engine().paths().clone();
        let recorded = match request {
            Request::Change(_) => cx.record_act().map_err(Failure::into_error),
            Request::Show => Ok(()),
        };
        Box::pin(async move {
            let told = tokio::task::spawn_blocking(move || -> anyhow::Result<AppSettings> {
                if let Some(this) = app_settings::this_app() {
                    app_settings::started_as(&paths, &this)?;
                }
                let done = match request {
                    Request::Show => Done::Shown,
                    Request::Change(change) => {
                        recorded?;
                        changed(&paths, &change)?;
                        Done::Changed
                    }
                };
                Ok(shown(&paths, done))
            })
            .await
            .map_err(anyhow::Error::from)??;
            Ok(told)
        })
    }
}

/// The app's program, or the refusal of a change where there is none.
fn installed(stored: &Stored) -> Result<std::path::PathBuf, Failure> {
    app_settings::program(stored).ok_or_else(|| {
        anyhow::Error::from(
            ExitError::new(
                Outcome::Error,
                "the snob desktop app is not installed on this computer; nothing was changed",
            )
            .with_reason("app_not_installed"),
        )
        .into()
    })
}

/// What of `change` an agent is asked about, each as a phrase: what acts on
/// the system, and a deeper diagnostic level.
fn asked_of_an_agent(paths: &AppPaths, stored: &Stored, change: &Change) -> Vec<String> {
    let mut asked = Vec::new();
    if let Some(on) = change.start_with_system {
        let now = app_settings::program(stored)
            .and_then(|program| app_settings::autostart(paths, program))
            .is_some_and(|autostart| autostart.is_on());
        if on != now {
            asked.push(if on {
                "Start snob's desktop app, hidden, at each sign-in to this computer".to_string()
            } else {
                "Stop snob's desktop app from starting at sign-in to this computer, so its \
                 automations wait until it is opened"
                    .to_string()
            });
        }
    }
    if let Some(depth) = change.diagnostics
        && depth > stored.diagnostics
    {
        asked.push(format!(
            "Let the diagnostic data the person hands over from the app hold {}",
            match depth {
                Depth::Full => "every event",
                _ => "what led to each failure",
            }
        ));
    }
    asked
}

/// Keeps `change`: the settings in `app.json`, starting with the system
/// where the system keeps it.
fn changed(paths: &AppPaths, change: &Change) -> anyhow::Result<()> {
    let stored = app_settings::read(paths);
    let program = installed(&stored).map_err(Failure::into_error)?;
    if let Some(on) = change.start_with_system {
        let autostart = app_settings::autostart(paths, program).ok_or_else(|| {
            refused("this system has no place to start the app from at sign-in").into_error()
        })?;
        autostart.set(on).map_err(|e| {
            refused(format!(
                "starting the app with the system was not changed: {e}"
            ))
            .into_error()
        })?;
    }
    app_settings::change(paths, |stored| {
        if let Some(theme) = change.theme {
            stored.theme = theme;
        }
        if let Some(language) = &change.language {
            stored.language.clone_from(language);
        }
        if let Some(keep) = change.keep_in_tray {
            stored.keep_in_tray = keep;
        }
        if let Some(depth) = change.diagnostics {
            stored.diagnostics = depth;
        }
        if let Some(on) = change.incognito {
            stored.incognito = Some(on);
        }
    })?;
    Ok(())
}

/// The settings as they stand, after `done`.
fn shown(paths: &AppPaths, done: Done) -> AppSettings {
    let stored = app_settings::read(paths);
    let incognito = stored.incognito();
    let program = app_settings::program(&stored);
    let start_with_system = program
        .clone()
        .and_then(|program| app_settings::autostart(paths, program))
        .is_some_and(|autostart| autostart.is_on());
    AppSettings {
        installed: program.is_some(),
        theme: stored.theme,
        language: stored
            .language
            .filter(|tag| LANGUAGES.contains(&tag.as_str())),
        keep_in_tray: stored.keep_in_tray,
        start_with_system,
        diagnostics: stored.diagnostics,
        incognito,
        done,
    }
}

fn refused(why: impl Into<String>) -> Failure {
    anyhow::Error::from(ExitError::new(Outcome::Error, why.into())).into()
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{AgentYes, Call, Engine, Via, Yes};
    use crate::engine::{EngineConfig, Layout, Transport};
    use crate::session::account::Registry;
    use crate::store::db::{Store, mcp_acts};
    use crate::store::secrets::SecretStore;

    const A: Pk = Pk::new(11);

    async fn engine() -> (tempfile::TempDir, AppPaths, Engine) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-app-settings-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        (tmp, paths, engine)
    }

    /// The app noted at a program that is there: installed.
    fn install(tmp: &tempfile::TempDir, paths: &AppPaths) {
        let program = tmp.path().join(crate::platform::update::edition::APP);
        std::fs::write(&program, "app").unwrap();
        app_settings::change(paths, |stored| stored.program = Some(program)).unwrap();
    }

    fn change(change: Change) -> Request {
        Request::Change(change)
    }

    #[tokio::test]
    async fn with_no_app_here_the_settings_show_and_no_change_is_kept() {
        let (_tmp, paths, engine) = engine().await;
        let shown = engine
            .run::<Settings>(Call::quiet(Who::Nobody), Request::Show)
            .await
            .unwrap();
        assert!(!shown.installed && !shown.start_with_system);
        assert_eq!(shown.theme, Theme::System);
        assert!(shown.keep_in_tray && shown.diagnostics == Depth::Stats);
        assert!(shown.incognito, "on unless turned off");

        let refused = engine
            .run::<Settings>(
                Call::quiet(Who::Nobody),
                change(Change {
                    theme: Some(Theme::Dark),
                    ..Change::default()
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(refused.reason(), Some(Reason::AppNotInstalled));
        assert!(!app_settings::file(&paths).exists(), "nothing kept");
    }

    #[tokio::test]
    async fn a_person_changes_every_setting_and_reads_it_back() {
        let (tmp, paths, engine) = engine().await;
        install(&tmp, &paths);
        let run = |request| engine.run::<Settings>(Call::quiet(Who::Nobody), request);
        let changed = run(change(Change {
            theme: Some(Theme::Light),
            language: Some(Some("es".into())),
            keep_in_tray: Some(false),
            start_with_system: Some(true),
            diagnostics: Some(Depth::Full),
            incognito: Some(false),
        }))
        .await
        .unwrap();
        assert_eq!(
            changed,
            AppSettings {
                installed: true,
                theme: Theme::Light,
                language: Some("es".into()),
                keep_in_tray: false,
                start_with_system: true,
                diagnostics: Depth::Full,
                incognito: false,
                done: Done::Changed,
            }
        );
        let shown = run(Request::Show).await.unwrap();
        assert_eq!(shown.done, Done::Shown);
        assert_eq!(
            AppSettings {
                done: Done::Changed,
                ..shown
            },
            changed
        );

        let system = run(change(Change {
            language: Some(None),
            start_with_system: Some(false),
            ..Change::default()
        }))
        .await
        .unwrap();
        assert_eq!(system.language, None);
        assert!(!system.start_with_system);

        let unknown = run(change(Change {
            language: Some(Some("fr".into())),
            ..Change::default()
        }))
        .await
        .unwrap_err();
        assert_eq!(unknown.kind(), Outcome::Error);
    }

    /// An agent changes the look with no question, and starting with the
    /// system or a deeper level only after a yes, recorded as its act and
    /// never counted as a write.
    #[tokio::test]
    async fn an_agent_is_asked_for_what_acts_on_the_system_or_hands_over_more() {
        let (tmp, paths, engine) = engine().await;
        install(&tmp, &paths);
        Registry::update(&paths, |registry| {
            registry.upsert(A, "alice", Epoch::new(1));
            registry.active = Some(A);
        })
        .unwrap();
        let agent = |yes: Option<Yes>| {
            let call = Call::quiet(Who::Pk(A));
            Call {
                by: By::Agent,
                ..match yes {
                    Some(yes) => call.with_yes(yes),
                    None => call,
                }
            }
        };

        let look = engine
            .run::<Settings>(
                agent(None),
                change(Change {
                    theme: Some(Theme::Dark),
                    keep_in_tray: Some(false),
                    diagnostics: Some(Depth::Stats),
                    ..Change::default()
                }),
            )
            .await
            .unwrap();
        assert_eq!(look.theme, Theme::Dark);

        for asked in [
            Change {
                start_with_system: Some(true),
                ..Change::default()
            },
            Change {
                diagnostics: Some(Depth::Failures),
                ..Change::default()
            },
        ] {
            let refused = engine
                .run::<Settings>(agent(None), change(asked))
                .await
                .unwrap_err();
            assert_eq!(refused.reason(), Some(Reason::ConsentRequired));
        }
        assert!(!app_settings::read(&paths).keep_in_tray);

        let yes = Yes::Agent(AgentYes {
            via: Via::Chat,
            client: Some("tester 1.0".into()),
            agent: None,
            bound_to: A,
        });
        let on = engine
            .run::<Settings>(
                agent(Some(yes)),
                change(Change {
                    start_with_system: Some(true),
                    ..Change::default()
                }),
            )
            .await
            .unwrap();
        assert!(on.start_with_system);
        let store = Store::open(&paths.account(A)).unwrap();
        let acts = mcp_acts::last_day(store.conn(), snob_core::clock::now_ms()).unwrap();
        assert_eq!(acts.len(), 1, "{acts:?}");
        assert_eq!(acts[0].action, "app_settings");
        assert_eq!(
            mcp_acts::writes_in_the_day(store.conn(), snob_core::clock::now_ms()).unwrap(),
            0
        );

        let same = engine
            .run::<Settings>(
                agent(None),
                change(Change {
                    start_with_system: Some(true),
                    diagnostics: Some(Depth::Stats),
                    ..Change::default()
                }),
            )
            .await
            .unwrap();
        assert!(same.start_with_system, "what is already so is not asked");
    }

    /// An agent turns Incognito off and on with no question: it changes
    /// only what the app sends of its person's own viewing.
    #[tokio::test]
    async fn an_agent_turns_incognito_off_and_on_with_no_question() {
        let (tmp, paths, engine) = engine().await;
        install(&tmp, &paths);
        Registry::update(&paths, |registry| {
            registry.upsert(A, "alice", Epoch::new(1));
            registry.active = Some(A);
        })
        .unwrap();
        let agent = || Call {
            by: By::Agent,
            ..Call::quiet(Who::Pk(A))
        };
        for on in [false, true, false] {
            let told = engine
                .run::<Settings>(
                    agent(),
                    change(Change {
                        incognito: Some(on),
                        ..Change::default()
                    }),
                )
                .await
                .unwrap();
            assert_eq!(told.incognito, on);
            assert_eq!(app_settings::read(&paths).incognito(), on);
        }
    }
}
