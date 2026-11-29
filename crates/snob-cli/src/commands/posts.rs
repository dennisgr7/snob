//! `snob posts`: the posts on an account's grid, and how to keep a copy.
//! **The listing is the use case `api::content::Posts`**; a post looked
//! into, a download and the view read through an account kept open for
//! them.
//!
//! **What it costs** is in [`snob_engine::actions::posts`]: the profile, then one read per
//! page of twelve posts.
//!
//! **A reader that comes back** names the newest posts it already has with
//! `--until`, and the read stops at the first page that holds one
//! ([`posts::reached`]): the listing then says how many pages it asked for
//! (`pages_read`) and whether it got there (`until`), so what is new is told
//! from what was only not read.
//!
//! **A private account the viewer does not follow is told apart from an account
//! with no posts**, as `highlights` tells it.
//!
//! **`--tab reels|tagged|reposts` reads another of the profile's tabs**
//! ([`posts::read_tab`]) the same way, a page of it a request: the listing,
//! `--pages`, `--until`, the view and `-d` alike.

use std::path::Path;

use anyhow::{Result, anyhow};
use comfy_table::Cell;
use snob_core::model::printable;
use snob_engine::actions::lists::target;
use snob_engine::actions::posts::{
    self, Fetched, Grid, GridRead, Listed, Post, Videos, files_of, post_json, read_grid, read_tab,
};
use snob_engine::api::{self, Document as _};
use snob_engine::platform::files;
use snob_engine::runtime::app::App;
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::paths::AccountPaths;
use snob_engine::runtime::secrets::SecretStore;
use snob_engine::runtime::sentences;
use snob_engine::runtime::shortcode::{MediaPk, code_of};

use crate::cli::{
    DownloadSelection, Format, MediaActionArgs, PostsArgs, Quality, StoryFormat, VideoArgs,
};
use crate::commands::common;
use crate::output::Presentation;
use crate::output::media::empty_document;
use crate::ui;

pub async fn run(args: PostsArgs, store: SecretStore, paths: &AccountPaths) -> Result<ExitCode> {
    args.action.refuse_stdout_download_early()?;
    let videos = videos_of(&args.video, &args.action)?;

    // Decided before anything is read, because it decides how much is: the view
    // reads the first page and the next as it is scrolled to, and the printed
    // form what `--pages` says.
    let browses = args.action.browses(
        args.list.format.is_some() || args.pages.is_some() || !args.until.is_empty(),
        ui::a_human_would_watch_the_listing_scroll_by(),
    );
    let until: Vec<MediaPk> = args.until.iter().map(|link| link.pk()).collect();
    if !browses && args.post.is_none() && args.action.selection().is_none() {
        let request = api::content::posts::Request {
            target: args.target.clone(),
            tab: args.tab.read(),
            pages: args.pages,
            until,
            pictures: false,
        };
        let listed = crate::case::run::<api::content::Posts>(request, None).await?;
        let Some(grid) = shown(&listed, &args)? else {
            return Ok(ExitCode::Ok);
        };
        return list_grid(
            grid,
            &listed,
            args.list.format,
            args.action.output.as_deref(),
        );
    }

    let app = common::reader(&store, paths, args.action.interactive, false)?;
    let typed = common::target_or_own(&app, args.target.as_deref()).await?;
    let known = target::known_pk_of(&app, args.target.as_deref(), &typed)?;
    let pages = if browses {
        1
    } else {
        posts::pages_to_read(args.pages, &until)
    };
    let at_least = args
        .post
        .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));

    let (fetched, read) = match args.tab.read() {
        None => {
            read_grid(
                app.client(),
                &typed,
                app.viewer().pk,
                known,
                pages,
                at_least,
                &until,
            )
            .await?
        }
        Some(tab) => {
            read_tab(
                app.client(),
                &typed,
                app.viewer().pk,
                known,
                tab,
                pages,
                at_least,
                &until,
            )
            .await?
        }
    };
    if app.cancel().is_canceled() {
        return Ok(ExitCode::Interrupted);
    }
    let listed = Listed {
        fetched,
        read,
        asked_until: !until.is_empty(),
        pictures: Vec::new(),
    };
    let Some(grid) = shown(&listed, &args)? else {
        return Ok(ExitCode::Ok);
    };

    if let Some(number) = args.post
        && number as usize > grid.posts.len()
    {
        return Err(no_such_post(grid, number as usize));
    }

    if browses {
        let start = args.post.map(|number| number as usize - 1);
        return crate::ui::posts::browse_grid(
            app.client(),
            grid.clone(),
            start,
            app.viewer(),
            paths,
        )
        .await;
    }

    let destination = args.action.output.as_deref();
    match (args.post, args.action.selection()) {
        (None, Some(selection)) => {
            let numbers = crate::output::media::numbers_of(selection, grid.posts.len(), |n| {
                no_such_post(grid, n)
            })?;
            let chosen: Vec<Post> = numbers.iter().map(|n| grid.posts[n - 1].clone()).collect();
            let Some(chosen) = filled_for_a_tab(&app, grid, chosen).await? else {
                return Ok(ExitCode::Interrupted);
            };
            let chosen: Vec<&Post> = chosen.iter().collect();
            let files = videos.prepare(files_of(&chosen));
            crate::output::posts::download(app.client_shared(), files, destination).await
        }
        (None, None) => list_grid(grid, &listed, args.list.format, destination),
        (Some(number), selection) => {
            let chosen = vec![grid.posts[number as usize - 1].clone()];
            let Some(chosen) = filled_for_a_tab(&app, grid, chosen).await? else {
                return Ok(ExitCode::Interrupted);
            };
            let Some(post) = chosen.first() else {
                return Ok(ExitCode::Ok);
            };
            match selection {
                Some(selection) => {
                    download_items(&app, post, selection, destination, &videos).await
                }
                None => list_items(
                    &grid.username,
                    number as usize,
                    post,
                    args.list.format,
                    destination,
                ),
            }
        }
    }
}

