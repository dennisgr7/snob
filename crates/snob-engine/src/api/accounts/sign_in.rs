use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use snob_core::outcome::Outcome;

use crate::accounts::login::{self, ByBrowser, Method, Opened, Stored};
use crate::accounts::relay::Relay;
use crate::api::{
    About, Ahead, AskAt, Before, By, Cx, Document, Failure, Fronts, Offer, Question, Run, Sends,
    Spec, UseCase, WhenHeld, Who, Yes,
};
use crate::browser::{self, Browser};
use crate::foundations::exit::ExitError;
use crate::platform::system::{interrupt, seat};

pub struct SignIn;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Window,
    Link,
}

pub trait Told: Send + Sync {
    fn opening(&self, browser: &Browser, place: Place, kept_at: &Path) {
        let _ = (browser, place, kept_at);
    }

    fn relayed(&self, relay: &Relay) {
        let _ = relay;
    }

    fn client(&self) -> Option<String> {
        None
    }

    fn agent(&self) -> Option<snob_core::doc::mcp::AgentKind> {
        None
    }
}

struct Silent;

impl Told for Silent {}

#[derive(Clone)]
pub struct Says(pub Arc<dyn Told>);

impl Default for Says {
    fn default() -> Self {
        Self(Arc::new(Silent))
    }
}

impl std::fmt::Debug for Says {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Says")
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub renewing: Option<String>,
    pub place: Place,
    pub browser: Option<String>,
    pub user_agent: Option<String>,
    #[serde(skip)]
    pub says: Says,
}

#[derive(Debug)]
pub struct Done(pub Stored);

impl Document for Done {
    const NAME: &'static str = "login";

    fn to_json(&self) -> serde_json::Value {
        self.0.document().to_json()
    }
}

