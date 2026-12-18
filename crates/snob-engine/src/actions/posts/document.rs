//! A post, a comment and a thread of replies as the JSON contract has them
//! (`snob_core::model::post`, docs/cli.md's "Output contract"), the grid and
//! the opened post they are listed in (`snob_core::doc::posts`), and both as
//! a front is handed them ([`Listed`], [`Page`]).

use serde_json::Value;
use snob_core::doc::posts as doc;
use snob_core::model::post as document;
use snob_core::model::printable;
use snob_ig::shortcode::code_of;

use super::{CommentLine, Comments, Fetched, Grid, GridRead, Post, Thread};

/// `post` as the JSON contract has it ([`document::Post`]): everything a
/// listing shows, its items with their addresses, and its number in the
/// listing when it has one.
pub fn post_document(post: &Post, number: Option<usize>) -> document::Post {
    let items = post
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| document::PostItem {
            number: i + 1,
            kind: item.kind.label().to_string(),
            width: item.width,
            height: item.height,
            url: item.url.clone(),
            pk: item.pk.clone(),
            alt: item.alt.clone(),
            duration: item.duration,
            best: item.best.as_ref().map(|best| document::BestTracks {
                width: best.video.width,
                height: best.video.height,
                codec: best.video.codecs.as_deref().map(printable),
                bytes: best.video.bytes.map(|video| {
                    let audio = best.audio.as_ref().and_then(|a| a.bytes).unwrap_or(0);
                    video.saturating_add(audio)
                }),
                video_url: best.video.url.clone(),
                audio_url: best.audio.as_ref().map(|a| a.url.clone()),
            }),
        })
        .collect();
    document::Post {
        pk: post.pk.to_string(),
        code: post.code.clone(),
        url: post.link(),
        owner: post.owner.clone(),
        kind: post.kind.word().to_string(),
        taken_at: post.taken_at.get(),
        caption: post.caption.join("\n"),
        location: post.location.clone(),
        likes: (!post.likes_hidden).then_some(post.likes).flatten(),
        liked_by: post.liked_by.as_ref().map(|l| document::LikedBy {
            name: l.name.clone(),
            others: l.others,
        }),
        comments: post.comments,
        plays: post.plays,
        views: post.views,
        tagged: post.tagged.clone(),
        mentions: post.mentions.clone(),
        with: post.with.clone(),
        items,
        number,
        owner_pk: post.owner_pk.clone(),
        tagged_accounts: post.tagged_accounts.clone(),
        with_accounts: post.with_accounts.clone(),
        likers_known: post.likers_known.clone(),
        likes_hidden: post.likes_hidden,
        reposts: post.reposts,
        shares: post.shares,
        plays_instagram: post.plays_instagram,
        plays_facebook: post.plays_facebook,
        duration: post.duration,
        music: post.music.clone(),
        place: post.place.clone(),
        pinned: post.pinned,
        paid_partnership: post.paid_partnership,
        caption_edited: post.caption_edited,
        notes: post.notes.clone(),
        ai_label: post.ai_label.clone(),
    }
}

/// `comment` as the JSON contract has it, its shown replies under it.
pub fn comment_document(comment: &CommentLine) -> document::PostComment {
    document::PostComment {
        author: comment.author.clone(),
        text: comment.text.clone(),
        created_at: comment.at.get(),
        likes: comment.likes,
        replies: comment.replies_count,
        shown_replies: comment.replies.iter().map(comment_document).collect(),
        pk: comment.pk.clone(),
        author_pk: comment.author_pk.clone(),
        more_replies: comment.more_replies,
        edited: comment.edited,
    }
}

/// `thread` as the JSON contract has it, under `replies_of`.
pub fn thread_document(thread: &Thread) -> document::RepliesOf {
    document::RepliesOf {
        comment_pk: thread.comment.to_string(),
        found: thread.found,
        count: thread.count,
        more: thread.more,
        replies: thread.replies.iter().map(comment_document).collect(),
    }
}

/// `grid` as its document: its posts numbered in the grid's order, and how
/// the read went (`read`); `asked_until` when the read was asked to stop at
/// posts already had, so `until` says whether it got there.
pub fn grid_document(grid: &Grid, read: GridRead, asked_until: bool) -> doc::Grid {
    doc::Grid::Shown(doc::Shown {
        username: printable(&grid.username),
        tab: grid.tab.map_or("posts", |tab| tab.segment()),
        declared_posts: grid.declared,
        more: grid.next.is_some(),
        pages_read: read.pages,
        until: asked_until.then(|| doc::Until {
            reached: read.reached.is_some(),
            code: read.reached.map(code_of),
        }),
        posts: grid
            .posts
            .iter()
            .enumerate()
            .map(|(index, post)| post_document(post, Some(index + 1)))
            .collect(),
    })
}

