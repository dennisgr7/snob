//! What an account has up right now (`snob stories`, the stories of a
//! profile's page): one read for every front. What a story is, and how one
//! is kept, is `media`.
//!
//! **Reading a story does not mark it as seen**
//! (`crates/snob-core/tests/no_seen.rs`). **It asks no consent** (AGENTS.md,
//! "Consent"): a story is what its account shows whoever opens the profile.

use anyhow::Result;
use snob_core::Pk;
use snob_core::doc::media as doc;
use snob_ig::client::IgClient;

use crate::actions::lists::target;
use crate::actions::media::{Holder, Stories, Story, story_from};

/// The stories of the account `typed` names: its profile, then its reel.
pub async fn named(client: &IgClient, typed: &str, known: Option<Pk>) -> Result<Stories> {
    let profile = client.profile_named(target::clean(typed), known).await?;
    Ok(Stories {
        items: of(client, profile.id, &profile.username).await?,
        username: profile.username,
    })
}

/// The stories `pk` has up, an account already resolved; none when its reel
/// answers nothing.
pub(crate) async fn of(client: &IgClient, pk: Pk, username: &str) -> Result<Vec<Story>> {
    let reel = client.stories(pk, username).await?;
    Ok(reel
        .map(|reel| reel.items.iter().map(story_from).collect())
        .unwrap_or_default())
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

#[cfg(test)]
mod tests {
    use snob_core::Epoch;
    use snob_core::doc::Document as _;

    use super::*;
    use crate::actions::media::Kind;

    /// The listing the command line pins, built by the engine: snob-core's
    /// sample, a story's thumbnail left out of it.
    #[test]
    fn the_stories_document_is_the_contracts() {
        let story = |kind, mentions: &[&str]| Story {
            pk: format!("30{}", mentions.len()),
            kind,
            taken_at: Epoch::new(1_773_576_000),
            expiring_at: Some(Epoch::new(1_773_662_400)),
            url: Some(format!("https://cdn.example/{}", mentions.len())),
            mentions: mentions.iter().map(ToString::to_string).collect(),
            thumb: Some("https://cdn.example/thumb.jpg".into()),
            best: None,
        };
        let stories = Stories {
            username: "someone".into(),
            items: vec![story(Kind::Photo, &["a", "b"]), story(Kind::Video, &[])],
        };
        assert_eq!(stories.document(), doc::stories());
        assert_eq!(stories.document().to_json(), doc::stories().to_json());
        assert_eq!(
            stories.holder().no_such(3).to_string(),
            "there is no story 3: @someone has 2 stories"
        );
    }
}
