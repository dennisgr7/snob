//! Downloading a story never marks it as seen.
//!
//! `snob stories` reads a reel and downloads media from the CDN. Registering a
//! view is a **separate** call that Instagram's own clients make explicitly,
//! and this project makes no calls that write. The consequence belongs to the
//! person whose story it is rather than to the person running the tool — their
//! viewer list stays a record of people who opened the story in the app — and
//! it is the one property here that nobody running the tool would ever notice
//! being broken.
//!
//! It is easy to break by accident and impossible to see. Adding `media/seen`
//! to the client is four lines that compile, pass every test, and read as an
//! obvious courtesy — mark what was viewed as viewed — while quietly turning a
//! read into a write. So the check reads the source: if any spelling of the
//! call appears in any `.rs` file of the repository, this fails and says where.
//!
//! # This is a backstop, and it is not the guarantee
//!
//! **A list of spellings cannot hold this line, and it is worth being honest
//! about why.** A browser capture in August 2026 showed what Instagram's own
//! client actually sends when a story is viewed: not `media/seen`, but the
//! GraphQL mutation `PolarisStoriesV3SeenMutation`, whose identifier on the
//! wire is `doc_id=26234228992942885`. A number. No list of English words
//! contains a number, and extending the list every time Meta renames something
//! is a race this file loses.
//!
//! What actually holds the line is in `snob-ig`: `IgClient::post` takes a
//! `graphql::Mutation` rather than a path, and that enum has twelve variants
//! carrying the six writes (a follow, an unfollow, a like of a reel, a post
//! or a story, a post's save, a post's repost, and their undoes), whose
//! absence of a wildcard arm makes a thirteenth a compile error. This
//! file catches
//! the earlier mistake — a helper, a constant, a URL written before the request
//! exists — which is the case its own planted-call test is about. Both are
//! worth having. Only one of them is structural.
//!
//! A source check rather than a runtime one, for the reason `tests/keyring.rs`
//! and `tests/sandbox.rs` both give: an integration test compiles the library
//! without `cfg(test)`, so an assertion inside the process is blind in exactly
//! the files that matter. There is also nothing to assert *about* — the defect
//! being guarded against is the presence of code, not the behavior of code that
//! is there.
//!
//! # Not only stories
//!
//! A capture of the web client in September 2026 showed it telling Instagram
//! what its user looked at in more ways than one: the activity feed and the
//! suggested accounts marked seen, view counts, per-post dwell and reels
//! watched carried inside ordinary reads, recent searches, time spent, and a
//! story like. Each is a write about the person running the tool, or about
//! the person whose content it is, and none is anything snob does. Their
//! spellings are here too. What holds the line for the page is the allowlist
//! in `snob-ig` (`allowlist/`), which lets out only the calls it names.
//!
//! **This file is exempt from itself.** It names every spelling in the list
//! below, which is the whole point of it. The one other place a spelling
//! may stand is a test that such a call is refused (`allowlist/validate.rs`,
//! `headless/guard.rs`): built from pieces, said so beside it, and **in test
//! code only**, never in a request snob builds.
//!
//! # Openings
//!
//! The desktop app's Reels section tells Instagram which reels it showed, as
//! instagram.com does, a reel may be liked from it, the command line and
//! MCP, a post of the home feed liked and saved, a story of Home's tray
//! liked, and, with Incognito off, a story of Home's tray the app showed
//! marked seen (docs/instagram.md, "Hard lines"). **Each such spelling has one opening: one
//! line of one file** ([`OPENINGS`]), a constant every other file names it
//! through. Anywhere else, and twice in its own file, it fails as any other
//! spelling does.

mod common;
use common::{relative, repo_root, source_files};

