//! A story's like and its undo, pressed in the story viewer the home tray
//! opens. The request is sent by `snob_ig`'s client from the home tab; this
//! module decides whether to send it.
//!
//! **A story the home tray's gallery served**: the press names its pk and
//! its owner's name, and the home tab refuses a story it did not serve, or
//! one named with another owner, with nothing sent. **The person's pace and
//! no write bucket**, as a post's heart: one press, one request, refused in
//! a cooldown. **Sent once, under its recorded number**. Named by no other
//! part of the engine (`crates/snob-core/tests/layers.rs`): the monitor, the
//! automations, a webhook and a schedule never like a story.

use anyhow::Result;
use snob_ig::graphql::Mutation;
use snob_ig::shortcode::MediaPk;

use snob_core::doc::writes::{StoryLiked, StoryRef};

use crate::actions::writes::follow::{Cleared, Gate, viewer_ref, write_gate};
use crate::agents::mcp_acts::WaitKind;
use crate::foundations::exit::ExitError;
use crate::session::app::{Acting, Viewer};

/// A story's like or its undo, and how one ended: the document's own words
/// (`snob_core::doc::writes`).
pub use snob_core::doc::writes::{StoryOutcome as Outcome, StoryVerb as Verb};

/// The mutation a story's `verb` goes out as.
fn mutation_of(verb: Verb) -> Mutation {
    match verb {
        Verb::Like => Mutation::LikeStory,
        Verb::Unlike => Mutation::UnlikeStory,
    }
}

/// `verb` made to `story` of `owner`, a story the home tray's gallery
/// served, from the home tab. **Refused in a cooldown, and without snob's
/// browser**, with nothing sent. Whether the story is liked now.
pub async fn write(app: &Acting, verb: Verb, owner: &str, story: MediaPk) -> Result<bool> {
    write_gate(app, verb.present(), Some(&|| no_browser(verb)))?;
    Ok(app
        .client()
        .story_from_the_page(mutation_of(verb), owner, story)
        .await?)
}

/// The document of a story's like that ran, as the account `viewer` made
/// it, Instagram saying the story is liked `now`.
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

/// The check a story's like makes before anything is read, from files
/// alone (`follow::Gate::clear`): **it has no path without snob's
/// browser**, and waits for no write bucket.
pub(crate) fn clear_ahead(gate: &Gate<'_>, verb: Verb) -> Result<Cleared> {
    gate.clear(
        verb.present(),
        Some(&|| no_browser(verb)),
        WaitKind::Request,
    )
}

/// The refusal of a story's like without a browser: it goes from the home
/// tab alone.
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

    /// A story of the home tray, opened in its gallery, is liked and the
    /// like taken back: each one request in the web's form from the
    /// story's own address, under the story viewer's route, counted on its
    /// document from 1, **and nothing else is written**: no seen, no
    /// other like.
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
