//! `flag_change`: development flags turned on, off, or back to what the
//! build ships, kept in `flags.json` (`local::flags`). **Refused in a
//! released build** (`flags_fixed`) before anything is written. Sends
//! nothing and acts as nobody.

use serde::Serialize;
use snob_core::doc::flags::{Done, Flags as Listed};
use snob_core::flags::Flag;

use crate::api::{
    Ahead, Before, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who,
};
use crate::local::flags;

pub struct FlagChange;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    TurnOn(Vec<Flag>),
    TurnOff(Vec<Flag>),
    /// Back to what the build ships: these, or every flag when none is
    /// named.
    Reset(Vec<Flag>),
}

impl UseCase for FlagChange {
    const SPEC: Spec = Spec {
        name: "flag_change",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::THE_APP_FOLLOWS_THEM),
        },
    };
    type Request = Request;
    type Out = Listed;

    /// It reads no account's files.
    fn who(_: &Request, _: Who) -> Who {
        Who::Nobody
    }

    fn ahead(before: &Before<'_>, _: &Request) -> Result<Ahead<Listed>, Failure> {
        if before.engine().flags().fixed() {
            return Err(anyhow::Error::from(flags::fixed()).into());
        }
        Ok(Ahead::Go)
    }

    fn run(cx: Cx, request: Request) -> Run<Listed> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let (named, to, done) = match &request {
                Request::TurnOn(named) => (named, Some(true), Done::TurnedOn),
                Request::TurnOff(named) => (named, Some(false), Done::TurnedOff),
                Request::Reset(named) => (named, None, Done::Reset),
            };
            flags::change(engine.paths(), named, to)?;
            Ok(Listed::of(&engine.read_flags_again(), done))
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<FlagChange>())
}

#[cfg(test)]
mod tests {
    use snob_core::flags::Source;

    use super::*;
    use crate::api::{Call, Engine};
    use crate::engine::{EngineConfig, Layout, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    async fn engine() -> (tempfile::TempDir, AppPaths, Engine) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-flags-case-{}", std::process::id()));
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

    /// Turned on, off and reset, the file keeps it and the engine's flags
    /// follow, unless the environment says otherwise.
    #[tokio::test]
    async fn a_person_turns_a_flag_on_and_off_and_back_to_the_build() {
        let (_tmp, paths, engine) = engine().await;
        let run = |request| engine.run::<FlagChange>(Call::quiet(Who::Active), request);
        if std::env::var_os("SNOB_FLAGS").is_some() {
            return;
        }
        let listed = engine
            .run::<super::super::Flags>(Call::quiet(Who::Active), ())
            .await
            .unwrap();
        assert!(!listed.fixed && listed.done == Done::Shown);
        assert_eq!(listed.flags.len(), Flag::ALL.len());

        let on = run(Request::TurnOn(vec![Flag::Search])).await.unwrap();
        assert_eq!(on.done, Done::TurnedOn);
        assert!(on.flags[0].on && on.flags[0].from == Source::File, "{on:?}");
        assert!(engine.flags().on(Flag::Search));
        assert!(flags::file(&paths).is_file());

        let off = run(Request::TurnOff(vec![Flag::Search])).await.unwrap();
        assert!(!off.flags[0].on && off.flags[0].from == Source::File);
        assert!(!engine.flags().on(Flag::Search));

        let reset = run(Request::Reset(Vec::new())).await.unwrap();
        assert_eq!(reset.done, Done::Reset);
        assert_eq!(reset.flags[0].from, Source::Build);
        assert_eq!(engine.flags().on(Flag::Search), Flag::Search.ships());
    }
}
