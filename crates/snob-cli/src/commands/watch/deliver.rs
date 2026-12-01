//! `snob watch deliver`: send what the queue owes the webhook, now.
//!
//! **No request to Instagram, and no session.**

use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::automation::monitor::delivery::delivery_from;
use snob_engine::automation::monitor::run::{drain_all, owed_all, settle_all};
use snob_engine::automation::monitor::webhook;
use snob_engine::foundations::exit::ExitError;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::local::watch_config;
use snob_engine::platform::system::interrupt;

use crate::cli::WatchDeliverArgs;
use crate::ui;

use super::webhook_given;
use super::wire::deliver_json;

pub(super) async fn deliver(
    args: WatchDeliverArgs,
    secrets: SecretStore,
    paths: &AppPaths,
) -> Result<Outcome> {
    settle_all(paths);

    if args.delivery.heartbeat || args.delivery.webhook_format.is_some() {
        ui::warn(
            "--heartbeat and --webhook-format change what a run makes, and a delivery sends \
             what was made: they do nothing here",
        );
    }

    let configured = watch_config::load(paths)?;
    let Some(delivery) = delivery_from(
        &webhook_given(&args.delivery),
        configured.as_ref(),
        &secrets,
    )?
    else {
        return Err(ExitError::new(
            Outcome::Error,
            "there is no webhook, so there is nowhere to deliver to",
        )
        .with_hint("\"snob watch setup\" configures one, or pass --webhook <url>")
        .into());
    };
    let shown = webhook::shown(&delivery.destination);

    let cancel = interrupt::install();
    let tried = drain_all(paths, &cancel, &delivery, true).await;

    let left = owed_all(paths, &delivery.destination);

    if args.output.json {
        ui::say!(
            "{}",
            super::wire::json_line(&deliver_json(&shown, tried, &left))
        );
    }
    ui::info(&match (tried, left.waiting) {
        (0, 0) => format!("Nothing is owed to {shown}."),
        (tried, 0) => format!("{tried} owed report{} sent to {shown}.", plural(tried)),
        (tried, waiting) => format!(
            "{tried} owed report{} tried at {shown}; {waiting} still waiting{}.",
            plural(tried),
            if tried > 0 && !delivery.left_undelivered() {
                ", run it again for the next ones"
            } else {
                ""
            }
        ),
    });
    if left.elsewhere > 0 {
        ui::info(&format!(
            "{} more {} queued for another address, and only that address is sent {}.",
            left.elsewhere,
            if left.elsewhere == 1 { "is" } else { "are" },
            if left.elsewhere == 1 { "it" } else { "them" },
        ));
    }

    if cancel.is_canceled() {
        return Ok(Outcome::Interrupted);
    }
    if delivery.left_undelivered() {
        return Err(ExitError::new(
            Outcome::Error,
            "a report did not reach the webhook; it stays queued, unless it was given up on \
             as said above",
        )
        .with_reason("not_delivered")
        .into());
    }
    Ok(Outcome::Ok)
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}
