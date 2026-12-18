//! [`Engine::run`] and [`Engine::ahead`]: **the one order of checks** every
//! call of every front goes through. Who the call acts as, from files; what
//! the use case decides ahead, from files; the yes; the action, which reaches
//! its account only through [`Cx`]; one line logged, never the request, and
//! what it came to recorded (`telemetry`), never the request either.

use std::sync::Arc;

use super::{
    About, Ahead, AskAt, Before, By, Call, Cx, Document, Engine, Failure, Question, Sends, UseCase,
    Viewer, Yes,
};
use crate::actions::lists::cross::Incomplete;
use crate::foundations::exit::ExitError;
use snob_core::doc::error::Reason;
use snob_core::doc::mcp::{AgentAction, Permission};
use snob_core::outcome::Outcome;
use snob_core::telemetry::{self, YesAnswer};

impl Engine {
    /// Who the call acts as and what the use case decides ahead, from files
    /// only, sending nothing: MCP's check before it asks.
    pub fn ahead<U: UseCase>(
        &self,
        call: &Call,
        request: &U::Request,
    ) -> Result<Ahead<U::Out>, Failure> {
        let viewer = self.resolve(&U::who(request, call.who.clone()))?;
        let ahead = U::ahead(
            &Before {
                engine: self,
                viewer: viewer.as_ref(),
                call,
            },
            request,
        )?;
        Ok(self.permitted::<U>(call, request, ahead)?.0)
    }

    /// An agent's call held to what agents may do, once its use case has
    /// decided ahead, with whether it goes on allowed with no yes: **a
    /// write names its action or is refused**; blocked, it is refused;
    /// allowed, its question goes; asked, a question is asked where none
    /// was. With two actions (an unfollow that may withdraw a request) it
    /// is blocked when both are, allowed when both are, else asked. A
    /// person's call is not held to it.
    fn permitted<U: UseCase>(
        &self,
        call: &Call,
        request: &U::Request,
        ahead: Ahead<U::Out>,
    ) -> Result<(Ahead<U::Out>, bool), Failure> {
        if call.by != By::Agent {
            return Ok((ahead, false));
        }
        let actions = U::agents_actions(request);
        let Some(first) = actions.first() else {
            if U::SPEC.sends == Sends::Writes {
                return Err(anyhow::anyhow!(
                    "{} names no action of what agents may do, so an agent may not call it",
                    U::SPEC.name
                )
                .into());
            }
            return Ok((ahead, false));
        };
        let states: Vec<Permission> = actions
            .iter()
            .map(|action| crate::agents::mcp_server::permission(self.paths(), *action))
            .collect();
        let all = |state| states.iter().all(|kept| *kept == state);
        if all(Permission::Block) {
            return Err(blocked(*first));
        }
        let allowed = all(Permission::Allow);
        Ok(match ahead {
            Ahead::Ask { .. } if allowed => (Ahead::Go, true),
            Ahead::Go if !allowed => (
                Ahead::Ask {
                    question: Question {
                        text: format!("Let an agent {}?", what_it_does(*first)),
                        warning: None,
                        about: match U::SPEC.sends {
                            Sends::Writes => About::Write,
                            _ => About::Settings,
                        },
                    },
                    at: AskAt::OfAnAgent,
                },
                false,
            ),
            Ahead::Go => (Ahead::Go, true),
            other => (other, false),
        })
    }

    /// Runs one use case in the order every call takes, with its notices
    /// going where the call's front says.
    pub async fn run<U: UseCase>(
        &self,
        call: Call,
        request: U::Request,
    ) -> Result<U::Out, Failure> {
        self.ran::<U>(call, request, true).await
    }

    /// Runs one use case as [`Self::run`] does, **for a look a host takes on
    /// a clock of its own**: one that answered is recorded nowhere, since
    /// nobody did anything. The app's look at the automations' runs every ten
    /// seconds was 1,069 of the 3,404 events it recorded in an hour (measured
    /// December 2026). One that failed is recorded as any other.
    pub async fn look<U: UseCase>(
        &self,
        call: Call,
        request: U::Request,
    ) -> Result<U::Out, Failure> {
        self.ran::<U>(call, request, false).await
    }

