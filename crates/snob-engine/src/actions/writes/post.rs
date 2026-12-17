//! A post of the home feed's like, its save, its repost and their undoing.
//! The request is sent by `snob_ig`'s client from the home tab; this module
//! decides whether to send it.
//!
//! **A post the home feed served**: the press names its pk alone, and the
//! home tab refuses a post it did not serve, with nothing sent, adding the
//! tracking token it served with it. **The person's pace and no write
//! bucket**, as a reel's heart: one press, one request, refused in a
//! cooldown; **but a repost**, which publishes to the person's followers:
//! it pays the write bucket, and one that would wait for it longer than a
//! press may is refused at once, saying when it could go. Taking it back
//! waits for nothing. **Sent once, under its recorded number**: no number
//! is looked for again. Named by no other part of the engine
//! (`crates/snob-core/tests/layers.rs`): the monitor, the automations, a
//! webhook and a schedule never like, save or repost.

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
        Verb::Repost => Mutation::Repost,
        Verb::UndoRepost => Mutation::UndoRepost,
    }
}

/// The post a write was made to, what became of it, and whether it is
/// liked, saved or reposted now, as Instagram's answer said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    pub pk: MediaPk,
    pub outcome: Outcome,
    pub liked: Option<bool>,
    pub saved: Option<bool>,
    pub reposted: Option<bool>,
}

/// `verb` made to `post`, a post the home feed served, from the home tab.
/// **Refused in a cooldown, and without snob's browser**, with nothing sent;
/// a repost also when the write bucket would hold it (`held_for_the_bucket`).
pub async fn write(app: &Acting, verb: Verb, post: MediaPk) -> Result<Done> {
    write_gate(app, verb.present(), Some(&|| no_browser(verb)))?;
    let now = app
        .client()
        .post_from_the_page(mutation_of(verb), post)
        .await
        .map_err(held_for_the_bucket)?;
    Ok(done(verb, post, now))
}

