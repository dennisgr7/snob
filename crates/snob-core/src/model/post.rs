//! A post, its items and its comments as snob hands them out: the JSON of
//! `snob posts`, `snob post` and `snob likers`. Every string in these is
//! already through [`super::printable`] when they are filled in.
//!
//! **A reader sees the keys in alphabetical order, not the fields'**: each
//! document goes out through a `serde_json::Value`, whose map is sorted.
//!
//! **No key for saves**: no answer of the web app carries a count of them
//! (none of 529 posts in the capture of 2026-11-13), and an empty one would
//! read as zero.

use serde::Serialize;

/// One post or reel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Post {
    /// The media's id, as text: it does not fit every JSON reader's numbers.
    pub pk: String,
    /// As its address carries it.
    pub code: String,
    pub url: String,
    pub owner: String,
    /// `photo`, `video`, `reel` or `carousel`.
    pub kind: String,
    /// Seconds since the epoch.
    pub taken_at: i64,
    /// Its lines, joined by a newline; empty when there is none.
    pub caption: String,
    pub location: Option<String>,
    /// `None` when the owner hid the counts, or the answer said none.
    pub likes: Option<u64>,
    pub liked_by: Option<LikedBy>,
    pub comments: Option<u64>,
    pub plays: Option<u64>,
    /// A video's views where Instagram counts views rather than plays: a
    /// feed or IGTV video of the reels tab. `plays` is then null.
    pub views: Option<u64>,
    pub tagged: Vec<String>,
    pub mentions: Vec<String>,
    /// The accounts it was posted with.
    pub with: Vec<String>,
    pub items: Vec<PostItem>,
    /// Its number in the listing it is in, when it is in one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<usize>,
    pub owner_pk: Option<String>,
    pub tagged_accounts: Vec<AccountRef>,
    pub with_accounts: Vec<AccountRef>,
    /// The likers the viewer knows that the app names under it, at most
    /// three; `liked_by` is the first of the app's older field.
    pub likers_known: Vec<AccountRef>,
    /// The owner hid the counts: `likes` is then `null` whatever the answer
    /// said, since it says a placeholder.
    pub likes_hidden: bool,
    pub reposts: Option<u64>,
    /// `null` for a photo, and when the owner turned the count off.
    pub shares: Option<u64>,
    /// A reel's plays on Instagram and on Facebook; `plays` is the sum.
    pub plays_instagram: Option<u64>,
    pub plays_facebook: Option<u64>,
    /// A video's length in seconds.
    pub duration: Option<f64>,
    pub music: Option<Music>,
    /// `location` is this place's name alone.
    pub place: Option<Place>,
    /// On a post read from the posts grid or the reels tab: pinned by the
    /// account read to the top of its posts grid (the reels tab's own pin is
    /// not read). Never on the tagged and reposts tabs. On a post read
    /// alone: pinned to the top of its owner's grid or a co-author's.
    pub pinned: bool,
    pub paid_partnership: bool,
    pub caption_edited: bool,
    /// The notes other accounts wrote on it where it was reposted, as a
    /// reposts tab shows them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// How Instagram labels it as made or changed with AI, as its answer
    /// names the way it found out: `AI_CREATED`, `AI_EDITED`,
    /// `CLASSIFIER_SCORE_HIGH`, `SELF_DISCLOSURE_FLOW` as seen. `null` when
    /// it shows no label, and where the answer it was read from carries none:
    /// a post read alone by its link may be labeled on its owner's grid.
    pub ai_label: Option<String>,
}

/// An account a post names. The pk is `null` where the answer gave a name
/// alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountRef {
    pub pk: Option<String>,
    pub username: String,
}

/// What a post plays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Music {
    /// `song` for licensed music, `original` for a video's own sound.
    pub kind: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// The artist's account on Instagram, when it has one.
    pub artist_username: Option<String>,
}

/// A place a post names.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub pk: Option<String>,
    pub name: Option<String>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
}

/// "Liked by `name` and `others` others".
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LikedBy {
    pub name: String,
    /// `None` when the owner hid the counts.
    pub others: Option<u64>,
}

/// One file of a post: a photo, or a video.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostItem {
    /// From one, in the post's order.
    pub number: usize,
    /// `photo` or `video`.
    pub kind: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// `None` when Instagram offered no copy of the file.
    pub url: Option<String>,
    /// The item's own media id, a carousel's child's included.
    pub pk: Option<String>,
    pub alt: Option<String>,
    /// A video's length in seconds.
    pub duration: Option<f64>,
    /// A video's widest rendition and its sound, when wider than `url`'s
    /// file: what a download saves when ffmpeg is installed.
    pub best: Option<BestTracks>,
}

