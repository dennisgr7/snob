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
use snob_engine::api::{Ahead, Call, Engine, Failure, Run, Sends, Spec, UseCase};

use super::cases::Found;
use super::{Page, Plan, Spends, ToolAction};
use crate::answer::Answer;
use crate::answer::document::{self, Shape};
use crate::exit::ExitCode;

/// One call of one use case, its request typed and its answer laid out in
/// its tool's [`Shape`].
pub trait Case: Send + Sync + std::fmt::Debug {
    fn spec(&self) -> &'static Spec;
    /// What a yes to this call made as `tool`, acting as `pk`, is bound to,
    /// and what the list it answers is held under for its later pages.
    fn binding(&self, tool: &str, pk: Option<Pk>) -> String;
    /// From files only, sending nothing: a refusal, an answer, or the
    /// question the call needs a yes to.
    fn ahead(&self, engine: &Engine, call: &Call) -> Result<Ahead<Answer>, Failure>;
    /// The use case run in the engine's order, and its document as an
    /// agent is handed it.
    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer>;
    fn clone_box(&self) -> Box<dyn Case>;
}

impl Clone for Box<dyn Case> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

/// The tool's call as the use case `U`, with `request` and answered in
/// `shape`: what a file of `tools::cases` hands back.
pub fn new<U: UseCase>(request: U::Request, shape: Shape) -> Found {
    let plan = plan_of(&U::SPEC, &shape);
    let case = Prepared::<U> {
        request,
        shape,
        case: PhantomData,
    };
    (ToolAction::Case(Box::new(case)), plan)
}

/// What the server reads of a case before it runs: what it may send, which
/// decides its permits, and which page of a list it hands back. **No
/// question yet**: `ahead` says whether one is asked (`lib.rs`).
fn plan_of(spec: &Spec, shape: &Shape) -> Plan {
    Plan {
        args: Vec::new(),
        ask: None,
        answers: &[ExitCode::Ok],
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
                held_only: false,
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

/// [`Case`] for the use case `U`.
struct Prepared<U: UseCase> {
    request: U::Request,
    shape: Shape,
    case: PhantomData<fn() -> U>,
}

impl<U: UseCase> std::fmt::Debug for Prepared<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared")
            .field("case", &U::SPEC.name)
            .field("request", &self.request)
            .field("shape", &self.shape)
            .finish()
    }
}

impl<U: UseCase> Case for Prepared<U> {
    fn spec(&self) -> &'static Spec {
        const { &U::SPEC }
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
            Ahead::Settled(out) => Ahead::Settled(document::document(&out, &self.shape)),
            Ahead::Ask { question, at } => Ahead::Ask { question, at },
        })
    }

    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer> {
        let Prepared { request, shape, .. } = *self;
        Box::pin(async move {
            let out = engine.run::<U>(call, request).await?;
            Ok(document::document(&out, &shape))
        })
    }

    fn clone_box(&self) -> Box<dyn Case> {
        Box::new(Self {
            request: self.request.clone(),
            shape: self.shape,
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
