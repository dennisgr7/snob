//! `snob mcp key`: the engine's use cases (`api::mcp::Key`, `api::mcp::KeyChange`)
//! and what the command line says of them.
//!
//! **The key is printed only to a terminal**, unless `--print` says otherwise
//! ([`may_print`]): an agent with a shell that ran `snob mcp key new` would
//! otherwise have the key in its transcript, and from there in its vendor's
//! logs. Everything else about the key, its form and where it is kept, is the
//! engine's (`agents::mcp_server::key`).

use std::io::IsTerminal;

use anyhow::Result;
use snob_core::doc::mcp::{KeyHeld, KeyringBefore, McpKeyChanged};
use snob_core::outcome::Outcome;
use snob_core::secret::Secret;
use snob_engine::agents::mcp_server::key::{ENV, Source, no_keyring};
use snob_engine::api;
use snob_engine::api::mcp::key_change::Request;
use snob_engine::foundations::exit::ExitError;

use crate::cli::{McpKeyCommand, McpKeyNewArgs, McpKeyShowArgs};
use crate::ui;

/// Whether the key may be printed: to a terminal, or anywhere with
/// `--print`.
fn may_print(print: bool, terminal: bool) -> bool {
    print || terminal
}

pub async fn run(command: &McpKeyCommand) -> Result<Outcome> {
    let terminal = std::io::stdout().is_terminal();
    match command {
        McpKeyCommand::New(args) => new(args, terminal).await,
        McpKeyCommand::Show(args) => show(args, terminal).await,
        McpKeyCommand::Revoke => revoke().await,
    }
}

async fn change(request: Request) -> Result<McpKeyChanged> {
    crate::case::run::<api::mcp::KeyChange>(request, None).await
}

async fn new(args: &McpKeyNewArgs, terminal: bool) -> Result<Outcome> {
    let printable = may_print(args.print, terminal);
    if args.env {
        return for_the_environment(printable).await;
    }
    let changed = change(Request::NewKeptIfPossible {
        replace: args.force,
    })
    .await?;
    let made = changed.made.as_ref().expect("a new key is made");
    let replacing = changed.before == KeyringBefore::Key;
    // Made and dropped: this one would be kept nowhere.
    if !changed.kept && !printable {
        return Err(ExitError::new(
            Outcome::Error,
            "there is no system keyring on this machine to keep the MCP key in, and the \
             key is printed only to a terminal",
        )
        .with_hint(format!(
            "run it in a terminal, or with --print, and set {ENV} to what it prints in the \
             server's environment"
        ))
        .into());
    }
    if printable {
        ui::say!("{}", made.expose());
    }
    let fingerprint = fingerprint_of(made);
    match (changed.kept, printable) {
        (true, true) => ui::info(&format!(
            "Kept in the system keyring, fingerprint {fingerprint}. Give it to the client; it is \
             not shown again, except by \"snob mcp key show --reveal\" in a terminal."
        )),
        (true, false) => ui::info(&format!(
            "Kept in the system keyring, fingerprint {fingerprint}, and not printed, since \
             standard output is not a terminal; \"snob mcp key show --reveal\" in a terminal \
             shows it."
        )),
        (false, _) => ui::warn(&format!(
            "there is no system keyring on this machine, so this key, fingerprint \
             {fingerprint}, was kept nowhere; set {ENV} to it in the server's environment, and \
             only there"
        )),
    }
    if replacing && changed.kept {
        ui::info("Every client given the old key stops working.");
    }
    environment_wins(changed.kept);
    Ok(Outcome::Ok)
}

/// The fingerprint of the key made: the document's `key` is the one in force,
/// which may be another.
fn fingerprint_of(made: &Secret) -> String {
    snob_engine::agents::mcp_server::key::Key::parse(made.expose())
        .map(|key| key.fingerprint())
        .unwrap_or_default()
}

