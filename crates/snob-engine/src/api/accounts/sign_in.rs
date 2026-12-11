//! `login`: an account signed in from a browser of snob's own, on the
//! computer snob runs on. **Whoever starts it, the person signs in**: the
//! request names no credential and takes none, and the only thing a front is
//! handed while it runs is where the person does it ([`Told`]): a window
//! here, or the page of a relay (`accounts::relay`) for a person who is not
//! in front of this computer. A pasted session stays the command line's own,
//! since a request never holds a secret.
//!
//! A person goes on without a yes. An agent needs one to sign in again as an
//! account already here: its profile may still be signed in, which stores
//! that session with nobody acting, and the account becomes the active one.
//! Another account asks nothing: its profile is new, so nothing is stored
//! unless the person signs in, and there is no account yet to bind a yes to.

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

/// Where the person signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// A window of snob's browser, on this computer's screen.
    Window,
    /// That browser without a window, shown in a page the person opens from
    /// wherever they are.
    Link,
}

/// What a front is told while a sign-in runs, to say it to the person.
pub trait Told: Send + Sync {
    /// The browser is about to start on a profile kept at `kept_at`.
    fn opening(&self, browser: &Browser, place: Place, kept_at: &Path) {
        let _ = (browser, place, kept_at);
    }

    /// The login page is on, and `relay` shows it ([`Place::Link`]).
    fn relayed(&self, relay: &Relay) {
        let _ = relay;
    }

    /// The agent's client, as its front names it, for the record of an
    /// agent's acts.
    fn client(&self) -> Option<String> {
        None
    }

    /// Which agent, as the OAuth grant its call came in under says.
    fn agent(&self) -> Option<snob_core::doc::mcp::AgentKind> {
        None
    }
}

/// A front with nothing to say.
struct Silent;

impl Told for Silent {}

/// The front's [`Told`], carried by the request and never written with it.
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
    /// The account to sign in again as, on its own browser profile, by
    /// username or pk; none for an account that is not here yet.
    pub renewing: Option<String>,
    pub place: Place,
    /// Which installed browser, by its name; none for the preferred one.
    pub browser: Option<String>,
    /// The User-Agent the person gave outright, when they gave one.
    pub user_agent: Option<String>,
    #[serde(skip)]
    pub says: Says,
}

/// A sign-in that stored a session.
#[derive(Debug)]
pub struct Done(pub Stored);

impl Document for Done {
    const NAME: &'static str = "login";

    fn to_json(&self) -> serde_json::Value {
        self.0.document().to_json()
    }
}

/// A second account signed in, confirmed, in place of the one in use: what
/// `snob_core::doc::accounts::signed_in` is the document of.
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

/// Read by no code: pins [`Done`] to the `login` document for the documents
/// guard (`snob-core`'s `tests/documents.rs`).
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    vec![(Done::NAME, Done(stored_sample()).to_json())]
}

/// Whether a test's script stands in for the browser.
fn scripted() -> bool {
    #[cfg(feature = "testing")]
    return std::env::var_os("SNOB_TEST_LOGIN").is_some();
    #[cfg(not(feature = "testing"))]
    false
}

/// Whether a window of snob's browser can open on this computer: one that
/// has a display, or a test's script standing in for the window, unless the
/// test says there is no display (`SNOB_TEST_NO_WINDOW`).
pub fn window_opens() -> bool {
    #[cfg(feature = "testing")]
    if std::env::var_os("SNOB_TEST_NO_WINDOW").is_some() {
        return false;
    }
    scripted() || seat::Seat::here().window != seat::Window::Nowhere
}

/// The refusal of a window where none opens, saying what the person can do.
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

/// The browser named, or the preferred one.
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
    /// The one request a sign-in sends, the check of its session, is charged
    /// to the account that signed in (`login::finish`), which no call can
    /// name ahead: nothing is opened through [`Cx`]. In a cooldown the
    /// session is stored unchecked.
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

    /// The account signed in again as, or nobody: a new account is none of
    /// those here, whichever the call was given.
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
            // Before the browser opens: a login done in it would have
            // nowhere to go.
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
            // Refused before anything opens where there is no display, so
            // the checks ahead are read on the one that needs none.
            place: Place::Link,
            browser: None,
            user_agent: None,
            says: Says::default(),
        }
    }

    /// Signing in again as an account here needs an agent's yes, bound to
    /// that account, and none of a person; another account asks nothing of
    /// either; a name that is no account's is refused before anything.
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

    /// The document is the sentences a terminal prints, and what a program
    /// reads beside them.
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
