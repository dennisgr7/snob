//! What an automation's action reads, other than the lists and posts the
//! monitor's tick reads: unfollowers, fans and friends (two lists crossed),
//! the friends two accounts have in common (four), who of the people you
//! follow follow an account (its "Followed by", a page of twelve at a time),
//! and its profile picture.
//!
//! **Every list comes out of `actions::lists::list`**, so its consent (the
//! automation's stored yes, as `watch.toml`'s), its pace, the day's budget
//! and a cooldown hold as for any command, and a list crossed against
//! another is refused when it was not read whole, or not at the same moment.
//!
//! **What "only what changed" compares against is every account the last run
//! found, before its filters** (`store::db::automation_marks`), moved only by
//! [`commit`], once the report is made: who came and went is worked out over
//! the whole set and filtered after, so an account that turns private under
//! "public" has not gone. A mark kept of a filtered set reads as it is.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::store::db::{automation_marks, users};
use anyhow::{Result, anyhow};
use snob_core::automation::{Filters, Planned, Read};
use snob_core::model::{ListKind, User};
use snob_core::{Epoch, Pk, sets};

use crate::actions::lists::{self, ListOutcome, ListQuery, Provenance};
use crate::session::app::Acting;

/// What one action found.
#[derive(Debug, Clone)]
pub struct Found {
    pub node: u32,
    pub what: Read,
    /// The account it was about; `None` for the viewer's own.
    pub username: Option<String>,
    /// The accounts it found that its filters let through.
    pub accounts: Vec<User>,
    /// How many it found before the filters.
    pub total: usize,
    /// Every account it found before the filters: what the mark is kept of.
    pub members: Vec<Pk>,
    /// What changed since the last run, when a filter asks for it.
    pub changes: Option<Changes>,
    /// When the lists it was worked out from were read, when that was not in
    /// this run (stored, their counters unmoved or unreadable).
    pub stored_since: Option<Epoch>,
    pub picture: Option<SavedPicture>,
}

/// What came and went since the last run's report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changes {
    /// The first run: what it found is the baseline, nothing is said.
    Baseline,
    Since {
        since: Epoch,
        added: Vec<User>,
        removed: Vec<User>,
    },
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Baseline => true,
            Self::Since { added, removed, .. } => added.is_empty() && removed.is_empty(),
        }
    }
}

/// A profile picture, saved or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPicture {
    /// Where it is, when the action saves pictures.
    pub path: Option<PathBuf>,
    /// Whether it was not there before: a new picture, or the first run.
    pub new: bool,
}

impl Found {
    /// What `only` lets through of it: what one output whose way there
    /// filters more is sent. Its counts before the filters stay.
    #[must_use]
    pub fn narrowed(&self, only: &Filters) -> Self {
        let mut narrowed = self.clone();
        if only.is_empty() {
            return narrowed;
        }
        narrowed.accounts = only.apply(narrowed.accounts);
        if let Some(Changes::Since { added, removed, .. }) = narrowed.changes.as_mut() {
            *added = only.apply(std::mem::take(added));
            *removed = only.apply(std::mem::take(removed));
        }
        narrowed
    }

    /// Whether it has news to report: a change, a new picture, or, without a
    /// "changes" filter, any account at all.
    pub fn has_news(&self) -> bool {
        match (&self.changes, &self.picture) {
            (_, Some(picture)) => picture.new,
            (Some(changes), None) => !changes.is_empty(),
            (None, None) => !self.accounts.is_empty(),
        }
    }
}

/// The question every list of an action asks: the monitor's, so an
/// automation spends what `snob watch` spends.
fn query(target: Option<String>, yes: bool) -> ListQuery {
    ListQuery {
        target,
        yes,
        refresh: false,
        cache: false,
        max_age: lists::DEFAULT_MAX_AGE,
        no_resume: false,
        max_pages: None,
        over_budget: Some(snob_ig::pager::OverBudget::Pause),
        walk_at_most_every: Some(lists::DEFAULT_MAX_AGE),
    }
}

