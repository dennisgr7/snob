//! `snob account`: the accounts signed in here, and the one a command acts as
//! when none is named.

use anyhow::Result;
use snob_core::Pk;
use snob_engine::runtime::account::{AccountRow, list_accounts, use_account};
use snob_engine::runtime::app::Viewer;
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::paths::AppPaths;
use snob_engine::runtime::secrets::SecretStore;
use snob_engine::runtime::sentences;

use crate::cli::{AccountCommand, AccountListArgs, AccountUseArgs};
use crate::ui;

/// Runs `account list` or `account use`.
pub fn run(
    command: AccountCommand,
    secrets: &SecretStore,
    paths: &AppPaths,
    flag: Option<&str>,
    env: Option<&str>,
) -> Result<ExitCode> {
    match command {
        AccountCommand::List(args) => list(&args, secrets, paths, flag, env),
        AccountCommand::Use(args) => make_active(&args, secrets, paths),
    }
}

fn list(
    args: &AccountListArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    flag: Option<&str>,
    env: Option<&str>,
) -> Result<ExitCode> {
    let listed = list_accounts(secrets, paths, flag, env)?;
    if let Some(viewer) = &listed.viewer {
        crate::front::act_as(viewer.clone());
    }

    if args.output.json {
        ui::say!(
            "{}",
            serde_json::to_string_pretty(&json(
                listed.active,
                &listed.accounts,
                listed.viewer.as_ref()
            ))?
        );
    } else if listed.accounts.is_empty() {
        ui::say!("No account is signed in here. Run \"snob login\".");
    } else {
        ui::say!("{}", table(&listed.accounts));
    }
    Ok(ExitCode::Ok)
}

fn make_active(args: &AccountUseArgs, secrets: &SecretStore, paths: &AppPaths) -> Result<ExitCode> {
    let used = use_account(&args.name, secrets, paths)?;

    let now = used.chosen.label();
    match used
        .previous
        .filter(|previous| previous.pk != used.chosen.pk)
    {
        Some(previous) => ui::say!("Active account: {now} (was {})", previous.label()),
        None => ui::say!("Active account: {now}"),
    }
    if !used.has_session {
        ui::warn(&format!(
            "{now} has no session stored here; sign in as it with \"snob login --account {}\"",
            used.chosen.pk
        ));
    }
    Ok(ExitCode::Ok)
}

/// The status object.
fn json(active: Option<Pk>, rows: &[AccountRow], viewer: Option<&Viewer>) -> serde_json::Value {
    serde_json::json!({
        "active": active,
        "accounts": rows
            .iter()
            .map(|row| serde_json::json!({
                "pk": row.pk,
                "username": row.username,
                "active": row.active,
                "session": row.session,
                "last_used": row.last_used,
            }))
            .collect::<Vec<_>>(),
        "viewer": viewer.map(Viewer::json),
    })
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
                row.session.unwrap_or("no session").to_string(),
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
    use snob_core::Epoch;

    fn rows() -> Vec<AccountRow> {
        vec![
            AccountRow {
                pk: Pk::new(42),
                username: "me".into(),
                active: true,
                session: Some("file"),
                last_used: Some(Epoch::new(1_790_000_000)),
            },
            AccountRow {
                pk: Pk::new(7),
                username: String::new(),
                active: false,
                session: None,
                last_used: None,
            },
        ]
    }

    #[test]
    fn the_table_marks_the_active_account_and_says_what_is_missing() {
        let table = table(&rows());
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

    #[test]
    fn the_object_names_the_active_account_and_the_viewer() {
        let viewer = Viewer {
            pk: Pk::new(42),
            username: Some("me".into()),
        };
        let said = json(Some(Pk::new(42)), &rows(), Some(&viewer));
        assert_eq!(said["active"], 42);
        assert_eq!(said["viewer"]["username"], "me");
        assert_eq!(said["accounts"][0]["session"], "file");
        assert_eq!(said["accounts"][0]["last_used"], 1_790_000_000);
        assert!(said["accounts"][1]["session"].is_null());
        assert!(said["accounts"][1]["last_used"].is_null());

        let nobody = json(None, &[], None);
        assert!(nobody["active"].is_null() && nobody["viewer"].is_null());
        assert_eq!(nobody["accounts"], serde_json::json!([]));
    }
}
