mod common;
use common::{relative, repo_root, source_files};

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

const THIS_FILE: &str = "crates/snob-core/tests/no_seen.rs";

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
        return;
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
    assert_eq!(
        mentions_in(
            "crates/snob-ig/src/web/reels.rs",
            r#"pub const STORY_SEEN: &str = "/api/v1/media/seen/";"#
        )
        .len(),
        1
    );
}