/// Reads what `planned` asks for, as `app`'s viewer, for the automation
/// `automation`. Lists and posts are the monitor's (`monitor::tick`),
/// refused here.
pub async fn read(app: &mut Acting, automation: &str, planned: &Planned) -> Result<Found> {
    let username = planned
        .account
        .name()
        .map(|name| lists::target::clean(name).to_string());
    let yes = planned.account.consent.is_some();
    let mut stored_since = None;
    let mut picture = None;
    let found = match &planned.what {
        Read::Lists | Read::Posts { .. } => {
            return Err(anyhow!("lists and posts are read by the monitor's tick"));
        }
        Read::Unfollowers => {
            let (accounts, since) = crossed(
                app,
                &query(username.clone(), yes),
                sets::Crossing::Unfollowers,
            )
            .await?;
            stored_since = since;
            accounts
        }
        Read::Fans => {
            let (accounts, since) =
                crossed(app, &query(username.clone(), yes), sets::Crossing::Fans).await?;
            stored_since = since;
            accounts
        }
        Read::Friends => {
            let (accounts, since) =
                crossed(app, &query(username.clone(), yes), sets::Crossing::Friends).await?;
            stored_since = since;
            accounts
        }
        Read::FriendsInCommon => {
            let name = username.clone().ok_or_else(about_another)?;
            let (their_friends, theirs) =
                crossed(app, &query(Some(name), yes), sets::Crossing::Friends).await?;
            let (my_friends, mine) =
                crossed(app, &query(None, false), sets::Crossing::Friends).await?;
            stored_since = theirs.into_iter().chain(mine).min();
            sets::intersection(&their_friends, &my_friends)
        }
        Read::KnownFollowers => {
            let name = username.clone().ok_or_else(about_another)?;
            known_followers(app, &name).await?
        }
        Read::Picture { save_to } => {
            picture = Some(save_picture(app, username.as_deref(), save_to.as_ref()).await?);
            Vec::new()
        }
    };
    let total = found.len();
    let members: Vec<Pk> = found.iter().map(|user| user.pk).collect();
    let changes = if planned.changes && planned.what.finds_accounts() {
        Some(changes_since(
            app,
            automation,
            planned.node,
            &found,
            &planned.only,
        )?)
    } else {
        None
    };
    let accounts = planned.only.apply(found);
    Ok(Found {
        node: planned.node,
        what: planned.what.clone(),
        username,
        accounts,
        total,
        members,
        changes,
        stored_since,
        picture,
    })
}

fn about_another() -> anyhow::Error {
    anyhow!("this action is about another account, and names none")
}

/// Both lists of an account, crossed through [`lists::cross::cross`] and
/// refused unless both were read whole: the crossing result, and when they were
/// read when not in this run.
async fn crossed(
    app: &mut Acting,
    query: &ListQuery,
    crossing: sets::Crossing,
) -> Result<(Vec<User>, Option<Epoch>)> {
    let outcome = lists::cross::cross(app, query, crossing, async |app, query, kind| {
        lists::list(app, query, kind).await
    })
    .await;
    app.progress().finish();
    let crossed = match outcome {
        Ok(crossed) => crossed,
        Err(e) => match e.downcast::<lists::cross::Incomplete>() {
            Ok(incomplete) => return Err(incomplete_error(incomplete.kind, &incomplete.outcome)),
            Err(other) => return Err(other),
        },
    };
    if !crossed.base_outcome.is_complete() {
        return Err(incomplete_error(crossing.base(), &crossed.base_outcome));
    }
    let since = [&crossed.against_outcome, &crossed.base_outcome]
        .iter()
        .filter(|outcome| !matches!(outcome.provenance, Provenance::Walked))
        .map(|outcome| outcome.taken_at)
        .min();
    Ok((crossed.result, since))
}

/// Refuses a list that was not read whole: crossed, every account missing
/// from it would be reported as what it is not.
fn incomplete_error(kind: ListKind, outcome: &ListOutcome) -> anyhow::Error {
    let why = match outcome.limited {
        Some(_) => crate::foundations::sentences::LIMITED_BY_INSTAGRAM,
        None => outcome.reason.as_str(),
    };
    outcome
        .refusal(format!(
            "the {} list was not read whole ({why}), so it is not crossed with the other",
            kind.as_str(),
        ))
        .into()
}

/// The people you follow who follow `name`, as its page's "Followed by"
/// lists them: its profile, then the mutual list a page at a time.
async fn known_followers(app: &mut Acting, name: &str) -> Result<Vec<User>> {
    if let Some(held) = app.held()? {
        return Err(crate::foundations::sentences::refuse_held(
            &held,
            "nothing can be sent",
        ));
    }
    let known = lists::target::known_pk(app, name)?;
    let info = app.profile_named(name, known).await?;
    let count = info.mutual.as_ref().map_or(0, |mutual| mutual.count);
    let mutual =
        crate::actions::profile::mutuals(app, info.id, &info.username, count, Vec::new()).await?;
    Ok(mutual.people)
}

