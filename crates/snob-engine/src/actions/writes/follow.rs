//! Two of the writes: follow and unfollow (a reel's like is
//! `crate::actions::writes::like`'s, a post's like, save and repost
//! `crate::actions::writes::post`'s). The request is sent by `snob_ig`'s client; this module
//! decides whether to send it, for the use case every front runs
//! (`api::writes::Follow`).
//!
//! **Checked from files before anything is read** (`Gate::clear`); a call
//! that has not already been told yes is asked through the front it handed
//! the engine (`Acting::confirm`). A yes given ahead (`-y`, the one `snob mcp`
//! collected) passes `confirmed` and is not asked again.

use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::doc::confirm::CardAccount;
use snob_core::doc::writes::{Followed, Target, ViewerRef};
use snob_core::model::printable;
use snob_core::session::Session;
use snob_ig::graphql::DocIds;
use snob_ig::model::{FriendshipStatus, WebProfileInfo};

use crate::actions::writes::facts;
use crate::agents::mcp_acts::{self, AheadOptions, WaitKind};
use crate::foundations::exit::ExitError;
use crate::session::app::{Acting, Viewer};
use crate::store::db::Store;
use crate::store::paths::AccountPaths;
use crate::store::secrets::SessionStore;

/// Which of the two writes, and how one ended: the document's own words
/// (`snob_core::doc::writes`).
pub use snob_core::doc::writes::{FollowOutcome as Outcome, FollowVerb as Verb};

/// What a write refused in a cooldown says it did not do.
pub const NOTHING_SENT: &str = "nothing can be sent";

/// The account, what became of the write, and Instagram's answer when one
/// was sent.
pub struct Done {
    pub profile: WebProfileInfo,
    pub outcome: Outcome,
    /// Instagram's answer to the write. Absent when nothing was sent.
    pub status: Option<FriendshipStatus>,
}

/// Checks an opened app makes before a write is sent: a CSRF token, the
/// browser when `no_browser` says the write has no other path, and any
/// active cooldown.
pub(crate) fn write_gate(
    app: &Acting,
    verb: &str,
    no_browser: Option<&dyn Fn() -> anyhow::Error>,
) -> Result<()> {
    if !app.client().can_write() {
        return Err(refuse_no_csrf(verb));
    }
    if !app.client().has_page()
        && let Some(err) = no_browser
    {
        return Err(err());
    }
    if let Some(held) = app.held()? {
        return Err(crate::foundations::sentences::refuse_held(
            &held,
            NOTHING_SENT,
        ));
    }
    Ok(())
}

/// The profile `typed` names, read: the one request before the write.
pub async fn profile_of(app: &Acting, typed: &str) -> Result<WebProfileInfo> {
    let known = crate::actions::lists::target::known_pk(app, typed)?;
    Ok(app
        .client()
        .profile_named(crate::actions::lists::target::clean(typed), known)
        .await?)
}

/// The write to `profile`, once `Gate::clear` let it through and
/// [`profile_of`] read it: refused for the viewer's own account, answered
/// from the profile when it would change nothing, asked unless `confirmed`.
pub async fn write(
    app: &mut Acting,
    verb: Verb,
    profile: WebProfileInfo,
    confirmed: bool,
) -> Result<Done> {
    // Refusing to follow yourself here rather than letting Instagram do it:
    // its answer is a generic 400 that `classify` cannot tell apart from a
    // real failure, and the user would be told the account is throttled.
    if Some(profile.id) == Some(app.client().session().ds_user_id) {
        return Err(anyhow!("you cannot {} your own account", verb.present()));
    }

    if let Some(settled) = already_done(verb, &profile) {
        return Ok(Done {
            profile,
            outcome: settled,
            status: None,
        });
    }

    // Asked with what the profile just read says, in the words an agent's
    // question has from what is stored.
    let read = CardAccount {
        pk: Some(profile.id),
        username: printable(&profile.username),
        name: None,
        is_verified: profile.is_verified,
        is_private: profile.is_private,
        you_follow: None,
        follows_you: None,
    };
    let question = question_ahead(verb, &read.username, Some(&read), None);
    if !confirmed && !app.confirm(question).await? {
        return Ok(Done {
            profile,
            outcome: Outcome::Declined,
            status: None,
        });
    }

    let ids = RememberedIds { db: app.db() };
    let client = app.client();
    let status = match verb {
        Verb::Follow => client.follow(profile.id, &profile.username, &ids).await?,
        Verb::Unfollow => client.unfollow(profile.id, &profile.username, &ids).await?,
    };
    let outcome = outcome(verb, &status);
    remember_own_write(app, &profile, outcome);
    Ok(Done {
        profile,
        outcome,
        status: Some(status),
    })
}