/// A repost the write bucket would hold past what a press may wait, said
/// as when it could go (`retry_at`, under the `budget_wait` reason), with
/// nothing sent or charged. Any other error as it came.
fn held_for_the_bucket(error: IgError) -> anyhow::Error {
    let IgError::WaitTooLong { wait, .. } = error else {
        return error.into();
    };
    let at = snob_core::clock::now_ms() + wait;
    let minutes = wait.as_secs().div_ceil(60);
    ExitError::new(
        snob_core::outcome::Outcome::Interrupted,
        format!("Instagram's pace allows the next repost in {minutes} min, so nothing was sent"),
    )
    .with_reason("budget_wait")
    .with_retry_at(at)
    .into()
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
/// and its undo), saved (a save and its undo) or reposted (a repost and
/// its undo) `now`.
pub fn done(verb: Verb, post: MediaPk, now: bool) -> Done {
    let outcome = match (verb, now) {
        (Verb::Like, true) => Outcome::Liked,
        (Verb::Unlike, false) => Outcome::Unliked,
        (Verb::Save, true) => Outcome::Saved,
        (Verb::Unsave, false) => Outcome::Unsaved,
        (Verb::Repost, true) => Outcome::Reposted,
        (Verb::UndoRepost, false) => Outcome::Unreposted,
        _ => Outcome::Unchanged,
    };
    let liked = matches!(verb, Verb::Like | Verb::Unlike).then_some(now);
    let saved = matches!(verb, Verb::Save | Verb::Unsave).then_some(now);
    let reposted = matches!(verb, Verb::Repost | Verb::UndoRepost).then_some(now);
    Done {
        pk: post,
        outcome,
        liked,
        saved,
        reposted,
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
        reposted: done.reposted,
        viewer: viewer_ref(viewer),
    }
}

/// The check a post's write makes before anything is read, from files
/// alone (`follow::Gate::clear`): **it has no path without snob's
/// browser**, and waits for no write bucket but a repost's.
pub(crate) fn clear_ahead(gate: &Gate<'_>, verb: Verb) -> Result<Cleared> {
    let wait = match verb {
        Verb::Repost => WaitKind::Write,
        Verb::Like | Verb::Unlike | Verb::Save | Verb::Unsave | Verb::UndoRepost => {
            WaitKind::Request
        }
    };
    gate.clear(verb.present(), Some(&|| no_browser(verb)), wait)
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
        let reposted = done(Verb::Repost, post, true);
        assert_eq!(
            (
                reposted.outcome,
                reposted.liked,
                reposted.saved,
                reposted.reposted
            ),
            (Outcome::Reposted, None, None, Some(true))
        );
        assert_eq!(
            done(Verb::UndoRepost, post, false).outcome,
            Outcome::Unreposted
        );
        assert_eq!(done(Verb::Repost, post, false).outcome, Outcome::Unchanged);
        for verb in [
            Verb::Like,
            Verb::Unlike,
            Verb::Save,
            Verb::Unsave,
            Verb::Repost,
            Verb::UndoRepost,
        ] {
            assert!(mutation_of(verb).of_a_post());
        }
    }

    /// A budget that counts what a write charges it, owing `owed` before
    /// the next.
    #[cfg(feature = "testing")]
    #[derive(Default)]
    struct Counted {
        writes: std::sync::atomic::AtomicUsize,
        owed: std::sync::Mutex<std::time::Duration>,
    }

    #[cfg(feature = "testing")]
    impl snob_core::budget::RateBudget for Counted {
        fn reserve(&self) -> Result<std::time::Duration, snob_core::budget::RateBudgetError> {
            Ok(std::time::Duration::ZERO)
        }
        fn reserve_write(&self) -> Result<std::time::Duration, snob_core::budget::RateBudgetError> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(*self.owed.lock().unwrap())
        }
        fn write_wait(&self) -> Result<std::time::Duration, snob_core::budget::RateBudgetError> {
            Ok(*self.owed.lock().unwrap())
        }
        fn cooldown(
            &self,
        ) -> Result<Option<snob_core::EpochMs>, snob_core::budget::RateBudgetError> {
            Ok(None)
        }
        fn start_cooldown(
            &self,
            _: &str,
            _: std::time::Duration,
        ) -> Result<snob_core::EpochMs, snob_core::budget::RateBudgetError> {
            Ok(snob_core::EpochMs::new(i64::MAX / 2))
        }
    }

    /// **A repost pays the write bucket and its undo does not**; and one
    /// the bucket would hold past half a minute is refused at once, saying
    /// when, with nothing sent or charged, while its undo still goes.
    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn a_repost_pays_the_write_bucket_and_is_never_held_for_it() {
        use snob_fake_ig::world::World;
        use std::sync::Arc;
        use std::sync::atomic::Ordering;

        let world = World::new();
        let budget = Arc::new(Counted::default());
        let pacer = snob_ig::pace::Pacer::new(Arc::clone(&budget) as _);
        let (app, _tab, server) =
            crate::actions::home::tests::on_the_fake_paid(&world, pacer).await;
        let page = crate::actions::home::feed(&app, None, 1).await.unwrap();
        let post = MediaPk::new(page.posts[0].post.pk.parse().unwrap());

        let done = write(&app, Verb::Repost, post).await.unwrap();
        assert_eq!(done.outcome, Outcome::Reposted);
        assert!(world.is_reposted(post.get()));
        assert_eq!(budget.writes.load(Ordering::SeqCst), 1, "the write bucket");
        let done = write(&app, Verb::UndoRepost, post).await.unwrap();
        assert_eq!(done.outcome, Outcome::Unreposted);
        assert!(!world.is_reposted(post.get()));
        assert_eq!(budget.writes.load(Ordering::SeqCst), 1, "no write bucket");

        *budget.owed.lock().unwrap() = std::time::Duration::from_secs(31);
        let sent = world.post_writes().len();
        let refused = write(&app, Verb::Repost, post).await.unwrap_err();
        let said = refused.downcast_ref::<ExitError>().expect("an exit error");
        assert_eq!(said.reason(), Some("budget_wait"), "{refused:#}");
        let at = said.retry_at().expect("when it could go");
        assert!(at > snob_core::clock::now_ms(), "{at:?}");
        assert!(format!("{refused:#}").contains("1 min"), "{refused:#}");
        assert_eq!(world.post_writes().len(), sent, "nothing was sent");
        assert_eq!(budget.writes.load(Ordering::SeqCst), 1, "nothing charged");
        assert!(!app.client().pacer().cancel_token().is_canceled());
        // Half a minute is waited.
        *budget.owed.lock().unwrap() = std::time::Duration::from_secs(30);
        assert_eq!(
            write(&app, Verb::Repost, post).await.unwrap().outcome,
            Outcome::Reposted
        );
        // Taking it back never waits for the bucket.
        *budget.owed.lock().unwrap() = std::time::Duration::from_secs(15 * 60);
        assert_eq!(
            write(&app, Verb::UndoRepost, post).await.unwrap().outcome,
            Outcome::Unreposted
        );
        let audit = world.audit(&server, &[]).await;
        assert!(audit.is_empty(), "{audit:?}");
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
