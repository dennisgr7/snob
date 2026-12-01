//! `snob changes`: who joined, left or was renamed between two stored captures
//! of a list, the use case `api::history::Changes`.
//!
//! **Sends nothing and writes nothing**: no request, so it answers in a
//! cooldown too, and no mark moved, so it is not the monitor and asking
//! twice gets one answer.

use anyhow::Result;
use snob_core::model::{ListKind, User};
use snob_engine::actions::history::{Compared, Missing, Pick};
use snob_engine::api::{self, Document as _};
use snob_engine::foundations::exit::ExitCode;
use snob_engine::foundations::sentences;

use crate::cli::{ChangesArgs, Format};
use crate::output::grid::{Grid, Value};
use crate::output::{self, Presentation, Rendered};

pub async fn run(args: ChangesArgs) -> Result<ExitCode> {
    let destination = args.output.path.as_deref();
    let format = output::effective_format(args.output.format, destination);
    output::check_destination(format, destination)?;

    let changed = crate::case::run::<api::history::Changes>(
        api::history::changes::Request {
            target: args.target.clone(),
            list: args.list.map(ListKind::from),
            pick: pick(&args, snob_core::clock::now()),
        },
        None,
    )
    .await?;
    let (whose, compared) = (&changed.account, &changed.compared);

    let rendered = match format {
        Format::Json => {
            let mut text = serde_json::to_string_pretty(&changed.to_json())?;
            text.push('\n');
            Rendered::Text(text)
        }
        other => grid(compared).render(other, Presentation::detect(destination))?,
    };
    output::write_rendered(&rendered, destination)?;
    for one in compared {
        crate::ui::info(&said(whose, one));
        if let Some(oldest) = &one.oldest_instead {
            crate::ui::warn(&format!(
                "no {} capture is that old; compared from the oldest one stored, of {}",
                one.kind,
                sentences::stored_on(oldest.taken_at.unwrap_or_default())
            ));
        }
    }
    Ok(ExitCode::Ok)
}

/// The two captures `--from`, `--to` and `--since` ask for.
fn pick(args: &ChangesArgs, now: snob_core::Epoch) -> Pick {
    match (args.from, args.to) {
        (Some(from), to) => Pick::Between { from, to },
        (None, Some(to)) => Pick::UpTo(to),
        (None, None) => args
            .since
            .as_ref()
            .map_or(Pick::Newest, |since| Pick::Since(since.at(now))),
    }
}

/// The sentence on standard error for one list.
fn said(whose: &str, one: &Compared) -> String {
    let Some((before, after)) = &one.between else {
        return match &one.alone {
            Some((capture, Missing::Later)) => format!(
                "{whose}'s {} list has no whole capture newer than the one of {} ({}), so \
                 there is nothing to compare it with yet; a later walk gives one.",
                one.kind,
                sentences::stored_on(capture.taken_at.unwrap_or_default()),
                capture.id,
            ),
            Some((capture, Missing::Earlier)) => format!(
                "{whose}'s {} list has no whole capture older than the one of {} ({}), so \
                 there is nothing to compare it with.",
                one.kind,
                sentences::stored_on(capture.taken_at.unwrap_or_default()),
                capture.id,
            ),
            None => format!(
                "{whose}'s {} list has fewer than two whole captures stored, so there is \
                 nothing to compare yet; a later walk gives one.",
                one.kind
            ),
        };
    };
    format!(
        "{whose}'s {}: {} gained, {} lost, {} renamed, between the capture of {} ({}) and the \
         one of {} ({}).",
        one.kind,
        one.diff.gained.len(),
        one.diff.lost.len(),
        one.renamed.len(),
        sentences::stored_on(before.taken_at.unwrap_or_default()),
        before.id,
        sentences::stored_on(after.taken_at.unwrap_or_default()),
        after.id,
    )
}

/// Every other format: one row per change.
fn grid(compared: &[Compared]) -> Grid {
    let mut rows = Vec::new();
    for one in compared {
        let Some((before, after)) = &one.between else {
            continue;
        };
        let ids = [
            Value::Number(before.id.max(0) as u64),
            Value::Number(after.id.max(0) as u64),
        ];
        let account = |change: &str, user: &User| {
            let mut row = vec![
                Value::Text(one.kind.as_str().into()),
                Value::Text(change.into()),
                Value::Number(user.pk.get()),
                Value::text(Some(&user.username)),
                Value::text(user.full_name.as_deref()),
                Value::Empty,
            ];
            row.extend(ids.clone());
            row
        };
        rows.extend(one.diff.gained.iter().map(|user| account("gained", user)));
        rows.extend(one.diff.lost.iter().map(|user| account("lost", user)));
        for rename in &one.renamed {
            let mut row = vec![
                Value::Text(one.kind.as_str().into()),
                Value::Text("renamed".into()),
                Value::Number(rename.pk.get()),
                Value::text(Some(&rename.to)),
                Value::Empty,
                Value::text(Some(&rename.from)),
            ];
            row.extend(ids.clone());
            rows.push(row);
        }
    }
    Grid {
        columns: vec![
            ("list", "List"),
            ("change", "Change"),
            ("pk", "Id"),
            ("username", "Username"),
            ("full_name", "Full name"),
            ("previous_username", "Was"),
            ("from_snapshot", "From"),
            ("to_snapshot", "To"),
        ],
        rows,
    }
}