/// The refusal of a session with no CSRF token to send the write `verb`.
pub(crate) fn refuse_no_csrf(verb: &str) -> anyhow::Error {
    ExitError::new(
        snob_core::outcome::Outcome::NoSession,
        format!("this session can read but not {verb}: it has no CSRF token"),
    )
    .with_hint(
        "run \"snob login --browser\", which captures it, or \
         \"snob login --paste --csrftoken <token>\"",
    )
    .into()
}

/// Who a write is asked for, for the check made before anything is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asker {
    /// A person, at the front they called from.
    Person,
    /// An agent, through `snob mcp`: nothing else of the account's may be
    /// using it on Instagram, and its writes of the day are capped.
    Agent { writes_a_day: u32 },
}

/// What a write is checked against before anything is read.
pub(crate) struct Gate<'a> {
    pub secrets: &'a SessionStore,
    pub paths: &'a AccountPaths,
    pub asker: Asker,
    /// Whether a request built now leaves from snob's browser.
    pub from_a_browser: bool,
    pub max_wait: Option<Duration>,
}

/// What the check ahead read: the session and the account's database.
pub(crate) struct Cleared {
    pub store: Store,
}

impl Gate<'_> {
    /// **The check a write makes before anything is read, from files
    /// alone, sending and writing nothing**: the session stored here, a
    /// CSRF token to write with unless the write leaves from the browser,
    /// the browser itself when `browser_only` says the write has no other
    /// path, and a cooldown; for an agent also nothing else of the
    /// account's using it, the day's cap on its writes, and the wait
    /// (`wait`) the engine's `max_wait` allows.
    pub(crate) fn clear(
        &self,
        verb: &str,
        browser_only: Option<&dyn Fn() -> anyhow::Error>,
        wait: WaitKind,
    ) -> Result<Cleared> {
        let can_write = |session: &Session| -> Result<()> {
            if session.csrftoken.is_none() && !self.from_a_browser {
                return Err(refuse_no_csrf(verb));
            }
            if !self.from_a_browser
                && let Some(refused) = browser_only
            {
                return Err(refused());
            }
            Ok(())
        };
        let now = snob_core::clock::now_ms();
        match self.asker {
            Asker::Agent { writes_a_day } => {
                let options = AheadOptions {
                    cooldown_doing: NOTHING_SENT,
                    write_cap: Some(Some(writes_a_day)),
                    wait,
                    max_wait: self.max_wait,
                };
                let ahead =
                    mcp_acts::check_ahead(self.secrets, self.paths, now, options, can_write)?;
                Ok(Cleared { store: ahead.store })
            }
            Asker::Person => {
                let session = mcp_acts::session_ahead(self.secrets, self.paths)?;
                can_write(&session)?;
                let (store, budget) = crate::session::app::standing(self.paths, now)?;
                // As an account opened to send skips it (`Account::begin`).
                if !crate::store::db::rate_budget::ignoring_cooldowns()
                    && let Some(held) = crate::session::app::held_in(&budget, self.paths, now)
                {
                    return Err(crate::foundations::sentences::refuse_held(
                        &held,
                        NOTHING_SENT,
                    ));
                }
                Ok(Cleared { store })
            }
        }
    }
}

/// The check a follow or an unfollow makes before anything is read
/// ([`Gate::clear`]): an agent's is bounded by the wait for the write
/// bucket.
pub(crate) fn clear_ahead(gate: &Gate<'_>, verb: Verb) -> Result<Cleared> {
    gate.clear(verb.present(), None, WaitKind::Write)
}