/// Every spelling of "tell them I looked".
///
/// `media/seen` is the endpoint the mobile API uses; `reels/seen` is the same
/// thing on a reel; `mark_seen` and `mark_as_seen` are what somebody would name
/// the function before they wrote the path, and the function usually arrives
/// before the URL does.
///
/// The last two are what the **web** client sends, which is the surface this
/// program is on and was therefore the gap that mattered: `SeenMutation` is the
/// Relay operation, and the seventeen digits are the `doc_id` it travels as.
/// Both were read off a real browser session in August 2026. The number is here
/// with no illusions about what it buys -- it catches a copied line, and it
/// catches nothing else, which is the point made at the top of this file.
///
/// The rest are what the web client sent on its own in September 2026: the
/// activity feed marked seen, the suggested accounts marked seen, the view
/// count of a video, the dwell and watched-reels fields inside feed and reels
/// reads, the ads-pool view state, the recent-search write, the time-spent
/// logger, and the two numbers of the story like and unlike.
///
/// The next two are the messages' read receipts, sent by the web client in a
/// recording of 2026-10-01 when a thread was opened: marking a thread as read
/// tells its other side the message was seen, which is a seen signal like any
/// other.
///
/// The last two are what the web client sends to share a post, from the same
/// recording: the link it mints for copying, which carries a token that ties
/// whoever opens it to the account that shared it, and the share sheet's
/// reads. Reading a post or a reel needs neither, and `snob post` drops that
/// token from a link it is given rather than send it.
///
/// The next is the query behind "Copy link" in a post's menu, recorded on
/// 2026-11-13 beside the `permalink/` read it precedes, which `share_to_app`
/// above already catches: the same token, asked for by its Relay name.
///
/// The rest are the parts of those writes that are not their names, as a
/// recording of 2026-11-21 shows them: the story seen's root field and the
/// moment it says the story was seen; the recent search's root field and
/// number; the ads pool's copy of the reels watched; clearing the search
/// history; and the like of a post, the like of a comment and the save of a
/// post, by number and root field, as the story like is.
///
/// The next are the same writes as the recording of 2026-11-13 numbered
/// them, a post's like, unlike, save and unsave, with the root fields of the
/// two undoings.
///
/// The next are the stories ads pool of the recording of 2026-11-21 (the
/// reels pool shares its name's end), its endpoint and its number: it tells
/// Instagram every owner of the tray as the home page loads, and the
/// position the viewer opened at.
///
/// The last are the like's and the unlike's names, and the unlike's number,
/// as the recording of 2026-11-22 sent them from the reels feed: the web's
/// generic media like, a post's as a reel's.
///
/// The next are a post's like, unlike and unsave as the recording of
/// 2026-12-17 numbered them from the home feed (its save's number is the
/// one of 2026-11-21 above).
///
/// And the event the web's event log names as a comment is shown (8 in the
/// morning's recording of 2026-11-21), which the Reels section's comments
/// never send.
const SEEN: [&str; 50] = [
    "media/seen",
    "reels/seen",
    "mark_seen",
    "mark_as_seen",
    "MarkSeen",
    "SeenMutation",
    "26234228992942885",
    "inbox_seen",
    "mark_su_seen",
    "unified_cvc",
    "feed_view_info",
    "seen_reels",
    "client_view_state_media_list",
    "RegisterInRecentSearches",
    "ScreenTimeLogger",
    "26938887309082050",
    "26510485515280697",
    "useIGDMarkThreadAsReadMutation",
    "useIGDMarkThreadAsReadValidationMutation",
    "share_to_app",
    "ShareSheetV3",
    "CopyLinkShareIds",
    "mark_story_reel_seen",
    "viewSeenAt",
    "register_recent_search",
    "27030919246576984",
    "organic_item_ids",
    "clear_search_history",
    "27182485238052618",
    "xig_media_like",
    "27184292767848867",
    "xig_comment_like",
    "27365486596441074",
    "xig_media_save",
    "28051398997871885",
    "29100661379564082",
    "xig_media_unlike",
    "27326721586982367",
    "27203919972607144",
    "xig_media_unsave",
    "AdsPoolQuery",
    "igwww_ads_graphql",
    "39789783847335845",
    "usePolarisLikeMediaXIGLikeMutation",
    "usePolarisLikeMediaXIGUnlikeMutation",
    "27345296031770102",
    "comment_impression",
    "29239450962377927",
    "29985658267787028",
    "27371251859134880",
];

/// This file, which names all of them.
const THIS_FILE: &str = "crates/snob-core/tests/no_seen.rs";