    async fn ran<U: UseCase>(
        &self,
        call: Call,
        request: U::Request,
        recorded_when_answered: bool,
    ) -> Result<U::Out, Failure> {
        let notices = Arc::clone(&call.front.notices);
        let agent = call.by == By::Agent;
        let started = std::time::Instant::now();
        let ran =
            crate::foundations::host::with_notices(notices, self.in_order::<U>(call, request))
                .await;
        let took = started.elapsed();
        match &ran {
            Ok(out) => {
                tracing::debug!(
                    target: "snob_engine::api",
                    case = U::SPEC.name,
                    outcome = out.outcome().as_str(),
                    "ran"
                );
                if recorded_when_answered {
                    crate::telemetry::use_case(
                        U::SPEC.name,
                        agent,
                        out.outcome(),
                        out.reason(),
                        None,
                        took,
                    );
                }
            }
            Err(failure) => {
                tracing::debug!(
                    target: "snob_engine::api",
                    case = U::SPEC.name,
                    outcome = failure.kind().as_str(),
                    reason = failure.reason().map(|reason| reason.as_str()),
                    "ran"
                );
                let (outcome, reason) = recorded(failure);
                crate::telemetry::use_case(
                    U::SPEC.name,
                    agent,
                    outcome,
                    reason,
                    Some(failure.error()),
                    took,
                );
            }
        }
        ran
    }

    async fn in_order<U: UseCase>(
        &self,
        call: Call,
        request: U::Request,
    ) -> Result<U::Out, Failure> {
        let viewer = self.resolve(&U::who(&request, call.who.clone()))?;
        let ahead = U::ahead(
            &Before {
                engine: self,
                viewer: viewer.as_ref(),
                call: &call,
            },
            &request,
        )?;
        let (ahead, allowed) = self.permitted::<U>(&call, &request, ahead)?;
        let given = match ahead {
            Ahead::Go => false,
            Ahead::Settled(out) => return Ok(out),
            Ahead::Ask { question, at } => {
                given(&call, viewer.as_ref(), &question, at, U::SPEC.name).await?
            }
        };
        let act = U::act(&request);
        U::run(
            Cx::new(self.clone(), U::SPEC, viewer, call, given, act).allowing(allowed),
            request,
        )
        .await
    }
}

/// Whether the call goes on with a yes (`true`), goes on to be asked inside
/// or with none needed (`false`), or is refused; how it was settled is
/// recorded.
async fn given(
    call: &Call,
    viewer: Option<&Viewer>,
    question: &Question,
    at: AskAt,
    name: &str,
) -> Result<bool, Failure> {
    let said = |answer| crate::telemetry::asked(name, about(question.about), answer);
    match &call.yes {
        Some(Yes::Agent(yes)) if viewer.map(|viewer| viewer.pk) != Some(yes.bound_to) => {
            said(YesAnswer::NotForThisCall);
            Err(not_for_this_call())
        }
        Some(_) => {
            said(YesAnswer::Used);
            Ok(true)
        }
        None => match at {
            AskAt::OfAnAgent if call.by == By::Person => Ok(false),
            AskAt::Inside if call.front.ask.can_ask() => {
                said(YesAnswer::Pending);
                Ok(false)
            }
            AskAt::Now if call.front.ask.can_ask() => {
                if let Some(warning) = &question.warning {
                    call.front.progress.warn(warning);
                }
                let ask = Arc::clone(&call.front.ask);
                let text = question.text.clone();
                // As `Acting::confirm` asks: never holding a worker while the
                // person thinks.
                let yes = tokio::task::spawn_blocking(move || ask.confirm(&text))
                    .await
                    .map_err(anyhow::Error::from)??;
                if yes {
                    said(YesAnswer::Given);
                    Ok(true)
                } else {
                    said(YesAnswer::Declined);
                    Err(declined(name))
                }
            }
            AskAt::Now | AskAt::Inside | AskAt::OfAnAgent => {
                said(YesAnswer::NobodyToAsk);
                Err(consent_required(name))
            }
        },
    }
}

