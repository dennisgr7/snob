use anyhow::Result;
use snob_ig::graphql::Mutation;
use snob_ig::shortcode::MediaPk;

use snob_core::doc::writes::{StoryLiked, StoryRef};

use crate::actions::writes::follow::{Cleared, Gate, viewer_ref, write_gate};
use crate::agents::mcp_acts::WaitKind;
use crate::foundations::exit::ExitError;
use crate::session::app::{Acting, Viewer};

pub use snob_core::doc::writes::{StoryOutcome as Outcome, StoryVerb as Verb};

fn mutation_of(verb: Verb) -> Mutation {
    match verb {
        Verb::Like => Mutation::LikeStory,
        Verb::Unlike => Mutation::UnlikeStory,
    }
}

pub async fn write(app: &Acting, verb: Verb, owner: &str, story: MediaPk) -> Result<bool> {
    write_gate(app, verb.present(), Some(&|| no_browser(verb)))?;
    Ok(app
        .client()
        .story_from_the_page(mutation_of(verb), owner, story)
        .await?)
}

pub fn written(verb: Verb, story: MediaPk, now: bool, viewer: &Viewer) -> StoryLiked {
    StoryLiked {
        action: verb,
        story: StoryRef {
            pk: story.get().to_string(),
        },
        outcome: if now {
            Outcome::Liked
        } else {
            Outcome::Unliked
        },
        liked: now,
        viewer: viewer_ref(viewer),
    }
}

pub(crate) fn clear_ahead(gate: &Gate<'_>, verb: Verb) -> Result<Cleared> {
    gate.clear(
        verb.present(),
        Some(&|| no_browser(verb)),
        WaitKind::Request,
    )
}

pub fn no_browser(verb: Verb) -> anyhow::Error {
    ExitError::new(
        snob_core::outcome::Outcome::Error,
        format!(
            "a story's {} goes from snob's browser alone, which this run does not use, so nothing was sent",
            verb.present()
        ),
    )
    .with_hint("unset SNOB_NO_BROWSER")
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn a_storys_like_sends_the_like_and_nothing_else() {
        use snob_fake_ig::world::{ME, SOMEONE, Story, World};

        let world = World::new();
        let story = "3200000000000000001";
        world.person(SOMEONE, |someone| {
            someone.username = "someone".into();
            someone.stories = vec![Story {
                pk: story.into(),
                taken_at: snob_core::clock::now_ms().get() / 1_000 - 3_600,
                video: false,
            }];
        });
        world.person(ME, |me| me.following.push(SOMEONE));
        let (app, _tab, server) = crate::actions::home::tests::on_the_fake(&world).await;
        let opened = app
            .client()
            .stories(snob_core::Pk::new(SOMEONE), "someone")
            .await
            .unwrap()
            .expect("the gallery serves the reel");
        assert_eq!(opened.items[0].has_liked, Some(false));
        let pk = MediaPk::new(story.parse().unwrap());

        assert!(write(&app, Verb::Like, "someone", pk).await.unwrap());
        assert!(world.story_is_liked(story));
        assert!(!write(&app, Verb::Unlike, "someone", pk).await.unwrap());
        assert!(!world.story_is_liked(story));

        let writes = world.story_writes();
        let sent: Vec<_> = writes
            .iter()
            .map(|write| (write.operation, write.client_mutation_id.as_str()))
            .collect();
        use snob_ig::allowlist::Operation;
        assert_eq!(
            sent,
            [(Operation::LikeStory, "1"), (Operation::UnlikeStory, "2")]
        );
        let address = format!("{}/stories/someone/{story}/", server.uri());
        assert!(writes.iter().all(|write| write.referrer == address
            && write.route.as_deref() == Some(snob_ig::web::STORIES_ROUTE)));
        assert!(world.post_writes().is_empty() && world.likes().is_empty());
        let audit = world.audit(&server, &[]).await;
        assert!(audit.is_empty(), "{audit:?}");
    }

    #[test]
    fn each_verb_goes_out_as_a_storys_own_mutation() {
        assert_eq!(mutation_of(Verb::Like), Mutation::LikeStory);
        assert_eq!(mutation_of(Verb::Unlike), Mutation::UnlikeStory);
        assert!(mutation_of(Verb::Like).of_a_story() && mutation_of(Verb::Unlike).of_a_story());
    }
}
