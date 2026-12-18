//! `snob_post`: one post or reel by its link, with its comments and the
//! threads of replies asked for, the use case `api::content::Post` as the
//! command line reads it. **No media address reaches the agent** (`case`),
//! and the small pictures asked for are the answer's images.

use serde_json::{Map, Value};
use snob_engine::actions::posts::{self, PostQuery};
use snob_engine::api;
use snob_engine::foundations::shortcode::{self, CommentPk, Shortcode};

use crate::answer::document::{Bound, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, count, echoed, flag, no_more};

/// Its answer is the post with its comments cut to what an answer holds,
/// not the post's whole document.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_post").then(|| planned(args).map_err(Unplannable::from))
}

/// **The post is named by its own address alone**, however its link was
/// pasted, and what is asked of its comments is held to what one read takes
/// (`PostQuery::checked`) before anything is sent.
fn planned(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(
        args,
        &["link", "pictures", "comments", "replies", "replies_of"],
    )?;
    let refused = || "\"link\" is not a post's or a reel's link, nor the code in one".to_string();
    let link = match args.get("link") {
        None | Some(Value::Null) => return Err("\"link\" is required".into()),
        Some(Value::String(given)) => Shortcode::parse(given).map_err(|_| refused())?,
        Some(_) => return Err(refused()),
    };
    let request = api::content::post::Request::of(&link, query(args)?, flag(args, "pictures")?);
    Ok(case::pictured::<api::content::Post>(
        request,
        Shape::Bounded(Bound::Post),
        |page| page.pictures.clone(),
    ))
}

/// What is read beyond the post and its first page of comments. **Asked for
/// aloud, a number is one at least and a list is not empty**: the engine
/// reads `0` and an empty list as not asked.
fn query(args: &Map<String, Value>) -> Result<PostQuery, String> {
    let most_pages = u64::from(posts::MOST_COMMENT_PAGES);
    let comments = match count(args, "comments")? {
        None => 1,
        Some(pages) if pages <= most_pages => pages as u32,
        Some(pages) => {
            return Err(format!(
                "comments {pages} is more than the {most_pages} pages one call reads"
            ));
        }
    };
    let replies = count(args, "replies")?.unwrap_or(0);
    let named: Vec<&Value> = match args.get("replies_of") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(named)) if !named.is_empty() => named.iter().collect(),
        Some(_) => {
            return Err(
                "\"replies_of\" is a list of comments, each by its pk as text, digits only".into(),
            );
        }
    };
    let mut replies_of: Vec<CommentPk> = Vec::with_capacity(named.len());
    for one in named {
        let pk = one.as_str().and_then(CommentPk::parse).ok_or_else(|| {
            format!(
                "\"replies_of\" names {}, which is no comment's pk: one to {} digits, as text",
                echoed(one),
                shortcode::MOST_COMMENT_PK_DIGITS
            )
        })?;
        replies_of.push(pk);
    }
    PostQuery {
        comments,
        replies: usize::try_from(replies).unwrap_or(usize::MAX),
        replies_of,
    }
    .checked()
    .map_err(|refused| refused.to_string())
}
