use serde::Serialize;
use snob_core::doc::flags::{Done, Flags as Listed};
use snob_core::flags::Flag;

use crate::api::{
    About, Ahead, AskAt, Before, By, Cx, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, WhenHeld, Who,
};
use crate::local::flags;

pub struct FlagChange;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    TurnOn(Vec<Flag>),
    TurnOff(Vec<Flag>),
    Reset(Vec<Flag>),
}

impl UseCase for FlagChange {
    const SPEC: Spec = Spec {
        name: "flag_change",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(super::THE_APP_FOLLOWS_THEM),
        },
    };
    type Request = Request;
    type Out = Listed;

    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Pk(pk) => Who::Pk(pk),
            _ => Who::Nobody,
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Listed>, Failure> {
        if before.engine().flags().fixed() {
            return Err(anyhow::Error::from(flags::fixed()).into());
        }
        if before.by() != By::Agent {
            return Ok(Ahead::Go);
        }
        let ids = |named: &[Flag]| {
            named
                .iter()
                .map(|flag| flag.id())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let text = match request {
            Request::TurnOn(named) => format!(
                "Turn on the development flags {} of snob on this computer?",
                ids(named)
            ),
            Request::TurnOff(named) => format!(
                "Turn off the development flags {} of snob on this computer?",
                ids(named)
            ),
            Request::Reset(named) if named.is_empty() => {
                "Set every development flag of snob on this computer back to what this build \
                 ships?"
                    .to_string()
            }
            Request::Reset(named) => format!(
                "Set the development flags {} of snob on this computer back to what this build \
                 ships?",
                ids(named)
            ),
        };
        Ok(Ahead::Ask {
            question: Question {
                text,
                warning: None,
                about: About::Settings,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<Listed> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let (named, to, done) = match &request {
                Request::TurnOn(named) => (named, Some(true), Done::TurnedOn),
                Request::TurnOff(named) => (named, Some(false), Done::TurnedOff),
                Request::Reset(named) => (named, None, Done::Reset),
            };
            cx.record_act()?;
            flags::change(engine.paths(), named, to)?;
            Ok(Listed::of(&engine.read_flags_again(), done))
        })
    }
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

    #[tokio::test]
    async fn an_agent_changes_a_flag_only_after_a_yes_and_it_is_recorded() {
        use snob_core::doc::error::Reason;
        use snob_core::{Epoch, Pk};

        use crate::api::{AgentYes, By, Via, Yes};
        use crate::store::db::{Store, mcp_acts};
        use crate::store::registry::Registry;

        const A: Pk = Pk::new(11);
        let (_tmp, paths, engine) = engine().await;
        if std::env::var_os("SNOB_FLAGS").is_some() {
            return;
        }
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

        let asked = engine
            .run::<FlagChange>(agent(None), Request::TurnOn(vec![Flag::Search]))
            .await
            .unwrap_err();
        assert_eq!(asked.reason(), Some(Reason::ConsentRequired));
        assert!(!flags::file(&paths).is_file(), "nothing changed");

        let yes = Yes::Agent(AgentYes {
            via: Via::Chat,
            client: Some("tester 1.0".into()),
            agent: None,
            bound_to: A,
        });
        let on = engine
            .run::<FlagChange>(agent(Some(yes)), Request::TurnOn(vec![Flag::Search]))
            .await
            .unwrap();
        assert_eq!(on.done, Done::TurnedOn);
        let store = Store::open(&paths.account(A)).unwrap();
        let acts = mcp_acts::last_day(store.conn(), snob_core::clock::now_ms()).unwrap();
        assert_eq!(acts.len(), 1, "{acts:?}");
        assert_eq!(acts[0].action, "flag_change");
        assert_eq!(acts[0].via, "chat");
        assert_eq!(
            mcp_acts::writes_in_the_day(store.conn(), snob_core::clock::now_ms()).unwrap(),
            0
        );
    }
}
