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

pub trait UseCase: 'static {
    const SPEC: Spec;
    type Request: Clone + std::fmt::Debug + serde::Serialize + Send + Sync + 'static;
    type Out: Document + Send;

    fn act(request: &Self::Request) -> Act {
        let _ = request;
        Act {
            action: Self::SPEC.name,
            target: None,
        }
    }

    fn agents_actions(request: &Self::Request) -> &'static [AgentAction] {
        let _ = request;
        &[]
    }

    fn who(request: &Self::Request, given: Who) -> Who {
        let _ = request;
        given
    }

    fn ahead(before: &Before<'_>, request: &Self::Request) -> Result<Ahead<Self::Out>, Failure> {
        let _ = (before, request);
        Ok(Ahead::Go)
    }

    fn run(cx: Cx, request: Self::Request) -> Run<Self::Out>;
}

pub type Run<T> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, Failure>>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub name: &'static str,
    pub sends: Sends,
    pub held: WhenHeld,
    pub fronts: Fronts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sends {
    Nothing,
    Reads,
    Writes,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Yes,
    No(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    pub action: &'static str,
    pub target: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Person,
    Agent,
}

#[derive(Clone)]
pub struct Call {
    pub who: Who,
    pub front: Front,
    pub yes: Option<Yes>,
    pub by: By,
}

impl Call {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Yes {
    Person,
    Agent(AgentYes),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentYes {
    pub via: Via,
    pub client: Option<String>,
    pub agent: Option<AgentKind>,
    pub bound_to: Pk,
}

pub enum Ahead<D> {
    Go,
    Settled(D),
    Ask { question: Question, at: AskAt },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskAt {
    Now,
    Inside,
    OfAnAgent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    pub warning: Option<String>,
    pub about: About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    Walk,
    Likers,
    Write,
    SignOut,
    Accounts,
    Automation,
    Settings,
}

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