/// A video's widest rendition, a video track and a sound track apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BestTracks {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// The video track's codec, `vp09...` as a rule.
    pub codec: Option<String>,
    /// Both tracks' size, as stated before any byte is fetched.
    pub bytes: Option<u64>,
    pub video_url: String,
    /// `null` for a video with no sound.
    pub audio_url: Option<String>,
}

/// One comment, with the replies shown under it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostComment {
    pub author: String,
    pub text: String,
    /// Seconds since the epoch.
    pub created_at: i64,
    pub likes: u64,
    /// How many replies it has, **more than any thread hands out** as a
    /// rule: what is left is not this less `shown_replies`.
    pub replies: u64,
    /// The replies the page of comments showed under it, or, once its
    /// thread was read (`more_replies` not `null`), every reply the thread
    /// handed out.
    pub shown_replies: Vec<PostComment>,
    /// What `--replies-of` names the comment by.
    pub pk: Option<String>,
    pub author_pk: Option<String>,
    /// `null` when its thread was not read; otherwise whether Instagram said
    /// the thread holds replies it did not hand out, which are not read.
    pub more_replies: Option<bool>,
    /// Whether its author edited it since it was written; `null` where the
    /// answer did not say.
    pub edited: Option<bool>,
}

/// The replies under a comment named by its id (`snob post --replies-of`),
/// which need not be among the comments read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepliesOf {
    pub comment_pk: String,
    /// `false` when Instagram answered with nothing, or with a comment on
    /// another post: `replies` is then empty.
    pub found: bool,
    /// How many replies the comment has, as Instagram counts them.
    pub count: Option<u64>,
    /// Whether Instagram said the thread holds replies it did not hand out.
    pub more: bool,
    pub replies: Vec<PostComment>,
}

/// One account that liked a post, and how the viewer stands with it when the
/// answer said. **The account it flattens carries no standing of its own**
/// (`you_follow` is this one's), or the object would name a key twice.
/// **`is_private` depends on the route**: the likers dialog's query, read
/// through the browser, names it on no account (none of 100 on 2026-11-21),
/// so it is left out; the REST read, without a browser or where the dialog's
/// query is not served, names it on every one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Liker {
    #[serde(flatten)]
    pub account: super::User,
    pub you_follow: Option<bool>,
    pub follows_you: Option<bool>,
}

