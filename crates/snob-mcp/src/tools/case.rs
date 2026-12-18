//! A tool that runs as a use case of `snob_engine::api`, erased to [`Case`]
//! so the server plans, asks, seals, runs and answers every one of them on
//! one path (`lib.rs`, `Server::call_case`), whichever use case it is.
//!
//! **A yes and a held page are bound to the tool, the use case, its request
//! and the account the call acts as, by its pk** ([`Case::binding`]): a yes
//! given while one account was active is no yes once another is, and a page
//! held for one account is never another's.

use std::marker::PhantomData;

use serde_json::{Map, Value};
use snob_core::Pk;
use snob_engine::api::{Ahead, Call, Engine, Failure, Run, Sends, Spec, UseCase, Who};

use super::cases::Found;
use super::{Page, Plan, Spends, ToolAction};
use crate::answer::Answer;
use crate::answer::document::{self, Addresses, Shape};
use snob_core::outcome::Outcome;

/// One call of one use case, its request typed and its answer laid out in
/// its tool's [`Shape`].
pub trait Case: Send + Sync + std::fmt::Debug {
    fn spec(&self) -> &'static Spec;
    /// Which account the call acts as, out of the one the server and the
    /// call name (`UseCase::who`): resolved once, before anything is asked.
    fn who(&self, given: Who) -> Who;
    /// What a yes to this call made as `tool`, acting as `pk`, is bound to.
    fn binding(&self, tool: &str, pk: Option<Pk>) -> String;
    /// What the list it answers is held under for its later pages: its
    /// binding, unless the call hands back a page of another call's list
    /// ([`held_as`]).
    fn page_key(&self, tool: &str, pk: Option<Pk>) -> String {
        self.binding(tool, pk)
    }
    /// From files only, sending nothing: a refusal, an answer, or the
    /// question the call needs a yes to.
    fn ahead(&self, engine: &Engine, call: &Call) -> Result<Ahead<Answer>, Failure>;
    /// The use case run in the engine's order, and its document as an
    /// agent is handed it.
    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer>;
    /// The request of a sign-in, for the server to say where its person
    /// signs in (`login.rs`); `None` of every other case.
    fn sign_in(&mut self) -> Option<&mut snob_engine::api::accounts::sign_in::Request> {
        None
    }
    fn clone_box(&self) -> Box<dyn Case>;
}

impl Clone for Box<dyn Case> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

/// The tool's call as the use case `U`, with `request` and answered in
/// `shape`, **with no address off instagram.com but an account's own link**
/// ([`Addresses::OwnLinkOnly`]): what a file of `tools::cases` hands back.
pub fn new<U: UseCase>(request: U::Request, shape: Shape) -> Found {
    prepared::<U>(request, shape, Addresses::OwnLinkOnly)
}

/// [`new`] for a use case whose document names an address the person
/// chose, a webhook's: every address off Meta's media hosts is kept
/// ([`Addresses::Chosen`]). Never for a document that names a post, a
/// story, a highlight or a picture.
pub fn keeping_addresses<U: UseCase>(request: U::Request, shape: Shape) -> Found {
    prepared::<U>(request, shape, Addresses::Chosen)
}

/// [`new`] for a use case that reads small pictures beside its document
/// when the call asks: `pictures` takes them out of what it answered, and
/// they become the answer's images (`document::pictured`).
pub fn pictured<U: UseCase>(request: U::Request, shape: Shape, pictures: Pictures<U>) -> Found {
    let plan = plan_of(&U::SPEC, &shape);
    let case = Prepared::<U> {
        request,
        shape,
        addresses: Addresses::OwnLinkOnly,
        pictures: Some(pictures),
        case: PhantomData,
    };
    (ToolAction::Case(Box::new(case)), plan)
}

/// [`new`] for a walk that runs as a job (`snob __job start`): the use
/// case decides ahead what the call needs, as for every case, and the walk
/// itself is `line`, the command the job runs, which goes through the same
/// use case in a process of its own. `wait` is how long the call waits for
/// it to end.
pub fn walked<U: UseCase>(
    request: U::Request,
    shape: Shape,
    line: Vec<String>,
    wait: u64,
) -> Found {
    let (action, plan) = new::<U>(request, shape);
    let plan = Plan {
        args: line,
        run: super::Run::Job { wait },
        records: true,
        ..plan
    };
    (action, plan)
}

/// A case of the tool's own, made of one or more use cases, answered in
/// the whole: what a tool that is no single use case hands back.
pub fn erased(case: Box<dyn Case>) -> Found {
    let plan = plan_of(case.spec(), &Shape::Whole);
    (ToolAction::Case(case), plan)
}

/// `found`, its list held where `first`'s is: a later page of a list is
/// handed back from what the call for its first page read, and a walk told
/// to refresh is held where the same walk without it would be.
pub fn held_as(found: Found, first: Found) -> Found {
    let (action, plan) = found;
    match (action, first.0) {
        (ToolAction::Case(case), ToolAction::Case(under)) => {
            (ToolAction::Case(Box::new(HeldAs { case, under })), plan)
        }
        (action, _) => (action, plan),
    }
}

/// A case whose list is held under another's key ([`held_as`]).
#[derive(Debug, Clone)]
struct HeldAs {
    case: Box<dyn Case>,
    under: Box<dyn Case>,
}

