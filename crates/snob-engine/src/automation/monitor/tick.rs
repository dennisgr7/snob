use anyhow::Result;
use snob_core::Pk;
use snob_core::model::{ListKind, StopReason};

use super::{
    Acting, ListOutcome, Outcome, PostsSkipped, Provenance, Skipped, TickList, TickPosts,
    TickReport, Watched, accounts, compare, store, target,
};

pub(super) fn refused_outcome(lists: &[TickList], posts: Option<PostsSkipped>) -> Outcome {
    let of_posts = match posts {
        Some(PostsSkipped::Cooldown) => Some(Outcome::RateLimited),
        Some(PostsSkipped::Incomplete(reason, said)) => {
            Some(said.unwrap_or_else(|| crate::foundations::exit::from_stop_reason(reason)))
        }
        _ => None,
    };
    lists
        .iter()
        .find_map(|list| match list.skipped {
            Some(Skipped::NobodyLooked(Provenance::Cooldown)) => Some(Outcome::RateLimited),
            Some(Skipped::Incomplete(reason, said)) => {
                Some(said.unwrap_or_else(|| crate::foundations::exit::from_stop_reason(reason)))
            }
            Some(Skipped::Limited(_)) => Some(crate::foundations::exit::from_stop_reason(
                StopReason::Truncated,
            )),
            _ => None,
        })
        .or(of_posts)
        .unwrap_or(Outcome::Error)
}

pub async fn tick(app: &mut Acting, watched: &Watched) -> Result<TickReport> {
    let args = watched.list_args();
    let before = app.client().pacer().spent();
    app.client().pacer().begin_action();

    let mut lists = Vec::new();
    let mut usable = Vec::new();
    let mut pk: Option<Pk> = None;

    let kinds: &[ListKind] = if watched.lists() {
        &[ListKind::Followers, ListKind::Following]
    } else {
        &[]
    };
    for &kind in kinds {
        let power_stop =
            !app.cancel().is_canceled() && app.stop_between_pages().is_some_and(|stop| stop());
        if app.cancel().is_canceled() || power_stop {
            if power_stop && !a_list_was_canceled(&lists) {
                app.warn(crate::foundations::sentences::BATTERY_CRITICAL_SKIP);
            }
            lists.push(TickList {
                kind,
                skipped: Some(Skipped::Incomplete(StopReason::Canceled, None)),
            });
            continue;
        }

        let outcome = match crate::actions::lists::list(app, &args, kind).await {
            Ok((_, outcome)) => outcome,
            Err(e) if crate::foundations::exit::from_chain(&e) == Some(Outcome::RateLimited) => {
                lists.push(TickList {
                    kind,
                    skipped: Some(Skipped::Incomplete(
                        StopReason::RateLimit,
                        Some(Outcome::RateLimited),
                    )),
                });
                continue;
            }
            Err(e) => return Err(e),
        };
        pk = Some(outcome.account_pk);

        let skipped = refusal(&outcome);
        if skipped.is_none() {
            usable.push((kind, outcome.snapshot_id));
        }
        lists.push(TickList { kind, skipped });
    }

    let after_lists = app.client().pacer().spent() > before;
    let battery_said = a_list_was_canceled(&lists);
    let looked_at_posts = super::posts::look(app, watched, after_lists, battery_said).await?;
    let posts_skipped = looked_at_posts.as_ref().and_then(|look| look.skipped);

    let pk = match (
        pk.or(looked_at_posts.as_ref().and_then(|look| look.pk)),
        watched.name(),
    ) {
        (Some(pk), _) => pk,
        (None, None) => app.viewer().pk,
        (None, Some(name)) => {
            let name = target::clean(name);
            accounts::find_pk_by_username(app.db().conn(), name)?.ok_or_else(|| {
                crate::foundations::sentences::refuse_nothing_looked_at(
                    name,
                    refused_outcome(&lists, posts_skipped),
                )
            })?
        }
    };

    let at = snob_core::clock::now();
    let head = store::history_head(app.db().conn())?;

    let mut compared = compare(app, pk, &usable, head)?;
    filter_what_changed(&mut compared.report, watched.only());
    let (tick_posts, read_posts, posts_commit) = match looked_at_posts {
        Some(look) => {
            compared.report.posts = look.report;
            (
                Some(TickPosts {
                    skipped: look.skipped,
                }),
                look.read,
                look.commit,
            )
        }
        None => (None, Vec::new(), None),
    };

    Ok(TickReport {
        viewer: app.viewer().clone(),
        report: compared.report,
        requests: app.client().pacer().spent().saturating_sub(before),
        lists,
        posts: tick_posts,
        timing: None,
        read_posts,
        posts_commit,
        committable: compared.marks,
        at,
        rename_cursor: compared.rename_cursor,
        renames_sent: compared.renames_sent,
    })
}

fn filter_what_changed(report: &mut super::WatchReport, only: &snob_core::automation::Filters) {
    if only.is_empty() {
        return;
    }
    for list in [report.followers.as_mut(), report.following.as_mut()]
        .into_iter()
        .flatten()
    {
        list.diff.gained = only.apply(std::mem::take(&mut list.diff.gained));
        list.diff.lost = only.apply(std::mem::take(&mut list.diff.lost));
    }
}

fn a_list_was_canceled(lists: &[TickList]) -> bool {
    lists.iter().any(|list| {
        matches!(
            list.skipped,
            Some(Skipped::Incomplete(StopReason::Canceled, _))
        )
    })
}

pub(super) fn refusal(outcome: &ListOutcome) -> Option<Skipped> {
    if !outcome.provenance.describes_now() {
        return Some(Skipped::NobodyLooked(outcome.provenance));
    }
    if let Some(limited) = outcome.limited {
        return Some(Skipped::Limited(limited));
    }
    if !outcome.is_complete() {
        return Some(Skipped::Incomplete(outcome.reason, outcome.stopped_by));
    }
    None
}
