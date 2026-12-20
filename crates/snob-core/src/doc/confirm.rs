use serde::Serialize;

use super::{Document, ViewerRef, json};
use crate::{Epoch, Pk};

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfirmCard {
    pub action: CardAction,
    pub account: Option<CardAccount>,
    pub reel: Option<CardReel>,
    pub effect: String,
    pub writes_left: Option<u32>,
    pub writes_a_day: Option<u32>,
    pub picture: Option<CardPicture>,
    pub viewer: ViewerRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardAccount {
    pub pk: Option<Pk>,
    pub username: String,
    pub name: Option<String>,
    pub is_verified: Option<bool>,
    pub is_private: Option<bool>,
    pub you_follow: Option<Stored>,
    pub follows_you: Option<Stored>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Stored {
    pub holds: bool,
    pub as_of: Epoch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardReel {
    pub code: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureOf {
    Account,
    Reel,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct CardPicture {
    pub of: PictureOf,
    pub mime: &'static str,
    pub bytes: usize,
    #[serde(skip)]
    pub data: Vec<u8>,
}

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

    #[test]
    fn a_cards_picture_is_told_by_its_size_never_its_bytes() {
        let told = follow().to_json();
        assert_eq!(told["picture"]["bytes"], 3);
        assert!(told["picture"].get("data").is_none(), "{told}");
        assert!(!format!("{:?}", follow()).contains("255"));
    }
}