/// **A follow or an unfollow a person pressed in the app is never held for
/// the write bucket**: one it would hold longer than
/// [`snob_ig::pace::PRESSED_WRITE_WAIT`] is refused before anything is read
/// ([`not_held`]). Asked of the budget alone, which charges nothing; the
/// CLI's follow waits as it always has.
pub(crate) fn refuse_a_long_wait(paths: &AccountPaths) -> Result<()> {
    let now = snob_core::clock::now_ms();
    let (_, budget) = crate::session::app::standing(paths, now)?;
    let owed = budget.next_write_at.get().saturating_sub(now.get());
    let wait = Duration::from_millis(u64::try_from(owed).unwrap_or(0));
    if wait > snob_ig::pace::PRESSED_WRITE_WAIT {
        return Err(not_held(wait, "follow or unfollow"));
    }
    Ok(())
}

/// A write a person pressed that the write bucket would hold `wait`, past
/// what a press may wait: said as when it could go (`retry_at`, under the
/// `budget_wait` reason), with nothing sent or charged.
pub(crate) fn not_held(wait: Duration, what: &str) -> anyhow::Error {
    let at = snob_core::clock::now_ms() + wait;
    let minutes = wait.as_secs().div_ceil(60);
    ExitError::new(
        snob_core::outcome::Outcome::Interrupted,
        format!("Instagram's pace allows the next {what} in {minutes} min, so nothing was sent"),
    )
    .with_reason("budget_wait")
    .with_retry_at(at)
    .into()
}

/// The question a write is asked with: snob's words, the validated
/// username, and what `stored` and `budget` say in snob's words
/// (`facts::stored_said`, `facts::budget_said`), **never a name or anything
/// else another person wrote**. The same for a person, asked once the
/// profile is read, and an agent, asked before anything is.
pub fn question_ahead(
    verb: Verb,
    target: &str,
    stored: Option<&CardAccount>,
    budget: Option<facts::Budget>,
) -> String {
    let target = crate::actions::lists::target::clean(target);
    let (first, effect) = match verb {
        Verb::Follow => (
            format!("Follow @{target} on Instagram?"),
            facts::follow_effect(stored.and_then(|stored| stored.is_private)),
        ),
        Verb::Unfollow => (
            format!("Unfollow @{target} on Instagram?"),
            facts::UNFOLLOW_EFFECT,
        ),
    };
    facts::question(
        first,
        stored
            .map(facts::stored_said)
            .unwrap_or_default()
            .into_iter()
            .chain([effect.to_string()])
            .chain(budget.map(facts::budget_said)),
    )
}

/// The document of a write that ran, as the account `viewer` made it.
pub fn followed(verb: Verb, done: &Done, viewer: &Viewer) -> Followed {
    // What the relationship is now: Instagram's answer to the write when
    // there was one, and the profile's own fields when there was not.
    let (following, requested) = match &done.status {
        Some(status) => (Some(status.following), Some(status.outgoing_request)),
        None => (
            done.profile.followed_by_viewer,
            done.profile.requested_by_viewer,
        ),
    };
    Followed {
        action: verb,
        target: Target {
            pk: done.profile.id,
            username: printable(&done.profile.username),
            is_private: done.profile.is_private,
        },
        outcome: done.outcome,
        changed: done.outcome.changed(),
        following,
        requested,
        viewer: viewer_ref(viewer),
        would: None,
        as_stored: None,
        message: None,
    }
}

/// The answer to a follow of `typed` from the account's stored following
/// list, when it holds the account ([`followed_as_stored`]): **nothing
/// asked, read or sent**. `None` when it does not, or for an unfollow.
pub(crate) fn answered_as_stored(
    cleared: &Cleared,
    verb: Verb,
    typed: &str,
    viewer: &Viewer,
) -> Result<Option<Followed>> {
    if verb != Verb::Follow {
        return Ok(None);
    }
    let now = snob_core::clock::now();
    let Some((user, taken_at)) = followed_as_stored(&cleared.store, viewer.pk, typed, now)? else {
        return Ok(None);
    };
    Ok(Some(Followed {
        action: verb,
        target: Target {
            pk: user.pk,
            username: printable(&user.username),
            is_private: user.is_private,
        },
        outcome: Outcome::AlreadyFollowing,
        changed: false,
        following: Some(true),
        requested: None,
        viewer: viewer_ref(viewer),
        would: Some("nothing"),
        as_stored: Some(taken_at),
        message: Some(format!(
            "nothing was asked or sent: the following list read at {} (as_stored) already has \
             this account. If that has changed since, a walk of the following list reads it \
             again.",
            crate::foundations::sentences::stored_on(taken_at)
        )),
    }))
}