/// What a grid's read found, as its document ([`grid_document`]), or the
/// name alone of an account the viewer is not shown.
pub fn fetched_document(fetched: &Fetched, read: GridRead, asked_until: bool) -> doc::Grid {
    match fetched {
        Fetched::Grid(grid) => grid_document(grid, read, asked_until),
        Fetched::Hidden { username } => doc::Grid::hidden(printable(username)),
    }
}

/// `post` opened, as its document: the comments read and, when comments
/// were named by their pk (`named`), the thread of each.
pub fn post_page(post: &Post, comments: &Comments, named: Option<&[Thread]>) -> doc::PostPage {
    doc::PostPage {
        post: post_document(post, None),
        comments: comments.lines.iter().map(comment_document).collect(),
        more_comments: comments.next.is_some(),
        replies_of: named.map(|threads| threads.iter().map(thread_document).collect()),
    }
}

/// A post as JSON ([`post_document`]), for the listings that put rows
/// together as values. A document of these types always serializes.
pub fn post_json(post: &Post, number: Option<usize>) -> Value {
    serde_json::to_value(post_document(post, number)).unwrap_or_default()
}

/// A comment as JSON ([`comment_document`]).
pub fn comment_json(comment: &CommentLine) -> Value {
    serde_json::to_value(comment_document(comment)).unwrap_or_default()
}

/// A grid as a front is handed it ([`super::read_grid`],
/// [`super::read_tab`]): what was found, how the read went, and the
/// pictures asked for beside it.
#[derive(Debug, Clone)]
pub struct Listed {
    pub fetched: Fetched,
    pub read: GridRead,
    /// Whether the read was told of posts to stop at (`until`).
    pub asked_until: bool,
    /// A small picture of each post's first item, in the grid's order, when
    /// they were asked for (`media::small_pictures`): for a reader that
    /// looks rather than saves, and no part of the document.
    pub pictures: Vec<Value>,
    /// The number (from 1) of the post the read was asked to look into,
    /// whose document is [`Listed::selected_document`]; the grid's stays the
    /// grid's.
    pub selected: Option<usize>,
}

impl Listed {
    pub fn document(&self) -> doc::Grid {
        fetched_document(&self.fetched, self.read, self.asked_until)
    }

    /// The selected post (`snob posts <user> <n>`) as its document, when a
    /// number was asked for and the grid holds it.
    pub fn selected_document(&self) -> Option<doc::GridPost> {
        let number = self.selected?;
        let Fetched::Grid(grid) = &self.fetched else {
            return None;
        };
        let post = grid.posts.get(number.checked_sub(1)?)?;
        Some(doc::GridPost {
            username: grid.username.clone(),
            post: post_document(post, Some(number)),
        })
    }
}

impl snob_core::doc::Document for Listed {
    const NAME: &'static str = "grid";
    fn to_json(&self) -> Value {
        snob_core::doc::json(&self.document())
    }
}

/// A post opened as a front is handed it: the post, the comments read, the
/// threads of the comments named, and the pictures asked for beside it.
#[derive(Debug, Clone)]
pub struct Page {
    pub post: Post,
    pub comments: Comments,
    /// The threads of the comments named by their pk, in the order first
    /// named.
    pub threads: Vec<Thread>,
    /// Whether comments were named: the document then lists their threads
    /// (`replies_of`), an empty list included.
    pub named: bool,
    /// A small picture of each item, when they were asked for; no part of
    /// the document.
    pub pictures: Vec<Value>,
}

impl Page {
    pub fn document(&self) -> doc::PostPage {
        post_page(
            &self.post,
            &self.comments,
            self.named.then_some(self.threads.as_slice()),
        )
    }
}

impl snob_core::doc::Document for Page {
    const NAME: &'static str = "post";
    fn to_json(&self) -> Value {
        snob_core::doc::json(&self.document())
    }
}

