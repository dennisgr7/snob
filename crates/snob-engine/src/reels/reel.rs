//! One reel of the feed, as a page served it: the post it is
//! ([`Reel::post`], a `posts::Post` of kind reel, so the save path takes it),
//! its address in the feed, and its token of having been served, kept
//! private ([`ShownReel`](super::ShownReel) is made from it alone).

use snob_core::EpochMs;
use snob_ig::model::clips::{ClipsItem, ServedReel};
use snob_ig::model::post::Media;
use snob_ig::shortcode::{self, MediaPk};

use crate::actions::posts::Post;

/// A reel the feed was served.
#[derive(Debug, Clone)]
pub struct Reel {
    item: ClipsItem,
    /// When its addresses were handed out, by the wall clock, which counts
    /// a machine's sleep where a process's own clock may not: they are read
    /// again once `fetch::REFRESH_AFTER` old.
    served_at: EpochMs,
    /// The last visit that served it (`Feed`): only a visit's own reels
    /// are named by its pages.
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

    /// Its code, as its address spells it: the answer's when that is a code
    /// spelling this reel's own pk, else the one its pk spells, so a page is
    /// never asked from another reel's address.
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

    /// Its address in the feed, `/reels/<code>/`: where the reels tab is
    /// moved as it is made current, and what a page asked then comes from.
    pub fn address(&self) -> String {
        format!("{}{}/", snob_ig::allowlist::REELS, self.code())
    }

    /// Everything its page said of it: its manifest, its pictures, its
    /// counts, its author.
    pub fn media(&self) -> &Media {
        &self.item.media
    }

    /// Whether the viewer had liked it, as the page said.
    pub fn has_liked(&self) -> Option<bool> {
        self.item.has_liked
    }

    /// What a like of it is made to, which the app hands to
    /// `crate::actions::writes::like::Heart`; `None` when its page served no tracking token.
    pub fn liked(&self) -> Option<snob_ig::model::clips::LikedReel> {
        self.item.liked()
    }

    /// The post it is, as every front's post is.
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

    /// When its addresses were handed out.
    pub fn served_at(&self) -> EpochMs {
        self.served_at
    }

    /// The same reel with its addresses read again (`fetch::refreshed`): the
    /// item that read them, its token kept.
    pub(super) fn with_media(&self, media: Media) -> Self {
        let mut item = self.item.clone();
        item.media = media;
        Self {
            item,
            served_at: snob_core::clock::now_ms(),
            visit: self.visit,
        }
    }

    /// The same reel, its addresses handed out at `at`.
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

    /// The reel `pk` as a page served it, under `code`.
    fn coded(pk: u64, code: &str) -> Reel {
        let answer = json!({ "data": { Operation::ClipsHome.root_field(): {
            "edges": [{ "node": { "media": {
                "pk": pk.to_string(), "code": code, "product_type": "clips",
            }}}],
        }}});
        let page = Connection::of(&answer).expect("a page");
        Reel::new(page.items.into_iter().next().expect("a reel"), 1)
    }

    /// A reel's address is its own code: the answer's when it spells the
    /// reel's pk, a private account's longer one included, and the one the
    /// pk spells when the answer's spells another reel's or is no code.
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
