use serde::Serialize;
use snob_core::doc::likers::Likers as Read;

use crate::actions::posts::{self, likers};
use crate::api::{
    About, Act, Ahead, AskAt, Before, By, Cx, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, WaitKind, WhenHeld,
};

pub struct Likers;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub link: String,
}

impl UseCase for Likers {
    const SPEC: Spec = Spec {
        name: "likers",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            app: Offer::No(
                "the app's post viewer shows a post as it opens and names no likers, other \
                 people's accounts that are read only after a yes",
            ),
            ..Fronts::ALL
        },
    };
    type Request = Request;
    type Out = Read;

    fn act(request: &Request) -> Act {
        Act {
            action: Self::SPEC.name,
            target: Some(
                likers::link(&request.link)
                    .map_or_else(|_| request.link.clone(), |link| link.code().to_string()),
            ),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Read>, Failure> {
        let link = likers::link(&request.link)?;
        let viewer = before
            .viewer()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        let left = match before.by() {
            By::Agent => before
                .check(WaitKind::None, None, "nothing can be sent")?
                .budget
                .accounts_left(),
            By::Person => {
                let engine = before.engine();
                let paths = engine.paths().account(viewer.pk);
                likers::left_ahead(
                    &engine.secrets().session_of(&paths),
                    &paths,
                    crate::engine::REFUSED_IN_A_COOLDOWN,
                )?
            }
        };
        likers::refuse_short_day(left)?;
        Ok(Ahead::Ask {
            question: Question {
                text: likers::question(link.code()),
                warning: Some(likers::READING.to_string()),
                about: About::Likers,
            },
            at: AskAt::Now,
        })
    }

    fn run(mut cx: Cx, request: Request) -> Run<Read> {
        Box::pin(async move {
            let link = likers::link(&request.link)?;
            let app = cx.account()?;
            let post = posts::fetch_link(&app, &link).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            Ok(posts::likers(&app, &post).await?)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use snob_core::doc::error::Reason;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{AgentYes, Ask, Call, Engine, Front, Via, Who, Yes};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;
    use snob_core::outcome::Outcome;

    const ME: Pk = Pk::new(42);
    const CODE: &str = "DYflVZABgAL";

    struct Sandbox {
        _tmp: tempfile::TempDir,
        engine: Engine,
        me: AccountPaths,
        secrets: SecretStore,
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = self.secrets.session_of(&self.me).delete();
        }
    }

    async fn sandbox(name: &str) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-likers-{name}-{}",
            std::process::id()
        ));
        let me = paths.account(ME);
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        me.admit_session(session.created_at).unwrap();
        secrets.session_of(&me).save(&session).unwrap();
        Registry::update(&paths, |registry| {
            registry.upsert(ME, "me", Epoch::new(1));
            registry.active = Some(ME);
        })
        .unwrap();
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets.clone())
        })
        .await
        .unwrap()
        .engine;
        Sandbox {
            _tmp: tmp,
            engine,
            me,
            secrets,
        }
    }

    fn of(link: &str) -> Request {
        Request { link: link.into() }
    }

    fn acts(me: &AccountPaths) -> Vec<(String, Option<String>)> {
        let store = crate::store::db::Store::open(me).unwrap();
        crate::store::db::mcp_acts::last_day(store.conn(), snob_core::clock::now_ms())
            .unwrap()
            .into_iter()
            .map(|act| (act.action, act.target_name))
            .collect()
    }

    fn agents() -> Call {
        Call {
            by: By::Agent,
            ..Call::quiet(Who::Pk(ME)).with_yes(Yes::Agent(AgentYes {
                via: Via::Form,
                client: Some("a client".into()),
                agent: None,
                bound_to: ME,
            }))
        }
    }

    struct Person {
        yes: bool,
        seen: Mutex<Vec<String>>,
    }

    impl Ask for Person {
        fn can_ask(&self) -> bool {
            true
        }
        fn confirm(&self, question: &str) -> anyhow::Result<bool> {
            self.seen.lock().unwrap().push(question.to_string());
            Ok(self.yes)
        }
    }

    fn at_a_terminal(yes: bool) -> (Call, Arc<Person>) {
        let person = Arc::new(Person {
            yes,
            seen: Mutex::new(Vec::new()),
        });
        let ask: Arc<dyn Ask> = person.clone();
        let call = Call {
            front: Front {
                ask,
                ..Front::quiet()
            },
            ..Call::quiet(Who::Active)
        };
        (call, person)
    }

    #[tokio::test]
    async fn a_likers_yes_is_recorded_before_the_first_request() {
        let sandbox = sandbox("recorded").await;
        let link = format!("https://www.instagram.com/p/{CODE}/liked_by/");
        let failed = sandbox
            .engine
            .run::<Likers>(agents(), of(&link))
            .await
            .expect_err("nothing can be sent");
        assert!(failed.doc.message.contains("browser"), "{failed:?}");
        assert_eq!(
            acts(&sandbox.me),
            [("likers".to_string(), Some(CODE.to_string()))]
        );

        let _ = sandbox
            .engine
            .run::<Likers>(Call::quiet(Who::Active).with_yes(Yes::Person), of(CODE))
            .await;
        assert_eq!(acts(&sandbox.me).len(), 1);
    }

    #[tokio::test]
    async fn likers_without_a_terminal_or_y_exit_130_and_send_nothing() {
        let sandbox = sandbox("unattended").await;
        let agent = Call {
            by: By::Agent,
            ..Call::quiet(Who::Pk(ME))
        };
        for call in [Call::quiet(Who::Active), agent] {
            let refused = sandbox
                .engine
                .run::<Likers>(call, of(CODE))
                .await
                .expect_err("nobody to ask");
            assert_eq!(refused.kind(), Outcome::Interrupted);
            assert_eq!(refused.reason(), Some(Reason::ConsentRequired));
        }
        assert!(acts(&sandbox.me).is_empty());
    }

    #[tokio::test]
    async fn a_person_is_asked_first_and_a_no_sends_nothing() {
        let sandbox = sandbox("asked").await;
        let (call, person) = at_a_terminal(false);
        let declined = sandbox
            .engine
            .run::<Likers>(call, of(CODE))
            .await
            .expect_err("a no");
        assert_eq!(declined.kind(), Outcome::Interrupted);
        assert_eq!(declined.reason(), Some(Reason::Declined));
        assert_eq!(*person.seen.lock().unwrap(), [likers::question(CODE)]);

        let (call, person) = at_a_terminal(true);
        let went_on = sandbox
            .engine
            .run::<Likers>(call, of(CODE))
            .await
            .expect_err("nothing can be sent");
        assert!(went_on.doc.message.contains("browser"), "{went_on:?}");
        assert_eq!(person.seen.lock().unwrap().len(), 1);

        let (call, person) = at_a_terminal(false);
        let _ = sandbox
            .engine
            .run::<Likers>(call.with_yes(Yes::Person), of(CODE))
            .await;
        assert!(person.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn the_question_names_the_post_by_its_code() {
        assert_eq!(
            likers::question(CODE),
            "Read the accounts that liked the post DYflVZABgAL on Instagram? They are other \
             people's accounts, about a hundred of them."
        );
        assert!(likers::READING.contains("other people"));
    }

    #[tokio::test]
    async fn what_the_files_refuse_is_refused_before_anybody_is_asked() {
        let sandbox = sandbox("ahead").await;
        let (person, asked) = at_a_terminal(true);
        let refused = sandbox
            .engine
            .run::<Likers>(person.clone(), of("https://example.com/p/x/"))
            .await
            .expect_err("no post");
        assert_eq!(refused.kind(), Outcome::Error);
        assert!(
            refused
                .doc
                .message
                .ends_with("give a post's or a reel's link"),
            "{refused:?}"
        );

        let store = crate::store::db::Store::open(&sandbox.me).unwrap();
        store
            .conn()
            .execute(
                "INSERT INTO account_reads (at_ms, accounts) VALUES (?1, 1000000)",
                [snob_core::clock::now_ms().get()],
            )
            .unwrap();
        for call in [person.clone(), agents()] {
            let refused = sandbox
                .engine
                .run::<Likers>(call, of(CODE))
                .await
                .expect_err("a short day");
            assert_eq!(refused.kind(), Outcome::Error);
            let said = &refused.doc.message;
            assert!(
                said.starts_with("the accounts this account may read today are nearly spent")
                    && said.ends_with("; nothing was sent"),
                "{refused:?}"
            );
        }

        crate::session::budget::start_cooldown_for_test(
            &sandbox.me,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        for (call, doing) in [
            (person, "no request can be made"),
            (agents(), "nothing can be sent"),
        ] {
            let refused = sandbox
                .engine
                .run::<Likers>(call, of(CODE))
                .await
                .expect_err("a cooldown");
            assert_eq!(refused.kind(), Outcome::RateLimited);
            assert!(refused.doc.message.ends_with(doing), "{refused:?}");
        }
        assert!(asked.seen.lock().unwrap().is_empty(), "nobody was asked");
        assert!(acts(&sandbox.me).is_empty(), "nothing was recorded");
    }
}