/// The JSON document of `snob likers`. `accounts` is **a sample**: the web
/// app is shown about a hundred, the viewer's contacts first, and is never
/// handed more.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Likers {
    /// As its address carries it.
    pub code: String,
    pub url: String,
    /// `None` when the owner hid the counts, which the answer is not taken
    /// to override.
    pub likes: Option<u64>,
    /// How many of them `accounts` holds.
    pub shown: usize,
    /// Whether `accounts` is every account that liked it: only when the
    /// count is known and they all came.
    pub complete: bool,
    pub accounts: Vec<Liker>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pk;
    use crate::model::User;

    /// One account with every optional field set, for the contract snapshots.
    fn sample_user(pk: u64, username: &str) -> User {
        User {
            pk: Pk::new(pk),
            username: username.into(),
            full_name: Some("Some One".into()),
            is_private: Some(true),
            is_verified: Some(false),
            pfp_url: Some("https://cdn.example/pfp.jpg".into()),
            pfp_anonymous: Some(false),
            // A liker says how the viewer stands on its own and flattens
            // this account, so the account carries none.
            you_follow: None,
            you_requested: None,
        }
    }

    /// One post holding a photo item, a video item with best tracks, and every
    /// metadata sub-object populated.
    fn sample_post() -> Post {
        Post {
            pk: "3995556159532654737".into(),
            code: "DdzEShhEWCR".into(),
            url: "https://www.instagram.com/reel/DdzEShhEWCR/".into(),
            owner: "someone".into(),
            kind: "reel".into(),
            taken_at: 1_773_576_000,
            caption: "sun\nwith someone".into(),
            location: Some("A beach".into()),
            likes: Some(80),
            liked_by: Some(LikedBy {
                name: "close".into(),
                others: Some(79),
            }),
            comments: Some(8),
            plays: Some(100),
            views: None,
            tagged: vec!["tagged".into()],
            mentions: vec!["friend".into()],
            with: vec!["partner".into()],
            items: vec![
                PostItem {
                    number: 1,
                    kind: "photo".into(),
                    width: Some(1080),
                    height: Some(1350),
                    url: Some("https://cdn.example/1.jpg".into()),
                    pk: Some("1001".into()),
                    alt: Some("A sunlit beach".into()),
                    duration: None,
                    best: None,
                },
                PostItem {
                    number: 2,
                    kind: "video".into(),
                    width: Some(1080),
                    height: Some(1920),
                    url: Some("https://cdn.example/2.mp4".into()),
                    pk: Some("1002".into()),
                    alt: Some("Waves at sunset".into()),
                    duration: Some(42.5),
                    best: Some(BestTracks {
                        width: Some(1080),
                        height: Some(1920),
                        codec: Some("vp09.00.41.08".into()),
                        bytes: Some(1_234_567),
                        video_url: "https://cdn.example/best-video.mp4".into(),
                        audio_url: Some("https://cdn.example/best-audio.mp4".into()),
                    }),
                },
            ],
            number: Some(1),
            owner_pk: Some("42".into()),
            tagged_accounts: vec![AccountRef {
                pk: Some("7".into()),
                username: "tagged".into(),
            }],
            with_accounts: vec![AccountRef {
                pk: Some("8".into()),
                username: "partner".into(),
            }],
            likers_known: vec![AccountRef {
                pk: Some("9".into()),
                username: "close".into(),
            }],
            likes_hidden: false,
            reposts: Some(4),
            shares: Some(6),
            plays_instagram: Some(90),
            plays_facebook: Some(10),
            duration: Some(42.5),
            music: Some(Music {
                kind: "song".into(),
                title: Some("Original song".into()),
                artist: Some("Artist".into()),
                artist_username: Some("artist".into()),
            }),
            place: Some(Place {
                pk: Some("100".into()),
                name: Some("A beach".into()),
                lat: Some(40.4168),
                lng: Some(-3.7038),
            }),
            pinned: true,
            paid_partnership: true,
            caption_edited: true,
            notes: vec!["worth saving".into()],
            ai_label: Some("AI_EDITED".into()),
        }
    }

    /// One comment with optional fields set, optionally carrying nested replies.
    fn sample_comment(
        pk: &str,
        author: &str,
        text: &str,
        replies: u64,
        more_replies: Option<bool>,
        shown_replies: Vec<PostComment>,
    ) -> PostComment {
        PostComment {
            author: author.into(),
            text: text.into(),
            created_at: 1_773_576_100,
            likes: 12,
            replies,
            shown_replies,
            pk: Some(pk.into()),
            author_pk: Some("55".into()),
            more_replies,
            edited: Some(true),
        }
    }

    #[test]
    fn a_populated_post_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(serde_json::to_string_pretty(&sample_post()).unwrap());
    }

    #[test]
    fn a_populated_post_comment_serializes_to_the_contract_shape() {
        let reply = sample_comment("202", "friend", "agreed", 0, Some(false), Vec::new());
        let comment = sample_comment("201", "someone", "first", 3, Some(true), vec![reply]);
        insta::assert_snapshot!(serde_json::to_string_pretty(&comment).unwrap());
    }

    #[test]
    fn a_populated_replies_of_serializes_to_the_contract_shape() {
        let thread = RepliesOf {
            comment_pk: "201".into(),
            found: true,
            count: Some(5),
            more: true,
            replies: vec![sample_comment(
                "202",
                "friend",
                "reply text",
                0,
                Some(false),
                Vec::new(),
            )],
        };
        insta::assert_snapshot!(serde_json::to_string_pretty(&thread).unwrap());
    }

    #[test]
    fn a_populated_likers_document_serializes_to_the_contract_shape() {
        let doc = Likers {
            code: "DdzEShhEWCR".into(),
            url: "https://www.instagram.com/p/DdzEShhEWCR/".into(),
            likes: Some(80),
            shown: 1,
            complete: false,
            accounts: vec![Liker {
                account: sample_user(9, "close"),
                you_follow: Some(true),
                follows_you: Some(false),
            }],
        };
        insta::assert_snapshot!(serde_json::to_string_pretty(&doc).unwrap());
    }

    #[test]
    fn a_liker_from_the_dialog_leaves_is_private_out_rather_than_saying_false() {
        let mut account = sample_user(9, "close");
        account.is_private = None;
        let liker = Liker {
            account,
            you_follow: Some(true),
            follows_you: Some(false),
        };
        let json = serde_json::to_value(&liker).unwrap();
        assert!(json.get("is_private").is_none(), "{json}");
        assert_eq!(json["username"], "close");
    }
}
