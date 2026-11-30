//! The card a yes is asked with: what is stored here about what a write, a
//! sign-out or a purge would act on, for a front that draws the question
//! rather than says it. **Of stored facts alone, read before the yes**:
//! nothing sent to build it, no address and no path in it. A picture rides
//! beside the document as its bytes, never in its JSON.

use serde::Serialize;

use super::{Document, ViewerRef, json};
use crate::{Epoch, Pk};

/// What a yes would let happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CardAction {
    Follow,
    Unfollow,
    Like,
    Unlike,
    Logout,
    Purge,
}

/// The card: the account or the reel it is about, as stored here, what a yes
/// does in snob's words, and how many writes agents have left today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfirmCard {
    pub action: CardAction,
    /// The account followed or unfollowed, or the one signed out or purged;
    /// `null` for a like and for a purge of everything.
    pub account: Option<CardAccount>,
    /// The reel of a like; `null` otherwise.
    pub reel: Option<CardReel>,
    /// What a yes does, in snob's words.
    pub effect: String,
    /// The writes agents may still make on this account today, this one
    /// included; `null` for a person's call and for what is not a write.
    pub writes_left: Option<u32>,
    /// The day's cap those are counted against; `null` with `writes_left`.
    pub writes_a_day: Option<u32>,
    /// The picture stored here of the account or the reel; `null` when none
    /// is, or one is over the size a small picture may have.
    pub picture: Option<CardPicture>,
    /// The account the call acts as.
    pub viewer: ViewerRef,
}

/// An account as stored here. **`name` is another person's words.**
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardAccount {
    /// `null` when nothing stored here names the account yet.
    pub pk: Option<Pk>,
    pub username: String,
    pub name: Option<String>,
    pub is_verified: Option<bool>,
    pub is_private: Option<bool>,
    /// Whether the viewer follows it, as stored; `null` when nothing says.
    pub you_follow: Option<Stored>,
    /// Whether it follows the viewer, as stored; `null` when nothing says.
    pub follows_you: Option<Stored>,
}

/// A fact as stored, with when what stored it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Stored {
    pub holds: bool,
    pub as_of: Epoch,
}

/// A reel, by its code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardReel {
    pub code: String,
}

/// What the picture is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureOf {
    Account,
    Reel,
}

/// A picture stored here: its kind and size in the JSON, its bytes beside it.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct CardPicture {
    pub of: PictureOf,
    pub mime: &'static str,
    pub bytes: usize,
    /// The picture itself, for a front to draw: never in the JSON.
    #[serde(skip)]
    pub data: Vec<u8>,
}

/// Its size rather than its contents: a derived one would spell out half a
/// megabyte of pixels into whatever printed it.
impl std::fmt::Debug for CardPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardPicture")
            .field("of", &self.of)
            .field("mime", &self.mime)
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl Document for ConfirmCard {
    const NAME: &'static str = "confirm_card";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// A follow's card, every field filled.
#[cfg(any(test, feature = "samples"))]
pub fn follow() -> ConfirmCard {
    ConfirmCard {
        action: CardAction::Follow,
        account: Some(CardAccount {
            pk: Some(Pk::new(7)),
            username: "someone".into(),
            name: Some("Some One".into()),
            is_verified: Some(true),
            is_private: Some(false),
            you_follow: Some(Stored {
                holds: false,
                as_of: Epoch::new(1_800_000_000),
            }),
            follows_you: Some(Stored {
                holds: true,
                as_of: Epoch::new(1_799_990_000),
            }),
        }),
        reel: None,
        effect: "They will be notified.".into(),
        writes_left: Some(7),
        writes_a_day: Some(10),
        picture: Some(CardPicture {
            of: PictureOf::Account,
            mime: "image/jpeg",
            bytes: 3,
            data: vec![0xff, 0xd8, 0xff],
        }),
        viewer: ViewerRef {
            pk: Pk::new(42),
            username: Some("me".into()),
        },
    }
}

/// A like's card, with nothing stored of the reel.
#[cfg(any(test, feature = "samples"))]
pub fn like() -> ConfirmCard {
    ConfirmCard {
        action: CardAction::Like,
        account: None,
        reel: Some(CardReel {
            code: "DAbCdEfGhIj".into(),
        }),
        effect: "Its author will be notified.".into(),
        writes_left: None,
        writes_a_day: None,
        picture: None,
        viewer: ViewerRef {
            pk: Pk::new(42),
            username: Some("me".into()),
        },
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (ConfirmCard::NAME, json(&follow())),
        ("confirm_card_like", json(&like())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_confirm_card_serializes_to_the_contract_shape() {
        for (name, card) in [("confirm_card", follow()), ("confirm_card_like", like())] {
            insta::assert_snapshot!(name, serde_json::to_string_pretty(&card.to_json()).unwrap());
        }
    }

    /// The picture's bytes never reach the JSON: a front hands them on as a
    /// picture, or not at all.
    #[test]
    fn a_cards_picture_is_told_by_its_size_never_its_bytes() {
        let told = follow().to_json();
        assert_eq!(told["picture"]["bytes"], 3);
        assert!(told["picture"].get("data").is_none(), "{told}");
        assert!(!format!("{:?}", follow()).contains("255"));
    }
}