/// The reel the grid's snapshot was taken of.
#[cfg(any(test, feature = "samples"))]
fn sample_reel() -> Post {
    use snob_ig::model::post::Media;
    let media: Media = serde_json::from_str(
        r#"{"pk":"3995556159532654737","code":"DdzEShhEWCR","product_type":"clips",
        "media_type":2,"taken_at":1790510400,"like_count":10,"comment_count":2,
        "user":{"pk":"42","username":"someone"},"caption":{"text":"sun\nwith @friend"},
        "location":{"pk":"100","name":"A beach","lat":40.4168,"lng":-3.7038},
        "top_likers":["close"],"usertags":{"in":[{"user":{"pk":"7","username":"tagged"}}]},
        "coauthor_producers":[{"pk":"8","username":"partner"}],
        "media_repost_count":4,"reshare_count":6,"play_count":100,"ig_play_count":90,
        "fb_play_count":10,"video_duration":42.5,"timeline_pinned_user_ids":["42"],
        "is_paid_partnership":true,
        "ai_label_info":{"gen_ai_detection_method":"AI_CREATED","subtitle_text":"x"},
        "clips_metadata":{"original_sound_info":{"original_audio_title":"Original audio",
          "ig_artist":{"username":"someone"}}},
        "image_versions2":{"candidates":[{"url":"https://cdn.example/1.jpg","width":1080,"height":1350}]},
        "video_versions":[{"url":"https://cdn.example/2.mp4","width":1080,"height":1920}]}"#,
    )
    .unwrap();
    Post::from_media(&media, "someone")
}

/// A tab of one reel, read over two pages as far as a post named to stop
/// at, with more past it.
#[cfg(any(test, feature = "samples"))]
fn sample_grid() -> (Grid, GridRead) {
    use snob_ig::client::ProfileTab;
    let first = sample_reel();
    let reached = first.pk;
    let mut grid = Grid::of(
        "someone",
        Some(ProfileTab::Reels),
        Some(snob_core::Pk::new(42)),
    );
    grid.posts = vec![first];
    grid.declared = Some(12);
    grid.next = Some("cursor-1".into());
    let read = GridRead {
        pages: 2,
        reached: Some(reached),
    };
    (grid, read)
}

/// The sample grid, read with posts named to stop at.
#[cfg(any(test, feature = "samples"))]
pub fn populated_listed() -> Listed {
    let (grid, read) = sample_grid();
    Listed {
        fetched: Fetched::Grid(grid),
        read,
        asked_until: true,
        pictures: Vec::new(),
        selected: None,
    }
}

