//! Two of the three writes: follow and unfollow (a reel's like is
//! `crate::actions::writes::like`'s). The request is sent by `snob_ig`'s client; this module
//! decides whether to send it, for the use case every front runs
//! (`api::writes::Follow`).
//!
//! **Checked from files before anything is read** ([`Gate::clear`]); a call
//! that has not already been told yes is asked through the front it handed
//! the engine (`App::confirm`). A yes given ahead (`-y`, the one `snob mcp`
//! collected) passes `confirmed` and is not asked again.

use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::doc::writes::{Followed, Target, ViewerRef};
use snob_core::model::printable;
use snob_core::session::Session;
use snob_ig::graphql::DocIds;
use snob_ig::model::{FriendshipStatus, WebProfileInfo};

use crate::runtime::app::{App, Viewer};
use crate::runtime::exit::{ExitCode, ExitError};
use crate::runtime::mcp_acts::{self, AheadOptions, WaitKind};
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

/// Follows or unfollows `typed`, or reports that it would change nothing:
/// [`refuse_ahead`], [`profile_of`], then [`write`].
///
/// `confirmed` is a yes already given (`-y`, or the one `snob mcp` asked
/// for). Without it, and with nobody there to ask, nothing is sent.
pub async fn run(app: &mut App, verb: Verb, typed: &str, confirmed: bool) -> Result<Done> {
    refuse_ahead(app, verb, confirmed)?;
    let profile = profile_of(app, typed).await?;
    write(app, verb, profile, confirmed).await
}

/// What would refuse this write before a profile is read: no CSRF token, a
/// cooldown, or nobody to ask and no yes given. Nothing is sent.
pub fn refuse_ahead(app: &App, verb: Verb, confirmed: bool) -> Result<()> {
    write_gate(
        app,
        verb.present(),
        None,
        Some(&format!("{}ed", verb.present())),
        confirmed,
    )
}

/// Checks shared by writes before anything is sent: a CSRF token, an optional
/// browser requirement, any active cooldown, and confirmation availability
/// when `unattended_past` is given.
pub(crate) fn write_gate(
    app: &App,
    verb: &str,
    no_browser: Option<&dyn Fn() -> anyhow::Error>,
    unattended_past: Option<&str>,
    confirmed: bool,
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
        return Err(crate::runtime::sentences::refuse_held(&held, NOTHING_SENT));
    }
    // Being unable to ask and being told no are two different events, and a
    // run that will refuse for want of an answer should not pay for a lookup
    // first. The advice goes in the message: a hint on exit 130 is never
    // shown.
    if let Some(past) = unattended_past
        && !confirmed
        && !app.can_ask()
    {
        return Err(crate::runtime::sentences::refuse_unattended(
            format!("nothing was {past}: it needs confirmation"),
            "Pass -y to confirm in advance.".to_string(),
        ));
    }
    Ok(())
}

/// The profile `typed` names, read: the one request before the write.
pub async fn profile_of(app: &App, typed: &str) -> Result<WebProfileInfo> {
    let known = crate::actions::lists::target::known_pk(app, typed)?;
    Ok(app
        .client()
        .profile_named(crate::actions::lists::target::clean(typed), known)
        .await?)
}

/// The write to `profile`, once [`refuse_ahead`] let it through and
/// [`profile_of`] read it: refused for the viewer's own account, answered
/// from the profile when it would change nothing, asked unless `confirmed`.
pub async fn write(
    app: &mut App,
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

    let name = printable(&profile.username);
    let question = match verb {
        Verb::Follow if profile.is_private == Some(true) => {
            format!("Send @{name} a follow request?")
        }
        Verb::Follow => format!("Follow @{name}?"),
        Verb::Unfollow => format!("Unfollow @{name}?"),
    };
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

/// The refusal of a session that has no CSRF token to write with.
pub fn cannot_write(verb: Verb) -> anyhow::Error {
    refuse_no_csrf(verb.present())
}

/// The refusal of a session with no CSRF token to send the write `verb`.
pub(crate) fn refuse_no_csrf(verb: &str) -> anyhow::Error {
    ExitError::new(
        ExitCode::NoSession,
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
                let (store, budget) = crate::runtime::app::standing(self.paths, now)?;
                // As an account opened to send skips it (`Account::begin`).
                if !crate::store::db::rate_budget::ignoring_cooldowns()
                    && let Some(held) = crate::runtime::app::held_in(&budget, self.paths, now)
                {
                    return Err(crate::runtime::sentences::refuse_held(&held, NOTHING_SENT));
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

/// The question a write is asked with before its profile is read: snob's
/// words and the validated username alone.
pub fn question_ahead(verb: Verb, target: &str) -> String {
    let target = crate::actions::lists::target::clean(target);
    match verb {
        Verb::Follow => format!(
            "Follow @{target} on Instagram? They will be notified (for a private account, a \
             follow request is sent)."
        ),
        Verb::Unfollow => format!("Unfollow @{target} on Instagram?"),
    }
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
            crate::runtime::sentences::stored_on(taken_at)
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

/// Checks [`followed_as_stored`] over an opened [`Ahead`] pre-check store without
/// exposing the underlying database to callers.
pub fn followed_ahead(
    ahead: &crate::runtime::mcp_acts::Ahead,
    viewer: snob_core::Pk,
    typed: &str,
    now: snob_core::Epoch,
) -> Result<Option<(snob_core::model::User, snob_core::Epoch)>> {
    followed_as_stored(&ahead.store, viewer, typed, now)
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
fn remember_own_write(app: &App, profile: &WebProfileInfo, outcome: Outcome) {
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
