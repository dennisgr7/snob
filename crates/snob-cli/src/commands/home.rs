//! `snob tray` and `snob feed`: the home page's stories tray and the pages
//! of its feed, through the engine's use cases `api::media::StoriesTray`
//! and `api::content::HomeFeed`. **Reading the tray marks no story as seen.**
//! Both are read off the home page the browser opens, one paid request at
//! most, each of the feed's next pages one more; they print the document
//! with `--json` or a line each.

use anyhow::Result;
use snob_core::doc::home::{FeedPost, HomeFeed, StoriesTray, TrayReel};
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_engine::api;
use snob_engine::foundations::sentences;

use crate::cli::{FeedArgs, HomeArgs};

pub async fn tray(args: HomeArgs) -> Result<Outcome> {
    let request = api::media::stories_tray::Request {
        state: args.state.map(|state| state.read()),
        name: args.name,
        limit: args.limit.map(|n| usize::try_from(n).unwrap_or(usize::MAX)),
    };
    let tray = crate::case::run::<api::media::StoriesTray>(request, None).await?;
    if args.output.json {
        crate::case::print_json(&tray)?;
    } else if tray.total == 0 {
        eprintln!("Nobody you follow has a story up right now.");
    } else if tray.reels.is_empty() {
        eprintln!(
            "None of the {} accounts with stories up is one you asked for.",
            tray.total
        );
    } else {
        crate::ui::say!("{}", tray_lines(&tray));
    }
    Ok(Outcome::Ok)
}

pub async fn feed(args: FeedArgs) -> Result<Outcome> {
    let request = api::content::home_feed::Request {
        after: args.after,
        pages: args.pages,
        no_suggested: args.no_suggested,
    };
    let feed = crate::case::run::<api::content::HomeFeed>(request, None).await?;
    if args.output.json {
        crate::case::print_json(&feed)?;
    } else {
        if !feed.posts.is_empty() {
            crate::ui::say!("{}", feed_lines(&feed));
        }
        eprintln!("{}", feed_note(&feed));
    }
    Ok(Outcome::Ok)
}

fn tray_lines(tray: &StoriesTray) -> String {
    tray.reels
        .iter()
        .map(tray_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `1. @someone  unseen  close friends  Dec 3 at 14:05`; an account the tray
/// did not name is `(no name)`, never its pk, which `snob stories` does not
/// take.
fn tray_line(reel: &TrayReel) -> String {
    let name = named(reel.username.as_deref());
    let mut parts = vec![
        format!("{}. {name}", reel.number),
        reel.state.as_str().to_string(),
    ];
    if reel.close_friends == Some(true) {
        parts.push("close friends".into());
    }
    if reel.muted == Some(true) {
        parts.push("muted".into());
    }
    if let Some(at) = reel.latest_at {
        parts.push(sentences::stored_on(at));
    }
    parts.join("  ")
}

fn feed_lines(feed: &HomeFeed) -> String {
    feed.posts
        .iter()
        .map(feed_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `1. @owner  photo  Dec 3 at 14:05  https://www.instagram.com/p/CODE/`,
/// with `suggested` before the address for a suggestion.
fn feed_line(entry: &FeedPost) -> String {
    let post = &entry.post;
    let mut parts = vec![
        format!(
            "{}. {}",
            post.number.unwrap_or_default(),
            named(Some(&post.owner))
        ),
        post.kind.clone(),
        sentences::stored_on(snob_core::Epoch::new(post.taken_at)),
    ];
    if entry.suggested {
        parts.push("suggested".into());
    }
    parts.push(post.url.clone());
    parts.join("  ")
}

/// `@name`, or `(no name)` when there is none to print.
fn named(name: Option<&str>) -> String {
    match name.map(printable) {
        Some(name) if !name.trim().is_empty() => format!("@{name}"),
        _ => "(no name)".into(),
    }
}

/// What standard error says under the pages: how many were read, what was
/// left out, and how to read on.
fn feed_note(feed: &HomeFeed) -> String {
    let posts = match feed.posts.len() {
        1 => "1 post".to_string(),
        n => format!("{n} posts"),
    };
    let mut note = match feed.pages {
        1 => format!("{posts} on 1 page of your feed"),
        n => format!("{posts} on {n} pages of your feed"),
    };
    match feed.ads {
        0 => {}
        1 => note.push_str("; 1 ad left out"),
        n => note.push_str(&format!("; {n} ads left out")),
    }
    match feed.suggested_left_out {
        0 => {}
        1 => note.push_str("; 1 suggestion left out"),
        n => note.push_str(&format!("; {n} suggestions left out")),
    }
    match feed.unread {
        0 => {}
        1 => note.push_str("; 1 entry snob could not read left out"),
        n => note.push_str(&format!("; {n} entries snob could not read left out")),
    }
    note.push('.');
    if feed.more {
        note.push_str(
            " More follows: --pages reads further, --after reads on from next in --json.",
        );
    }
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_says_whether_anything_in_it_is_new() {
        let tray = snob_core::doc::home::stories_tray();
        let lines = tray_lines(&tray);
        let mut lines = lines.lines();
        let first = lines.next().unwrap();
        assert!(
            first.starts_with("1. @someone  unseen  close friends  "),
            "{first}"
        );
        let second = lines.next().unwrap();
        assert!(second.starts_with("2. (no name)  seen  "), "{second}");
    }

    #[test]
    fn a_suggestion_is_marked_and_the_ads_are_counted() {
        let feed = snob_core::doc::home::home_feed();
        let lines = feed_lines(&feed);
        let second = lines.lines().nth(1).unwrap();
        assert!(second.starts_with("2. @stranger  "), "{second}");
        assert!(second.contains("  suggested  https://"), "{second}");
        assert_eq!(
            feed_note(&feed),
            "2 posts on 1 page of your feed; 1 ad left out. More follows: --pages reads \
             further, --after reads on from next in --json."
        );
        let last = HomeFeed {
            posts: Vec::new(),
            ads: 0,
            pages: 3,
            more: false,
            next: None,
            ..feed
        };
        assert_eq!(feed_note(&last), "0 posts on 3 pages of your feed.");
        let unread = HomeFeed { unread: 2, ..last };
        assert_eq!(
            feed_note(&unread),
            "0 posts on 3 pages of your feed; 2 entries snob could not read left out."
        );
    }
}