impl Case for HeldAs {
    fn spec(&self) -> &'static Spec {
        self.case.spec()
    }
    fn who(&self, given: Who) -> Who {
        self.case.who(given)
    }
    fn binding(&self, tool: &str, pk: Option<Pk>) -> String {
        self.case.binding(tool, pk)
    }
    fn page_key(&self, tool: &str, pk: Option<Pk>) -> String {
        self.under.page_key(tool, pk)
    }
    fn ahead(&self, engine: &Engine, call: &Call) -> Result<Ahead<Answer>, Failure> {
        self.case.ahead(engine, call)
    }
    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer> {
        self.case.run(engine, call)
    }
    fn clone_box(&self) -> Box<dyn Case> {
        Box::new(self.clone())
    }
}

fn prepared<U: UseCase>(request: U::Request, shape: Shape, addresses: Addresses) -> Found {
    let plan = plan_of(&U::SPEC, &shape);
    let case = Prepared::<U> {
        request,
        shape,
        addresses,
        pictures: None,
        case: PhantomData,
    };
    (ToolAction::Case(Box::new(case)), plan)
}

/// What the server reads of a case before it runs: what it may send, which
/// decides its permits, and which page of a list it hands back. **No
/// question yet**: `ahead` says whether one is asked (`lib.rs`). **A page
/// past the first of a use case that sends is only ever handed back from
/// what the server holds** (`held_only`): it never reads Instagram.
fn plan_of(spec: &Spec, shape: &Shape) -> Plan {
    Plan {
        args: Vec::new(),
        ask: None,
        answers: &[Outcome::Ok],
        spends: match spec.sends {
            Sends::Nothing => Spends::Nothing,
            Sends::Reads => Spends::Reads,
            Sends::Writes => Spends::Writes,
        },
        page: match *shape {
            Shape::Paged {
                rows,
                offset,
                limit,
                brief,
            } => Some(Page {
                offset,
                // Bound once the account is known (`lib.rs`).
                of: String::new(),
                held_only: spec.sends != Sends::Nothing,
                limit,
                rows,
                brief,
            }),
            Shape::Whole | Shape::Bounded(_) => None,
        },
        run: super::Run::Inline,
        acting_as: None,
        records: false,
    }
}

/// The small pictures read beside what `U` answered, as
/// `media::small_pictures` hands them out.
pub type Pictures<U> = fn(&<U as UseCase>::Out) -> Vec<Value>;

/// [`Case`] for the use case `U`.
struct Prepared<U: UseCase> {
    request: U::Request,
    shape: Shape,
    addresses: Addresses,
    /// The small pictures in what it answered ([`pictured`]).
    pictures: Option<Pictures<U>>,
    case: PhantomData<fn() -> U>,
}

impl<U: UseCase> std::fmt::Debug for Prepared<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared")
            .field("case", &U::SPEC.name)
            .field("request", &self.request)
            .field("shape", &self.shape)
            .field("addresses", &self.addresses)
            .finish()
    }
}

impl<U: UseCase> Case for Prepared<U> {
    fn spec(&self) -> &'static Spec {
        const { &U::SPEC }
    }

    fn who(&self, given: Who) -> Who {
        U::who(&self.request, given)
    }

    fn binding(&self, tool: &str, pk: Option<Pk>) -> String {
        let mut whose = Map::new();
        whose.insert("as".into(), pk.map_or(Value::Null, |pk| pk.get().into()));
        Value::Array(vec![
            tool.into(),
            U::SPEC.name.into(),
            snob_core::doc::json(&self.request),
            Value::Object(whose),
        ])
        .to_string()
    }

    fn ahead(&self, engine: &Engine, call: &Call) -> Result<Ahead<Answer>, Failure> {
        Ok(match engine.ahead::<U>(call, &self.request)? {
            Ahead::Go => Ahead::Go,
            Ahead::Settled(out) => {
                Ahead::Settled(document::document(&out, &self.shape, self.addresses))
            }
            Ahead::Ask { question, at } => Ahead::Ask { question, at },
        })
    }

    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer> {
        let Prepared {
            request,
            shape,
            addresses,
            pictures,
            ..
        } = *self;
        Box::pin(async move {
            let out = engine.run::<U>(call, request).await?;
            let pictures = pictures.map_or_else(Vec::new, |pictures| pictures(&out));
            Ok(document::pictured(&out, &shape, addresses, pictures))
        })
    }

    fn sign_in(&mut self) -> Option<&mut snob_engine::api::accounts::sign_in::Request> {
        (&mut self.request as &mut dyn std::any::Any).downcast_mut()
    }

    fn clone_box(&self) -> Box<dyn Case> {
        Box::new(Self {
            request: self.request.clone(),
            shape: self.shape,
            addresses: self.addresses,
            pictures: self.pictures,
            case: PhantomData,
        })
    }
}

/// A tool only a test offers, consulted before every other
/// (`tools::parse_action`): how the generic path is driven with a use case
/// of the test's own.
#[cfg(test)]
pub(crate) type Probe = fn(&str, &Map<String, Value>) -> Option<Found>;

#[cfg(test)]
pub(crate) static PROBE: std::sync::OnceLock<Probe> = std::sync::OnceLock::new();