/// How a document names the account a write was made as.
pub(crate) fn viewer_ref(viewer: &Viewer) -> ViewerRef {
    ViewerRef {
        pk: viewer.pk,
        username: viewer.safe_username(),
    }
}

/// How recent a walk of the following list has to be for a follow to be
/// answered as already so from it, with nothing asked.
const FOLLOWED_AS_STORED_FOR: i64 = 3_600;

/// The account `typed` names, when the account's own following list, walked
/// within the last hour and with its own writes since applied
/// (`own_writes`), holds it; with when that list was read. **Only for a
/// follow**: a stored list cannot tell an unfollow that would change nothing
/// from one that would withdraw a pending request, which no list holds.
pub(crate) fn followed_as_stored(
    store: &crate::store::db::Store,
    viewer: snob_core::Pk,
    typed: &str,
    now: snob_core::Epoch,
) -> Result<Option<(snob_core::model::User, snob_core::Epoch)>> {
    use crate::store::db::{own_writes, users};
    let conn = store.conn();
    let Some(pk) = users::pk_named(conn, crate::actions::lists::target::clean(typed))? else {
        return Ok(None);
    };
    let not_before = snob_core::Epoch::new(now.get() - FOLLOWED_AS_STORED_FOR);
    Ok(match own_writes::followed(conn, viewer, pk, not_before)? {
        own_writes::Followed::Yes { user, taken_at } => Some((user, taken_at)),
        own_writes::Followed::No { .. } | own_writes::Followed::NoCapture => None,
    })
}

/// What the profile already says, when it says the request would change
/// nothing.
fn already_done(verb: Verb, profile: &WebProfileInfo) -> Option<Outcome> {
    match verb {
        Verb::Follow if profile.followed_by_viewer == Some(true) => Some(Outcome::AlreadyFollowing),
        Verb::Follow if profile.requested_by_viewer == Some(true) => {
            Some(Outcome::AlreadyRequested)
        }
        // Both facts have to be *known*: an absent `requested_by_viewer` is not
        // "no pending request", which is the assumption the doc-comment above
        // forbids -- an unfollow that would withdraw a pending request must
        // not be refused on a field Instagram merely left out.
        Verb::Unfollow
            if profile.followed_by_viewer == Some(false)
                && profile.requested_by_viewer == Some(false) =>
        {
            Some(Outcome::NotFollowing)
        }
        _ => None,
    }
}

/// What actually happened, as Instagram describes it afterwards.
///
/// **Following a private account does not follow it — it asks.**
fn outcome(verb: Verb, status: &FriendshipStatus) -> Outcome {
    match verb {
        Verb::Follow if status.following => Outcome::Followed,
        Verb::Follow if status.outgoing_request => Outcome::Requested,
        Verb::Unfollow if !status.following && !status.outgoing_request => Outcome::Unfollowed,
        _ => Outcome::Unchanged,
    }
}

/// Writes down a write that changed how the account stands with another, a
/// follow that became a request included, so a stored list is handed out with
/// it applied until the next walk reads it (`own_writes`,
/// `actions::lists::serve_stored`).
///
/// **Not a reason to fail the run**: the write has happened, and saying it
/// failed would invite sending it again.
fn remember_own_write(app: &Acting, profile: &WebProfileInfo, outcome: Outcome) {
    use crate::store::db::own_writes::{self, Verb as Written};
    let verb = match outcome {
        Outcome::Followed => Written::Follow,
        Outcome::Unfollowed => Written::Unfollow,
        Outcome::Requested => Written::Request,
        _ => return,
    };
    let conn = app.db().conn();
    let user = snob_core::model::User::named(profile.id, profile.username.clone());
    let recorded = crate::store::db::users::upsert(conn, &user)
        .and_then(|_| own_writes::record(conn, profile.id, verb, snob_core::clock::now()));
    if let Err(e) = recorded {
        tracing::debug!(error = %e, "the write could not be written down for the stored lists");
    }
}

