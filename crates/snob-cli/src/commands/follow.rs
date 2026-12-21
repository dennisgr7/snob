use anyhow::Result;
use snob_core::doc::confirm::CardAction;
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_engine::api::{Document, Failure, Yes};

use crate::cli::FollowArgs;
use crate::ui;

pub use snob_engine::actions::writes::follow::Verb;

pub async fn run(args: FollowArgs, verb: Verb) -> Result<Outcome> {
    if args.dry_run {
        let action = match verb {
            Verb::Follow => CardAction::Follow,
            Verb::Unfollow => CardAction::Unfollow,
        };
        return rehearse(action, &args.target, args.output.json).await;
    }
    let request = snob_engine::api::writes::follow::Request {
        verb,
        target: args.target.clone(),
        pressed: false,
    };
    let followed = crate::case::try_run_with::<snob_engine::api::writes::Follow>(
        crate::front::who(),
        false,
        args.consent.yes.then_some(Yes::Person),
        request,
    )
    .await
    .map_err(|failure| in_advance(failure, &format!("{}ed", verb.present())))?;
    if args.output.json {
        crate::case::print_json(&followed)?;
    } else {
        if let Some(sentence) = followed.outcome.sentence(verb, &followed.target.username) {
            ui::info(&sentence);
        }
        if followed.as_stored.is_some()
            && let Some(message) = &followed.message
        {
            ui::info(message);
        }
    }
    Ok(followed.outcome())
}

pub(crate) async fn rehearse(action: CardAction, target: &str, json: bool) -> Result<Outcome> {
    let card = crate::case::run::<snob_engine::api::writes::Card>(
        snob_engine::api::writes::card::Request {
            action,
            target: Some(target.to_string()),
        },
        None,
    )
    .await?;
    if json {
        crate::case::print_json(&card)?;
        return Ok(Outcome::Ok);
    }
    let what = match (&card.account, &card.reel) {
        (Some(account), _) => {
            let username = format!("@{}", printable(&account.username));
            match account.name.as_deref().filter(|name| !name.is_empty()) {
                Some(name) => format!("{username} ({})", printable(name)),
                None => username,
            }
        }
        (None, Some(reel)) => format!("the reel {}", printable(&reel.code)),
        (None, None) => String::new(),
    };
    let verb = match action {
        CardAction::Follow => "follow",
        CardAction::Unfollow => "unfollow",
        CardAction::Like => "like",
        CardAction::Unlike => "unlike",
        CardAction::Logout => "log out",
        CardAction::Purge => "purge",
    };
    ui::say!("Would {verb} {what}. {}", card.effect);
    ui::info("Nothing was sent: this was a dry run.");
    Ok(Outcome::Ok)
}

pub(crate) fn in_advance(failure: Failure, past: &str) -> anyhow::Error {
    if failure.reason() == Some(snob_core::doc::error::Reason::ConsentRequired) {
        return snob_engine::foundations::sentences::refuse_unattended(
            format!("nothing was {past}: it needs confirmation"),
            "Pass -y to confirm in advance.".to_string(),
        );
    }
    failure.into_error()
}