/// What `failure` came to, as it is recorded: a list read short
/// ([`Incomplete`]), which a front words, as the refusal every front makes of
/// it, stopped or limited, not as an error nobody named.
fn recorded(failure: &Failure) -> (Outcome, Option<Reason>) {
    let short = failure
        .error()
        .chain()
        .find_map(|cause| cause.downcast_ref::<Incomplete>());
    match short {
        Some(incomplete) => {
            let refused = Failure::read(&incomplete.outcome.refusal(incomplete.to_string()).into());
            (refused.code, refused.reason)
        }
        None => (failure.kind(), failure.reason()),
    }
}

/// What a yes was asked for, in what snob records.
fn about(about: About) -> telemetry::About {
    match about {
        About::Walk => telemetry::About::Walk,
        About::Likers => telemetry::About::Likers,
        About::Write => telemetry::About::Write,
        About::SignOut => telemetry::About::SignOut,
        About::Accounts => telemetry::About::Accounts,
        About::Automation => telemetry::About::Automation,
        About::Settings => telemetry::About::Settings,
    }
}

/// What an agent is told of `action`, blocked: nothing was sent, and where
/// the person changes it.
pub(crate) fn blocked(action: AgentAction) -> Failure {
    ExitError::new(
        Outcome::Error,
        format!(
            "the person has blocked agents from doing this ({}); nothing was sent",
            action.as_str()
        ),
    )
    .with_reason("blocked_for_agents")
    .with_hint(
        "it is the person's to change, in the app's settings under \"What agents may do\" or \
         with \"snob mcp --permission\"",
    )
    .into()
}

/// `action` in a few words, after "Let an agent".
fn what_it_does(action: AgentAction) -> &'static str {
    match action {
        AgentAction::LikePost => "like or unlike a post",
        AgentAction::LikeStory => "like or unlike a story",
        AgentAction::LikeReel => "like or unlike a reel",
        AgentAction::Save => "save or unsave a post",
        AgentAction::Repost => "repost a post to your followers",
        AgentAction::UndoRepost => "take a repost back",
        AgentAction::Follow => "follow an account",
        AgentAction::Unfollow => "unfollow an account",
        AgentAction::Withdraw => "withdraw a follow request",
        AgentAction::IncognitoOff => "turn the desktop app's Incognito off",
    }
}

fn not_for_this_call() -> Failure {
    ExitError::new(
        Outcome::Error,
        "the yes was given for another account or another call; nothing was sent",
    )
    .with_reason("not_for_this_call")
    .with_hint("ask again")
    .into()
}

fn consent_required(name: &str) -> Failure {
    crate::foundations::sentences::refuse_unattended(
        format!("{name} needs a yes"),
        "Give the yes with the call.".to_string(),
    )
    .into()
}

