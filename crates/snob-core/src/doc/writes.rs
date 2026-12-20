use serde::Serialize;

pub use super::ViewerRef;
use super::schema::{
    self, Described, boolean, integer, nullable, object, object_with, string, tokens,
};
use super::{Document, json};
use crate::outcome::Outcome;
use crate::{Epoch, Pk};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowVerb {
    Follow,
    Unfollow,
}

impl FollowVerb {
    pub fn present(self) -> &'static str {
        match self {
            Self::Follow => "follow",
            Self::Unfollow => "unfollow",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowOutcome {
    AlreadyFollowing,
    AlreadyRequested,
    NotFollowing,
    Declined,
    Followed,
    Requested,
    Unfollowed,
    Unchanged,
}

impl FollowOutcome {
    pub fn token(self) -> &'static str {
        match self {
            Self::AlreadyFollowing => "already_following",
            Self::AlreadyRequested => "already_requested",
            Self::NotFollowing => "not_following",
            Self::Declined => "declined",
            Self::Followed => "followed",
            Self::Requested => "requested",
            Self::Unfollowed => "unfollowed",
            Self::Unchanged => "unchanged",
        }
    }

    pub fn changed(self) -> bool {
        matches!(self, Self::Followed | Self::Requested | Self::Unfollowed)
    }

    pub fn sentence(self, verb: FollowVerb, name: &str) -> Option<String> {
        Some(match self {
            Self::AlreadyFollowing => format!("You already follow @{name}."),
            Self::AlreadyRequested => {
                format!("You have already asked to follow @{name}, and they have not answered yet.")
            }
            Self::NotFollowing => format!("You do not follow @{name}."),
            Self::Declined => return None,
            Self::Followed => format!("Now following @{name}."),
            Self::Requested => format!("Asked to follow @{name}. They have to accept it."),
            Self::Unfollowed => format!("No longer following @{name}."),
            Self::Unchanged => match verb {
                FollowVerb::Follow => {
                    format!("Instagram accepted the request, but @{name} is still not followed.")
                }
                FollowVerb::Unfollow => {
                    format!("Instagram accepted the request, but @{name} is still followed.")
                }
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Target {
    pub pk: Pk,
    pub username: String,
    pub is_private: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Followed {
    pub action: FollowVerb,
    pub target: Target,
    pub outcome: FollowOutcome,
    pub changed: bool,
    pub following: Option<bool>,
    pub requested: Option<bool>,
    pub viewer: ViewerRef,
    // contract: absent unless the follow was answered from the stored
    // following list, with nothing asked or sent; then "nothing".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub would: Option<&'static str>,
    // contract: absent unless answered from the stored following list; then
    // when that list was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub as_stored: Option<Epoch>,
    // contract: absent unless answered from the stored following list; then
    // the sentence that says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Document for Followed {
    const NAME: &'static str = "follow";
    fn outcome(&self) -> Outcome {
        match self.outcome {
            FollowOutcome::Declined => Outcome::Interrupted,
            _ => Outcome::Ok,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LikeVerb {
    Like,
    Unlike,
}

impl LikeVerb {
    pub fn present(self) -> &'static str {
        match self {
            Self::Like => "like",
            Self::Unlike => "unlike",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LikeOutcome {
    AlreadyLiked,
    NotLiked,
    Declined,
    Liked,
    Unliked,
    Unchanged,
}

impl LikeOutcome {
    pub fn token(self) -> &'static str {
        match self {
            Self::AlreadyLiked => "already_liked",
            Self::NotLiked => "not_liked",
            Self::Declined => "declined",
            Self::Liked => "liked",
            Self::Unliked => "unliked",
            Self::Unchanged => "unchanged",
        }
    }

    pub fn changed(self) -> bool {
        matches!(self, Self::Liked | Self::Unliked)
    }

    pub fn sentence(self, verb: LikeVerb, code: &str) -> Option<String> {
        Some(match self {
            Self::AlreadyLiked => format!("You already like the reel {code}."),
            Self::NotLiked => format!("You do not like the reel {code}."),
            Self::Declined => return None,
            Self::Liked => format!("Liked the reel {code}."),
            Self::Unliked => format!("Took back your like of the reel {code}."),
            Self::Unchanged => match verb {
                LikeVerb::Like => {
                    format!("Instagram accepted the like, but the reel {code} is still not liked.")
                }
                LikeVerb::Unlike => {
                    format!("Instagram accepted the request, but the reel {code} is still liked.")
                }
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reel {
    pub code: String,
    pub pk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Liked {
    pub action: LikeVerb,
    pub reel: Reel,
    pub outcome: LikeOutcome,
    pub changed: bool,
    pub liked: Option<bool>,
    pub viewer: ViewerRef,
}

impl Document for Liked {
    const NAME: &'static str = "like";
    fn outcome(&self) -> Outcome {
        match self.outcome {
            LikeOutcome::Declined => Outcome::Interrupted,
            _ => Outcome::Ok,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PostVerb {
    Like,
    Unlike,
    Save,
    Unsave,
    Repost,
    UndoRepost,
}

impl PostVerb {
    pub fn present(self) -> &'static str {
        match self {
            Self::Like => "like",
            Self::Unlike => "unlike",
            Self::Save => "save",
            Self::Unsave => "unsave",
            Self::Repost => "repost",
            Self::UndoRepost => "undo_repost",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PostOutcome {
    Liked,
    Unliked,
    Saved,
    Unsaved,
    Reposted,
    Unreposted,
    Unchanged,
}

impl PostOutcome {
    pub fn token(self) -> &'static str {
        match self {
            Self::Liked => "liked",
            Self::Unliked => "unliked",
            Self::Saved => "saved",
            Self::Unsaved => "unsaved",
            Self::Reposted => "reposted",
            Self::Unreposted => "unreposted",
            Self::Unchanged => "unchanged",
        }
    }

    pub fn changed(self) -> bool {
        !matches!(self, Self::Unchanged)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostRef {
    pub pk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostWritten {
    pub action: PostVerb,
    pub post: PostRef,
    pub outcome: PostOutcome,
    pub changed: bool,
    pub liked: Option<bool>,
    pub saved: Option<bool>,
    pub reposted: Option<bool>,
    pub viewer: ViewerRef,
}

impl Document for PostWritten {
    const NAME: &'static str = "post_write";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for PostWritten {
    fn schema() -> serde_json::Value {
        let _: fn(&PostWritten) = |PostWritten {
                                       action: _,
                                       post: PostRef { pk: _ },
                                       outcome: _,
                                       changed: _,
                                       liked: _,
                                       saved: _,
                                       reposted: _,
                                       viewer: _,
                                   }| {};
        use PostOutcome as P;
        let _: fn(P) = |outcome| match outcome {
            P::Liked
            | P::Unliked
            | P::Saved
            | P::Unsaved
            | P::Reposted
            | P::Unreposted
            | P::Unchanged => {}
        };
        use PostVerb as V;
        let _: fn(V) = |verb| match verb {
            V::Like | V::Unlike | V::Save | V::Unsave | V::Repost | V::UndoRepost => {}
        };
        object(&[
            (
                "action",
                tokens(&[
                    V::Like,
                    V::Unlike,
                    V::Save,
                    V::Unsave,
                    V::Repost,
                    V::UndoRepost,
                ]),
            ),
            ("post", object(&[("pk", string())])),
            (
                "outcome",
                tokens(&[
                    P::Liked,
                    P::Unliked,
                    P::Saved,
                    P::Unsaved,
                    P::Reposted,
                    P::Unreposted,
                    P::Unchanged,
                ]),
            ),
            ("changed", boolean()),
            ("liked", nullable(boolean())),
            ("saved", nullable(boolean())),
            ("reposted", nullable(boolean())),
            ("viewer", schema::viewer()),
        ])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StoryVerb {
    Like,
    Unlike,
}

impl StoryVerb {
    pub fn present(self) -> &'static str {
        match self {
            Self::Like => "like",
            Self::Unlike => "unlike",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StoryOutcome {
    Liked,
    Unliked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoryRef {
    pub pk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoryLiked {
    pub action: StoryVerb,
    pub story: StoryRef,
    pub outcome: StoryOutcome,
    pub liked: bool,
    pub viewer: ViewerRef,
}

impl Document for StoryLiked {
    const NAME: &'static str = "story_like";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for StoryLiked {
    fn schema() -> serde_json::Value {
        let _: fn(&StoryLiked) = |StoryLiked {
                                      action: _,
                                      story: StoryRef { pk: _ },
                                      outcome: _,
                                      liked: _,
                                      viewer: _,
                                  }| {};
        use StoryOutcome as O;
        let _: fn(O) = |outcome| match outcome {
            O::Liked | O::Unliked => {}
        };
        use StoryVerb as V;
        let _: fn(V) = |verb| match verb {
            V::Like | V::Unlike => {}
        };
        object(&[
            ("action", tokens(&[V::Like, V::Unlike])),
            ("story", object(&[("pk", string())])),
            ("outcome", tokens(&[O::Liked, O::Unliked])),
            ("liked", boolean()),
            ("viewer", schema::viewer()),
        ])
    }
}

impl Described for Followed {
    fn schema() -> serde_json::Value {
        let _: fn(&Followed) = |Followed {
                                    action: _,
                                    target:
                                        Target {
                                            pk: _,
                                            username: _,
                                            is_private: _,
                                        },
                                    outcome: _,
                                    changed: _,
                                    following: _,
                                    requested: _,
                                    viewer: _,
                                    would: _,
                                    as_stored: _,
                                    message: _,
                                }| {};
        use FollowOutcome as F;
        let _: fn(F) = |outcome| match outcome {
            F::AlreadyFollowing
            | F::AlreadyRequested
            | F::NotFollowing
            | F::Declined
            | F::Followed
            | F::Requested
            | F::Unfollowed
            | F::Unchanged => {}
        };
        let _: fn(FollowVerb) = |verb| match verb {
            FollowVerb::Follow | FollowVerb::Unfollow => {}
        };
        object_with(
            &[
                (
                    "action",
                    tokens(&[FollowVerb::Follow, FollowVerb::Unfollow]),
                ),
                (
                    "target",
                    object(&[
                        ("pk", integer()),
                        ("username", string()),
                        ("is_private", nullable(boolean())),
                    ]),
                ),
                (
                    "outcome",
                    tokens(&[
                        F::AlreadyFollowing,
                        F::AlreadyRequested,
                        F::NotFollowing,
                        F::Declined,
                        F::Followed,
                        F::Requested,
                        F::Unfollowed,
                        F::Unchanged,
                    ]),
                ),
                ("changed", boolean()),
                ("following", nullable(boolean())),
                ("requested", nullable(boolean())),
                ("viewer", schema::viewer()),
            ],
            &[
                ("would", tokens(&["nothing"])),
                ("as_stored", integer()),
                ("message", string()),
            ],
        )
    }
}

impl Described for Liked {
    fn schema() -> serde_json::Value {
        let _: fn(&Liked) = |Liked {
                                 action: _,
                                 reel: Reel { code: _, pk: _ },
                                 outcome: _,
                                 changed: _,
                                 liked: _,
                                 viewer: _,
                             }| {};
        use LikeOutcome as L;
        let _: fn(L) = |outcome| match outcome {
            L::AlreadyLiked | L::NotLiked | L::Declined | L::Liked | L::Unliked | L::Unchanged => {}
        };
        let _: fn(LikeVerb) = |verb| match verb {
            LikeVerb::Like | LikeVerb::Unlike => {}
        };
        object(&[
            ("action", tokens(&[LikeVerb::Like, LikeVerb::Unlike])),
            ("reel", object(&[("code", string()), ("pk", string())])),
            (
                "outcome",
                tokens(&[
                    L::AlreadyLiked,
                    L::NotLiked,
                    L::Declined,
                    L::Liked,
                    L::Unliked,
                    L::Unchanged,
                ]),
            ),
            ("changed", boolean()),
            ("liked", nullable(boolean())),
            ("viewer", schema::viewer()),
        ])
    }
}

#[cfg(any(test, feature = "samples"))]
fn viewer() -> ViewerRef {
    ViewerRef {
        pk: Pk::new(7),
        username: Some("someone".into()),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn ran() -> Followed {
    Followed {
        action: FollowVerb::Follow,
        target: Target {
            pk: Pk::new(9001),
            username: "stranger".into(),
            is_private: Some(true),
        },
        outcome: FollowOutcome::Requested,
        changed: true,
        following: Some(false),
        requested: Some(true),
        viewer: viewer(),
        would: None,
        as_stored: None,
        message: None,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn already() -> Followed {
    Followed {
        action: FollowVerb::Unfollow,
        target: Target {
            pk: Pk::new(9002),
            username: "nobody".into(),
            is_private: None,
        },
        outcome: FollowOutcome::NotFollowing,
        changed: false,
        following: Some(false),
        requested: Some(false),
        viewer: viewer(),
        would: None,
        as_stored: None,
        message: None,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn as_stored() -> Followed {
    Followed {
        action: FollowVerb::Follow,
        target: Target {
            pk: Pk::new(1000),
            username: "user0".into(),
            is_private: Some(false),
        },
        outcome: FollowOutcome::AlreadyFollowing,
        changed: false,
        following: Some(true),
        requested: None,
        viewer: viewer(),
        would: Some("nothing"),
        as_stored: Some(Epoch::new(1_773_583_200)),
        message: Some(
            "nothing was asked or sent: the following list read at 2026-03-15 14:00 \
             (as_stored) already has this account. If that has changed since, a walk of the \
             following list reads it again."
                .into(),
        ),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn liked() -> Liked {
    Liked {
        action: LikeVerb::Like,
        reel: Reel {
            code: "DAbCdEfGhIj".into(),
            pk: "3466375131966345763".into(),
        },
        outcome: LikeOutcome::Liked,
        changed: true,
        liked: Some(true),
        viewer: viewer(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn post_liked() -> PostWritten {
    PostWritten {
        action: PostVerb::Like,
        post: PostRef {
            pk: "3466375131966345764".into(),
        },
        outcome: PostOutcome::Liked,
        changed: true,
        liked: Some(true),
        saved: None,
        reposted: None,
        viewer: viewer(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn story_liked() -> StoryLiked {
    StoryLiked {
        action: StoryVerb::Like,
        story: StoryRef {
            pk: "3200000000000000001".into(),
        },
        outcome: StoryOutcome::Liked,
        liked: true,
        viewer: viewer(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Followed::NAME, json(&ran())),
        ("follow_already", json(&already())),
        ("follow_as_stored", json(&as_stored())),
        (Liked::NAME, json(&liked())),
        (PostWritten::NAME, json(&post_liked())),
        (StoryLiked::NAME, json(&story_liked())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_follow_serializes_to_the_contract_shape() {
        for (name, followed) in [
            ("follow_ran", ran()),
            ("follow_already", already()),
            ("follow_as_stored", as_stored()),
        ] {
            insta::assert_snapshot!(
                name,
                serde_json::to_string_pretty(&followed.to_json()).unwrap()
            );
        }
    }

    #[test]
    fn their_schemas_take_every_sample() {
        for (name, sample) in samples() {
            let schema = if name == Liked::NAME {
                Liked::schema()
            } else if name == PostWritten::NAME {
                PostWritten::schema()
            } else if name == StoryLiked::NAME {
                StoryLiked::schema()
            } else {
                Followed::schema()
            };
            assert_eq!(
                schema::accepts(&schema, &sample),
                Ok(()),
                "{name}: {sample}"
            );
        }
    }

    #[test]
    fn a_like_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(serde_json::to_string_pretty(&liked().to_json()).unwrap());
    }

    #[test]
    fn a_posts_write_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "post_write",
            serde_json::to_string_pretty(&post_liked().to_json()).unwrap()
        );
        use PostOutcome as P;
        for outcome in [P::Liked, P::Unliked, P::Saved, P::Unsaved, P::Unchanged] {
            assert_eq!(json(&outcome), serde_json::json!(outcome.token()));
            assert_eq!(outcome.changed(), outcome != P::Unchanged);
        }
        use PostVerb as V;
        for verb in [V::Like, V::Unlike, V::Save, V::Unsave] {
            assert_eq!(json(&verb), serde_json::json!(verb.present()));
        }
    }

    #[test]
    fn a_storys_like_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "story_like",
            serde_json::to_string_pretty(&story_liked().to_json()).unwrap()
        );
    }

    #[test]
    fn only_an_answer_from_the_stored_list_says_so() {
        let sent = ran().to_json();
        for key in ["would", "as_stored", "message"] {
            assert!(sent.get(key).is_none(), "{key}");
            assert!(as_stored().to_json().get(key).is_some(), "{key}");
        }
        let declined = Followed {
            outcome: FollowOutcome::Declined,
            changed: false,
            ..already()
        };
        assert_eq!(declined.outcome(), Outcome::Interrupted);
        assert_eq!(ran().outcome(), Outcome::Ok);
        let declined = Liked {
            outcome: LikeOutcome::Declined,
            ..liked()
        };
        assert_eq!(declined.outcome(), Outcome::Interrupted);
    }

    #[test]
    fn every_outcome_is_written_as_its_token() {
        use FollowOutcome as F;
        for outcome in [
            F::AlreadyFollowing,
            F::AlreadyRequested,
            F::NotFollowing,
            F::Declined,
            F::Followed,
            F::Requested,
            F::Unfollowed,
            F::Unchanged,
        ] {
            assert_eq!(json(&outcome), serde_json::json!(outcome.token()));
        }
        use LikeOutcome as L;
        for outcome in [
            L::AlreadyLiked,
            L::NotLiked,
            L::Declined,
            L::Liked,
            L::Unliked,
            L::Unchanged,
        ] {
            assert_eq!(json(&outcome), serde_json::json!(outcome.token()));
        }
        for verb in [FollowVerb::Follow, FollowVerb::Unfollow] {
            assert_eq!(json(&verb), serde_json::json!(verb.present()));
        }
        for verb in [LikeVerb::Like, LikeVerb::Unlike] {
            assert_eq!(json(&verb), serde_json::json!(verb.present()));
        }
    }
}
