//! What snob keeps on this computer, measured, and the two kinds of it a
//! person may remove from the app: the cache, which the views fetch again,
//! and an account's history (`runtime::storage`). **Measuring opens no
//! database**, and none of it sends anything. Offered by the app alone.

use serde::Serialize;
use snob_core::Pk;

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::runtime::storage::{self, Outcome};

pub struct Storage;

/// What the storage page asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// What is kept, by kind and by account.
    Measure,
    /// The cache of `only`, or of every account.
    ClearCache { only: Option<Pk> },
    /// The history of `only`, or of every account; what paces an account
    /// stays (`storage::forget_history`).
    ForgetHistory { only: Option<Pk> },
}

/// Not decided yet: whether a person at a terminal or an agent may clear
/// what is kept from there.
const NOT_DECIDED: &str = "not decided: may a person or an agent clear history from here";

impl UseCase for Storage {
    const SPEC: Spec = Spec {
        name: "storage",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(NOT_DECIDED),
            mcp: Offer::No(NOT_DECIDED),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Outcome;

    fn run(cx: Cx, request: Request) -> Run<Outcome> {
        let paths = cx.engine().paths().clone();
        Box::pin(async move {
            // Each walks or removes files: off the async workers.
            let done = tokio::task::spawn_blocking(move || match request {
                Request::Measure => Outcome::Kept(storage::kept(&paths)),
                Request::ClearCache { only } => {
                    Outcome::Cleared(storage::clear_cache(&paths, only))
                }
                Request::ForgetHistory { only } => {
                    Outcome::Forgotten(storage::forget_every(&paths, only))
                }
            })
            .await
            .map_err(anyhow::Error::from)?;
            Ok(done)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Storage>())
}

#[cfg(test)]
mod tests {
    use snob_core::Epoch;

    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Layout, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    /// What is kept lists the account with a directory here, its cache
    /// cleared frees it, and its history forgotten is told.
    #[tokio::test]
    async fn the_storage_page_measures_clears_and_forgets() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let me = Pk::new(42);
        let account = paths.account(me);
        drop(crate::store::db::Store::open(&account).unwrap());
        let cache = account.cache_dir();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("kept.json"), b"{}").unwrap();
        Registry::update(&paths, |registry| registry.upsert(me, "me", Epoch::new(1))).unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-storage-case-{}", std::process::id()));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        let run = |request| engine.run::<Storage>(Call::quiet(Who::Nobody), request);

        let Outcome::Kept(kept) = run(Request::Measure).await.unwrap() else {
            panic!("measured");
        };
        let held = kept.accounts.iter().find(|held| held.pk == me).unwrap();
        assert!(!held.signed_in && held.history.bytes > 0 && held.cache.bytes > 0);
        assert_eq!(held.username.as_deref(), Some("me"));

        let Outcome::Cleared(cleared) = run(Request::ClearCache { only: Some(me) }).await.unwrap()
        else {
            panic!("cleared");
        };
        assert!(cleared.freed.bytes > 0 && cleared.failure.is_none());
        assert!(!cache.join("kept.json").exists());

        let Outcome::Forgotten(forgotten) =
            run(Request::ForgetHistory { only: None }).await.unwrap()
        else {
            panic!("forgotten");
        };
        assert!(forgotten.busy.is_empty() && forgotten.failed.is_empty());
    }
}