/// The account's profile picture, at the best size the web serves, saved in
/// `save_to` as `<name>-<digest>`: a picture already there is not new.
async fn save_picture(
    app: &mut Acting,
    name: Option<&str>,
    save_to: Option<&PathBuf>,
) -> Result<SavedPicture> {
    if let Some(held) = app.held()? {
        return Err(crate::foundations::sentences::refuse_held(
            &held,
            "nothing can be sent",
        ));
    }
    let (typed, known) = match name {
        Some(name) => (name.to_string(), lists::target::known_pk(app, name)?),
        None => {
            let own = match app.viewer().username.clone() {
                Some(own) => own,
                None => app
                    .client()
                    .resolve_username(app.viewer().pk)
                    .await?
                    .ok_or_else(|| anyhow!("your account's name is not known"))?,
            };
            (own, Some(app.viewer().pk))
        }
    };
    let info = app.profile_named(&typed, known).await?;
    let picture = crate::actions::profile::picture_of(app, info).await?;
    let Some(dir) = save_to else {
        return Ok(SavedPicture {
            path: None,
            new: false,
        });
    };
    let stem = format!(
        "{}-{}",
        snob_core::model::printable(&picture.username),
        crate::actions::media::short_digest(&picture.bytes)
    );
    crate::platform::files::usable_stem(&stem)?;
    let path = dir.join(format!("{stem}.{}", picture.extension()));
    if path.exists() {
        return Ok(SavedPicture {
            path: Some(path),
            new: false,
        });
    }
    std::fs::create_dir_all(dir)?;
    let mut file = crate::platform::files::create_new(&path)?;
    std::io::Write::write_all(&mut file, &picture.bytes)?;
    file.sync_all()?;
    Ok(SavedPicture {
        path: Some(path),
        new: true,
    })
}

/// What came and went among everything an action found since the mark the
/// last run left, then what `only` lets through of it.
fn changes_since(
    app: &Acting,
    automation: &str,
    node: u32,
    found: &[User],
    only: &Filters,
) -> Result<Changes> {
    let conn = app.db().conn();
    let Some(mark) = automation_marks::get(conn, automation, node)? else {
        return Ok(Changes::Baseline);
    };
    let (added, removed) = came_and_went(&mark.members, found);
    let removed = removed
        .into_iter()
        .map(|pk| -> Result<User> {
            Ok(users::find(conn, pk)?.unwrap_or_else(|| User::named(pk, String::new())))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Changes::Since {
        since: mark.taken_at,
        added: only.apply(added),
        removed: only.apply(removed),
    })
}

/// Who of `found` is not in `marked`, and who of `marked` is not in `found`.
fn came_and_went(marked: &[Pk], found: &[User]) -> (Vec<User>, Vec<Pk>) {
    let before: HashSet<Pk> = marked.iter().copied().collect();
    let now: HashSet<Pk> = found.iter().map(|user| user.pk).collect();
    let added = found
        .iter()
        .filter(|user| !before.contains(&user.pk))
        .cloned()
        .collect();
    let removed = marked
        .iter()
        .filter(|pk| !now.contains(pk))
        .copied()
        .collect();
    (added, removed)
}

/// Moves the mark of what `found` found to now, once its report is made:
/// the next run compares against it. Nothing for an action with no
/// "changes" filter.
pub fn commit(app: &Acting, automation: &str, found: &Found, at: Epoch) -> Result<()> {
    if found.changes.is_none() {
        return Ok(());
    }
    automation_marks::set(app.db().conn(), automation, found.node, at, &found.members)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::automation::Only;

    fn user(pk: u64, private: bool) -> User {
        User {
            is_private: Some(private),
            ..User::named(Pk::new(pk), format!("u{pk}"))
        }
    }

    /// Under "public", an account that turns private has not gone: who came
    /// and went is worked out over everything found, filtered after.
    #[test]
    fn an_account_a_filter_now_hides_has_not_gone() {
        let marked = [Pk::new(1), Pk::new(2)];
        let found = [user(1, false), user(2, true), user(3, false)];
        let (added, removed) = came_and_went(&marked, &found);
        let added = Filters::new([Only::Changes, Only::Public]).apply(added);
        assert_eq!(
            added.iter().map(|user| user.pk.get()).collect::<Vec<_>>(),
            [3]
        );
        assert!(removed.is_empty(), "2 is still there, only private now");
    }

    #[test]
    fn an_output_whose_way_filters_more_is_told_less() {
        let found = Found {
            node: 2,
            what: Read::Fans,
            username: None,
            accounts: vec![user(1, false), user(2, true)],
            total: 2,
            members: vec![Pk::new(1), Pk::new(2)],
            changes: Some(Changes::Since {
                since: Epoch::new(1),
                added: vec![user(1, false), user(2, true)],
                removed: vec![user(3, true)],
            }),
            stored_since: None,
            picture: None,
        };
        let private = found.narrowed(&Filters::new([Only::Private]));
        assert_eq!(private.accounts.len(), 1);
        assert_eq!(private.total, 2, "what it found before the filters");
        let Some(Changes::Since { added, removed, .. }) = &private.changes else {
            panic!("changes");
        };
        assert_eq!((added.len(), removed.len()), (1, 1));
        let public = found.narrowed(&Filters::new([Only::Public]));
        assert!(public.has_news());
        assert!(!found.narrowed(&Filters::new([Only::Verified])).has_news());
    }
}
