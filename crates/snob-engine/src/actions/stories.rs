//! What an account has up right now (`snob stories`, the stories of a
//! profile's page): one read for every front. What a story is, and how one
//! is kept, is `media`.
//!
//! **Reading a story does not mark it as seen**
//! (`crates/snob-core/tests/no_seen.rs`). **It asks no consent** (docs/instagram.md,
//! "Consent"): a story is what its account shows whoever opens the profile.

use anyhow::Result;
use snob_core::Pk;
use snob_core::doc::Document;
use snob_core::doc::media as doc;

use crate::actions::lists::target;
use crate::actions::media::{Holder, Stories, Story, story_from};
use crate::session::app::Acting;

/// The stories of the account `typed` names: its profile, then its reel.
pub async fn named(app: &Acting, typed: &str, known: Option<Pk>) -> Result<Stories> {
    let profile = app
        .client()
        .profile_named(target::clean(typed), known)
        .await?;
    Ok(Stories {
        items: of(app, profile.id, &profile.username).await?,
        username: profile.username,
    })
}

/// The stories `pk` has up, an account already resolved; none when its reel
/// answers nothing.
pub(crate) async fn of(app: &Acting, pk: Pk, username: &str) -> Result<Vec<Story>> {
    let reel = app.client().stories(pk, username).await?;
    Ok(reel
        .map(|reel| reel.items.iter().map(story_from).collect())
        .unwrap_or_default())
}

/// What a read of an account's stories answers: the stories, for a front
/// that draws them, and the small pictures read beside them when asked
/// for, which are no part of the document.
#[derive(Debug, Clone)]
pub struct Listed {
    pub stories: Stories,
    /// As `media::small_pictures` hands them out.
    pub pictures: Vec<serde_json::Value>,
}

impl Document for Listed {
    const NAME: &'static str = "stories";
    fn to_json(&self) -> serde_json::Value {
        self.stories.document().to_json()
    }
}

impl Stories {
    /// The listing as its document: each story by its number, from 1.
    pub fn document(&self) -> doc::Stories {
        doc::Stories {
            username: self.username.clone(),
            stories: self
                .items
                .iter()
                .enumerate()
                .map(|(index, story)| doc::StoryRow {
                    number: index + 1,
                    pk: story.pk.clone(),
                    kind: story.kind.label().to_string(),
                    taken_at: story.taken_at,
                    expiring_at: story.expiring_at,
                    mentions: story.mentions.clone(),
                    url: story.url.clone(),
                })
                .collect(),
        }
    }

    /// What a selection of these stories numbers, and the sentence for one
    /// that is not up.
    pub fn holder(&self) -> Holder<'_> {
        Holder::Stories {
            username: &self.username,
            stories: self.items.len(),
        }
    }
}

/// A photo tagging two accounts and a video tagging nobody, both expiring,
/// each with its thumbnail: snob-core's sample as the engine holds it.
#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Listed {
    use crate::actions::media::Kind;
    let story = |kind, mentions: &[&str]| Story {
        pk: format!("30{}", mentions.len()),
        kind,
        taken_at: snob_core::Epoch::new(1_773_576_000),
        expiring_at: Some(snob_core::Epoch::new(1_773_662_400)),
        url: Some(format!("https://cdn.example/{}", mentions.len())),
        mentions: mentions.iter().map(ToString::to_string).collect(),
        thumb: Some("https://cdn.example/thumb.jpg".into()),
        best: None,
        viewed: Default::default(),
    };
    Listed {
        stories: Stories {
            username: "someone".into(),
            items: vec![story(Kind::Photo, &["a", "b"]), story(Kind::Video, &[])],
        },
        pictures: Vec::new(),
    }
}

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`,
/// this engine value's included.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    let listed: Listed = populated();
    vec![("stories", listed.to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The listing a front is handed prints the stories' document, the one
    /// the command line's snapshot pinned before the listing was the
    /// engine's: a story's thumbnail and the pictures read beside it are no
    /// part of it.
    #[test]
    fn a_populated_story_listing_serializes_to_the_contract_shape() {
        let listed = Listed {
            pictures: vec![serde_json::json!({"of": 1, "missing": "none is offered"})],
            ..populated()
        };
        assert_eq!(samples().len(), 1);
        insta::assert_snapshot!(serde_json::to_string_pretty(&listed.to_json()).unwrap());
    }

    /// The listing the command line pins, built by the engine: snob-core's
    /// sample, a story's thumbnail left out of it.
    #[test]
    fn the_stories_document_is_the_contracts() {
        let stories = populated().stories;
        assert_eq!(stories.document(), doc::stories());
        assert_eq!(stories.document().to_json(), doc::stories().to_json());
        assert_eq!(
            stories.holder().no_such(3).to_string(),
            "there is no story 3: @someone has 2 stories"
        );
    }
}
