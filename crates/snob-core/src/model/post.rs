use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Post {
    pub pk: String,
    pub code: String,
    pub url: String,
    pub owner: String,
    pub kind: String,
    pub taken_at: i64,
    pub caption: String,
    pub location: Option<String>,
    pub likes: Option<u64>,
    pub liked_by: Option<LikedBy>,
    pub comments: Option<u64>,
    pub plays: Option<u64>,
    pub views: Option<u64>,
    pub tagged: Vec<String>,
    pub mentions: Vec<String>,
    pub with: Vec<String>,
    pub items: Vec<PostItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<usize>,
    pub owner_pk: Option<String>,
    pub tagged_accounts: Vec<AccountRef>,
    pub with_accounts: Vec<AccountRef>,
    pub likers_known: Vec<AccountRef>,
    pub likes_hidden: bool,
    pub reposts: Option<u64>,
    pub shares: Option<u64>,
    pub plays_instagram: Option<u64>,
    pub plays_facebook: Option<u64>,
    pub duration: Option<f64>,
    pub music: Option<Music>,
    pub place: Option<Place>,
    pub pinned: bool,
    pub paid_partnership: bool,
    pub caption_edited: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    pub ai_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountRef {
    pub pk: Option<String>,
    pub username: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Music {
    pub kind: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub artist_username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub pk: Option<String>,
    pub name: Option<String>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LikedBy {
    pub name: String,
    pub others: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostItem {
    pub number: usize,
    pub kind: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub url: Option<String>,
    pub pk: Option<String>,
    pub alt: Option<String>,
    pub duration: Option<f64>,
    pub best: Option<BestTracks>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BestTracks {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: Option<String>,
    pub bytes: Option<u64>,
    pub video_url: String,
    pub audio_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostComment {
    pub author: String,
    pub text: String,
    pub created_at: i64,
    pub likes: u64,
    pub replies: u64,
    pub shown_replies: Vec<PostComment>,
    pub pk: Option<String>,
    pub author_pk: Option<String>,
    pub more_replies: Option<bool>,
    pub edited: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepliesOf {
    pub comment_pk: String,
    pub found: bool,
    pub count: Option<u64>,
    pub more: bool,
    pub replies: Vec<PostComment>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Liker {
    #[serde(flatten)]
    pub account: super::User,
    pub you_follow: Option<bool>,
    pub follows_you: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Likers {
    pub code: String,
    pub url: String,
    pub likes: Option<u64>,
    pub shown: usize,
    pub complete: bool,
    pub accounts: Vec<Liker>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pk;
    use crate::model::User;

    fn sample_user(pk: u64, username: &str) -> User {
        User {
            pk: Pk::new(pk),
            username: username.into(),
            full_name: Some("Some One".into()),
            is_private: Some(true),
            is_verified: Some(false),
            pfp_url: Some("https://cdn.example/pfp.jpg".into()),
            pfp_anonymous: Some(false),
            you_follow: None,
            you_requested: None,
        }
    }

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
