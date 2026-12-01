//! `snob snapshots`: the captures of an account's lists stored here, the
//! use case `api::history::Snapshots`.
//!
//! **Sends nothing and writes nothing.**

use anyhow::Result;
use snob_core::model::ListKind;
use snob_engine::actions::history::Listed;
use snob_engine::api::{self, Document as _};
use snob_engine::foundations::exit::ExitCode;

use crate::cli::{Format, SnapshotsArgs};
use crate::output::grid::{Grid, Value};
use crate::output::{self, Presentation, Rendered};

pub async fn run(args: SnapshotsArgs) -> Result<ExitCode> {
    let destination = args.output.path.as_deref();
    let format = output::effective_format(args.output.format, destination);
    output::check_destination(format, destination)?;

    let captures = crate::case::run::<api::history::Snapshots>(
        api::history::snapshots::Request {
            target: args.target.clone(),
            list: args.list.map(ListKind::from),
        },
        None,
    )
    .await?;
    let (whose, listed) = (&captures.account, &captures.listed);

    let rendered = match format {
        Format::Json => {
            let mut text = serde_json::to_string_pretty(&captures.to_json())?;
            text.push('\n');
            Rendered::Text(text)
        }
        other => grid(listed).render(other, Presentation::detect(destination))?,
    };
    output::write_rendered(&rendered, destination)?;
    crate::ui::info(&match listed.len() {
        0 => format!("No capture of {whose}'s lists is stored."),
        1 => format!("1 capture of {whose}'s lists is stored."),
        n => format!("{n} captures of {whose}'s lists are stored."),
    });
    Ok(ExitCode::Ok)
}

/// One row per capture, newest first.
fn grid(listed: &[Listed]) -> Grid {
    Grid {
        columns: vec![
            ("id", "Id"),
            ("list", "List"),
            ("taken_at", "Ended"),
            ("started_at", "Began"),
            ("source", "Source"),
            ("accounts", "Accounts"),
            ("declared", "Declared"),
            ("complete", "Whole"),
            ("stopped", "Stopped"),
            ("limited", "Limited"),
        ],
        rows: listed
            .iter()
            .map(|listed| {
                let snapshot = &listed.snapshot;
                vec![
                    Value::Number(snapshot.id.max(0) as u64),
                    Value::Text(snapshot.kind.as_str().to_string()),
                    snapshot.taken_at.map_or(Value::Empty, Value::Moment),
                    Value::Moment(snapshot.started_at),
                    Value::Text(listed.source.clone()),
                    Value::Number(snapshot.member_count),
                    snapshot.declared_count.map_or(Value::Empty, Value::Number),
                    Value::Flag(listed.complete),
                    Value::text(listed.stopped_by.as_deref()),
                    Value::Flag(listed.limited),
                ]
            })
            .collect(),
    }
}