/// The grid `listed` holds, when it holds posts; else what a person is told
/// instead, **a private account the viewer does not follow apart from one
/// with no posts**, and for a run that prints a document the grid's own,
/// with nothing in it.
fn shown<'a>(listed: &'a Listed, args: &PostsArgs) -> Result<Option<&'a Grid>> {
    let grid = match &listed.fetched {
        Fetched::Hidden { username } => {
            ui::info(&format!(
                "the posts of @{} are not visible: the account is private and you do not follow it",
                printable(username)
            ));
            None
        }
        Fetched::Grid(grid) if grid.posts.is_empty() => {
            ui::info(&format!(
                "@{} has no {}.",
                printable(&grid.username),
                grid.what()
            ));
            None
        }
        Fetched::Grid(grid) => Some(grid),
    };
    if grid.is_none() && args.action.selection().is_none() && !args.action.interactive {
        let destination = args.action.output.as_deref();
        let format = common::checked_format(args.list.format, destination, "a grid")?;
        empty_document(format, destination, || grid_json(listed, Format::Json))?;
    }
    Ok(grid)
}

/// `chosen`, the posts a number or `-d` named, as they are listed or saved:
/// a grid's as the grid read them, and a tab's read again by their info
/// first ([`posts::filled`]), since a tab hands out no video's address and a
/// carousel's items as covers alone. `None` when Ctrl+C stopped a wait.
async fn filled_for_a_tab(app: &App, grid: &Grid, chosen: Vec<Post>) -> Result<Option<Vec<Post>>> {
    if grid.tab.is_none() {
        return Ok(Some(chosen));
    }
    posts::filled(app.client(), chosen).await
}

/// `-d` inside one post: the items by the numbers its listing printed.
pub(crate) async fn download_items(
    app: &App,
    post: &Post,
    selection: DownloadSelection,
    destination: Option<&Path>,
    videos: &Videos,
) -> Result<ExitCode> {
    let numbers =
        crate::output::media::numbers_of(selection, post.items.len(), |n| no_such_item(post, n))?;
    let files = videos.prepare(numbers.iter().map(|n| post.file(n - 1)).collect());
    crate::output::posts::download(app.client_shared(), files, destination).await
}

