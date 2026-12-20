use std::collections::HashSet;
use std::path::PathBuf;

use crate::store::db::{automation_marks, users};
use anyhow::{Result, anyhow};
use snob_core::automation::{Filters, Planned, Read};
use snob_core::model::{ListKind, User};
use snob_core::{Epoch, Pk, sets};

use crate::actions::lists::{self, ListOutcome, ListQuery, Provenance};
use crate::session::app::Acting;
use crate::store::paths::AppPaths;

#[derive(Debug, Clone)]
pub struct Found {
    pub node: u32,
    pub what: Read,
    pub username: Option<String>,
    pub accounts: Vec<User>,
    pub total: usize,
    pub members: Vec<Pk>,
    pub changes: Option<Changes>,
    pub stored_since: Option<Epoch>,
    pub picture: Option<SavedPicture>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changes {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPicture {
    pub path: Option<PathBuf>,
    pub new: bool,
}

impl Found {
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

    pub fn has_news(&self) -> bool {
        match (&self.changes, &self.picture) {
            (_, Some(picture)) => picture.new,
            (Some(changes), None) => !changes.is_empty(),
            (None, None) => !self.accounts.is_empty(),
        }
    }
}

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

pub async fn read(
    app: &mut Acting,
    paths: &AppPaths,
    automation: &str,
    planned: &Planned,
) -> Result<Found> {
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
            picture = Some(
                save_picture(
                    app,
                    (paths, automation, planned.node),
                    username.as_deref(),
                    save_to.as_ref(),
                )
                .await?,
            );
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

async fn save_picture(
    app: &mut Acting,
    library: (&AppPaths, &str, u32),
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
    let (paths, automation, node) = library;
    let (path, new) = super::results::keep_picture(
        paths,
        automation,
        node,
        name,
        &snob_core::model::printable(&picture.username),
        picture.extension(),
        &picture.bytes,
        save_to.map(PathBuf::as_path),
    )?;
    Ok(SavedPicture {
        path: Some(path),
        new,
    })
}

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
