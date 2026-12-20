use anyhow::Result;
use snob_core::Pk;
use snob_core::doc::Document;
use snob_core::doc::media as doc;

use crate::actions::lists::target;
use crate::actions::media::{Holder, Stories, Story, story_from};
use crate::session::app::Acting;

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

pub(crate) async fn of(app: &Acting, pk: Pk, username: &str) -> Result<Vec<Story>> {
    let reel = app.client().stories(pk, username).await?;
    Ok(reel
        .map(|reel| reel.items.iter().map(story_from).collect())
        .unwrap_or_default())
}

#[derive(Debug, Clone)]
pub struct Listed {
    pub stories: Stories,
    pub pictures: Vec<serde_json::Value>,
}

impl Document for Listed {
    const NAME: &'static str = "stories";
    fn to_json(&self) -> serde_json::Value {
        self.stories.document().to_json()
    }
}

impl Stories {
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

    pub fn holder(&self) -> Holder<'_> {
        Holder::Stories {
            username: &self.username,
            stories: self.items.len(),
        }
    }
}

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

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    let listed: Listed = populated();
    vec![("stories", listed.to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_populated_story_listing_serializes_to_the_contract_shape() {
        let listed = Listed {
            pictures: vec![serde_json::json!({"of": 1, "missing": "none is offered"})],
            ..populated()
        };
        assert_eq!(samples().len(), 1);
        insta::assert_snapshot!(serde_json::to_string_pretty(&listed.to_json()).unwrap());
    }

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
