//! `mcp_key_change`: makes the key a client presents to `snob mcp --listen`
//! and keeps it in the system keyring, or removes it from there. **A key made
//! rides beside the document** (`McpKeyChanged::made`), once, for the front
//! to hand the person alone; never in its JSON, a log or a file of snob's.
//! **The keyring alone is touched**: a key in `SNOB_MCP_KEY` stays the one
//! in force wherever it is set, and the document says so.

use serde::Serialize;
use snob_core::doc::mcp::{KeyHeld, KeyState, McpKeyChanged};
use snob_core::outcome::Outcome;
use snob_core::secret::Secret;

use crate::agents::mcp_server::key::{self, Key};
use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::foundations::exit::ExitError;
use crate::local::secrets::{Kind, SecretStore, Stored};

pub struct KeyChange;

/// What is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// A new key, kept in the keyring; `replace` lets it take the place of
    /// one there, which every client given the old one stops working with.
    New { replace: bool },
    /// The key in the keyring removed.
    Revoke,
}

impl UseCase for KeyChange {
    const SPEC: Spec = Spec {
        name: "mcp_key_change",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(
                "\"snob mcp key new\" and \"snob mcp key revoke\" make and remove it, and print a \
                 key made only to a terminal unless told otherwise",
            ),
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
            let made = match request {
                Request::New { replace } => Some(new(secrets, replace)?),
                Request::Revoke => {
                    secrets
                        .forget_secret(Kind::McpKey)
                        .map_err(anyhow::Error::from)?;
                    None
                }
            };
            Ok(McpKeyChanged {
                key: now(secrets),
                made,
            })
        })
    }
}

/// A new key kept in the keyring, refused where there is no keyring (it
/// would be kept nowhere, and a front shows no key) or where one is kept
/// and `replace` does not say to take its place.
fn new(secrets: &SecretStore, replace: bool) -> anyhow::Result<Secret> {
    match secrets.load_secret(Kind::McpKey)? {
        Stored::Found(_) if !replace => {
            return Err(ExitError::new(
                Outcome::Error,
                "there is already an MCP key in the system keyring",
            )
            .with_hint("replacing it stops every client given the old one")
            .into());
        }
        Stored::Unreachable => return Err(key::no_keyring().into()),
        Stored::Found(_) | Stored::Nothing => {}
    }
    let made = Key::generate()?;
    secrets.save_secret(Kind::McpKey, &made.secret())?;
    Ok(made.secret())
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

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<KeyChange>())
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

    /// A key is made once, refused a second time unless it replaces the
    /// first, handed over beside the document alone, and removed again.
    #[tokio::test]
    async fn a_key_is_made_replaced_and_revoked_in_the_keyring() {
        let (_tmp, engine, secrets) = sandbox("cycle").await;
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

        let revoked = run(Request::Revoke).await.unwrap();
        assert!(revoked.made.is_none());
        assert!(matches!(
            secrets.load_secret(Kind::McpKey).unwrap(),
            Stored::Nothing
        ));
    }
}
