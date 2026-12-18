//! `mcp_key_change`: makes the key a client presents to `snob mcp --listen`
//! and keeps it in the system keyring, or removes it from there. **A key made
//! rides beside the document** (`McpKeyChanged::made`), once, for the front
//! to hand the person alone; never in its JSON, a log or a file of snob's.
//! **The keyring alone is touched**: a key in `SNOB_MCP_KEY` stays the one
//! in force wherever it is set, and the document says so. A key made for that
//! variable is kept nowhere and leaves the keyring as it is.

use serde::Serialize;
use snob_core::doc::mcp::{KeyHeld, KeyState, KeyringBefore, McpKeyChanged};
use snob_core::outcome::Outcome;
use snob_core::secret::Secret;

use crate::agents::mcp_server::key::{self, Key};
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::foundations::exit::ExitError;
use crate::local::secrets::{Kind, SecretStore, Stored};

pub struct KeyChange;

/// What is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// A new key, kept in the keyring; `replace` lets it take the place of
    /// one there, which every client given the old one stops working with.
    /// Refused where there is no keyring.
    New { replace: bool },
    /// [`Request::New`], and where there is no keyring the key is still made,
    /// kept nowhere (`McpKeyChanged::kept`), for a front that shows it.
    NewKeptIfPossible { replace: bool },
    /// A key for `SNOB_MCP_KEY`: made, kept nowhere, the keyring left as it
    /// is, a key it holds included, since another server may be serving that
    /// one.
    NewForEnvironment,
    /// The key in the keyring removed.
    Revoke,
}

impl UseCase for KeyChange {
    const SPEC: Spec = Spec {
        name: "mcp_key_change",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = McpKeyChanged;

    fn run(cx: Cx, request: Request) -> Run<McpKeyChanged> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let secrets = engine.secrets();
            let changed = match request {
                Request::New { replace } => new(secrets, replace, true)?,
                Request::NewKeptIfPossible { replace } => new(secrets, replace, false)?,
                Request::NewForEnvironment => Changed {
                    made: Some(Key::generate()?.secret()),
                    kept: false,
                    before: KeyringBefore::Untouched,
                    was: None,
                },
                Request::Revoke => revoke(secrets)?,
            };
            Ok(McpKeyChanged {
                key: now(secrets),
                made: changed.made,
                kept: changed.kept,
                before: changed.before,
                was: changed.was,
            })
        })
    }
}

/// What a change did, before the key now in force is read.
struct Changed {
    made: Option<Secret>,
    kept: bool,
    before: KeyringBefore,
    was: Option<String>,
}

/// What the keyring held, and the fingerprint of a key in it.
fn held(stored: &Stored) -> (KeyringBefore, Option<String>) {
    match stored {
        Stored::Found(secret) => (
            KeyringBefore::Key,
            Key::parse(secret.expose())
                .ok()
                .map(|key| key.fingerprint()),
        ),
        Stored::Nothing => (KeyringBefore::Nothing, None),
        Stored::Unreachable => (KeyringBefore::Unreachable, None),
    }
}

/// What a new key does, given what the keyring holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Keep a new key, replacing whatever was there.
    Keep,
    /// There is one, and `replace` was not given.
    Refuse,
    /// There is no keyring: make one and keep nothing.
    KeepNothing,
    /// There is no keyring, and the front wants one kept.
    NoKeyring,
}

fn plan(stored: &Stored, replace: bool, needs_keyring: bool) -> Plan {
    match stored {
        Stored::Found(_) if !replace => Plan::Refuse,
        Stored::Found(_) | Stored::Nothing => Plan::Keep,
        Stored::Unreachable if needs_keyring => Plan::NoKeyring,
        Stored::Unreachable => Plan::KeepNothing,
    }
}

/// A new key kept in the keyring, refused where one is kept and `replace`
/// does not say to take its place, and, with `needs_keyring`, where there is
/// no keyring (the key would be kept nowhere, and a front shows none).
fn new(secrets: &SecretStore, replace: bool, needs_keyring: bool) -> anyhow::Result<Changed> {
    let stored = secrets.load_secret(Kind::McpKey)?;
    let plan = plan(&stored, replace, needs_keyring);
    let (before, was) = held(&stored);
    drop(stored);
    match plan {
        Plan::Refuse => {
            return Err(ExitError::new(
                Outcome::Error,
                "there is already an MCP key in the system keyring",
            )
            .with_hint(
                "\"snob mcp key new --force\" replaces it, and every client given the old one \
                 stops working",
            )
            .into());
        }
        Plan::NoKeyring => return Err(key::no_keyring().into()),
        Plan::Keep | Plan::KeepNothing => {}
    }
    let made = Key::generate()?;
    let kept = plan == Plan::Keep;
    if kept {
        secrets.save_secret(Kind::McpKey, &made.secret())?;
    }
    Ok(Changed {
        made: Some(made.secret()),
        kept,
        before,
        was,
    })
}

/// The key in the keyring removed, whichever it is.
fn revoke(secrets: &SecretStore) -> anyhow::Result<Changed> {
    let stored = secrets.load_secret(Kind::McpKey)?;
    let (before, was) = held(&stored);
    drop(stored);
    secrets.forget_secret(Kind::McpKey)?;
    Ok(Changed {
        made: None,
        kept: false,
        before,
        was,
    })
}

