//! A post of the home feed's like, its save and their undoing. The request
//! is sent by `snob_ig`'s client from the home tab; this module decides
//! whether to send it.
//!
//! **A post the home feed served**: the press names its pk alone, and the
//! home tab refuses a post it did not serve, with nothing sent, adding the
//! tracking token it served with it. **The person's pace and no write
//! bucket**, as a reel's heart: one press, one request, refused in a
//! cooldown. **Sent once, under its recorded number**: no number is looked
//! for again. Named by no other part of the engine
//! (`crates/snob-core/tests/layers.rs`): the monitor, the automations, a
//! webhook and a schedule never like or save.

use anyhow::Result;
use snob_ig::error::IgError;
use snob_ig::graphql::Mutation;
use snob_ig::shortcode::MediaPk;

use snob_core::doc::writes::{PostRef, PostWritten};

use crate::actions::writes::follow::{Cleared, Gate, viewer_ref, write_gate};
use crate::agents::mcp_acts::WaitKind;
use crate::foundations::exit::ExitError;
use crate::session::app::{Acting, Viewer};

/// A post's write, and how one ended: the document's own words
/// (`snob_core::doc::writes`).
pub use snob_core::doc::writes::{PostOutcome as Outcome, PostVerb as Verb};

/// The mutation a post's `verb` goes out as.
fn mutation_of(verb: Verb) -> Mutation {
    match verb {
        Verb::Like => Mutation::LikePost,
        Verb::Unlike => Mutation::UnlikePost,
        Verb::Save => Mutation::SavePost,
        Verb::Unsave => Mutation::UnsavePost,
    }
}

/// The post a write was made to, what became of it, and whether it is
/// liked or saved now, as Instagram's answer said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    pub pk: MediaPk,
    pub outcome: Outcome,
    pub liked: Option<bool>,
    pub saved: Option<bool>,
}

/// `verb` made to `post`, a post the home feed served, from the home tab.
/// **Refused in a cooldown, and without snob's browser**, with nothing sent.
pub async fn write(app: &Acting, verb: Verb, post: MediaPk) -> Result<Done> {
    write_gate(app, verb.present(), Some(&|| no_browser(verb)))?;
    let now = app
        .client()
        .post_from_the_page(mutation_of(verb), post)
        .await?;
    Ok(done(verb, post, now))
}

/// Sends `verb` made to `post` from the home tab **on a task of its own**,
/// so leaving the screen does not abandon it; whether the post is liked or
/// saved now, as Instagram said, comes on the receiver, if anything still
/// holds it. **Refused in a cooldown**, with nothing sent.
pub fn send(
    app: &Acting,
    verb: Verb,
    post: MediaPk,
) -> Result<tokio::sync::oneshot::Receiver<Result<bool, IgError>>> {
    write_gate(app, verb.present(), Some(&|| no_browser(verb)))?;
    let client = app.client_shared();
    let (said, hears) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let now = client.post_from_the_page(mutation_of(verb), post).await;
        // Nobody may hold the receiver any more: the write went all the same.
        let _ = said.send(now);
    });
    Ok(hears)
}

/// What `verb` made of `post`, Instagram saying the post is liked (a like
/// and its undo) or saved (a save and its undo) `now`.
pub fn done(verb: Verb, post: MediaPk, now: bool) -> Done {
    let outcome = match (verb, now) {
        (Verb::Like, true) => Outcome::Liked,
        (Verb::Unlike, false) => Outcome::Unliked,
        (Verb::Save, true) => Outcome::Saved,
        (Verb::Unsave, false) => Outcome::Unsaved,
        _ => Outcome::Unchanged,
    };
    let liked = matches!(verb, Verb::Like | Verb::Unlike).then_some(now);
    let saved = matches!(verb, Verb::Save | Verb::Unsave).then_some(now);
    Done {
        pk: post,
        outcome,
        liked,
        saved,
    }
}

/// The document of a post's write that ran, as the account `viewer` made
/// it.
pub fn written(verb: Verb, done: &Done, viewer: &Viewer) -> PostWritten {
    PostWritten {
        action: verb,
        post: PostRef {
            pk: done.pk.get().to_string(),
        },
        outcome: done.outcome,
        changed: done.outcome.changed(),
        liked: done.liked,
        saved: done.saved,
        viewer: viewer_ref(viewer),
    }
}

