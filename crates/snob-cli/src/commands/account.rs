//! `snob account`: the accounts signed in here, and the one a command acts as
//! when none is named. **The engine's use cases** (`api::accounts::Accounts`,
//! `api::accounts::UseAccount`): this file prints their documents or says
//! them.

use anyhow::Result;
use snob_core::doc::accounts::{AccountRow, Kept};
use snob_engine::api;
use snob_engine::foundations::exit::ExitCode;
use snob_engine::foundations::sentences;
use snob_engine::session::app::Viewer;

use crate::cli::{AccountCommand, AccountListArgs, AccountUseArgs};
use crate::ui;

/// Runs `account list` or `account use`.
pub async fn run(command: AccountCommand) -> Result<ExitCode> {
    match command {
        AccountCommand::List(args) => list(&args).await,
        AccountCommand::Use(args) => make_active(&args).await,
    }
}

async fn list(args: &AccountListArgs) -> Result<ExitCode> {
    let listed = crate::case::run::<api::accounts::Accounts>(
        api::accounts::accounts::Request::default(),
        None,
    )
    .await?;
    if let Some(viewer) = &listed.viewer {
        crate::front::act_as(Viewer {
            pk: viewer.pk,
            username: viewer.username.clone(),
        });
    }

    if args.output.json {
        crate::case::print_json(&listed)?;
    } else if listed.accounts.is_empty() {
        ui::say!("No account is signed in here. Run \"snob login\".");
    } else {
        ui::say!("{}", table(&listed.accounts));
    }
    Ok(ExitCode::Ok)
}

/// What it did on standard output, and a warning for each line after the
/// first of what a person is told (no session stored for it).
async fn make_active(args: &AccountUseArgs) -> Result<ExitCode> {
    let used = crate::case::run::<api::accounts::UseAccount>(
        api::accounts::use_account::Request {
            target: args.name.clone(),
        },
        None,
    )
    .await?;
    let mut lines = used.text.lines();
    if let Some(first) = lines.next() {
        ui::say!("{first}");
    }
    for warning in lines {
        ui::warn(warning);
    }
    Ok(ExitCode::Ok)
}

/// The accounts, one a line under a header, the active one marked `*`.
fn table(rows: &[AccountRow]) -> String {
    let lines: Vec<[String; 4]> = rows
        .iter()
        .map(|row| {
            [
                sentences::label(
                    row.pk,
                    Some(row.username.as_str()).filter(|name| !name.is_empty()),
                ),
                row.pk.to_string(),
                row.session.map_or("no session", Kept::as_str).to_string(),
                row.last_used
                    .map_or_else(|| "never".to_string(), sentences::dated),
            ]
        })
        .collect();
    let header = ["ACCOUNT", "ID", "SESSION", "LAST USED"].map(String::from);
    let widths: Vec<usize> = (0..3)
        .map(|column| {
            std::iter::once(&header)
                .chain(&lines)
                .map(|line| line[column].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let marks =
        std::iter::once(" ").chain(rows.iter().map(|row| if row.active { "*" } else { " " }));
    std::iter::once(&header)
        .chain(&lines)
        .zip(marks)
        .map(|(line, mark)| {
            format!(
                "{mark} {:<w0$}  {:<w1$}  {:<w2$}  {}",
                line[0],
                line[1],
                line[2],
                line[3],
                w0 = widths[0],
                w1 = widths[1],
                w2 = widths[2],
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_marks_the_active_account_and_says_what_is_missing() {
        let table = table(&snob_core::doc::accounts::listed().accounts);
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 3, "{table}");
        assert!(lines[0].starts_with("  ACCOUNT"), "{table}");
        assert!(lines[1].starts_with("* @me "), "{table}");
        assert!(lines[2].starts_with("  account 7 "), "{table}");
        assert!(lines[2].contains("no session") && lines[2].ends_with("never"));
        // The columns line up.
        let at = |line: &str| line.find("SESSION").or_else(|| line.find("file"));
        assert_eq!(at(lines[0]), at(lines[1]));
    }
}
