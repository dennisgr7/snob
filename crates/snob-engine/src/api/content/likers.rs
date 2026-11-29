//! `likers`: the accounts that liked a post, as many as Instagram shows the
//! web app (`actions::posts::likers`). **They are other people's accounts,
//! so a yes comes before any request**: a link that names no post, the
//! session, a cooldown and a day whose accounts cannot pay for them are
//! refused from files first, then the question is asked, or the call must
//! carry the yes; an agent's act is recorded before the post is read.

use serde::Serialize;
use snob_core::model::post::Likers as Document;

use crate::actions::posts::{self, likers};
use crate::api::{
    About, Act, Ahead, AskAt, Before, By, Cx, Entry, Failure, Fronts, Offer, Question, Run, Sends,
    Spec, UseCase, WaitKind, WhenHeld,
};

pub struct Likers;

/// One post whose likers are read.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The post's or reel's link, or the code in it, as typed.
    pub link: String,
}

impl UseCase for Likers {
    const SPEC: Spec = Spec {
        name: "likers",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            app: Offer::No("the app opens no post"),
            ..Fronts::ALL
        },
    };
    type Request = Request;
    type Out = Document;

    /// Recorded under the post's code.
    fn act(request: &Request) -> Act {
        Act {
            action: Self::SPEC.name,
            target: Some(
                likers::link(&request.link)
                    .map_or_else(|_| request.link.clone(), |link| link.code().to_string()),
            ),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Document>, Failure> {
        let link = likers::link(&request.link)?;
        let viewer = before
            .viewer()
            .ok_or_else(crate::runtime::sentences::no_session)?;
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

    fn run(mut cx: Cx, request: Request) -> Run<Document> {
        Box::pin(async move {
            let link = likers::link(&request.link)?;
            let app = cx.account()?;
            let post = posts::fetch_link(app.client(), &link).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            Ok(posts::likers(app.client(), &post).await?)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Likers>())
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
    use crate::runtime::exit::ExitCode;
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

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

    /// An engine signed in as `ME` **that can send nothing**: a request
    /// built in it is refused before it leaves, for want of a browser.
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

    /// The acts recorded on the account, by action and target.
    fn acts(me: &AccountPaths) -> Vec<(String, Option<String>)> {
        let store = crate::store::db::Store::open(me).unwrap();
        crate::store::db::mcp_acts::last_day(store.conn(), snob_core::clock::now_ms())
            .unwrap()
            .into_iter()
            .map(|act| (act.action, act.target_name))
            .collect()
    }

    /// A call an agent's client was told yes to, bound to `ME`.
    fn agents() -> Call {
        Call {
            by: By::Agent,
            ..Call::quiet(Who::Pk(ME)).with_yes(Yes::Agent(AgentYes {
                via: Via::Form,
                client: Some("a client".into()),
                writes_a_day: 10,
                bound_to: ME,
            }))
        }
    }

    /// A person at a terminal who answers `yes`, and what they were shown.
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

    /// A refusal that came before the first request: not the refusal of a
    /// request this engine cannot send.
    fn refused_ahead(failure: &Failure) {
        assert!(
            !failure.doc.message.contains("browser"),
            "a request was built: {failure:?}"
        );
    }

    /// **The act is recorded before the first request**: the post's read
    /// is the first thing this engine refuses, and the act is there.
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

        // A person's yes is no agent's act.
        let _ = sandbox
            .engine
            .run::<Likers>(Call::quiet(Who::Active).with_yes(Yes::Person), of(CODE))
            .await;
        assert_eq!(acts(&sandbox.me).len(), 1);
    }

    /// No terminal and no yes, a person's or an agent's: **exit 130, with
    /// nothing sent and nothing recorded**, refused after the files said
    /// the read could be made.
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
            refused_ahead(&refused);
            assert_eq!(refused.kind(), ExitCode::Interrupted);
            assert_eq!(refused.reason(), Some(Reason::ConsentRequired));
        }
        assert!(acts(&sandbox.me).is_empty());
    }

    /// A person is asked the one question before anything is sent, and a no
    /// is `declined`, exit 130; a yes goes on to the post's read.
    #[tokio::test]
    async fn a_person_is_asked_first_and_a_no_sends_nothing() {
        let sandbox = sandbox("asked").await;
        let (call, person) = at_a_terminal(false);
        let declined = sandbox
            .engine
            .run::<Likers>(call, of(CODE))
            .await
            .expect_err("a no");
        refused_ahead(&declined);
        assert_eq!(declined.kind(), ExitCode::Interrupted);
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

        // `-y` answers in advance: nobody is asked.
        let (call, person) = at_a_terminal(false);
        let _ = sandbox
            .engine
            .run::<Likers>(call.with_yes(Yes::Person), of(CODE))
            .await;
        assert!(person.seen.lock().unwrap().is_empty());
    }

    /// The question is snob's words and the code alone, whatever link it
    /// came in, and the person is told what it reads before it.
    #[test]
    fn the_question_names_the_post_by_its_code() {
        assert_eq!(
            likers::question(CODE),
            "Read the accounts that liked the post DYflVZABgAL on Instagram? They are other \
             people's accounts, about a hundred of them."
        );
        assert!(likers::READING.contains("other people"));
    }

    /// From files, before anybody is asked: a link that names no post, a
    /// cooldown, and a day whose accounts cannot pay for a post's likers,
    /// for a person and for an agent.
    #[tokio::test]
    async fn what_the_files_refuse_is_refused_before_anybody_is_asked() {
        let sandbox = sandbox("ahead").await;
        let (person, asked) = at_a_terminal(true);
        let refused = sandbox
            .engine
            .run::<Likers>(person.clone(), of("https://example.com/p/x/"))
            .await
            .expect_err("no post");
        refused_ahead(&refused);
        assert_eq!(refused.kind(), ExitCode::Error);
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
            refused_ahead(&refused);
            assert_eq!(refused.kind(), ExitCode::Error);
            assert!(refused.doc.message.contains("nearly spent"), "{refused:?}");
        }

        crate::runtime::budget::start_cooldown_for_test(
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
            assert_eq!(refused.kind(), ExitCode::RateLimited);
            assert!(refused.doc.message.ends_with(doing), "{refused:?}");
        }
        assert!(asked.seen.lock().unwrap().is_empty(), "nobody was asked");
        assert!(acts(&sandbox.me).is_empty(), "nothing was recorded");
    }
}
