use serde_json::{Map, Value};
use snob_engine::accounts::status::Sections;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::accounts::STATUS_SECTIONS;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, echoed, no_more};

pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::status::Status>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_status").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["sections"])?;
    let request = match args.get("sections") {
        None | Some(Value::Null) => api::accounts::status::Request::default(),
        Some(named) => api::accounts::status::Request {
            sections: sections(named)?,
            update: false,
        },
    };
    Ok(case::keeping_addresses::<api::accounts::Status>(
        request,
        Shape::Whole,
    ))
}

fn sections(named: &Value) -> Result<Sections, String> {
    let wrong = || {
        format!(
            "sections is a list of {}, at least one",
            STATUS_SECTIONS.join(", ")
        )
    };
    let Value::Array(named) = named else {
        return Err(wrong());
    };
    let mut sections = Sections::none();
    for section in named {
        let slot = match section.as_str() {
            Some("session") => &mut sections.session,
            Some("budget") => &mut sections.budget,
            Some("answers") => &mut sections.answers,
            Some("cooldown") => &mut sections.cooldown,
            Some("lists") => &mut sections.lists,
            Some("watch") => &mut sections.watch,
            Some("agents") => &mut sections.agents,
            Some("jobs") => &mut sections.jobs,
            _ => return Err(format!("{} is not a section; {}", echoed(section), wrong())),
        };
        *slot = true;
    }
    if sections.any() {
        Ok(sections)
    } else {
        Err(wrong())
    }
}