/// What `-d` saves a video as, decided before anything is asked of Instagram,
/// so a `--quality best` with no ffmpeg costs nothing.
pub(crate) fn videos_of(video: &VideoArgs, action: &MediaActionArgs) -> Result<Videos> {
    if action.selection().is_none() {
        return Ok(Videos::Compat { say_how: false });
    }
    if action.output.as_deref().is_some_and(files::is_stdout) {
        if video.quality == Some(Quality::Best) {
            anyhow::bail!(
                "-o - streams one file as it arrives, and a video at its best is two \
                 joined once both are whole; save it to a file, or leave out --quality best"
            );
        }
        return Ok(Videos::Compat { say_how: false });
    }
    Videos::resolve(video.quality.map(Into::into), video.ffmpeg.as_deref())
}

/// The sentence for a post number the grid does not hold.
fn no_such_post(grid: &Grid, number: usize) -> anyhow::Error {
    let read = grid.posts.len();
    let more = if grid.next.is_some() {
        " in the pages read; --pages reads further"
    } else {
        ""
    };
    anyhow!(
        "there is no post {number}: the grid of @{} holds {}{more}",
        printable(&grid.username),
        match read {
            1 => "one".to_string(),
            n => format!("{n} posts"),
        }
    )
}

/// The sentence for an item number a post does not hold.
pub(crate) fn no_such_item(post: &Post, asked: usize) -> anyhow::Error {
    anyhow!(
        "there is no item {asked}: the post {} holds {}",
        post.code,
        match post.items.len() {
            1 => "one".to_string(),
            n => format!("{n} items"),
        }
    )
}

/// What a person is told of a read `--until` shaped (`asked_until`), on
/// standard error: a listing that stopped where it was asked to, or one
/// that never got there, looks the same in a table.
fn say_how_far(grid: &Grid, asked_until: bool, read: GridRead) {
    if !asked_until {
        return;
    }
    let pages = match read.pages {
        1 => "one page".to_string(),
        n => format!("{n} pages"),
    };
    match read.reached {
        Some(pk) => ui::info(&format!(
            "Read {pages}, as far as the post {}.",
            code_of(pk)
        )),
        None if grid.next.is_some() => ui::info(&format!(
            "Read {pages} and none holds a post named with --until: there are more \
             new posts than these, or that post is gone or pinned. --pages reads further."
        )),
        None => ui::info(&format!(
            "Read {pages}, the whole grid, and none holds a post named with --until."
        )),
    }
}

/// Prints the grid `listed` holds.
fn list_grid(
    grid: &Grid,
    listed: &Listed,
    format: Option<StoryFormat>,
    destination: Option<&Path>,
) -> Result<ExitCode> {
    let format = common::checked_format(format, destination, "a grid")?;
    let text = match format {
        Format::Json | Format::Ndjson => grid_json(listed, format)?,
        _ => grid_table(grid, Presentation::detect(destination)),
    };
    say_how_far(grid, listed.asked_until, listed.read);
    let tab = match grid.tab {
        None => String::new(),
        Some(tab) => format!(" --tab {}", tab.segment()),
    };
    let hint = format!(
        "snob posts {}{tab} <number> to look inside one, -d <number> to save one whole, or -i to browse",
        printable(&grid.username)
    );
    crate::output::media::print_listing(text, destination, &hint)
}