/// The sample reel opened, with two comments read, more to read, and the
/// thread of the first, named.
#[cfg(any(test, feature = "samples"))]
pub fn populated_page() -> Page {
    use snob_core::Epoch;
    use snob_ig::shortcode::CommentPk;
    let line = |pk: &str, author: &str| CommentLine {
        author: author.into(),
        text: "words".into(),
        at: Epoch::new(1_790_510_450),
        likes: 1,
        replies_count: 2,
        replies: Vec::new(),
        pk: Some(pk.into()),
        author_pk: None,
        author_picture: None,
        more_replies: None,
        edited: None,
    };
    Page {
        post: sample_reel(),
        comments: Comments {
            lines: vec![
                line("18000000000000001", "a"),
                line("18000000000000002", "b"),
            ],
            next: Some("next".into()),
            total: Some(9),
        },
        threads: vec![Thread {
            comment: CommentPk::parse("18000000000000001").expect("a comment's pk"),
            found: true,
            count: Some(2),
            more: false,
            replies: vec![line("18000000000000003", "c")],
        }],
        named: true,
        pictures: Vec::new(),
    }
}

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`,
/// these engine values' included.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    let listed: Listed = populated_listed();
    let page: Page = populated_page();
    vec![("grid", listed.to_json()), ("post", page.to_json())]
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use snob_core::Epoch;
    use snob_core::doc::Document;
    use snob_ig::shortcode::CommentPk;

    use super::*;

    fn reel() -> Post {
        sample_reel()
    }

    fn grid() -> (Grid, GridRead) {
        sample_grid()
    }

    /// The grid's document as the command line and the MCP server built it
    /// by hand before it was typed (`grid_json` in each). Its rows come from
    /// the same `post_json` the builder uses, so this pins the envelope (its
    /// keys, `until`, `tab`, `more`); the rows rest on `populated_grid()`, its
    /// snapshot and the command line's.
    fn by_hand(grid: &Grid, read: GridRead, asked_until: bool) -> Value {
        let until = asked_until.then(|| {
            json!({
                "reached": read.reached.is_some(),
                "code": read.reached.map(code_of),
            })
        });
        json!({
            "username": grid.username,
            "tab": grid.tab.map_or("posts", |tab| tab.segment()),
            "declared_posts": grid.declared,
            "more": grid.next.is_some(),
            "pages_read": read.pages,
            "until": until,
            "posts": grid
                .posts
                .iter()
                .enumerate()
                .map(|(index, post)| post_json(post, Some(index + 1)))
                .collect::<Vec<_>>(),
        })
    }

    #[test]
    fn a_grid_is_the_document_its_snapshot_pins() {
        let (grid, read) = grid();
        let document = grid_document(&grid, read, true);
        assert_eq!(document, snob_core::doc::posts::populated_grid());
        assert_eq!(document.to_json(), by_hand(&grid, read, true));
    }

    #[test]
    fn a_grid_read_without_until_and_one_empty_are_as_they_were_built_by_hand() {
        let (mut grid, read) = grid();
        assert_eq!(
            grid_document(&grid, read, false).to_json(),
            by_hand(&grid, read, false)
        );
        grid.posts.clear();
        grid.next = None;
        grid.tab = None;
        let read = GridRead::default();
        let printed = grid_document(&grid, read, true).to_json();
        assert_eq!(printed, by_hand(&grid, read, true));
        assert_eq!(printed["tab"], "posts");
        assert_eq!(printed["until"], json!({"reached": false, "code": null}));
    }

    #[test]
    fn a_grid_the_viewer_is_not_shown_is_its_name_and_null_posts() {
        let fetched = Fetched::Hidden {
            username: "someone".into(),
        };
        assert_eq!(
            fetched_document(&fetched, GridRead::default(), true).to_json(),
            json!({"username": "someone", "posts": null})
        );
    }

    #[test]
    fn an_opened_post_is_as_it_was_built_by_hand() {
        let post = reel();
        let line = |pk: &str, author: &str| CommentLine {
            author: author.into(),
            text: "words".into(),
            at: Epoch::new(1_790_510_450),
            likes: 1,
            replies_count: 2,
            replies: Vec::new(),
            pk: Some(pk.into()),
            author_pk: None,
            author_picture: None,
            more_replies: None,
            edited: None,
        };
        let comments = Comments {
            lines: vec![
                line("18000000000000001", "a"),
                line("18000000000000002", "b"),
            ],
            next: Some("next".into()),
            total: Some(9),
        };
        let threads = [Thread {
            comment: CommentPk::parse("18000000000000001").unwrap(),
            found: true,
            count: Some(2),
            more: false,
            replies: vec![line("18000000000000003", "c")],
        }];
        let by_hand = |named: Option<&[Thread]>| {
            let mut document = json!({
                "post": post_json(&post, None),
                "comments": comments.lines.iter().map(comment_json).collect::<Vec<_>>(),
                "more_comments": comments.next.is_some(),
            });
            if let Some(named) = named {
                document["replies_of"] =
                    json!(named.iter().map(thread_document).collect::<Vec<_>>());
            }
            document
        };
        for named in [None, Some(&threads[..]), Some(&[][..])] {
            assert_eq!(
                post_page(&post, &comments, named).to_json(),
                by_hand(named),
                "{named:?}"
            );
        }
    }

    /// The grid a front is handed prints the grid's document, the one the
    /// command line's snapshot pinned before the listing was the engine's.
    #[test]
    fn a_populated_grid_serializes_to_the_contract_shape() {
        let listed = populated_listed();
        assert_eq!(listed.document(), snob_core::doc::posts::populated_grid());
        assert_eq!(samples().len(), 2);
        insta::assert_snapshot!(serde_json::to_string_pretty(&listed.to_json()).unwrap());
    }

    /// The post a front is handed prints the opened post's document; with
    /// no comment named it has no `replies_of`, and with comments named and
    /// none found an empty one.
    #[test]
    fn a_populated_post_page_serializes_to_the_contract_shape() {
        let page = populated_page();
        let json = page.to_json();
        assert_eq!(json["replies_of"].as_array().map(Vec::len), Some(1));
        insta::assert_snapshot!(serde_json::to_string_pretty(&json).unwrap());
        let unnamed = Page {
            named: false,
            ..populated_page()
        };
        assert!(unnamed.to_json().get("replies_of").is_none());
        let none_found = Page {
            threads: Vec::new(),
            ..populated_page()
        };
        assert_eq!(none_found.to_json()["replies_of"], json!([]));
    }
}