/// Where the key a server started now would take is, as the settings say it.
fn now(secrets: &SecretStore) -> KeyState {
    match key::load(secrets) {
        Ok(Some((found, source))) => KeyState {
            held: source.held(),
            fingerprint: Some(found.fingerprint()),
        },
        Ok(None) => KeyState {
            held: KeyHeld::Nowhere,
            fingerprint: None,
        },
        Err(_) => KeyState {
            held: KeyHeld::Unreadable,
            fingerprint: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::Document;

    use super::*;
    use crate::api::{Call, Who};
    use crate::engine::{Engine, EngineConfig, Layout, Transport};
    use crate::store::paths::AppPaths;

    async fn sandbox(name: &str) -> (tempfile::TempDir, Engine, SecretStore) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-mcp-key-change-{name}-{}",
            std::process::id()
        ));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths, secrets.clone())
        })
        .await
        .unwrap()
        .engine;
        (tmp, engine, secrets)
    }

    /// Removes the key a test that fails would leave in the keyring.
    struct Forgotten(SecretStore);

    impl Drop for Forgotten {
        fn drop(&mut self) {
            let _ = self.0.forget_secret(Kind::McpKey);
        }
    }

    /// A key is made once, refused a second time unless it replaces the
    /// first, handed over beside the document alone, and removed again.
    #[tokio::test]
    async fn a_key_is_made_replaced_and_revoked_in_the_keyring() {
        let (_tmp, engine, secrets) = sandbox("cycle").await;
        let _forgotten = Forgotten(secrets.clone());
        if std::env::var_os(key::ENV).is_some_and(|set| !set.is_empty()) {
            return; // that key is the one in force, whatever the keyring holds
        }
        if secrets
            .save_secret(Kind::McpKey, &Key::generate().unwrap().secret())
            .is_err()
        {
            return; // no keyring on this machine
        }
        secrets.forget_secret(Kind::McpKey).unwrap();
        let run = |request| engine.run::<KeyChange>(Call::quiet(Who::Nobody), request);

        let first = run(Request::New { replace: false }).await.unwrap();
        let made = first.made.clone().expect("a key made is handed over");
        assert!(made.expose().starts_with(key::PREFIX));
        assert!(!first.to_json().to_string().contains(made.expose()));
        assert_eq!(first.key.held, KeyHeld::Keyring);
        assert!(first.kept);
        assert_eq!(first.before, KeyringBefore::Nothing);
        let print = first.key.fingerprint.clone().unwrap();
        assert_eq!(print, Key::parse(made.expose()).unwrap().fingerprint());

        let refused = run(Request::New { replace: false }).await;
        assert!(refused.is_err(), "one is kept already");
        assert_eq!(
            secrets
                .load_secret(Kind::McpKey)
                .unwrap()
                .found()
                .unwrap()
                .expose(),
            made.expose(),
            "nothing replaced on a refusal"
        );

        let second = run(Request::New { replace: true }).await.unwrap();
        assert_ne!(second.key.fingerprint.as_deref(), Some(print.as_str()));
        assert_eq!(second.before, KeyringBefore::Key);
        assert_eq!(second.was.as_deref(), Some(print.as_str()));

        let revoked = run(Request::Revoke).await.unwrap();
        assert!(revoked.made.is_none());
        assert_eq!(revoked.before, KeyringBefore::Key);
        assert_eq!(revoked.was, second.key.fingerprint);
        assert!(matches!(
            secrets.load_secret(Kind::McpKey).unwrap(),
            Stored::Nothing
        ));
    }

    /// A key is kept only where there is room for it.
    #[test]
    fn a_key_is_kept_only_where_there_is_room_for_it() {
        let found = || Stored::Found(Secret::new(Key::generate().unwrap().expose()));
        assert_eq!(plan(&found(), false, true), Plan::Refuse);
        assert_eq!(plan(&found(), false, false), Plan::Refuse);
        assert_eq!(plan(&found(), true, true), Plan::Keep);
        assert_eq!(plan(&Stored::Nothing, false, true), Plan::Keep);
        assert_eq!(plan(&Stored::Nothing, true, false), Plan::Keep);
        assert_eq!(plan(&Stored::Unreachable, false, true), Plan::NoKeyring);
        assert_eq!(plan(&Stored::Unreachable, false, false), Plan::KeepNothing);
    }

    /// A key for the variable is made and kept nowhere, the keyring left as
    /// it is.
    #[tokio::test]
    async fn a_key_for_the_environment_is_kept_nowhere() {
        let (_tmp, engine, secrets) = sandbox("env").await;
        let made = engine
            .run::<KeyChange>(Call::quiet(Who::Nobody), Request::NewForEnvironment)
            .await
            .unwrap();
        let key = made.made.clone().expect("a key made is handed over");
        assert!(Key::parse(key.expose()).is_ok());
        assert!(!made.kept);
        assert_eq!(made.before, KeyringBefore::Untouched);
        assert!(!made.to_json().to_string().contains(key.expose()));
        assert!(!matches!(
            secrets.load_secret(Kind::McpKey).unwrap(),
            Stored::Found(_)
        ));
    }
}
