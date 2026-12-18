//! Everything a front calls: **every action is one [`UseCase`]**, one file
//! `api/<area>/<action>.rs`, run by [`Engine::run`] in one order of checks,
//! answering a document of `snob_core::doc` or the one [`Failure`].
//!
//! A use case declares what it sends, what it does in a cooldown and which
//! fronts offer it ([`Spec`]); `ahead` decides from files alone, and `run`
//! is glue over the free functions of the module that owns each rule.

pub mod accounts;
pub mod app;
pub mod automations;
pub mod content;
mod cx;
mod entries;
pub mod flags;
pub mod history;
pub mod jobs;
pub mod lists;
pub mod mcp;
pub mod media;
mod run;
pub mod telemetry;
pub mod writes;

use snob_core::Pk;
use snob_core::doc::mcp::{AgentAction, AgentKind};

/// What [`Before::check`] read: the session, and the budget's state.
pub use crate::agents::mcp_acts::Ahead as Checked;
pub use crate::agents::mcp_acts::{Via, WaitKind};
pub use crate::engine::{Engine, WhenHeld, Who};
pub use crate::foundations::exit::Failure;
pub use crate::foundations::facts::Viewer;
pub use crate::foundations::host::{Ask, Front, Notices, Progress, stderr_notices};
pub use cx::Cx;
pub use entries::{Entry, entries};
pub use snob_core::doc::{Carry, Document};
pub use snob_ig::pace::CancelToken;

/// One action a front offers.
pub trait UseCase: 'static {
    const SPEC: Spec;
    /// The arguments, typed. Serialize: MCP binds a yes to it. Never holds a
    /// secret.
    type Request: Clone + std::fmt::Debug + serde::Serialize + Send + Sync + 'static;
    /// What `run` answers: a document, or an engine value that carries more
    /// and builds its document in `to_json`. `Send`: a host hands the answer
    /// back across threads.
    type Out: Document + Send;

    /// What an agent's act is recorded as (the verb, and the target as
    /// typed): by default the spec's name and no target.
    fn act(request: &Self::Request) -> Act {
        let _ = request;
        Act {
            action: Self::SPEC.name,
            target: None,
        }
    }

    /// The actions of what agents may do (`mcp_server::permission`) an
    /// agent's call of it is: none by default. **A use case that sends
    /// writes names one**, or an agent's call of it is refused
    /// (`api::run`).
    fn agents_actions(request: &Self::Request) -> &'static [AgentAction] {
        let _ = request;
        &[]
    }

    /// Which account the call acts as, out of the one its front was
    /// `given` (`Call::who`): that one by default. Every front resolves
    /// this one, before `ahead` and before an agent is asked
    /// (`Engine::run`, MCP's own resolve), so a yes is bound to it.
    fn who(request: &Self::Request, given: Who) -> Who {
        let _ = request;
        given
    }

    /// Before anything is sent, from files only: a refusal, an answer that
    /// needs no request, or the question this call needs a yes to.
    fn ahead(before: &Before<'_>, request: &Self::Request) -> Result<Ahead<Self::Out>, Failure> {
        let _ = (before, request);
        Ok(Ahead::Go)
    }

    /// The action. A boxed local future: the engine's futures are not
    /// `Send`, as an opened account holds its database.
    fn run(cx: Cx, request: Self::Request) -> Run<Self::Out>;
}

/// What [`UseCase::run`] answers.
pub type Run<T> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, Failure>>>>;

/// What a use case is, for the order of checks and for every front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub name: &'static str,
    pub sends: Sends,
    pub held: WhenHeld,
    pub fronts: Fronts,
}

/// What a use case sends: nothing opens no `spend.lock` and records no act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sends {
    Nothing,
    Reads,
    Writes,
}

/// Which fronts offer a use case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fronts {
    pub cli: Offer,
    pub mcp: Offer,
    pub app: Offer,
}

impl Fronts {
    pub const ALL: Fronts = Fronts {
        cli: Offer::Yes,
        mcp: Offer::Yes,
        app: Offer::Yes,
    };
}

/// Whether a front offers a use case; **an exception carries its reason
/// here, and nowhere else**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Yes,
    No(&'static str),
}

/// An agent's act as `mcp_acts` records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    pub action: &'static str,
    pub target: Option<String>,
}

/// Who is on the other side of the front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Person,
    Agent,
}

