//! `snob likers LINK`: the accounts that liked a post, as many as Instagram
//! shows the web app, through the engine's use case `api::content::Likers`;
//! snob says it is a sample, beside the count when the owner did not hide it.
//!
//! **They are other people's accounts**, so the engine asks first, before
//! any request (docs/instagram.md, "Consent"): this hands it the terminal to
//! ask at and `-y`'s yes, and no terminal without `-y` is exit 130 with
//! nothing sent.

use anyhow::Result;
use snob_core::model::post::Likers;
use snob_engine::actions::posts;
use snob_engine::api::{AgentYes, Call, Failure, Yes};
use snob_engine::runtime::exit::{ExitCode, ExitError};
use snob_engine::runtime::paths::AccountPaths;
use snob_engine::runtime::secrets::SecretStore;
use snob_engine::runtime::sentences;

use crate::cli::{Format, LikersArgs};
use crate::commands::common;
use crate::output::Rendered;
use crate::ui;

pub async fn run(args: LikersArgs, _store: SecretStore, paths: &AccountPaths) -> Result<ExitCode> {
    // A destination that cannot hold the format must not cost a request.
    let destination = common::destination(&args.output)?;
    let request = snob_engine::api::content::likers::Request {
        link: args.link.clone(),
    };
    // No progress bar: two requests, the post and its likers.
    let call = Call {
        who: crate::front::who(),
        front: crate::front::front(false),
        yes: yes(&args, paths),
        by: crate::front::by(),
    };
    let likers = crate::front::engine()
        .run::<snob_engine::api::content::Likers>(call, request)
        .await
        .map_err(|failure| in_our_words(failure, &args.link))?;
    ui::info(&shown_line(&likers));

    let accounts: Vec<_> = likers
        .accounts
        .iter()
        .map(|liker| liker.account.clone())
        .collect();
    match destination.format() {
        Format::Json | Format::Ndjson => {
            let rows = likers
                .accounts
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()?;
            let mut text =
                crate::output::media::rows_or_envelope(rows, destination.format(), |_| {
                    snob_engine::api::Document::to_json(&likers)
                })?;
            if !text.is_empty() {
                text.push('\n');
            }
            destination.write_rendered(&Rendered::Text(text))?;
        }
        _ => destination.write(&accounts)?,
    }
    Ok(ExitCode::Ok)
}

/// The yes the run carries: `-y`'s, or, where `snob mcp` started this run
/// on a yes it obtained (`--confirmed-via`), that one, recorded as the
/// agent's act on this account.
fn yes(args: &LikersArgs, paths: &AccountPaths) -> Option<Yes> {
    if !args.consent.yes {
        return None;
    }
    Some(match args.agent.confirmed_via {
        Some(via) => Yes::Agent(AgentYes {
            via,
            client: args.agent.confirmed_for.clone(),
            writes_a_day: snob_engine::runtime::mcp_acts::WRITES_A_DAY,
            bound_to: paths.pk(),
        }),
        None => Yes::Person,
    })
}

/// The engine's refusal of a read nobody could confirm, and its no, in the
/// words this command has always said them, naming the post's code; every
/// other failure as the engine gave it.
fn in_our_words(failure: Failure, typed: &str) -> anyhow::Error {
    use snob_core::doc::error::Reason;
    let code = || {
        posts::likers::link(typed)
            .map(|link| link.code().to_string())
            .unwrap_or_else(|_| typed.to_string())
    };
    match failure.reason() {
        Some(Reason::ConsentRequired) => sentences::refuse_unattended(
            format!("reading the likers of {} needs confirmation", code()),
            "Pass -y to confirm in advance.".to_string(),
        ),
        Some(Reason::Declined) => ExitError::new(
            ExitCode::Interrupted,
            format!(
                "nothing was read: the likers of {} were not confirmed",
                code()
            ),
        )
        // As a list's question answered no (`sentences::refuse_declined`),
        // so a script tells it from a Ctrl+C, which shares the exit code.
        .with_reason("declined")
        .into(),
        _ => failure.into_error(),
    }
}

/// What standard error says about how much of the list this is.
fn shown_line(likers: &Likers) -> String {
    let shown = posts::grouped(likers.shown as u64);
    let accounts = if likers.shown == 1 {
        "account"
    } else {
        "accounts"
    };
    match likers.likes {
        _ if likers.complete => format!("all {shown} {accounts} that liked it"),
        Some(likes) => format!(
            "{shown} of the {} accounts that liked it: Instagram shows a sample, the accounts \
             you know first",
            posts::grouped(likes)
        ),
        None => format!(
            "{shown} {accounts} that liked it; the owner hid how many there are, and Instagram \
             shows a sample"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn likers(likes: Option<u64>, shown: usize) -> Likers {
        Likers {
            code: "DYflVZABgAL".into(),
            url: "https://www.instagram.com/p/DYflVZABgAL/".into(),
            likes,
            shown,
            complete: likes == Some(shown as u64),
            accounts: Vec::new(),
        }
    }

    #[test]
    fn the_likers_say_they_are_a_sample() {
        assert_eq!(
            shown_line(&likers(Some(603_328), 105)),
            "105 of the 603,328 accounts that liked it: Instagram shows a sample, the \
             accounts you know first"
        );
        assert_eq!(
            shown_line(&likers(Some(2), 2)),
            "all 2 accounts that liked it"
        );
    }

    #[test]
    fn hidden_counts_withhold_the_total() {
        let line = shown_line(&likers(None, 40));
        assert!(
            line.starts_with("40 accounts that liked it; the owner hid"),
            "{line}"
        );
        assert!(!line.contains(" of "), "{line}");
    }

    /// The engine's refusals, said as this command always said them: the
    /// exit and the reason are the engine's.
    #[test]
    fn a_read_nobody_confirmed_is_said_in_this_commands_words() {
        use snob_engine::runtime::exit;
        let link = "https://www.instagram.com/p/DYflVZABgAL/";
        let unattended = in_our_words(
            Failure::of(sentences::refuse_unattended(
                "likers needs a yes".into(),
                "Give the yes with the call.".into(),
            )),
            link,
        );
        assert_eq!(exit::from_chain(&unattended), Some(ExitCode::Interrupted));
        assert_eq!(
            unattended.to_string(),
            "reading the likers of DYflVZABgAL needs confirmation, and there is no terminal to \
             ask at. Pass -y to confirm in advance."
        );
        let declined = in_our_words(
            Failure::of(
                ExitError::new(ExitCode::Interrupted, "nothing was done")
                    .with_reason("declined")
                    .into(),
            ),
            link,
        );
        assert_eq!(exit::from_chain(&declined), Some(ExitCode::Interrupted));
        assert_eq!(
            declined
                .downcast_ref::<ExitError>()
                .and_then(ExitError::reason),
            Some("declined")
        );
        assert!(declined.to_string().contains("likers of DYflVZABgAL"));
    }
}