/// `new --env`: a key for [`ENV`], what replacing one taken from there
/// needs (`Source::replace_it`). **The keyring is left as it is**, a key it
/// holds included, since another server may be serving that one.
async fn for_the_environment(printable: bool) -> Result<Outcome> {
    if !printable {
        return Err(ExitError::new(
            Outcome::Error,
            format!("a key for {ENV} is kept nowhere, and is printed only to a terminal"),
        )
        .with_hint("run it in a terminal, or with --print")
        .into());
    }
    let changed = change(Request::NewForEnvironment).await?;
    let made = changed.made.as_ref().expect("a new key is made");
    ui::say!("{}", made.expose());
    ui::info(&format!(
        "Kept nowhere, fingerprint {}; set {ENV} to it wherever the server is started, and \
         give it to the clients. The system keyring was not touched.",
        fingerprint_of(made)
    ));
    Ok(Outcome::Ok)
}

async fn show(args: &McpKeyShowArgs, terminal: bool) -> Result<Outcome> {
    let printable = may_print(args.print, terminal);
    if args.reveal && !printable {
        return Err(ExitError::new(
            Outcome::Error,
            "the key is printed only to a terminal, and standard output is not one",
        )
        .with_hint("add --print to print it here anyway")
        .into());
    }
    let told = crate::case::run::<api::mcp::Key>(api::mcp::key::Request, None).await?;
    let source = match told.held {
        KeyHeld::Environment => Source::Environment,
        KeyHeld::Keyring => Source::Keyring,
        KeyHeld::Unreadable => {
            let refused = no_keyring();
            if args.reveal {
                return Err(refused.into());
            }
            ui::say!("There is no system keyring here, and {ENV} is not set.");
            if let Some(hint) = refused.hint() {
                ui::info(&format!("hint: {hint}"));
            }
            return Ok(Outcome::Ok);
        }
        KeyHeld::Nowhere => {
            if args.reveal {
                return Err(ExitError::new(Outcome::Error, "there is no MCP key")
                    .with_hint("make one with \"snob mcp key new\"")
                    .into());
            }
            ui::say!("There is no MCP key: none in the system keyring, and {ENV} is not set.");
            ui::info("hint: make one with \"snob mcp key new\"");
            return Ok(Outcome::Ok);
        }
    };
    let described = format!(
        "The MCP key is read from {}, fingerprint {}.",
        source.describe(),
        told.fingerprint
    );
    if args.reveal {
        // The key alone on standard output, so it can be handed on as it is.
        ui::say!("{}", told.key.expose());
        ui::info(&described);
    } else {
        ui::say!("{described}");
    }
    if source == Source::Environment {
        ui::warn(&format!(
            "{ENV} is set here, and wherever it is set it is the key, whatever the system \
             keyring holds"
        ));
    }
    Ok(Outcome::Ok)
}

async fn revoke() -> Result<Outcome> {
    let changed = change(Request::Revoke).await?;
    match (changed.before, changed.was) {
        (KeyringBefore::Key, Some(fingerprint)) => {
            ui::say!("The MCP key, fingerprint {fingerprint}, was removed from the system keyring.")
        }
        (KeyringBefore::Key, None) => ui::say!("The MCP key was removed from the system keyring."),
        (KeyringBefore::Unreachable, _) => {
            ui::say!("There is no system keyring here, so there was no MCP key in one.");
        }
        _ => ui::say!("There was no MCP key in the system keyring."),
    }
    if changed.before == KeyringBefore::Key {
        ui::info(
            "A server already running keeps it until it is restarted; clients given it stop \
             working once it is.",
        );
    }
    environment_wins(true);
    Ok(Outcome::Ok)
}

/// Says that [`ENV`] overrides the keyring, when it is set here: a key kept
/// or removed there changes nothing for a server started with it.
fn environment_wins(about_the_keyring: bool) {
    let set = std::env::var_os(ENV).is_some_and(|value| !value.is_empty());
    if set && about_the_keyring {
        ui::warn(&format!(
            "{ENV} is set here, and a server started with it takes that key, whatever the \
             system keyring holds; unset it where the server is started"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_printed_to_a_terminal_or_on_request() {
        assert!(may_print(false, true));
        assert!(may_print(true, false));
        assert!(may_print(true, true));
        assert!(!may_print(false, false));
    }
}