/// One call of a use case: as whom, through what, with what yes.
#[derive(Clone)]
pub struct Call {
    pub who: Who,
    pub front: Front,
    pub yes: Option<Yes>,
    pub by: By,
}

impl Call {
    /// Nothing drawn, nobody to ask, the engine's notices, and stopped by
    /// the engine's root.
    pub fn quiet(who: Who) -> Self {
        Self {
            who,
            front: Front {
                notices: crate::foundations::host::current_notices(),
                ..Front::quiet()
            },
            yes: None,
            by: By::Person,
        }
    }

    #[must_use]
    pub fn with_yes(mut self, yes: Yes) -> Self {
        self.yes = Some(yes);
        self
    }

    #[must_use]
    pub fn stopped_by(mut self, cancel: CancelToken) -> Self {
        self.front.cancel = Some(cancel);
        self
    }
}

/// A yes the call carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Yes {
    /// Given by the person before the call: `-y`, the app's own dialog, a
    /// press.
    Person,
    /// Given through an agent's client (MCP's sealed ticket).
    Agent(AgentYes),
}

/// A yes an agent's client gave, and the account it was asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentYes {
    pub via: Via,
    pub client: Option<String>,
    /// Which agent, as the OAuth grant the call came in under says: none
    /// over standard input and output or with the key.
    pub agent: Option<AgentKind>,
    pub bound_to: Pk,
}

/// What `ahead` decided.
pub enum Ahead<D> {
    Go,
    /// The answer, with nothing sent.
    Settled(D),
    /// The question this call needs a yes to, and when it is needed.
    Ask {
        question: Question,
        at: AskAt,
    },
}

/// When the yes of an [`Ahead::Ask`] is needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskAt {
    /// Before anything is sent: a person's front is asked now by the
    /// engine, else the call must carry a yes.
    Now,
    /// The use case asks at its own point when a person can be asked;
    /// otherwise the yes is needed now.
    Inside,
    /// Only a call by an agent needs a yes: a person's front goes on.
    OfAnAgent,
}

/// A question, in snob's words alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    pub warning: Option<String>,
    pub about: About,
}

/// What a question is about, for the rules a front asks it under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    Walk,
    Likers,
    Write,
    SignOut,
    Accounts,
    Automation,
    /// What snob is set to do: the MCP server's settings, the development
    /// flags, whether snob records its own use.
    Settings,
}

/// What `ahead` sees: files only.
pub struct Before<'a> {
    engine: &'a Engine,
    viewer: Option<&'a Viewer>,
    call: &'a Call,
}

impl Before<'_> {
    pub fn engine(&self) -> &Engine {
        self.engine
    }

    pub fn viewer(&self) -> Option<&Viewer> {
        self.viewer
    }

    pub fn by(&self) -> By {
        self.call.by
    }

    pub fn can_ask(&self) -> bool {
        self.call.front.ask.can_ask()
    }

    /// The check made before a yes is asked for on an agent's call, sending
    /// and writing nothing: the session, nothing else of the account's using
    /// it, the cooldown (`doing` says what is not done in one; deliberately
    /// ignores `SNOB_IGNORE_COOLDOWN`, which is a person-only escape hatch),
    /// the day's cap on an agent's writes when `cap` is given, and the
    /// engine's `max_wait`.
    pub fn check(&self, wait: WaitKind, cap: Option<u32>, doing: &str) -> Result<Checked, Failure> {
        let viewer = self
            .viewer
            .ok_or_else(crate::foundations::sentences::no_session)?;
        let paths = self.engine.paths().account(viewer.pk);
        let secrets = self.engine.secrets().session_of(&paths);
        let options = crate::agents::mcp_acts::AheadOptions {
            cooldown_doing: doing,
            write_cap: cap.map(Some),
            wait,
            max_wait: self.engine.limits().max_wait,
        };
        Ok(crate::agents::mcp_acts::check_ahead(
            &secrets,
            &paths,
            snob_core::clock::now_ms(),
            options,
            |_| Ok(()),
        )?)
    }
}

// What a host moves across threads: the MCP server runs a call on a blocking
// thread (`spawn_blocking`, then `Handle::block_on`) and the app on a runtime
// of its own, each handed the engine and the call and answered the result.
const _: () = {
    const fn send<T: Send>() {}
    send::<Engine>();
    send::<Call>();
    send::<Failure>();
};

#[allow(dead_code)]
fn an_answer_is_send<U: UseCase>() {
    fn send<T: Send>() {}
    send::<Result<U::Out, Failure>>();
}
