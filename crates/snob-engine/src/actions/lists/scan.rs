use std::sync::Arc;

use anyhow::Result;
use snob_core::Epoch;
use snob_core::doc::scan as doc;
use snob_core::filters::Filter;
use snob_core::model::{ListKind, User, printable};
use snob_core::sets::ScanSet;

use crate::actions::lists::{self, ListOutcome, ListQuery, Provenance, cross, people, target};
use crate::foundations::exit::ExitError;
use crate::foundations::facts::Held;
use crate::foundations::sentences::{self, Blocked};
use crate::session::app::{Acting, Viewer};

#[derive(Debug)]
pub struct Scan {
    pub target: String,
    pub name: Option<String>,
    pub scanned: Arc<cross::Scanned>,
    pub filtered: bool,
    pub counts: cross::Counts,
    pub in_common: people::FollowedBy,
    pub followed_by: Option<Vec<User>>,
}

impl Scan {
    pub fn followed_by_at(&self) -> Option<Epoch> {
        match &self.in_common {
            people::FollowedBy::Current(found) => Some(found.taken_at),
            _ => None,
        }
    }

    pub fn requests(&self) -> u32 {
        self.scanned.followers_outcome.requests + self.scanned.following_outcome.requests
    }

    pub fn document(&self) -> doc::Scan {
        document(
            &self.target,
            self.filtered,
            self.counts,
            self.followed_by
                .as_deref()
                .map(|people| (people, self.followed_by_at())),
            &self.scanned.followers_outcome,
            &self.scanned.following_outcome,
        )
    }
}

pub fn document(
    target: &str,
    filtered: bool,
    counts: cross::Counts,
    followed_by: Option<(&[User], Option<Epoch>)>,
    followers: &ListOutcome,
    following: &ListOutcome,
) -> doc::Scan {
    let list = |outcome: &ListOutcome| doc::ListSource {
        source: if outcome.is_stored() {
            doc::Source::Cached
        } else {
            doc::Source::Fetched
        },
        taken_at: outcome.taken_at,
        requests: outcome.requests,
    };
    let cross::Counts {
        followers: followers_count,
        following: following_count,
        friends,
        fans,
        unfollowers,
    } = counts;
    doc::Scan {
        target: target.to_string(),
        filtered,
        counts: doc::Counts {
            followers: followers_count,
            following: following_count,
            friends,
            fans,
            unfollowers,
        },
        followed_by: followed_by.map(|(people, taken_at)| doc::FollowedBy {
            count: people.len(),
            accounts: people.to_vec(),
            taken_at,
        }),
        lists: doc::Lists {
            followers: list(followers),
            following: list(following),
        },
    }
}

impl snob_core::doc::Document for Scan {
    const NAME: &'static str = "scan";
    fn to_json(&self) -> serde_json::Value {
        snob_core::doc::json(&self.document())
    }
}

pub fn named(typed: Option<&str>, viewer: &Viewer) -> String {
    match typed {
        Some(raw) => printable(target::clean(raw)),
        None => viewer
            .safe_username()
            .unwrap_or_else(|| viewer.pk.to_string()),
    }
}

pub async fn read(app: &mut Acting, query: &ListQuery, filter: &Filter) -> Result<Scan> {
    read_through(app, query, filter, None).await
}

pub async fn read_through(
    app: &mut Acting,
    query: &ListQuery,
    filter: &Filter,
    crossings: Option<&cross::Crossings>,
) -> Result<Scan> {
    let typed = query.target.as_deref();
    let target = named(typed, app.viewer());
    let scanned = if query.cache {
        kept(app, typed, crossings)?
    } else {
        let subject = target::label(app, typed);
        app.progress().begin(&subject);
        let scanned = cross::scan(app, query, async |app, query, kind| {
            lists::list_and_tell(app, query, kind, |_| Ok(())).await
        })
        .await;
        app.progress().finish();
        Arc::new(scanned?)
    };
    let name = match typed {
        Some(typed) => Some(target::clean(typed).to_string()),
        None => app.known_username(scanned.followers_outcome.account_pk)?,
    };
    let viewer = app.viewer().clone();
    let in_common = people::followed_by(
        app,
        viewer.pk,
        &scanned.followers,
        scanned.followers_outcome.is_own(&viewer),
        query.max_age,
        snob_core::clock::now(),
    )?;
    let followed_by = match &in_common {
        people::FollowedBy::Current(found) => Some(cross::set(
            &[],
            &[],
            ScanSet::FollowedBy,
            Some(&found.people),
            filter,
        )),
        _ => None,
    };
    Ok(Scan {
        target,
        name,
        filtered: !filter.is_empty(),
        counts: scanned.counts(|user| filter.allows(user)),
        scanned,
        in_common,
        followed_by,
    })
}