#[cfg(any(test, feature = "samples"))]
fn stored_sample() -> Stored {
    use crate::api::Viewer;
    use snob_core::Pk;
    Stored {
        viewer: Viewer {
            pk: Pk::new(7),
            username: Some("other".into()),
        },
        check: login::Check::Confirmed,
        kept_in: "system keyring".into(),
        kept: snob_core::doc::accounts::Kept::Keyring,
        accounts: 2,
        was_active: Some(Viewer {
            pk: Pk::new(42),
            username: Some("me".into()),
        }),
        stays_signed_in: None,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    vec![(Done::NAME, Done(stored_sample()).to_json())]
}

fn scripted() -> bool {
    #[cfg(feature = "testing")]
    return std::env::var_os("SNOB_TEST_LOGIN").is_some();
    #[cfg(not(feature = "testing"))]
    false
}

pub fn window_opens() -> bool {
    #[cfg(feature = "testing")]
    if std::env::var_os("SNOB_TEST_NO_WINDOW").is_some() {
        return false;
    }
    scripted() || seat::Seat::here().window != seat::Window::Nowhere
}

fn no_window() -> Failure {
    ExitError::new(
        Outcome::Error,
        "a browser window cannot open on the computer snob runs on: it has no display",
    )
    .with_hint(
        "the person can run \"snob login --remote\" in a terminal there, which shows the login \
         in the browser of the computer they are at, or \"snob login --paste\"",
    )
    .into()
}

fn canceled() -> Failure {
    Failure::of(
        anyhow::Error::new(ExitError::new(Outcome::Interrupted, "nothing was stored"))
            .context(login::Canceled),
    )
}

fn pick(name: Option<&str>) -> anyhow::Result<Browser> {
    let found = match name {
        Some(name) => browser::detect_all()
            .into_iter()
            .find(|installed| installed.name == name),
        None => browser::detect(),
    };
    #[cfg(feature = "testing")]
    let found = found.or_else(|| scripted().then(Browser::scripted));
    found.ok_or_else(|| login::NoBrowser.into())
}

impl UseCase for SignIn {
    const SPEC: Spec = Spec {
        name: "login",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            app: Offer::No(
                "the app signs in on its own screens, which draw each step of \
                 `accounts::login` and take a pasted session too",
            ),
            ..Fronts::ALL
        },
    };
    type Request = Request;
    type Out = Done;

    fn who(request: &Request, _: Who) -> Who {
        match &request.renewing {
            Some(name) => Who::Named(name.clone()),
            None => Who::Nobody,
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Done>, Failure> {
        if request.place == Place::Window && !window_opens() {
            return Err(no_window());
        }
        let Some(account) = before.viewer() else {
            return Ok(Ahead::Go);
        };
        let account = account.label();
        Ok(Ahead::Ask {
            question: Question {
                text: format!(
                    "Start a sign-in as {account} in snob on this computer? The person signs \
                     in, in snob's own browser; if that browser is still signed in as \
                     {account}, its session is stored again with nobody typing. {account} \
                     becomes the active account: every later call that names no account, \
                     here and in the terminal, acts as it."
                ),
                warning: None,
                about: About::Accounts,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<Done> {
        Box::pin(async move {
            let engine = cx.engine().clone();
            let paths = engine.paths();
            let ready = login::ready_store(engine.secrets().clone(), paths)?;
            let found = pick(request.browser.as_deref())?;
            let renewing = cx.viewer().cloned();
            if let Some(account) = &renewing
                && let Ok(Some(stored)) = ready.store.session_of(&paths.account(account.pk)).load()
            {
                login::announce_replacement(&stored);
            }
            let cancel = cx
                .front()
                .cancel
                .clone()
                .unwrap_or_else(|| interrupt::run_stop_under(engine.stop()));
            let progress = Arc::clone(&cx.front().progress);
            let says = Arc::clone(&request.says.0);
            let place = request.place;
            let requested = request.user_agent.clone();

            let stored = login::by_browser(
                ByBrowser {
                    browser: &found,
                    user_agent_pinned: requested.is_some(),
                    renewing,
                    method: match place {
                        Place::Window => Method::Browser,
                        Place::Link => Method::Remote,
                    },
                },
                ready.store,
                paths,
                &cancel,
                engine.limits(),
                async |opened: Opened<'_>| {
                    says.opening(&found, place, opened.kept_at);
                    #[cfg(feature = "testing")]
                    if let Some(handed) = login::scripted_window(&cancel).await {
                        return handed;
                    }
                    match place {
                        Place::Window => {
                            login::in_a_window(
                                &found,
                                requested,
                                opened.profile,
                                &cancel,
                                &*progress,
                            )
                            .await
                        }
                        Place::Link => {
                            login::remotely(
                                &found,
                                requested,
                                opened.profile,
                                paths,
                                &cancel,
                                &*progress,
                                |relay| says.relayed(relay),
                            )
                            .await
                        }
                    }
                },
            )
            .await?;
            let Some(stored) = stored else {
                return Err(canceled());
            };
            if cx.by() == By::Agent {
                let via = match cx.yes() {
                    Some(Yes::Agent(yes)) if cx.given() => Some(yes.via),
                    _ => None,
                };
                crate::agents::mcp_acts::signed_in(
                    &paths.account(stored.viewer.pk),
                    via,
                    request.says.0.client().as_deref(),
                    request.says.0.agent(),
                );
            }
            Ok(Done(stored))
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::accounts::{Checked, SignedIn};
    use snob_core::doc::error::Reason;
    use snob_core::{Epoch, EpochMs, Pk};

    use super::*;
    use crate::accounts::login::Check;
    use crate::api::{Call, Engine};
    use crate::engine::{EngineConfig, Transport};
    use crate::foundations::facts::Held;
    use crate::store::paths::AppPaths;
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    const A: Pk = Pk::new(11);

    fn asking(renewing: Option<&str>) -> Request {
        Request {
            renewing: renewing.map(str::to_string),
            place: Place::Link,
            browser: None,
            user_agent: None,
            says: Says::default(),
        }
    }

    #[tokio::test]
    async fn only_an_agent_renewing_an_account_is_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-sign-in-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        Registry::update(&paths, |registry| {
            registry.upsert(A, "alice", Epoch::new(1));
            registry.active = Some(A);
        })
        .unwrap();
        let ahead = |by: By, renewing: Option<&str>| {
            let mut call = Call::quiet(Who::Active);
            call.by = by;
            engine.ahead::<SignIn>(&call, &asking(renewing))
        };

        for by in [By::Person, By::Agent] {
            assert!(matches!(ahead(by, None), Ok(Ahead::Go)), "a new account");
            let unknown = ahead(by, Some("carol")).err().unwrap();
            assert_eq!(unknown.reason(), Some(Reason::NoSuchAccount));
            let Ok(Ahead::Ask { question, at }) = ahead(by, Some("alice")) else {
                panic!("an account here is asked about");
            };
            assert_eq!(at, AskAt::OfAnAgent);
            assert_eq!(question.about, About::Accounts);
            assert!(question.text.contains("@alice"), "{}", question.text);
        }
        assert_eq!(
            SignIn::who(&asking(Some("alice")), Who::Active),
            Who::Named("alice".into())
        );
        assert_eq!(SignIn::who(&asking(None), Who::Pk(A)), Who::Nobody);
    }

    fn stored(check: Check) -> Stored {
        Stored {
            check,
            ..stored_sample()
        }
    }

    #[test]
    fn a_stored_session_is_one_document() {
        let confirmed = stored(Check::Confirmed).document();
        assert_eq!(confirmed, snob_core::doc::accounts::signed_in());
        assert_eq!(samples()[0].1, confirmed.to_json());
        insta::assert_snapshot!(
            Done::NAME,
            serde_json::to_string_pretty(&Done(stored(Check::Confirmed)).to_json()).unwrap()
        );

        let mut skipped = stored(Check::Skipped(Held {
            until_ms: EpochMs::new(90_000),
            braked: Vec::new(),
        }));
        skipped.was_active = Some(skipped.viewer.clone());
        skipped.stays_signed_in = skipped.was_active.clone();
        let document = skipped.document();
        assert_eq!(document.check, Checked::Skipped);
        assert_eq!(document.held_until, Some(Epoch::new(90)));
        assert_eq!(document.previous, None, "the same one is no previous one");
        let lines: Vec<&str> = document.text.lines().collect();
        assert_eq!(lines[0], "Session stored in the system keyring.");
        assert!(
            lines[1].starts_with("Warning: it was not checked: "),
            "{}",
            lines[1]
        );
        assert!(
            lines[2].starts_with("@other stays signed in; "),
            "{}",
            lines[2]
        );
        assert_eq!(lines.len(), 3);
        assert_eq!(
            schema_of(&document),
            Ok(()),
            "what the engine builds is what the schema takes"
        );
    }

    fn schema_of(document: &SignedIn) -> Result<(), String> {
        use snob_core::doc::schema::{self, Described};
        schema::accepts(&SignedIn::schema(), &document.to_json())
    }
}
