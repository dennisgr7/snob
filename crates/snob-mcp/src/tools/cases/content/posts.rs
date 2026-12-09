//! `snob_posts`: a grid or a tab of an account's posts, a page of the
//! answer at a time, the use case `api::content::Posts` as the command line
//! reads it. **No media address reaches the agent** (`case`), and the small
//! pictures asked for are the answer's images.

use serde_json::{Map, Value};
use snob_engine::api;
use snob_engine::foundations::ig::ProfileTab;
use snob_engine::foundations::shortcode::{MediaPk, Shortcode};

use crate::answer::document::Shape;
use crate::tools::cases::{Found, Listed};
use crate::tools::content::{MOST_GRID_PAGES, MOST_UNTIL};
use crate::tools::{Offer, Unplannable, account, case, count, echoed, flag, no_more, offset};

/// Its answer is a page of the grid's posts, not the grid's whole
/// document.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_posts").then(|| planned(args).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(
        args,
        &[
            "account", "pages", "offset", "until", "brief", "pictures", "tab",
        ],
    )?;
    let target = account(args, false)?;
    let tab = match args.get("tab") {
        None | Some(Value::Null) => None,
        Some(Value::String(tab)) => match tab.as_str() {
            "posts" => None,
            "reels" => Some(ProfileTab::Reels),
            "tagged" => Some(ProfileTab::Tagged),
            "reposts" => Some(ProfileTab::Reposts),
            _ => return Err(not_a_tab(tab)),
        },
        Some(other) => return Err(not_a_tab(other)),
    };
    let until = until(args)?;
    // The most one call reads is the server's; how many a read told of
    // posts to stop at takes is the engine's (`posts::pages_to_read`).
    let pages = match count(args, "pages")? {
        None => None,
        Some(pages) if pages <= MOST_GRID_PAGES => Some(pages as u32),
        Some(pages) => {
            return Err(format!(
                "pages {pages} is more than the {MOST_GRID_PAGES} one call reads"
            ));
        }
    };
    let request = api::content::posts::Request {
        target,
        tab,
        pages,
        until,
        pictures: flag(args, "pictures")?,
        post: None,
    };
    Ok(case::pictured::<api::content::Posts>(
        request,
        Shape::Paged {
            rows: Some("posts"),
            offset: offset(args)?,
            limit: None,
            brief: flag(args, "brief")?,
        },
        |listed| listed.pictures.clone(),
    ))
}

fn not_a_tab(given: &dyn std::fmt::Display) -> String {
    format!(
        "tab {} is not one of posts, reels, tagged and reposts",
        echoed(given)
    )
}

/// The posts the reader already has, each once, by the code or the link
/// `snob_posts` answered them with.
fn until(args: &Map<String, Value>) -> Result<Vec<MediaPk>, String> {
    let refused = || {
        "\"until\" is a list of posts, each by its code or its link (url), as snob_posts \
         answered them"
            .to_string()
    };
    let given: Vec<&Value> = match args.get("until") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(given)) => given.iter().collect(),
        Some(one @ Value::String(_)) => vec![one],
        Some(_) => return Err(refused()),
    };
    if given.len() > MOST_UNTIL {
        return Err(format!(
            "until names {} posts, more than the {MOST_UNTIL} one call takes: give the newest \
             few you have",
            given.len()
        ));
    }
    let mut pks: Vec<MediaPk> = Vec::with_capacity(given.len());
    for one in given {
        let parsed = one
            .as_str()
            .and_then(|text| Shortcode::parse(text).ok())
            .ok_or_else(refused)?;
        // By its pk: two spellings of one post are one post.
        let pk = parsed.pk();
        if !pks.contains(&pk) {
            pks.push(pk);
        }
    }
    Ok(pks)
}