/// The mutation ids, remembered in the `meta` table between runs.
///
/// **Discovery is what makes a rotated id fix itself, and caching is what makes
/// discovery affordable.**
pub(crate) struct RememberedIds<'a> {
    pub(crate) db: &'a crate::store::db::Store,
}

impl DocIds for RememberedIds<'_> {
    fn get(&self, friendly_name: &str) -> Option<String> {
        self.db.remembered(&key(friendly_name)).ok().flatten()
    }

    fn put(&self, friendly_name: &str, doc_id: &str) {
        if let Err(e) = self.db.remember(&key(friendly_name), doc_id) {
            tracing::debug!(error = %e, "the mutation id could not be remembered");
        }
    }
}

/// Namespaced, because `meta` holds facts about the database and these are
/// facts about Instagram.
fn key(friendly_name: &str) -> String {
    format!("graphql.doc_id.{friendly_name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Pk;

    fn profile(followed: Option<bool>, requested: Option<bool>) -> WebProfileInfo {
        WebProfileInfo {
            id: Pk::new(7),
            username: "someone".into(),
            full_name: None,
            is_private: None,
            is_verified: None,
            followed_by_viewer: followed,
            requested_by_viewer: requested,
            profile_pic_url: None,
            profile_pic_url_hd: None,
            followers: None,
            following: None,
            follows_viewer: None,
            has_requested_viewer: None,
            biography: None,
            external_url: None,
            posts: None,
            mutual: None,
            highlight_reel_count: None,
            is_business_account: None,
            category_name: None,
            anonymous_picture: None,
            latest_reel_media: None,
            // The route that answered. Search is the fallback for the accounts
            // `web_profile_info` cannot serialize; these fixtures are the
            // ordinary case.
            via: snob_ig::model::Via::Profile,
        }
    }

    #[test]
    fn a_relationship_that_already_holds_costs_no_request() {
        assert!(already_done(Verb::Follow, &profile(Some(true), None)).is_some());
        assert!(already_done(Verb::Unfollow, &profile(Some(false), Some(false))).is_some());
        assert!(already_done(Verb::Follow, &profile(Some(false), Some(true))).is_some());
    }

    /// The endpoint omits these fields on some answers. Unknown has to mean
    /// "send it and find out", or the command stops working the day Instagram
    /// drops the field.
    #[test]
    fn an_unknown_relationship_is_not_treated_as_settled() {
        assert!(already_done(Verb::Follow, &profile(None, None)).is_none());
        assert!(already_done(Verb::Unfollow, &profile(None, None)).is_none());
        // Half-known is still unknown: not following, but with the pending
        // request unreported, unfollow may still have a request to withdraw.
        assert!(already_done(Verb::Unfollow, &profile(Some(false), None)).is_none());
    }

    /// A pending request is not a follow, and unfollow has something to do
    /// about it: withdrawing the request.
    #[test]
    fn a_pending_request_is_still_something_to_withdraw() {
        assert!(already_done(Verb::Unfollow, &profile(Some(false), Some(true))).is_none());
    }

    #[test]
    fn following_a_private_account_is_reported_as_the_request_it_is() {
        let asked = FriendshipStatus {
            following: false,
            outgoing_request: true,
            ..Default::default()
        };
        let told = outcome(Verb::Follow, &asked);
        assert_eq!(told, Outcome::Requested);
        let said = told.sentence(Verb::Follow, "someone").unwrap();
        assert!(said.contains("Asked to follow"), "{said}");
        assert!(!said.contains("Now following"), "{said}");
    }

    #[test]
    fn a_write_instagram_accepted_but_did_not_apply_is_not_called_a_success() {
        let unchanged = FriendshipStatus::default();
        let told = outcome(Verb::Follow, &unchanged);
        assert!(!told.changed());
        let said = told.sentence(Verb::Follow, "someone").unwrap();
        assert!(said.contains("still not followed"), "{said}");
    }
}
