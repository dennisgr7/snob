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
    let mut line = vec![command.to_string()];
    if let Some(target) = &args.target {
        line.push(target.clone());
        line.push("-y".into());
    } else if args.walk.consent.yes {
        line.push("-y".into());
    }
    if args.walk.refresh {
        line.push("--refresh".into());
    }
    if args.walk.offline {
        line.push("--offline".into());
    }
    if args.walk.max_age != engine::DEFAULT_MAX_AGE {
        line.push(format!(
            "--max-age={}",
            snob_core::duration::format(args.walk.max_age)
        ));
    }
    if let Some(limit) = args.limit {
        line.push(format!("--limit={limit}"));
    }
    if let Some(pages) = args.walk.max_pages {
        line.push(format!("--max-pages={pages}"));
    }
    let attr_name = |attr: &crate::cli::Attr| match attr {
        crate::cli::Attr::Verified => "verified",
        crate::cli::Attr::Private => "private",
        crate::cli::Attr::NoPfp => "no-pfp",
    };
    for attr in &args.filter.hide {
        line.push(format!("--hide={}", attr_name(attr)));
    }
    for attr in &args.filter.only {
        line.push(format!("--only={}", attr_name(attr)));
    }
    if args.walk.same_day {
        line.push("--same-day".into());
    }
    line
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
                "--refresh",
                "--max-age=1h",
                "--limit=5",
                "--hide=verified",
                "--only=no-pfp",
                "--same-day"
            ]
        );
        assert!(crate::jobs::argv::check(&line).is_ok());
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
