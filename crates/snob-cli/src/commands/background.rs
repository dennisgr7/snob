use std::io::IsTerminal;
use std::time::Duration;

use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::actions::lists as engine;
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;

use crate::cli::{Cli, JobStartArgs, ListArgs};
use crate::ui;

pub async fn run(
    cli: &Cli,
    command: &'static str,
    args: &ListArgs,
    store: &SecretStore,
    account: &AccountPaths,
) -> Result<Outcome> {
    {
        let mut app = super::common::open(&args.walk, &store.session_of(account), account)?;
        engine::ask_consent_with(&mut app, &engine::ListQuery::from(args), ui::can_be_asked())
            .await?;
    }

    let start = JobStartArgs {
        wait: Duration::ZERO,
        tool: None,
        arguments: None,
        started_by: None,
        check: false,
        command: job_command(command, args),
    };
    let Some(record) = crate::jobs::start::start(cli, &start, store, account).await? else {
        return Ok(Outcome::Interrupted);
    };

    if !std::io::stdout().is_terminal() {
        ui::say!("{}", serde_json::to_string(&record)?);
        return Ok(Outcome::Ok);
    }
    let id = record["job_id"].as_str().unwrap_or_default();
    ui::say!(
        "{} {id}.",
        if record["reused"] == true {
            "That walk is already running, as job"
        } else {
            "Started job"
        }
    );
    ui::say!(
        "\"snob jobs show {id}\" says how far it is and, once it ends, what it found; \
         \"snob jobs cancel {id}\" stops it, keeping what it read."
    );
    Ok(Outcome::Ok)
}

fn job_command(command: &str, args: &ListArgs) -> Vec<String> {
    let attributes = |given: &[crate::cli::Attr]| -> Vec<snob_core::filters::Attribute> {
        given
            .iter()
            .copied()
            .map(super::common::attribute)
            .collect()
    };
    let hide = attributes(&args.filter.hide);
    let only = attributes(&args.filter.only);
    snob_engine::jobs::line::build(
        command,
        &snob_engine::jobs::line::Wanted {
            target: args.target.as_deref(),
            yes: args.target.is_some() || args.walk.consent.yes,
            hide: &hide,
            only: &only,
            delivery: snob_engine::jobs::line::Delivery::AsTyped,
            refresh: args.walk.refresh,
            offline: args.walk.offline,
            max_age: (args.walk.max_age != engine::DEFAULT_MAX_AGE).then_some(args.walk.max_age),
            limit: args.limit,
            max_pages: args.walk.max_pages,
            same_day: args.walk.same_day,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn list_args(line: &[&str]) -> ListArgs {
        match Cli::try_parse_from(line).unwrap().command {
            crate::cli::Command::Followers(args) => args,
            _ => panic!("not followers"),
        }
    }

    #[test]
    fn the_job_runs_the_walk_that_was_typed_with_the_yes_that_was_given() {
        let args = list_args(&[
            "snob",
            "followers",
            "someone",
            "--background",
            "--refresh",
            "--max-age",
            "1h",
            "--hide",
            "verified",
            "--only",
            "no-pfp",
            "--limit",
            "5",
            "--same-day",
        ]);
        let line = job_command("followers", &args);
        assert_eq!(
            line,
            [
                "followers",
                "someone",
                "-y",
                "--hide=verified",
                "--only=no-pfp",
                "--refresh",
                "--max-age=1h",
                "--limit=5",
                "--same-day"
            ]
        );
        assert!(crate::jobs::argv::check(&line).is_ok());

        let args = list_args(&[
            "snob",
            "followers",
            "--background",
            "--hide",
            "verified",
            "--hide",
            "no-pfp,verified",
            "--max-pages",
            "3",
            "--max-age",
            "24h",
        ]);
        let line = job_command("followers", &args);
        assert_eq!(
            line,
            ["followers", "--hide=verified,no-pfp", "--max-pages=3"]
        );
        let checked = crate::jobs::argv::check(&line).unwrap();
        assert_eq!(checked.line.max_pages, Some(3));
        assert_eq!(checked.walk.max_pages, Some(3));
    }

    #[test]
    fn a_flag_a_job_would_drop_is_refused_beside_background() {
        for flag in [&["-o", "out.csv"][..], &["--no-resume"], &["--dry-run"]] {
            let mut line = vec!["snob", "followers", "--background"];
            line.extend_from_slice(flag);
            assert!(Cli::try_parse_from(&line).is_err(), "{flag:?}");
        }
    }
}
