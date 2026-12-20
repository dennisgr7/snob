use snob_core::EpochMs;
use snob_ig::model::clips::{ClipsItem, ServedReel};
use snob_ig::model::post::Media;
use snob_ig::shortcode::{self, MediaPk};

use crate::actions::posts::Post;

#[derive(Debug, Clone)]
pub struct Reel {
    item: ClipsItem,
    served_at: EpochMs,
    pub(super) visit: u32,
}

impl Reel {
    pub(super) fn new(item: ClipsItem, visit: u32) -> Self {
        Self {
            item,
            served_at: snob_core::clock::now_ms(),
            visit,
        }
    }

    pub fn pk(&self) -> MediaPk {
        self.item.media.pk
    }

    pub fn code(&self) -> String {
        self.item
            .media
            .code
            .clone()
            .filter(|code| {
                shortcode::pk_of(code) == Some(self.pk())
                    && shortcode::Shortcode::parse(code).is_ok_and(|parsed| parsed.code() == code)
            })
            .unwrap_or_else(|| shortcode::code_of(self.pk()))
    }

    pub fn address(&self) -> String {
        format!("{}{}/", snob_ig::allowlist::REELS, self.code())
    }

    pub fn media(&self) -> &Media {
        &self.item.media
    }

    pub fn has_liked(&self) -> Option<bool> {
        self.item.has_liked
    }

    pub fn liked(&self) -> Option<snob_ig::model::clips::LikedReel> {
        self.item.liked()
    }

    pub fn post(&self) -> Post {
        let owner = self
            .item
            .media
            .user
            .as_ref()
            .and_then(|user| user.username.as_deref())
            .unwrap_or_default();
        Post::from_media(&self.item.media, owner)
    }

    pub fn served_at(&self) -> EpochMs {
        self.served_at
    }

    pub(super) fn with_media(&self, media: Media) -> Self {
        let mut item = self.item.clone();
        item.media = media;
        Self {
            item,
            served_at: snob_core::clock::now_ms(),
            visit: self.visit,
        }
    }

    #[cfg(test)]
    pub(super) fn handed_out_at(mut self, at: EpochMs) -> Self {
        self.served_at = at;
        self
    }

    pub(super) fn served(&self) -> &ServedReel {
        self.item.served()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use snob_ig::allowlist::Operation;
    use snob_ig::model::clips::Connection;

    use super::*;

    fn coded(pk: u64, code: &str) -> Reel {
        let answer = json!({ "data": { Operation::ClipsHome.root_field(): {
            "edges": [{ "node": { "media": {
                "pk": pk.to_string(), "code": code, "product_type": "clips",
            }}}],
        }}});
        let page = Connection::of(&answer).expect("a page");
        Reel::new(page.items.into_iter().next().expect("a reel"), 1)
    }

    #[test]
    fn a_reels_address_never_names_another_reel() {
        let pk = 3_100_000_000_000_000_001;
        let own = shortcode::code_of(MediaPk::new(pk));
        let longer = format!("{own}xYz_-");
        assert_eq!(coded(pk, &longer).address(), format!("/reels/{longer}/"));
        let another = shortcode::code_of(MediaPk::new(pk + 1));
        for not_its_own in [
            another,
            format!("{own}/x"),
            format!("{own}.x"),
            format!("{own}!"),
        ] {
            assert_eq!(
                coded(pk, &not_its_own).address(),
                format!("/reels/{own}/"),
                "{not_its_own}"
            );
        }
    }
}