fn declined(name: &str) -> Failure {
    ExitError::new(
        Outcome::Interrupted,
        format!("nothing was done: {name} was not confirmed"),
    )
    .with_reason("declined")
    .into()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use snob_core::doc::error::Reason;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::super::*;
    use crate::engine::{EngineConfig, Transport};
    use crate::session::app::OpenConfig;
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;
    use snob_core::outcome::Outcome;

    const ME: Pk = Pk::new(42);

    /// What happened, in order, as the fake use case and the fake person saw it.
    #[derive(Clone, Debug, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn push(&self, line: String) {
            self.0.lock().unwrap().push(line);
        }
        fn lines(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    #[derive(Clone, Copy, Debug, serde::Serialize)]
    enum Opens {
        Account,
        Reader,
    }

    #[derive(Clone, Debug, serde::Serialize)]
    struct Request {
        #[serde(skip)]
        log: Log,
        #[serde(skip)]
        me: Option<AccountPaths>,
        #[serde(skip)]
        ask: Option<AskAt>,
        settle: bool,
        opens: Opens,
        asks_inside: bool,
    }

    impl Request {
        fn new(log: &Log, me: &AccountPaths, opens: Opens) -> Self {
            Self {
                log: log.clone(),
                me: Some(me.clone()),
                ask: None,
                settle: false,
                opens,
                asks_inside: false,
            }
        }
    }

    #[derive(Debug)]
    struct Done;

    impl super::super::Document for Done {
        const NAME: &'static str = "done";
        fn to_json(&self) -> serde_json::Value {
            serde_json::Value::Null
        }
    }

    fn acts(me: &AccountPaths) -> i64 {
        let store = crate::store::db::Store::open(me).unwrap();
        crate::store::db::mcp_acts::count(store.conn()).unwrap()
    }

    fn ahead_of(request: &Request) -> Result<Ahead<Done>, Failure> {
        request.log.push("ahead".into());
        if request.settle {
            return Ok(Ahead::Settled(Done));
        }
        Ok(match request.ask {
            Some(at) => Ahead::Ask {
                question: Question {
                    text: "go on?".into(),
                    warning: None,
                    about: About::Walk,
                },
                at,
            },
            None => Ahead::Go,
        })
    }

    fn run_of(mut cx: Cx, request: Request) -> Run<Done> {
        Box::pin(async move {
            let log = request.log.clone();
            log.push(format!("run, given {}", cx.given()));
            let app = match request.opens {
                Opens::Account => cx.account()?,
                Opens::Reader => cx.reader()?,
            };
            let me = request.me.as_ref().unwrap();
            log.push(format!("opened, {} acts", acts(me)));
            if request.asks_inside {
                let yes = app.confirm("inside?".into()).await?;
                log.push(format!("answered {yes} inside"));
            }
            Ok(Done)
        })
    }

    macro_rules! fake {
        ($name:ident, $sends:expr, $held:expr) => {
            struct $name;
            impl UseCase for $name {
                const SPEC: Spec = Spec {
                    name: stringify!($name),
                    sends: $sends,
                    held: $held,
                    fronts: Fronts::ALL,
                };
                type Request = Request;
                type Out = Done;
                fn ahead(_: &Before<'_>, request: &Request) -> Result<Ahead<Done>, Failure> {
                    ahead_of(request)
                }
                fn run(cx: Cx, request: Request) -> Run<Done> {
                    run_of(cx, request)
                }
            }
        };
    }

    fake!(Reads, Sends::Reads, WhenHeld::Refuse);
    fake!(Stored, Sends::Nothing, WhenHeld::Answer);
    fake!(Unnamed, Sends::Writes, WhenHeld::Refuse);

    /// A write that names its action, a follow.
    struct Writes;
    impl UseCase for Writes {
        const SPEC: Spec = Spec {
            name: "follow",
            sends: Sends::Writes,
            held: WhenHeld::Refuse,
            fronts: Fronts::ALL,
        };
        type Request = Request;
        type Out = Done;
        fn agents_actions(_: &Request) -> &'static [snob_core::doc::mcp::AgentAction] {
            &[snob_core::doc::mcp::AgentAction::Follow]
        }
        fn ahead(_: &Before<'_>, request: &Request) -> Result<Ahead<Done>, Failure> {
            ahead_of(request)
        }
        fn run(cx: Cx, request: Request) -> Run<Done> {
            run_of(cx, request)
        }
    }

    /// A person who answers `yes` to every question, writing it down.
    struct Person {
        log: Log,
        yes: bool,
    }

    impl Ask for Person {
        fn can_ask(&self) -> bool {
            true
        }
        fn confirm(&self, question: &str) -> anyhow::Result<bool> {
            self.log.push(format!("asked {question}"));
            Ok(self.yes)
        }
    }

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

    async fn sandbox(name: &str, spend_alone: bool) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-api-{name}-{}", std::process::id()));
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
            limits: OpenConfig {
                max_wait: None,
                spend_alone,
            },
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

    fn agents_yes(bound_to: Pk) -> Yes {
        Yes::Agent(AgentYes {
            via: Via::Form,
            client: Some("a client".into()),
            agent: None,
            bound_to,
        })
    }

    fn agent(yes: Option<Yes>) -> Call {
        Call {
            by: By::Agent,
            yes,
            ..Call::quiet(Who::Active)
        }
    }

    fn person_asked(log: &Log, yes: bool) -> Call {
        let mut call = Call::quiet(Who::Active);
        call.front.ask = Arc::new(Person {
            log: log.clone(),
            yes,
        });
        call
    }

    fn reason(failure: &Failure) -> Option<Reason> {
        failure.reason()
    }

    mod the_order_of_checks_is_fixed {
        use super::*;

        #[tokio::test]
        async fn a_use_case_that_sends_nothing_takes_no_spend_lock() {
            let sandbox = sandbox("nothing", true).await;
            let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
                .unwrap()
                .expect("nothing else holds it");
            let log = Log::default();

            sandbox
                .engine
                .run::<Stored>(
                    Call::quiet(Who::Active),
                    Request::new(&log, &sandbox.me, Opens::Reader),
                )
                .await
                .expect("a stored read takes no spend.lock");
            let refused = sandbox
                .engine
                .run::<Reads>(
                    Call::quiet(Who::Active),
                    Request::new(&log, &sandbox.me, Opens::Account),
                )
                .await
                .expect_err("a read that may send takes it");
            assert_eq!(reason(&refused), Some(Reason::Busy));
        }

        #[tokio::test]
        async fn a_cooldown_is_refused_before_the_account_is_opened() {
            let sandbox = sandbox("held", true).await;
            crate::session::budget::start_cooldown_for_test(
                &sandbox.me,
                "throttled",
                std::time::Duration::from_secs(7_200),
            )
            .unwrap();
            // Opening would refuse as busy: the cooldown is refused first.
            let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
                .unwrap()
                .expect("nothing else holds it");
            let log = Log::default();

            let refused = sandbox
                .engine
                .run::<Reads>(
                    Call::quiet(Who::Active),
                    Request::new(&log, &sandbox.me, Opens::Account),
                )
                .await
                .expect_err("a cooldown refuses");
            assert_eq!(refused.kind(), Outcome::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
            assert_eq!(log.lines(), ["ahead", "run, given false"]);
        }

        #[tokio::test]
        async fn with_no_yes_there_is_no_act_and_no_request() {
            let sandbox = sandbox("no-yes", false).await;
            let log = Log::default();
            let mut request = Request::new(&log, &sandbox.me, Opens::Account);
            request.ask = Some(AskAt::Now);

            let refused = sandbox
                .engine
                .run::<Reads>(agent(None), request)
                .await
                .expect_err("nobody gave a yes");
            assert_eq!(refused.kind(), Outcome::Interrupted);
            assert_eq!(reason(&refused), Some(Reason::ConsentRequired));
            assert_eq!(log.lines(), ["ahead"], "the use case never ran");
            assert_eq!(acts(&sandbox.me), 0);
        }

        #[tokio::test]
        async fn an_agents_yes_bound_to_another_account_is_refused() {
            let sandbox = sandbox("bound", false).await;
            let log = Log::default();
            let mut request = Request::new(&log, &sandbox.me, Opens::Account);
            request.ask = Some(AskAt::Inside);

            let refused = sandbox
                .engine
                .run::<Reads>(agent(Some(agents_yes(Pk::new(99)))), request)
                .await
                .expect_err("a yes for another account");
            assert_eq!(reason(&refused), Some(Reason::NotForThisCall));
            assert_eq!(log.lines(), ["ahead"]);
            assert_eq!(acts(&sandbox.me), 0);
        }

        #[tokio::test]
        async fn the_act_is_recorded_before_the_first_request() {
            let sandbox = sandbox("act", false).await;
            let log = Log::default();
            let mut request = Request::new(&log, &sandbox.me, Opens::Account);
            request.ask = Some(AskAt::Now);

            sandbox
                .engine
                .run::<Reads>(agent(Some(agents_yes(ME))), request)
                .await
                .unwrap();
            assert_eq!(
                log.lines(),
                ["ahead", "run, given true", "opened, 1 acts"],
                "recorded as the account is handed over, before anything is sent"
            );
        }

        #[tokio::test]
        async fn a_question_asked_inside_is_asked_inside_and_never_before() {
            let sandbox = sandbox("inside", false).await;
            let log = Log::default();
            let mut request = Request::new(&log, &sandbox.me, Opens::Account);
            request.ask = Some(AskAt::Inside);
            request.asks_inside = true;

            sandbox
                .engine
                .run::<Reads>(person_asked(&log, true), request)
                .await
                .unwrap();
            assert_eq!(
                log.lines(),
                [
                    "ahead",
                    "run, given false",
                    "opened, 0 acts",
                    "asked inside?",
                    "answered true inside"
                ]
            );
        }
    }

    #[tokio::test]
    async fn a_question_asked_now_is_asked_by_the_engine_before_the_run() {
        let sandbox = sandbox("now", false).await;
        let log = Log::default();
        let mut request = Request::new(&log, &sandbox.me, Opens::Account);
        request.ask = Some(AskAt::Now);

        sandbox
            .engine
            .run::<Reads>(person_asked(&log, true), request.clone())
            .await
            .unwrap();
        assert_eq!(
            log.lines(),
            ["ahead", "asked go on?", "run, given true", "opened, 0 acts"]
        );

        let declined = sandbox
            .engine
            .run::<Reads>(person_asked(&log, false), request)
            .await
            .expect_err("a no");
        assert_eq!(declined.kind(), Outcome::Interrupted);
        assert_eq!(reason(&declined), Some(Reason::Declined));
    }

    #[tokio::test]
    async fn a_settled_answer_runs_nothing_and_a_signing_out_question_asks_only_an_agent() {
        let sandbox = sandbox("settled", false).await;
        let log = Log::default();
        let mut settled = Request::new(&log, &sandbox.me, Opens::Account);
        settled.settle = true;
        sandbox
            .engine
            .run::<Reads>(agent(None), settled)
            .await
            .unwrap();
        assert_eq!(log.lines(), ["ahead"]);

        let mut agents = Request::new(&log, &sandbox.me, Opens::Reader);
        agents.ask = Some(AskAt::OfAnAgent);
        sandbox
            .engine
            .run::<Stored>(Call::quiet(Who::Active), agents.clone())
            .await
            .expect("a person goes on");
        let refused = sandbox
            .engine
            .run::<Stored>(agent(None), agents)
            .await
            .expect_err("an agent needs a yes");
        assert_eq!(reason(&refused), Some(Reason::ConsentRequired));
    }

    #[tokio::test]
    async fn a_name_not_signed_in_here_is_no_such_account_and_never_another() {
        let sandbox = sandbox("unknown", false).await;
        let log = Log::default();
        for who in [Who::Named("someone".into()), Who::Pk(Pk::new(7))] {
            let refused = sandbox
                .engine
                .run::<Reads>(
                    Call::quiet(who),
                    Request::new(&log, &sandbox.me, Opens::Account),
                )
                .await
                .expect_err("nobody by that name");
            assert_eq!(reason(&refused), Some(Reason::NoSuchAccount));
        }
        assert!(log.lines().is_empty(), "nothing was decided");
        assert_eq!(
            sandbox
                .engine
                .resolve(&Who::Named("@ME".into()))
                .unwrap()
                .map(|viewer| viewer.pk),
            Some(ME)
        );
    }

    /// A list read short is recorded as the refusal it is, stopped or
    /// limited: neither is worth offering an export for.
    #[test]
    fn a_list_read_short_is_recorded_as_refused() {
        use super::{Incomplete, recorded};
        use crate::actions::lists::{ListOutcome, Provenance};
        use snob_core::model::{ListKind, StopReason};
        let short = |outcome| {
            recorded(&Failure::of(
                Incomplete {
                    crossing: None,
                    kind: ListKind::Followers,
                    outcome,
                }
                .into(),
            ))
        };
        assert_eq!(
            short(ListOutcome::for_test(
                Provenance::Walked,
                StopReason::Canceled
            )),
            (Outcome::Interrupted, None)
        );
        let limited = ListOutcome {
            limited: Some(snob_ig::pager::Limited {
                shown: 49,
                declared: Some(600),
            }),
            ..ListOutcome::for_test(Provenance::Walked, StopReason::Truncated)
        };
        assert_eq!(short(limited), (Outcome::Error, Some(Reason::ListLimited)));
    }

    /// **An agent's write meets what agents may do**: blocked, it is
    /// refused before it runs; allowed, it runs with no yes and is recorded;
    /// asked, a yes is needed as ever. A person's call is held to none of it.
    mod what_agents_may_do {
        use super::*;
        use crate::agents::mcp_server;
        use snob_core::doc::mcp::{AgentAction, Permission};

        fn set(sandbox: &Sandbox, action: AgentAction, state: Permission) {
            let mut kept = mcp_server::stored(sandbox.engine.paths()).unwrap();
            kept.permissions.insert(action, state);
            mcp_server::keep(sandbox.engine.paths(), &kept).unwrap();
        }

        fn asking(log: &Log, sandbox: &Sandbox) -> Request {
            Request {
                ask: Some(AskAt::OfAnAgent),
                ..Request::new(log, &sandbox.me, Opens::Account)
            }
        }

        #[tokio::test]
        async fn blocked_an_agents_write_is_refused_and_a_persons_goes() {
            let sandbox = sandbox("blocked", false).await;
            set(&sandbox, AgentAction::Follow, Permission::Block);
            let log = Log::default();

            let refused = sandbox
                .engine
                .run::<Writes>(agent(Some(agents_yes(ME))), asking(&log, &sandbox))
                .await
                .expect_err("blocked");
            assert_eq!(reason(&refused), Some(Reason::BlockedForAgents));
            assert_eq!(log.lines(), ["ahead"]);
            assert_eq!(acts(&sandbox.me), 0);
            let Err(ahead) = sandbox
                .engine
                .ahead::<Writes>(&agent(None), &asking(&log, &sandbox))
            else {
                panic!("blocked ahead of the question too");
            };
            assert_eq!(reason(&ahead), Some(Reason::BlockedForAgents));

            sandbox
                .engine
                .run::<Writes>(person_asked(&log, true), asking(&log, &sandbox))
                .await
                .expect("the person's own goes");
        }

        #[tokio::test]
        async fn allowed_an_agents_write_runs_with_no_yes_and_is_recorded() {
            let sandbox = sandbox("allowed", false).await;
            set(&sandbox, AgentAction::Follow, Permission::Allow);
            let log = Log::default();

            let ahead = sandbox
                .engine
                .ahead::<Writes>(&agent(None), &asking(&log, &sandbox))
                .unwrap();
            assert!(matches!(ahead, Ahead::Go), "no question");
            sandbox
                .engine
                .run::<Writes>(agent(None), asking(&log, &sandbox))
                .await
                .expect("allowed");
            assert_eq!(
                log.lines(),
                ["ahead", "ahead", "run, given false", "opened, 1 acts"]
            );
            let store = crate::store::db::Store::open(&sandbox.me).unwrap();
            let recorded =
                crate::store::db::mcp_acts::last_day(store.conn(), snob_core::clock::now_ms())
                    .unwrap();
            assert_eq!(recorded[0].via, "allowed");
        }

        #[tokio::test]
        async fn asked_as_it_ships_an_agents_write_needs_its_yes() {
            let sandbox = sandbox("asked", false).await;
            let log = Log::default();
            let refused = sandbox
                .engine
                .run::<Writes>(agent(None), asking(&log, &sandbox))
                .await
                .expect_err("no yes");
            assert_eq!(reason(&refused), Some(Reason::ConsentRequired));
            sandbox
                .engine
                .run::<Writes>(agent(Some(agents_yes(ME))), asking(&log, &sandbox))
                .await
                .expect("its yes");
        }

        #[tokio::test]
        async fn a_write_that_names_no_action_is_refused_to_an_agent_alone() {
            let sandbox = sandbox("unnamed", false).await;
            let log = Log::default();
            sandbox
                .engine
                .run::<Unnamed>(agent(Some(agents_yes(ME))), asking(&log, &sandbox))
                .await
                .expect_err("an agent's");
            assert_eq!(log.lines(), ["ahead"]);
            sandbox
                .engine
                .run::<Unnamed>(person_asked(&log, true), asking(&log, &sandbox))
                .await
                .expect("the person's own goes");
        }
    }
}