/// Prints what one post holds, after what it says.
pub(crate) fn list_items(
    username: &str,
    number: usize,
    post: &Post,
    format: Option<StoryFormat>,
    destination: Option<&Path>,
) -> Result<ExitCode> {
    let format = common::checked_format(format, destination, "a post's listing")?;
    let text = match format {
        Format::Json | Format::Ndjson => {
            let rows = post_json(post, None)["items"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            crate::output::media::rows_or_envelope(rows, format, |_| {
                serde_json::json!({
                    "username": username,
                    "post": post_json(post, Some(number)),
                })
            })?
        }
        _ => post_text(post, Presentation::detect(destination)),
    };
    crate::output::media::print_listing(
        text,
        destination,
        "--download <number> to save one, or --interactive to see it with its comments",
    )
}

/// A post as a person reads it in a terminal: what it says, then its items
/// numbered.
pub(crate) fn post_text(post: &Post, presentation: Presentation) -> String {
    let mut text = String::new();
    for line in about(post) {
        text.push_str(&line);
        text.push('\n');
    }
    let mut table = crate::output::media::listing_table(&["#", "Kind", "Size"], presentation);
    for (index, item) in post.items.iter().enumerate() {
        table.add_row([
            Cell::new(index + 1),
            Cell::new(item.kind.label()),
            Cell::new(size_of(item.width, item.height)),
        ]);
    }
    text.push_str(&table.to_string());
    text
}

/// The lines that say what a post is, in the order the app shows them
/// under it: whose and with whom, when and where, the caption, who is
/// tagged and mentioned, the likes, the comments and the plays.
pub fn about(post: &Post) -> Vec<String> {
    let mut lines = Vec::new();
    let mut whose = format!("@{}", post.owner);
    if !post.with.is_empty() {
        whose.push_str(&format!(" with {}", names(&post.with)));
    }
    let mut what = format!("{whose} · {}", post.kind.label());
    if let Some(length) = post.duration.map(posts::length) {
        what.push_str(&format!(" · {length}"));
    }
    lines.push(what);
    // A tab's post carries no date: its place, if any, stands alone.
    let mut when: Vec<String> = Vec::new();
    if post.taken_at != snob_core::Epoch::default() {
        when.push(sentences::dated(post.taken_at));
    }
    when.extend(post.location.clone());
    if !when.is_empty() {
        lines.push(when.join(" · "));
    }
    lines.push(post.link());
    let marks: Vec<&str> = [
        (post.pinned, "Pinned"),
        (post.paid_partnership, "Paid partnership"),
        (post.caption_edited, "Caption edited"),
    ]
    .into_iter()
    .filter_map(|(on, mark)| on.then_some(mark))
    .chain(post.ai_label.as_deref().map(ai_mark))
    .collect();
    if !marks.is_empty() {
        lines.push(marks.join(" · "));
    }
    if let Some(music) = post.music.as_ref().and_then(posts::music_line) {
        lines.push(music);
    }
    if !post.caption.is_empty() {
        lines.push(String::new());
        lines.extend(post.caption.iter().cloned());
        lines.push(String::new());
    }
    if !post.tagged.is_empty() {
        lines.push(format!("Tagged: {}", names(&post.tagged)));
    }
    if !post.mentions.is_empty() {
        lines.push(format!("Mentions: {}", names(&post.mentions)));
    }
    // Another account's words, filtered when they were read (`Post::notes`).
    for note in &post.notes {
        lines.push(format!("Note: {note}"));
    }
    let mut counts: Vec<String> = Vec::new();
    if let Some(liked) = post.liked_line() {
        counts.push(liked);
    }
    if let Some(n) = post.comments {
        counts.push(match n {
            1 => "1 comment".into(),
            n => format!("{} comments", posts::grouped(n)),
        });
    }
    if let Some(n) = post.plays {
        let mut plays = match n {
            1 => "1 play".to_string(),
            n => format!("{} plays", posts::grouped(n)),
        };
        if let (Some(instagram), Some(facebook)) = (post.plays_instagram, post.plays_facebook)
            && facebook > 0
        {
            plays.push_str(&format!(
                " ({} on Instagram, {} on Facebook)",
                posts::grouped(instagram),
                posts::grouped(facebook)
            ));
        }
        counts.push(plays);
    } else if let Some(n) = post.views {
        // A video Instagram counts by views (a feed or IGTV one in the reels
        // tab) has no plays to say, and its views are not plays.
        counts.push(match n {
            1 => "1 view".into(),
            n => format!("{} views", posts::grouped(n)),
        });
    }
    if let Some(n) = post.reposts.filter(|n| *n > 0) {
        counts.push(match n {
            1 => "1 repost".into(),
            n => format!("{} reposts", posts::grouped(n)),
        });
    }
    if let Some(n) = post.shares {
        counts.push(match n {
            1 => "1 share".into(),
            n => format!("{} shares", posts::grouped(n)),
        });
    }
    if !counts.is_empty() {
        lines.push(counts.join(" · "));
    }
    lines
}

/// What a post's AI label says, as the app's label reads in English: how
/// Instagram found AI made or changed it (`Post::ai_label`), its own word
/// for a method not seen yet.
pub fn ai_mark(label: &str) -> &'static str {
    match label {
        "AI_CREATED" => "AI info: made with AI",
        "AI_EDITED" => "AI info: edited with AI",
        "CLASSIFIER_SCORE_HIGH" => "AI info: Instagram detected AI",
        "SELF_DISCLOSURE_FLOW" => "AI info: its author says AI was used",
        _ => "AI info",
    }
}

