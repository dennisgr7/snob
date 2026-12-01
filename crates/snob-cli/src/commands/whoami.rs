//! `snob whoami`: whose session is stored here, and whether Instagram still
//! takes it. **The engine's use case** (`api::accounts::Whoami`): this file
//! says what came back, on standard error, and prints the document or its
//! lines.

use anyhow::Result;
use snob_core::doc::whoami::{Checked, NotChecked, Whoami};
use snob_engine::api;
use snob_engine::api::Document;
use snob_engine::foundations::exit::ExitCode;

use crate::cli::WhoamiArgs;
use crate::report;

/// Reports on the session of the account this run acts as, if any account
/// is signed in at all.
pub async fn run(args: WhoamiArgs) -> Result<ExitCode> {
    let checked = crate::case::run::<api::accounts::Whoami>(
        api::accounts::whoami::Request {
            offline: args.offline,
        },
        None,
    )
    .await?;
    tell(&checked);
    if args.output.json {
        crate::case::print_json(&checked)?;
    } else if checked.doc.not_checked != Some(NotChecked::NoSession) {
        crate::ui::say!("{}", describe(&checked.doc));
    }
    Ok(checked.outcome())
}

/// What a person is told on standard error, so the JSON on standard output
/// stays parseable.
fn tell(checked: &Checked) {
    let doc = &checked.doc;
    match doc.not_checked {
        Some(NotChecked::NoSession) => eprintln!("No session stored. Run \"snob login\"."),
        Some(NotChecked::SignedOut) => {
            if let Some(error) = &doc.error {
                eprintln!("{}. Run \"snob login\".", report::opening(&error.message));
            }
        }
        _ => {}
    }
    if let Some(held) = &checked.held {
        eprintln!("{}, so the session was not checked.", report::opening(held));
    }
    if let Some(said) = &checked.said {
        eprintln!("The session is not responding: {said}");
    }
}

fn describe(doc: &Whoami) -> String {
    let mut lines = Vec::new();
    let pk = doc.pk.map(|pk| pk.to_string()).unwrap_or_default();
    match &doc.username {
        Some(name) => lines.push(format!("Account:  @{name} ({pk})")),
        None => lines.push(format!("Account:  {pk}")),
    }
    if let Some(origin) = doc.origin {
        lines.push(format!("Origin:   {origin}"));
    }
    lines.push(match doc.alive {
        _ if doc.not_checked == Some(NotChecked::SignedOut) => {
            "Status:   signed out on this computer".to_string()
        }
        Some(true) => "Status:   the session is responding".to_string(),
        Some(false) => "Status:   the session is NOT responding".to_string(),
        None => "Status:   not checked".to_string(),
    });
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines a person reads, from the document alone: the account, where
    /// its session came from, and what Instagram said, or why it was not
    /// asked.
    #[test]
    fn the_lines_are_read_off_the_document() {
        let alive = snob_core::doc::whoami::alive();
        assert_eq!(
            describe(&alive),
            "Account:  @me (42)\nOrigin:   browser\nStatus:   the session is responding"
        );
        let held = snob_core::doc::whoami::in_a_cooldown();
        assert!(describe(&held.doc).ends_with("Status:   not checked"));
        let gone = Whoami {
            alive: Some(false),
            not_checked: Some(NotChecked::SignedOut),
            origin: Some(snob_core::session::SessionOrigin::Paste),
            username: None,
            ..alive
        };
        assert_eq!(
            describe(&gone),
            "Account:  42\nOrigin:   manual paste\nStatus:   signed out on this computer"
        );
    }
}