/// Where a spelling of [`SEEN`] may stand: the one file, on one line, and
/// nowhere else.
///
/// - The key of the reels feed's next page that names the reels shown since
///   the page before, `web::SEEN_REELS`: the Reels section's pages tell
///   Instagram what its viewer showed, as the web's do.
/// - The path of the play report, `web::UNIFIED_CVC`: the Reels section's
///   viewer reports each play start of a reel it shows, as the web's
///   player does, and nothing else is reported.
/// - A reel's like and its undo: their names and numbers,
///   `graphql::Mutation::LikeReel`'s and `UnlikeReel`'s accessors, and
///   their answers' roots, `allowlist::Operation::LikeReel.root_field()`
///   and `UnlikeReel`'s. Sent for a reel alone, which
///   `snob_engine::actions::writes::like` tells from a post before the like is
///   armed.
/// - A post's like, save and their undoes, pressed in the home feed: their
///   numbers, `graphql::Mutation::LikePost`'s and the rest's, and the
///   save's and its undo's answers' roots, `allowlist::Operation::SavePost`'s
///   and `UnsavePost`'s (the like's are the reel's). Sent from the home tab
///   alone, for a post the feed served.
/// - A story's like and its undo, pressed in its viewer: their numbers,
///   `graphql::Mutation::LikeStory`'s and `UnlikeStory`'s. Sent from the
///   home tab alone, from the story's own address, for a story the tray's
///   gallery served; never with the seen the web sends beside them.
/// - A story's seen, sent by the desktop app alone with Incognito off, for
///   a story of the tray's gallery it showed: its name, number and the
///   moment it says, `web::SEEN_NAME`, `SEEN_DOC_ID` and `SEEN_KEYS`, and
///   its answer's root, `allowlist::Operation::StorySeen.root_field()`.
///   Made only through `snob_engine::looked`, which no other front, no
///   automation and the monitor never name (`layers.rs`).
const OPENINGS: [(&str, &str); 20] = [
    ("crates/snob-ig/src/web/reels.rs", "seen_reels"),
    ("crates/snob-ig/src/web/play.rs", "unified_cvc"),
    (
        "crates/snob-ig/src/graphql.rs",
        "usePolarisLikeMediaXIGLikeMutation",
    ),
    (
        "crates/snob-ig/src/graphql.rs",
        "usePolarisLikeMediaXIGUnlikeMutation",
    ),
    ("crates/snob-ig/src/graphql.rs", "27182485238052618"),
    ("crates/snob-ig/src/graphql.rs", "27345296031770102"),
    ("crates/snob-ig/src/allowlist/ops.rs", "xig_media_like"),
    ("crates/snob-ig/src/allowlist/ops.rs", "xig_media_unlike"),
    ("crates/snob-ig/src/graphql.rs", "29239450962377927"),
    ("crates/snob-ig/src/graphql.rs", "29985658267787028"),
    ("crates/snob-ig/src/graphql.rs", "27365486596441074"),
    ("crates/snob-ig/src/graphql.rs", "27371251859134880"),
    ("crates/snob-ig/src/allowlist/ops.rs", "xig_media_save"),
    ("crates/snob-ig/src/allowlist/ops.rs", "xig_media_unsave"),
    ("crates/snob-ig/src/graphql.rs", "26938887309082050"),
    ("crates/snob-ig/src/graphql.rs", "26510485515280697"),
    ("crates/snob-ig/src/web/looked.rs", "SeenMutation"),
    ("crates/snob-ig/src/web/looked.rs", "26234228992942885"),
    ("crates/snob-ig/src/web/looked.rs", "viewSeenAt"),
    (
        "crates/snob-ig/src/allowlist/ops.rs",
        "mark_story_reel_seen",
    ),
];

/// The spellings no opening will ever let out: a highlight or a post marked
/// seen, a story by the REST call, the activity feed, the suggestions, the
/// threads, the search history, time spent, the ads pools, the share sheet,
/// a comment's like and a comment shown.
const NEVER_OPENED: [&str; 22] = [
    "media/seen",
    "reels/seen",
    "mark_seen",
    "feed_view_info",
    "client_view_state_media_list",
    "organic_item_ids",
    "AdsPoolQuery",
    "igwww_ads_graphql",
    "useIGDMarkThreadAsReadMutation",
    "useIGDMarkThreadAsReadValidationMutation",
    "inbox_seen",
    "mark_su_seen",
    "RegisterInRecentSearches",
    "ScreenTimeLogger",
    "share_to_app",
    "ShareSheetV3",
    "CopyLinkShareIds",
    "27184292767848867",
    "xig_comment_like",
    "28051398997871885",
    "29100661379564082",
    "comment_impression",
];

#[test]
fn nothing_tells_instagram_what_was_seen() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };

    let mut violations = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let name = relative(&root, &file);
        if name == THIS_FILE {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        violations.extend(mentions_in(&name, &contents));
    }

    assert!(
        violations.is_empty(),
        "{} line(s) would tell somebody their story was viewed:\n{}\n\n\
         Reading a reel does not register a view. Sending one of these does, \
         and nothing but the app's Reels viewer may.",
        violations.len(),
        violations.join("\n")
    );
}

