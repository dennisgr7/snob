use anyhow::Result;
use snob_core::model::ListKind;
use snob_core::watch::{Basis, ListDiff, Rename};
use snob_core::{Epoch, Pk};

use super::{
    Acting, Compared, ListReport, Viewer, WatchReport, accounts, snapshots, store, target, users,
};

pub fn from_store(app: &Acting, typed: Option<&str>) -> Result<WatchReport> {
    Ok(look(app, typed)?.1.report)
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn record_from_store(app: &mut Acting, typed: Option<&str>) -> Result<WatchReport> {
    let (pk, compared) = look(app, typed)?;

    let (_, db, _) = app.parts();
    store::commit_report(
        db,
        pk,
        &compared.marks,
        snob_core::clock::now(),
        compared.rename_cursor,
        &compared.renames_sent,
        None,
        None,
    )?;

    Ok(compared.report)
}

fn look(app: &Acting, typed: Option<&str>) -> Result<(Pk, Compared)> {
    let (pk, username) = resolve(app, typed)?;

    let mut usable = Vec::new();
    for kind in [ListKind::Followers, ListKind::Following] {
        if let Some(latest) = snapshots::latest_complete(app.db().conn(), pk, kind)? {
            usable.push((kind, latest.id));
        }
    }

    let head = store::history_head(app.db().conn())?;
    let mut compared = compare(app, pk, &usable, head)?;
    compared.report.username = username;
    Ok((pk, compared))
}

pub(super) fn compare(
    app: &Acting,
    pk: Pk,
    usable: &[(ListKind, i64)],
    head: i64,
) -> Result<Compared> {
    let mut followers = None;
    let mut following = None;
    for &(kind, snapshot_id) in usable {
        let report = list_report(app, pk, kind, snapshot_id)?;
        match kind {
            ListKind::Followers => followers = report,
            ListKind::Following => following = report,
        }
    }

    let verified: Vec<&ListReport> = [followers.as_ref(), following.as_ref()]
        .into_iter()
        .flatten()
        .filter(|report| report.verified())
        .collect();

    let mut renamed: Vec<Rename> = Vec::new();
    let mut announcing: Vec<i64> = Vec::new();
    if !verified.is_empty() {
        let since = store::rename_cursor(app.db().conn(), pk)?;
        let already = store::renames_already_sent(app.db().conn(), pk)?;
        let mut seen = std::collections::HashSet::new();
        for report in &verified {
            for rename in
                store::renames_since(app.db().conn(), report.basis.mark_to(), since, head)?
            {
                if already.contains(&rename.history_id) {
                    continue;
                }
                if seen.insert(rename.pk) {
                    announcing.push(rename.history_id);
                    renamed.push(rename);
                }
            }
        }
    }

    let verified_kinds: Vec<ListKind> = verified.iter().map(|report| report.kind).collect();
    let marks: Vec<(ListKind, i64)> = [followers.as_ref(), following.as_ref()]
        .into_iter()
        .flatten()
        .map(|report| (report.kind, report.basis.mark_to()))
        .collect();

    let first_report = store::mark(app.db().conn(), pk, ListKind::Followers)?.is_none()
        && store::mark(app.db().conn(), pk, ListKind::Following)?.is_none();

    let mut every_list_accounted_for = true;
    for kind in [ListKind::Followers, ListKind::Following] {
        if verified_kinds.contains(&kind) {
            continue;
        }
        if !snapshots::any_capture(app.db().conn(), pk, kind)? {
            continue;
        }
        if first_report && marks.iter().any(|&(marked, _)| marked == kind) {
            continue;
        }
        every_list_accounted_for = false;
    }

    let covered = (!marks.is_empty() && every_list_accounted_for).then_some(head);

    Ok(Compared {
        report: WatchReport {
            account_pk: pk,
            username: users::name(app.db().conn(), pk)?,
            is_self: app.viewer().pk == pk,
            followers,
            following,
            renamed,
            posts: None,
        },
        marks,
        rename_cursor: covered,
        renames_sent: announcing,
    })
}

fn list_report(
    app: &Acting,
    pk: Pk,
    kind: ListKind,
    snapshot_id: i64,
) -> Result<Option<ListReport>> {
    let conn = app.db().conn();
    let Some(latest) = snapshots::find_usable(conn, snapshot_id)? else {
        return Ok(None);
    };

    let mark = store::mark(conn, pk, kind)?;
    let Some(basis) = Basis::decide(mark.and_then(|m| m.snapshot_id), Some(latest.id)) else {
        return Ok(None);
    };

    let diff = match basis {
        Basis::Baseline { .. } | Basis::Unchanged { .. } => ListDiff::default(),
        Basis::Compare { before, after } => {
            let moment = conn.unchecked_transaction()?;
            let Some(_) = snapshots::find_usable(&moment, before)? else {
                return Ok(None);
            };
            ListDiff::between(
                &snapshots::members(&moment, before)?,
                &snapshots::members(&moment, after)?,
            )
        }
    };

    Ok(Some(ListReport {
        kind,
        basis,
        since: mark.map(|m| m.compared_at),
        until: latest.taken_at.unwrap_or_default(),
        diff,
        total: latest.member_count as usize,
    }))
}

fn resolve(app: &Acting, typed: Option<&str>) -> Result<(Pk, Option<String>)> {
    let Some(typed) = typed else {
        let viewer = app.viewer();
        return Ok((viewer.pk, viewer.username.clone()));
    };

    let name = target::clean(typed);
    let Some(pk) = accounts::find_pk_by_username(app.db().conn(), name)? else {
        return Err(crate::foundations::sentences::refuse_never_walked(name));
    };

    Ok((pk, users::name(app.db().conn(), pk)?))
}

#[derive(Debug)]
pub struct Unreported {
    pub viewer: Viewer,
    pub report: WatchReport,
    pub at: Epoch,
}

pub fn unreported(app: &Acting, typed: Option<&str>) -> Result<Unreported> {
    Ok(Unreported {
        viewer: app.viewer().clone(),
        report: from_store(app, typed)?,
        at: snob_core::clock::now(),
    })
}

impl snob_core::doc::Document for Unreported {
    const NAME: &'static str = "watch_diff";

    fn to_json(&self) -> serde_json::Value {
        super::payload::stored_json(&self.viewer, &self.report, self.at)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    vec![(Unreported::NAME, populated().to_json())]
}

#[cfg(any(test, feature = "samples"))]
fn populated() -> Unreported {
    let user = |pk: u64, username: &str| snob_core::model::User {
        pk: Pk::new(pk),
        username: username.into(),
        full_name: Some(format!("Full {username}")),
        is_private: Some(false),
        is_verified: Some(true),
        pfp_url: None,
        pfp_anonymous: None,
        you_follow: Some(true),
        you_requested: Some(false),
    };
    Unreported {
        viewer: Viewer {
            pk: Pk::new(42),
            username: Some("me".into()),
        },
        report: WatchReport {
            account_pk: Pk::new(42),
            username: Some("me".into()),
            is_self: true,
            followers: Some(ListReport {
                kind: ListKind::Followers,
                basis: Basis::Compare {
                    before: 3,
                    after: 4,
                },
                since: Some(Epoch::new(1_000)),
                until: Epoch::new(2_000),
                diff: ListDiff {
                    gained: vec![user(1, "arrived"), user(3, "also_arrived")],
                    lost: vec![user(2, "left")],
                },
                total: 4,
            }),
            following: None,
            renamed: vec![Rename {
                pk: Pk::new(7),
                history_id: 7,
                from: "before".into(),
                to: "after".into(),
                at: Epoch::new(1_500),
            }],
            posts: None,
        },
        at: Epoch::new(1_700_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_populated_diff_serializes_to_the_contract_shape() {
        use snob_core::doc::Document as _;
        assert_eq!(samples().len(), 1);
        let mut body = populated().to_json();
        body["run"]["tool"]["version"] = serde_json::json!("0.0.0");
        insta::assert_snapshot!(
            Unreported::NAME,
            serde_json::to_string_pretty(&body).unwrap()
        );
    }
}
