use anyhow::Result;
use snob_core::doc::whoami::{Checked, NotChecked, Whoami};
use snob_core::outcome::Outcome;
use snob_engine::api;
use snob_engine::api::Document;
use snob_engine::foundations::exit::ExitError;

use crate::cli::WhoamiArgs;
use crate::report;

pub async fn run(args: WhoamiArgs) -> Result<Outcome> {
    let checked = crate::case::run::<api::accounts::Whoami>(
        api::accounts::whoami::Request {
            offline: args.offline,
        },
        None,
    )
    .await?;
    if args.output.json
        && let Some(error) = &checked.doc.error
    {
        return Err(refused(error));
    }
    tell(&checked);
    if args.output.json {
        crate::case::print_json(&checked)?;
    } else if checked.doc.not_checked != Some(NotChecked::NoSession) {
        crate::ui::say!("{}", describe(&checked.doc));
    }
    Ok(checked.outcome())
}

fn refused(error: &snob_core::doc::whoami::SessionError) -> anyhow::Error {
    let mut refused = ExitError::new(error.code, error.message.clone());
    if error.code == Outcome::NoSession {
        refused = refused.with_hint(LOG_IN);
    }
    if let Some(url) = &error.url {
        refused = refused.with_url(url.clone());
    }
    refused.into()
}

const LOG_IN: &str = "run \"snob login\"";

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
