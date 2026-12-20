use std::path::Path;

use anyhow::Result;
use comfy_table::Cell;
use snob_core::doc::saved::SavedPosts;
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_engine::actions::lists::target;
use snob_engine::actions::posts::{
    self, Fetched, Grid, GridRead, Listed, Post, read_grid, read_tab,
};
use snob_engine::api::{self, Document as _};
use snob_engine::foundations::sentences;
use snob_engine::foundations::shortcode::{MediaPk, code_of};
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;

use crate::cli::{Format, PostsArgs, StoryFormat};
use crate::commands::common;
use crate::output::Presentation;
use crate::output::media::empty_document;
use crate::ui;

pub async fn run(args: PostsArgs, store: SecretStore, paths: &AccountPaths) -> Result<Outcome> {
    args.action.refuse_stdout_download_early()?;
    let until: Vec<MediaPk> = args.until.iter().map(|link| link.pk()).collect();
    if let Some(selection) = args.action.selection() {
        let destination = args.action.output.as_deref();
        let (into, mode) = crate::output::media::save_target(destination, false);
        let request = api::media::download_posts::Request {
            target: args.target.clone(),
            tab: args.tab.read(),
            pages: args.pages,
            until,
            post: args.post.map(|n| n as usize),
            items: crate::output::media::chosen(selection),
            videos: crate::output::media::videos_asked(&args.video),
            into,
            bounds: snob_engine::actions::media::Bounds::default(),
            mode,
        };
        return match crate::case::run::<api::media::DownloadPosts>(request, None).await? {
            SavedPosts::Hidden { username, .. } => {
                ui::info(&format!(
                    "the posts of @{} are not visible: the account is private and you do not follow it",
                    printable(&username)
                ));
                Ok(Outcome::Ok)
            }
            SavedPosts::Empty { username, what } => {
                ui::info(&format!("@{} has no {what}.", printable(&username)));
                Ok(Outcome::Ok)
            }
            SavedPosts::Saved(saved) => {
                crate::output::media::print_saved(&saved.report, destination, mode, "files")
            }
            SavedPosts::Batch(batch) => {
                crate::output::media::print_saved(&batch.report, destination, mode, "files")
            }
        };
    }

    let browses = args.action.browses(
        args.list.format.is_some() || args.pages.is_some() || !args.until.is_empty(),
        ui::a_human_would_watch_the_listing_scroll_by(),
    );
    if !browses {
        let request = api::content::posts::Request {
            target: args.target.clone(),
            tab: args.tab.read(),
            pages: args.pages,
            until,
            pictures: false,
            post: args.post.map(|n| n as usize),
        };
        let listed = crate::case::run::<api::content::Posts>(request, None).await?;
        let Some(grid) = shown(&listed, &args)? else {
            return Ok(Outcome::Ok);
        };
        let destination = args.action.output.as_deref();
        if let Some(number) = args.post {
            let post = &grid.posts[number as usize - 1];
            return list_items(&listed, post, args.list.format, destination);
        }
        return list_grid(grid, &listed, args.list.format, destination);
    }

    let app = common::reader(&store, paths, args.action.interactive, false)?;
    let typed = common::target_or_own(&app, args.target.as_deref()).await?;
    let known = target::known_pk_of(&app, args.target.as_deref(), &typed)?;
    let at_least = args
        .post
        .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));

    let (fetched, read) = match args.tab.read() {
        None => read_grid(&app, &typed, app.viewer().pk, known, 1, at_least, &until).await?,
        Some(tab) => {
            read_tab(
                &app,
                &typed,
                app.viewer().pk,
                known,
                tab,
                1,
                at_least,
                &until,
            )
            .await?
        }
    };
    if app.cancel().is_canceled() {
        return Ok(Outcome::Interrupted);
    }
    let listed = Listed {
        fetched,
        read,
        asked_until: !until.is_empty(),
        pictures: Vec::new(),
        selected: None,
    };
    let Some(grid) = shown(&listed, &args)? else {
        return Ok(Outcome::Ok);
    };

    if let Some(number) = args.post
        && number as usize > grid.posts.len()
    {
        return Err(grid.holder().no_such(number as usize));
    }

    let start = args.post.map(|number| number as usize - 1);
    crate::ui::posts::browse_grid(&app, grid.clone(), start, paths).await
}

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

fn list_grid(
    grid: &Grid,
    listed: &Listed,
    format: Option<StoryFormat>,
    destination: Option<&Path>,
) -> Result<Outcome> {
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

pub(crate) fn list_items(
    listed: &Listed,
    post: &Post,
    format: Option<StoryFormat>,
    destination: Option<&Path>,
) -> Result<Outcome> {
    let format = common::checked_format(format, destination, "a post's listing")?;
    let text = match format {
        Format::Json | Format::Ndjson => {
            let document = listed
                .selected_document()
                .map(|selected| selected.to_json())
                .unwrap_or_default();
            let rows = document["post"]["items"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            crate::output::media::rows_or_envelope(rows, format, |_| document)?
        }
        _ => post_text(post, Presentation::detect(destination)),
    };
    crate::output::media::print_listing(
        text,
        destination,
        "--download <number> to save one, or --interactive to see it with its comments",
    )
}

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

pub fn ai_mark(label: &str) -> &'static str {
    match label {
        "AI_CREATED" => "AI info: made with AI",
        "AI_EDITED" => "AI info: edited with AI",
        "CLASSIFIER_SCORE_HIGH" => "AI info: Instagram detected AI",
        "SELF_DISCLOSURE_FLOW" => "AI info: its author says AI was used",
        _ => "AI info",
    }
}

fn names(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("@{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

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

pub(crate) const PIN: &str = "\u{1f4cc}";

pub(crate) fn headline_cell(post: &Post, width: usize) -> String {
    let headline = clipped(post.headline(), width);
    if post.pinned {
        format!("{PIN} {headline}")
    } else {
        headline
    }
}

pub(crate) fn clipped(text: &str, width: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(width).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn grid_json(listed: &Listed, format: Format) -> Result<String> {
    let document = listed.to_json();
    let rows = document["posts"].as_array().cloned().unwrap_or_default();
    crate::output::media::rows_or_envelope(rows, format, |_| document)
}

#[cfg(test)]
mod tests {
    use snob_engine::foundations::ig::PostMedia as Media;

    use super::*;

    fn post(json: &str) -> Post {
        Post::from_media(&serde_json::from_str::<Media>(json).unwrap(), "someone")
    }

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