/// The walk over one file's text, so a test can hand it a fixture.
///
/// Split out for the reason the sibling guards give about their own: a guard
/// that walks the tree and finds nothing looks exactly like a guard that walks
/// nothing, and the two have to be told apart by something.
fn mentions_in(name: &str, contents: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (index, line) in contents.lines().enumerate() {
        for spelling in SEEN {
            if line.contains(spelling) && !OPENINGS.contains(&(name, spelling)) {
                found.push(format!("{name}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    found
}

/// The guard finds what it is looking for when it is there.
///
/// Without this, a typo in `SEEN` — or a walk that reads no files — is a test
/// that passes for ever while watching nothing, which is the failure mode every
/// source-reading guard in this directory shares.
#[test]
fn the_guard_sees_the_call_it_exists_to_stop() {
    let planted = r#"
        // An innocent-looking courtesy.
        self.post("/api/v1/media/seen/", &fields, referer).await?;
    "#;
    let caught = mentions_in("crates/snob-ig/src/client.rs", planted);
    assert_eq!(
        caught.len(),
        1,
        "the guard missed a planted call: {caught:?}"
    );
    assert!(caught[0].contains("client.rs:3"));

    assert!(
        mentions_in("x.rs", "let seen = already_downloaded.contains(&pk);").is_empty(),
        "the word \"seen\" on its own is not the call, and must not be reported"
    );

    // The spelling the web client actually uses, which is the one the list was
    // missing until a capture showed it. Planted in both of its forms, because
    // whoever adds this will have copied one or the other.
    for planted in [
        r#"        Self::Seen => "PolarisStoriesV3SeenMutation","#,
        r#"        Self::Seen => "26234228992942885","#,
    ] {
        assert_eq!(
            mentions_in("crates/snob-ig/src/graphql.rs", planted).len(),
            1,
            "the guard missed the mutation a browser really sends: {planted}"
        );
    }
}

/// Each spelling the web client was seen sending on its own, planted the way
/// it would arrive: a path, a field copied into a form, an operation's name
/// or number.
#[test]
fn the_guard_sees_what_the_web_client_sends_on_its_own() {
    for planted in [
        r#"    self.post("/api/v1/news/inbox_seen/", &[], "").await?;"#,
        r#"    const SUGGESTED: &str = "/api/v1/web/discover/mark_su_seen/";"#,
        r#"    let url = base.join("/video/unified_cvc/")?;"#,
        r#"    form.push(("feed_view_info", dwell));"#,
        r#"    variables["seen_reels"] = watched;"#,
        r#"    variables["client_view_state_media_list"] = shown;"#,
        r#"    Self::Recent => "usePolarisRegisterInRecentSearchesMutation","#,
        r#"    Self::Time => "PolarisScreenTimeLogger_syncMutation","#,
        r#"    Self::Like => "26938887309082050","#,
        r#"    Self::Unlike => "26510485515280697","#,
        r#"    Self::Read => "useIGDMarkThreadAsReadMutation","#,
        r#"    Self::Checked => "useIGDMarkThreadAsReadValidationMutation","#,
        r#"    Self::CopyLink => "usePolarisPostFastOptionCopyLinkShareIdsQuery","#,
        r#"    const ROOT: &str = "xdt_mark_story_reel_seen";"#,
        r#"    variables["viewSeenAt"] = now;"#,
        r#"    const ROOT: &str = "xig_fbsearch_register_recent_search_click";"#,
        r#"    Self::Recent => "27030919246576984","#,
        r#"    api_request["organic_item_ids"] = shown;"#,
        r#"    const ROOT: &str = "xig_clear_search_history";"#,
        r#"    Self::LikePost => "27182485238052618","#,
        r#"    const ROOT: &str = "xig_media_like";"#,
        r#"    Self::LikeComment => "27184292767848867","#,
        r#"    const ROOT: &str = "xig_comment_like";"#,
        r#"    Self::Save => "27365486596441074","#,
        r#"    const ROOT: &str = "xig_media_save";"#,
        r#"    Self::LikePost => "28051398997871885","#,
        r#"    Self::UnlikePost => "29100661379564082","#,
        r#"    const ROOT: &str = "xig_media_unlike";"#,
        r#"    Self::Save => "27326721586982367","#,
        r#"    Self::Unsave => "27203919972607144","#,
        r#"    const ROOT: &str = "xig_media_unsave";"#,
        r#"    Self::LikeReel => "usePolarisLikeMediaXIGLikeMutation","#,
        r#"    Self::UnlikeReel => "usePolarisLikeMediaXIGUnlikeMutation","#,
        r#"    Self::UnlikeReel => "27345296031770102","#,
    ] {
        assert_eq!(
            mentions_in("crates/snob-ig/src/client/write.rs", planted).len(),
            1,
            "the guard missed a write the web client sends: {planted}"
        );
    }
}

/// Each opening's spelling stands on one line of its one file: a second
/// line, a helper beside the constant, is a second way out.
#[test]
fn each_opening_is_spelled_once_in_its_one_file() {
    let Some(root) = repo_root() else {
        return;
    };
    for (file, spelling) in OPENINGS {
        assert!(
            SEEN.contains(&spelling),
            "{spelling} is not a spelling of SEEN"
        );
        let contents = std::fs::read_to_string(root.join(file))
            .unwrap_or_else(|e| panic!("{file}, the opening of {spelling}: {e}"));
        let lines: Vec<String> = contents
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(spelling))
            .map(|(index, line)| format!("{file}:{}: {}", index + 1, line.trim()))
            .collect();
        assert_eq!(
            lines.len(),
            1,
            "{spelling} has to stand on one line of {file}, its one opening: {lines:?}"
        );
    }
}

/// An opening nothing spells is one left open for the next spelling: it goes
/// with its constant.
#[test]
fn no_opening_is_left_unused() {
    let Some(root) = repo_root() else {
        return;
    };
    for (at, (file, spelling)) in OPENINGS.iter().enumerate() {
        assert!(
            !OPENINGS[..at].iter().any(|(_, other)| other == spelling),
            "{spelling} has two openings"
        );
        let contents = std::fs::read_to_string(root.join(file)).unwrap_or_default();
        assert!(
            contents.contains(spelling),
            "{file} no longer spells {spelling}: its opening goes too"
        );
    }
}

/// What a person's viewing tells nobody stays shut, whatever opens.
#[test]
fn what_is_never_opened_has_no_opening() {
    for spelling in NEVER_OPENED {
        assert!(SEEN.contains(&spelling), "{spelling} is not in SEEN");
        assert!(
            !OPENINGS
                .iter()
                .any(|(_, opened)| opened.contains(spelling) || spelling.contains(opened)),
            "{spelling} has an opening"
        );
    }
}

/// An opening is one file's: the same spelling anywhere else is caught,
/// whichever opening it is, in the command line, the fake Instagram, the
/// engine or another file of `snob-ig`.
#[test]
fn an_opening_spelled_in_another_file_fails() {
    for (file, spelling) in OPENINGS {
        let constant = format!(r#"pub const OPENED: &str = "{spelling}";"#);
        assert!(
            mentions_in(file, &constant).is_empty(),
            "the opening itself: {spelling}"
        );
        for (elsewhere, planted) in [
            (
                "crates/snob-cli/src/commands/reels.rs",
                format!(r#"    let url = base.join("/x/{spelling}/")?;"#),
            ),
            (
                "testing/fake-ig/src/world.rs",
                format!(r#"    let list = data.get("{spelling}");"#),
            ),
            (
                "testing/fake-ig/src/clips.rs",
                format!(r#"        .and(path("/video/{spelling}/"))"#),
            ),
            (
                "crates/snob-engine/src/reels/played.rs",
                format!(r#"    const REPORT: &str = "{spelling}";"#),
            ),
            ("crates/snob-ig/src/web/reels.rs", constant.clone()),
            ("crates/snob-ig/src/web/play.rs", constant.clone()),
            ("crates/snob-ig/src/graphql.rs", constant.clone()),
            ("crates/snob-ig/src/allowlist/ops.rs", constant.clone()),
            ("crates/snob-ig/src/client/write.rs", constant.clone()),
            ("crates/snob-cli/src/commands/like.rs", constant.clone()),
            (
                "crates/snob-engine/src/actions/writes/like.rs",
                constant.clone(),
            ),
        ] {
            if elsewhere == file {
                continue;
            }
            assert_eq!(
                mentions_in(elsewhere, &planted).len(),
                1,
                "a spelling outside its opening: {elsewhere}: {planted}"
            );
        }
    }
    // A spelling with no opening is caught in the openings' own file too.
    assert_eq!(
        mentions_in(
            "crates/snob-ig/src/web/reels.rs",
            r#"pub const STORY_SEEN: &str = "/api/v1/media/seen/";"#
        )
        .len(),
        1
    );
}