/// The check a post's write makes before anything is read, from files
/// alone (`follow::Gate::clear`): **it has no path without snob's
/// browser**, and waits for no write bucket.
pub(crate) fn clear_ahead(gate: &Gate<'_>, verb: Verb) -> Result<Cleared> {
    gate.clear(
        verb.present(),
        Some(&|| no_browser(verb)),
        WaitKind::Request,
    )
}

/// The refusal of a post's write without a browser: it goes from the home
/// tab alone.
pub fn no_browser(verb: Verb) -> anyhow::Error {
    ExitError::new(
        snob_core::outcome::Outcome::Error,
        format!(
            "a post's {} goes from snob's browser alone, which this run does not use, so nothing was sent",
            verb.present()
        ),
    )
    .with_hint("unset SNOB_NO_BROWSER")
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Instagram said is believed over what was pressed: a like it
    /// answered as not liked changed nothing, and each verb says only its
    /// own state.
    #[test]
    fn the_answer_is_believed_over_the_press() {
        let post = MediaPk::new(7);
        let liked = done(Verb::Like, post, true);
        assert_eq!(liked.outcome, Outcome::Liked);
        assert_eq!((liked.liked, liked.saved), (Some(true), None));
        let refused = done(Verb::Like, post, false);
        assert_eq!(refused.outcome, Outcome::Unchanged);
        assert!(!refused.outcome.changed());
        assert_eq!(done(Verb::Unlike, post, false).outcome, Outcome::Unliked);
        let saved = done(Verb::Save, post, true);
        assert_eq!(
            (saved.outcome, saved.liked, saved.saved),
            (Outcome::Saved, None, Some(true))
        );
        assert_eq!(done(Verb::Unsave, post, false).outcome, Outcome::Unsaved);
        assert_eq!(done(Verb::Unsave, post, true).outcome, Outcome::Unchanged);
        for verb in [Verb::Like, Verb::Unlike, Verb::Save, Verb::Unsave] {
            assert!(mutation_of(verb).of_a_post());
        }
    }

    /// A post the home feed served is liked, saved and taken back, each
    /// one request in the web's form, counted on its document from 1; a
    /// post it did not serve is refused with nothing sent.
    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn a_post_the_feed_served_is_liked_and_saved_and_no_other_is() {
        use snob_fake_ig::world::{self as ig, World};

        let world = World::new();
        let (app, _tab, server) = crate::actions::home::tests::on_the_fake(&world).await;

        let unserved = MediaPk::new(ig::post_pk(ig::FIRST_USER, 0));
        let refused = write(&app, Verb::Like, unserved).await.unwrap_err();
        assert!(
            format!("{refused:#}").contains("did not serve"),
            "{refused:#}"
        );
        assert!(world.post_writes().is_empty(), "nothing is sent for it");

        let page = crate::actions::home::feed(&app, None, 1).await.unwrap();
        let first = &page.posts[0];
        assert_eq!(first.liked, Some(false));
        let post = MediaPk::new(first.post.pk.parse().unwrap());
        for (verb, outcome) in [
            (Verb::Like, Outcome::Liked),
            (Verb::Save, Outcome::Saved),
            (Verb::Unlike, Outcome::Unliked),
            (Verb::Unsave, Outcome::Unsaved),
        ] {
            let done = write(&app, verb, post).await.unwrap();
            assert_eq!(done.outcome, outcome);
        }
        assert_eq!(world.post_is(post.get()), (false, false));
        let writes = world.post_writes();
        let counted: Vec<_> = writes
            .iter()
            .map(|write| write.client_mutation_id.as_str())
            .collect();
        assert_eq!(counted, ["1", "2", "3", "4"]);
        assert!(
            writes.iter().all(
                |write| !write.apps && write.route.as_deref() == Some(snob_ig::web::FEED_ROUTE)
            )
        );
        let audit = world.audit(&server, &[]).await;
        assert!(audit.is_empty(), "{audit:?}");
    }
}
