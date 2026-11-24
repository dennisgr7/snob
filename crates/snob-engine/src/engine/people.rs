//! Who you both know.
//!
//! Strictly from storage, and strictly from a **complete** snapshot, with
//! the account's own writes since applied.

use anyhow::Result;
use snob_core::Epoch;
use snob_core::model::{ListKind, User};
use snob_core::sets;
use snob_store::store::{own_writes, snapshots};

use crate::app::App;

/// The overlap, and when the list it was worked out from was captured.
#[derive(Debug)]
pub struct InCommon {
    pub people: Vec<User>,
    /// When the capture of your own following finished.
    pub taken_at: Epoch,
}

impl InCommon {
    /// Whether this is recent enough to stand beside lists walked this minute.
    pub fn is_current(&self, max_age: std::time::Duration, now: Epoch) -> bool {
        self.taken_at + max_age >= now
    }
}

/// The accounts you follow that are among `followers`.
pub fn in_common(app: &App, followers: &[User]) -> Result<Option<InCommon>> {
    let viewer = app.viewer();
    let Some(snapshot) =
        snapshots::latest_complete(app.db().conn(), viewer.pk, ListKind::Following)?
    else {
        return Ok(None);
    };

    let taken_at = snapshot.taken_at.unwrap_or(snapshot.started_at);
    let conn = app.db().conn();
    let mut mine = snapshots::members(conn, snapshot.id)?;
    // The account's own following, as `serve_stored` hands it out: an
    // account unfollowed through snob since is not followed any more.
    own_writes::apply(conn, &mut mine, taken_at)?;
    own_writes::stand(conn, &mut mine, snapshot.id, taken_at)?;
    Ok(Some(InCommon {
        // Ordered by the list of people you follow rather than by their
        // followers: the names are there to be recognized, and that is the list
        // you know.
        people: sets::intersection(&mine, followers),
        taken_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The moment arrives as plain seconds and becomes an [`Epoch`] here, at
    /// the edge, so the assertions below read as an age against `SIX_HOURS`.
    fn found(taken_at: i64) -> InCommon {
        InCommon {
            people: Vec::new(),
            taken_at: Epoch::new(taken_at),
        }
    }

    const SIX_HOURS: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

    /// The opening line of `snob scan someone` is the one figure in the answer
    /// that no flag refreshes, so without this it could name accounts
    /// unfollowed months ago and read exactly like one worked out this minute.
    #[test]
    fn a_stored_overlap_expires_like_every_other_stored_answer() {
        let now = 1_000_000;

        assert!(found(now).is_current(SIX_HOURS, Epoch::new(now)));
        let six_hours = 6 * 3600;
        assert!(
            found(now - six_hours).is_current(SIX_HOURS, Epoch::new(now)),
            "the boundary is inclusive, like is_still_good's"
        );
        assert!(!found(now - six_hours - 1).is_current(SIX_HOURS, Epoch::new(now)));
    }
}