fn kept(
    app: &mut Acting,
    typed: Option<&str>,
    crossings: Option<&cross::Crossings>,
) -> Result<Arc<cross::Scanned>> {
    let found = target::from_store(app, typed, ListKind::Followers)?;
    let held = app.held()?;
    let viewer = app.viewer().pk;
    let served_for = if held.is_some() {
        Provenance::Cooldown
    } else {
        Provenance::CacheFlag
    };
    let mut scanned = match cross::kept_in(app.db(), viewer, found.pk, crossings)? {
        cross::Kept::Pair(scanned) => scanned,
        cross::Kept::Apart {
            followers,
            following,
        } => {
            let refused = sentences::refuse_different_moments(
                served_for,
                served_for,
                followers.taken_at.unwrap_or_default(),
                following.taken_at.unwrap_or_default(),
            );
            return Err(match &held {
                Some(held) => dated(refused, held),
                None => refused,
            });
        }
        cross::Kept::Missing(kind) => {
            return Err(match &held {
                Some(held) => sentences::refuse_in_cooldown(held, Blocked::NothingStored(kind)),
                None => sentences::refuse_nothing_stored(kind, typed),
            });
        }
    };
    if !scanned.own_writes.is_empty() {
        app.warn(&sentences::own_writes_applied(
            scanned.following_outcome.taken_at,
            &scanned.own_writes,
        ));
    }
    if held.is_some() {
        let scanned = Arc::make_mut(&mut scanned);
        scanned.followers_outcome.provenance = Provenance::Cooldown;
        scanned.following_outcome.provenance = Provenance::Cooldown;
    }
    for (kind, outcome) in [
        (ListKind::Followers, &scanned.followers_outcome),
        (ListKind::Following, &scanned.following_outcome),
    ] {
        if let Some(held) = &held {
            app.warn(&sentences::serving_stored_in_cooldown(
                held,
                kind,
                outcome.taken_at,
            ));
        }
        lists::tell_served(app, kind, outcome);
    }
    Ok(scanned)
}

fn dated(refused: anyhow::Error, held: &Held) -> anyhow::Error {
    match refused.downcast::<ExitError>() {
        Ok(refused) => refused.with_cooldown_until(held.until_ms).into(),
        Err(refused) => refused,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Scan {
    use snob_core::Pk;
    use snob_core::model::StopReason;
    let outcome = |provenance, taken_at, requests| ListOutcome {
        taken_at: Epoch::new(taken_at),
        requests,
        ..ListOutcome::for_test(provenance, StopReason::Completed)
    };
    let sample = doc::populated();
    let in_common = sample
        .followed_by
        .expect("the sample names who is followed");
    Scan {
        target: "someone".into(),
        name: Some("someone".into()),
        scanned: Arc::new(cross::Scanned {
            followers: Vec::new(),
            following: Vec::new(),
            followers_outcome: outcome(Provenance::CounterVerified, 1_773_583_200, 1),
            following_outcome: outcome(Provenance::Walked, 1_773_583_260, 5),
            own_writes: Vec::new(),
            at: Epoch::new(1_773_583_260),
        }),
        filtered: true,
        counts: cross::Counts {
            followers: 120,
            following: 80,
            friends: 60,
            fans: 60,
            unfollowers: 20,
        },
        in_common: people::FollowedBy::Current(people::InCommon {
            people: vec![User::named(Pk::new(1), "unfiltered")],
            taken_at: Epoch::new(1_773_576_000),
        }),
        followed_by: Some(in_common.accounts),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    let scan: Scan = populated();
    vec![("scan", scan.to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::doc::Document as _;

    #[test]
    fn a_populated_scan_serializes_to_the_contract_shape() {
        let scan = populated();
        assert_eq!(scan.document(), doc::populated());
        assert_eq!(scan.requests(), 6);
        assert_eq!(samples().len(), 1);
        insta::assert_snapshot!(serde_json::to_string_pretty(&scan.to_json()).unwrap());
    }

    #[test]
    fn a_scan_names_its_account_as_it_was_asked_for() {
        let viewer = Viewer {
            pk: snob_core::Pk::new(42),
            username: Some("me".into()),
        };
        assert_eq!(named(Some("@SomeOne"), &viewer), "SomeOne");
        assert_eq!(named(None, &viewer), "me");
        let unnamed = Viewer {
            username: None,
            ..viewer
        };
        assert_eq!(named(None, &unnamed), "42");
    }
}
