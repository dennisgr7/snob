use serde_json::{Map, Value};
use snob_core::Pk;
use snob_engine::api::{self, Ahead, Call, Engine, Failure, Run, Spec, Who};

use crate::answer::Answer;
use crate::answer::document::{self, Addresses, Shape};
use crate::tools::case::{self, Case};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, no_more};

pub const LISTED: Listed = Listed::NOTHING;

pub fn planned(args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    no_more(args, &[])?;
    Ok(case::erased(Box::new(Shown {
        accounts: offer.accounts || offer.naming,
    })))
}

#[derive(Debug, Clone)]
struct Shown {
    accounts: bool,
}

impl Case for Shown {
    fn spec(&self) -> &'static Spec {
        const { &<api::mcp::Settings as api::UseCase>::SPEC }
    }

    fn who(&self, _: Who) -> Who {
        Who::Nobody
    }

    fn binding(&self, tool: &str, _: Option<Pk>) -> String {
        tool.to_string()
    }

    fn ahead(&self, _: &Engine, _: &Call) -> Result<Ahead<Answer>, Failure> {
        Ok(Ahead::Go)
    }

    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer> {
        Box::pin(async move {
            let mcp = engine
                .run::<api::mcp::Settings>(call.clone(), api::mcp::settings::Request::Show)
                .await?;
            let flags = engine.run::<api::flags::Flags>(call.clone(), ()).await?;
            let recording = engine
                .run::<api::telemetry::Settings>(
                    call.clone(),
                    api::telemetry::settings::Request::Show,
                )
                .await?;
            let app = engine
                .run::<api::app::Settings>(call, api::app::settings::Request::Show)
                .await?;
            let mcp = document::document(&mcp, &Shape::Whole, Addresses::Chosen).body;
            let flags = document::document(&flags, &Shape::Whole, Addresses::Chosen).body;
            let recording = snob_core::doc::Document::to_json(&recording);
            let mut shown = Map::new();
            shown.insert("mcp".into(), super::mcp_view(mcp, self.accounts));
            shown.insert("flags".into(), flags);
            shown.insert("recording".into(), super::recording_view(&recording));
            if app.installed {
                shown.insert("app".into(), snob_core::doc::Document::to_json(&app));
            }
            Ok(Answer {
                failed: false,
                body: Value::Object(shown),
                whole: None,
                pictures: Vec::new(),
            })
        })
    }

    fn clone_box(&self) -> Box<dyn Case> {
        Box::new(self.clone())
    }
}