/// `@a, @b`.
fn names(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("@{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `1080×1350`, or a dash when the answer did not say.
pub(crate) fn size_of(width: Option<u32>, height: Option<u32>) -> String {
    match (width, height) {
        (Some(w), Some(h)) => format!("{w}×{h}"),
        _ => "-".into(),
    }
}

fn grid_table(grid: &Grid, presentation: Presentation) -> String {
    let mut table = crate::output::media::listing_table(
        &["#", "Kind", "Posted", "Likes", "Comments", "Caption"],
        presentation,
    );
    for (index, post) in grid.posts.iter().enumerate() {
        let likes = if post.likes_hidden {
            "-".to_string()
        } else {
            post.likes.map_or("-".into(), posts::grouped)
        };
        table.add_row([
            Cell::new(index + 1),
            Cell::new(post.kind.label()),
            Cell::new(post.posted()),
            Cell::new(likes),
            Cell::new(post.comments.map_or("-".into(), posts::grouped)),
            Cell::new(headline_cell(post, 60)),
        ]);
    }
    table.to_string()
}

/// The pin the app draws on a post pinned to the top of the grid, in front
/// of its caption in a row: pinned posts come first whatever their date, and
/// without it a listing reads as if the account had posted them last.
pub(crate) const PIN: &str = "\u{1f4cc}";

/// A row's caption: its first line cut to `width` characters, behind
/// [`PIN`] when the post is pinned.
pub(crate) fn headline_cell(post: &Post, width: usize) -> String {
    let headline = clipped(post.headline(), width);
    if post.pinned {
        format!("{PIN} {headline}")
    } else {
        headline
    }
}

/// The first `width` characters of `text`, and an ellipsis when it went on.
pub(crate) fn clipped(text: &str, width: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(width).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// The grid's JSON, the engine's document (`snob_core::doc::posts::Grid`):
/// NDJSON is its posts alone, one to a line.
fn grid_json(listed: &Listed, format: Format) -> Result<String> {
    let document = listed.to_json();
    let rows = document["posts"].as_array().cloned().unwrap_or_default();
    crate::output::media::rows_or_envelope(rows, format, |_| document)
}

#[cfg(test)]
mod tests {
    use snob_engine::runtime::ig::PostMedia as Media;

    use super::*;

    fn post(json: &str) -> Post {
        Post::from_media(&serde_json::from_str::<Media>(json).unwrap(), "someone")
    }

    /// A post's AI label is said among its marks in plain words, never the
    /// label's own text, and a method not seen yet as the app's own word.
    #[test]
    fn an_ai_label_is_said_among_the_marks() {
        let labeled = |method: &str| {
            about(&post(&format!(
                r#"{{"pk":"1","media_type":1,"timeline_pinned_user_ids":["7"],"user":{{"pk":"7"}},
                "ai_label_info":{{"gen_ai_detection_method":"{method}","subtitle_text":"x"}}}}"#
            )))
        };
        assert!(
            labeled("AI_EDITED").contains(&"Pinned · AI info: edited with AI".to_string()),
            "{:?}",
            labeled("AI_EDITED")
        );
        assert!(labeled("A_NEW_ONE").contains(&"Pinned · AI info".to_string()));
        assert!(!labeled("NONE").iter().any(|line| line.contains("AI")));
    }

    #[test]
    fn a_post_is_said_in_the_order_the_app_shows_it() {
        let post = post(
            r#"{"pk":"3995556159532654737","code":"DdzEShhEWCR","media_type":1,"taken_at":1790510400,
            "caption":{"text":"sun\nwith @friend"},"like_count":80,"comment_count":8,
            "top_likers":["close"],"usertags":{"in":[{"user":{"username":"tagged"}}]},
            "coauthor_producers":[{"username":"partner"}],"location":{"name":"A beach"}}"#,
        );
        let lines = about(&post);
        assert_eq!(lines[0], "@someone with @partner · photo");
        assert!(lines[1].ends_with(" · A beach"), "{lines:?}");
        assert_eq!(lines[2], "https://www.instagram.com/p/DdzEShhEWCR/");
        assert_eq!(lines[4..6], ["sun", "with @friend"]);
        assert!(lines.contains(&"Tagged: @tagged".to_string()), "{lines:?}");
        assert!(
            lines.contains(&"Mentions: @friend".to_string()),
            "{lines:?}"
        );
        assert_eq!(
            lines.last().unwrap(),
            "Liked by close and 79 others · 8 comments"
        );
    }

    /// A reel says its length, its marks, its sound, and its plays by
    /// network beside its reposts and shares.
    #[test]
    fn a_reel_says_its_length_marks_sound_and_counts() {
        let reel = post(
            r#"{"pk":"5","product_type":"clips","media_type":2,"taken_at":1790510400,
            "like_count":10,"comment_count":2,"user":{"pk":"42","username":"someone"},
            "media_repost_count":4,"reshare_count":6,
            "play_count":100,"ig_play_count":90,"fb_play_count":10,"video_duration":42.7,
            "clips_metadata":{"original_sound_info":{"original_audio_title":"Original audio",
              "ig_artist":{"username":"someone"}}},
            "timeline_pinned_user_ids":["42"],"is_paid_partnership":true}"#,
        );
        let lines = about(&reel);
        assert_eq!(lines[0], "@someone · reel · 0:42");
        assert!(
            lines.contains(&"Pinned · Paid partnership".to_string()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"Sound: Original audio · someone".to_string()),
            "{lines:?}"
        );
        assert_eq!(
            lines.last().map(String::as_str),
            Some(
                "10 likes · 2 comments · 100 plays (90 on Instagram, 10 on Facebook) · 4 reposts · 6 shares"
            )
        );
    }

    #[test]
    fn a_video_that_counts_views_says_them_and_no_plays() {
        let video = post(
            r#"{"pk":"6","product_type":"feed","media_type":2,"taken_at":1790510400,
            "like_count":3,"user":{"pk":"42","username":"someone"},"view_count":1234}"#,
        );
        assert_eq!(video.plays, None);
        assert_eq!(video.views, Some(1234));
        assert_eq!(
            about(&video).last().map(String::as_str),
            Some("3 likes · 1,234 views")
        );
        let once = post(r#"{"pk":"7","media_type":2,"view_count":1}"#);
        assert_eq!(about(&once).last().map(String::as_str), Some("1 view"));
    }

    #[test]
    fn a_long_caption_is_clipped_in_a_row() {
        assert_eq!(clipped("abcdef", 3), "abc…");
        assert_eq!(clipped("abc", 3), "abc");
    }

    #[test]
    fn a_pinned_post_wears_a_pin_in_its_row() {
        let pinned = post(
            r#"{"pk":"1","user":{"pk":"42","username":"someone"},
                "timeline_pinned_user_ids":["42"],"caption":{"text":"hello"}}"#,
        );
        let other = post(r#"{"pk":"2","user":{"pk":"42"},"caption":{"text":"hello"}}"#);
        assert_eq!(headline_cell(&pinned, 60), format!("{PIN} hello"));
        assert_eq!(headline_cell(&other, 60), "hello");
        let mut grid = Grid::of("someone", None, None);
        grid.posts = vec![pinned, other];
        grid.declared = Some(2);
        let plain = Presentation {
            interactive: false,
            hyperlinks: false,
            color: false,
            width: None,
        };
        let table = grid_table(&grid, plain);
        assert_eq!(table.matches(PIN).count(), 1, "{table}");
    }
}
