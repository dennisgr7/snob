use std::marker::PhantomData;

use serde_json::{Map, Value};
use snob_core::Pk;
use snob_engine::api::{Ahead, Call, Engine, Failure, Run, Sends, Spec, UseCase, Who};

use super::cases::Found;
use super::{Page, Plan, Spends, ToolAction};
use crate::answer::Answer;
use crate::answer::document::{self, Addresses, Shape};
use snob_core::outcome::Outcome;

pub trait Case: Send + Sync + std::fmt::Debug {
    fn spec(&self) -> &'static Spec;
    fn who(&self, given: Who) -> Who;
    fn binding(&self, tool: &str, pk: Option<Pk>) -> String;
    fn page_key(&self, tool: &str, pk: Option<Pk>) -> String {
        self.binding(tool, pk)
    }
    fn ahead(&self, engine: &Engine, call: &Call) -> Result<Ahead<Answer>, Failure>;
    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer>;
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

pub fn new<U: UseCase>(request: U::Request, shape: Shape) -> Found {
    prepared::<U>(request, shape, Addresses::OwnLinkOnly)
}

pub fn keeping_addresses<U: UseCase>(request: U::Request, shape: Shape) -> Found {
    prepared::<U>(request, shape, Addresses::Chosen)
}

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

pub fn erased(case: Box<dyn Case>) -> Found {
    let plan = plan_of(case.spec(), &Shape::Whole);
    (ToolAction::Case(case), plan)
}

pub fn held_as(found: Found, first: Found) -> Found {
    let (action, plan) = found;
    match (action, first.0) {
        (ToolAction::Case(case), ToolAction::Case(under)) => {
            (ToolAction::Case(Box::new(HeldAs { case, under })), plan)
        }
        (action, _) => (action, plan),
    }
}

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

pub type Pictures<U> = fn(&<U as UseCase>::Out) -> Vec<Value>;

struct Prepared<U: UseCase> {
    request: U::Request,
    shape: Shape,
    addresses: Addresses,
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

#[cfg(test)]
pub(crate) type Probe = fn(&str, &Map<String, Value>) -> Option<Found>;

#[cfg(test)]
pub(crate) static PROBE: std::sync::OnceLock<Probe> = std::sync::OnceLock::new();
