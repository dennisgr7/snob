//! `snob mcp key`: the one key a client presents to reach `snob mcp` over the
//! network, kept in the system keyring (`secrets::Kind::McpKey`).
//!
//! **Only a key in snob's own form is taken**, from the keyring and from
//! `SNOB_MCP_KEY` alike: `snob_mcp_` and 43 base64url characters that decode to
//! exactly 32 bytes ([`Key::parse`]).
//!
//! **Keyring only, by design** (`SecretStore::save_secret` says why).
//!
//! **The key is printed only to a terminal**, unless `--print` says otherwise
//! ([`may_print`]): an agent with a shell that ran `snob mcp key new` would
//! otherwise have the key in its transcript, and from there in its vendor's
//! logs.

use std::io::IsTerminal;

use anyhow::Result;
use snob_core::secret::Secret;
use snob_engine::local::secrets::{Kind, SecretStore, Stored};

use crate::args::{McpKeyCommand, McpKeyNewArgs, McpKeyShowArgs};
use crate::exit::ExitError;
use crate::ui;
use snob_core::outcome::Outcome;

pub use snob_engine::agents::mcp_server::key::{
    ENV, InStore, Key, Malformed, PREFIX, Source, from_env, from_store, load, no_keyring,
};

/// Whether the key may be printed: to a terminal, or anywhere with
/// `--print`.
fn may_print(print: bool, terminal: bool) -> bool {
    print || terminal
}

/// What `new` does, given what the keyring holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Keep a new key, replacing whatever was there.
    Keep,
    /// There is one, and `--force` was not given.
    Refuse,
    /// There is no keyring: make one, print it, keep nothing.
    PrintOnly,
}

fn plan(stored: &Stored, force: bool) -> Plan {
    match stored {
        Stored::Found(_) if !force => Plan::Refuse,
        Stored::Found(_) | Stored::Nothing => Plan::Keep,
        Stored::Unreachable => Plan::PrintOnly,
    }
}

pub fn run(command: &McpKeyCommand, store: &SecretStore) -> Result<Outcome> {
    match command {
        McpKeyCommand::New(args) => new(args, store),
        McpKeyCommand::Show(args) => show(args, store),
        McpKeyCommand::Revoke => revoke(store),
    }
}

fn new(args: &McpKeyNewArgs, store: &SecretStore) -> Result<Outcome> {
    let printable = may_print(args.print, std::io::stdout().is_terminal());
    if args.env {
        return for_the_environment(printable);
    }
    // Read before anything is drawn: whether there is one decides whether to go
    // on at all.
    let stored = store.load_secret(Kind::McpKey)?;
    let plan = plan(&stored, args.force);
    let replacing = matches!(stored, Stored::Found(_));
    drop(stored);
    match plan {
        Plan::Refuse => {
            return Err(ExitError::new(
                Outcome::Error,
                "there is already an MCP key in the system keyring",
            )
            .with_hint(
                "\"snob mcp key new --force\" replaces it, and every client given the old one \
                 stops working",
            )
            .into());
        }
        // Checked before a key is made, since this one would be kept nowhere.
        Plan::PrintOnly if !printable => {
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
        Plan::Keep | Plan::PrintOnly => {}
    }

    let key = Key::generate()?;
    if plan == Plan::Keep {
        store.save_secret(Kind::McpKey, &Secret::new(key.expose()))?;
    }
    if printable {
        ui::say!("{}", key.expose());
    }
    let fingerprint = key.fingerprint();
    match (plan, printable) {
        (Plan::Keep, true) => ui::info(&format!(
            "Kept in the system keyring, fingerprint {fingerprint}. Give it to the client; it is \
             not shown again, except by \"snob mcp key show --reveal\" in a terminal."
        )),
        (Plan::Keep, false) => ui::info(&format!(
            "Kept in the system keyring, fingerprint {fingerprint}, and not printed, since \
             standard output is not a terminal; \"snob mcp key show --reveal\" in a terminal \
             shows it."
        )),
        _ => ui::warn(&format!(
            "there is no system keyring on this machine, so this key, fingerprint \
             {fingerprint}, was kept nowhere; set {ENV} to it in the server's environment, and \
             only there"
        )),
    }
    if replacing && plan == Plan::Keep {
        ui::info("Every client given the old key stops working.");
    }
    environment_wins(plan == Plan::Keep);
    Ok(Outcome::Ok)
}

/// `new --env`: a key for [`ENV`], what replacing one taken from there
/// needs (`Source::replace_it`). **The keyring is left as it is**, a key it
/// holds included, since another server may be serving that one.
fn for_the_environment(printable: bool) -> Result<Outcome> {
    if !printable {
        return Err(ExitError::new(
            Outcome::Error,
            format!("a key for {ENV} is kept nowhere, and is printed only to a terminal"),
        )
        .with_hint("run it in a terminal, or with --print")
        .into());
    }
    let key = Key::generate()?;
    ui::say!("{}", key.expose());
    ui::info(&format!(
        "Kept nowhere, fingerprint {}; set {ENV} to it wherever the server is started, and \
         give it to the clients. The system keyring was not touched.",
        key.fingerprint()
    ));
    Ok(Outcome::Ok)
}

fn show(args: &McpKeyShowArgs, store: &SecretStore) -> Result<Outcome> {
    let printable = may_print(args.print, std::io::stdout().is_terminal());
    if args.reveal && !printable {
        return Err(ExitError::new(
            Outcome::Error,
            "the key is printed only to a terminal, and standard output is not one",
        )
        .with_hint("add --print to print it here anyway")
        .into());
    }
    let found = match from_env(std::env::var_os(ENV).as_deref())? {
        Some(key) => Some((key, Source::Environment)),
        None => match from_store(store)? {
            InStore::Found(key) => Some((key, Source::Keyring)),
            InStore::Nothing => None,
            InStore::Unreachable => {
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
        },
    };
    let Some((key, source)) = found else {
        if args.reveal {
            return Err(ExitError::new(Outcome::Error, "there is no MCP key")
                .with_hint("make one with \"snob mcp key new\"")
                .into());
        }
        ui::say!("There is no MCP key: none in the system keyring, and {ENV} is not set.");
        ui::info("hint: make one with \"snob mcp key new\"");
        return Ok(Outcome::Ok);
    };
    let described = format!(
        "The MCP key is read from {}, fingerprint {}.",
        source.describe(),
        key.fingerprint()
    );
    if args.reveal {
        // The key alone on standard output, so it can be handed on as it is.
        ui::say!("{}", key.expose());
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

fn revoke(store: &SecretStore) -> Result<Outcome> {
    match store.load_secret(Kind::McpKey)? {
        Stored::Found(secret) => {
            let fingerprint = Key::parse(secret.expose())
                .ok()
                .map(|key| key.fingerprint());
            drop(secret);
            store.forget_secret(Kind::McpKey)?;
            match fingerprint {
                Some(fingerprint) => ui::say!(
                    "The MCP key, fingerprint {fingerprint}, was removed from the system keyring."
                ),
                None => ui::say!("The MCP key was removed from the system keyring."),
            }
            ui::info(
                "A server already running keeps it until it is restarted; clients given it stop \
                 working once it is.",
            );
        }
        Stored::Nothing => ui::say!("There was no MCP key in the system keyring."),
        Stored::Unreachable => {
            ui::say!("There is no system keyring here, so there was no MCP key in one.");
        }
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

    /// A key made here, in the form it is stored and sent.
    fn made() -> String {
        Key::generate().unwrap().expose().to_string()
    }

    #[test]
    fn a_key_for_the_environment_is_printed_only_where_it_may_be() {
        let refused = for_the_environment(false).unwrap_err();
        assert_eq!(crate::exit::exit_code_for(&refused), Outcome::Error);
        assert!(refused.to_string().contains(ENV), "{refused}");
    }

    #[test]
    fn a_key_is_kept_only_where_there_is_room_for_it() {
        let found = Stored::Found(Secret::new(made()));
        assert_eq!(plan(&found, false), Plan::Refuse);
        assert_eq!(plan(&found, true), Plan::Keep);
        assert_eq!(plan(&Stored::Nothing, false), Plan::Keep);
        assert_eq!(plan(&Stored::Nothing, true), Plan::Keep);
        assert_eq!(plan(&Stored::Unreachable, false), Plan::PrintOnly);
    }

    #[test]
    fn the_key_is_printed_to_a_terminal_or_on_request() {
        assert!(may_print(false, true));
        assert!(may_print(true, false));
        assert!(may_print(true, true));
        assert!(!may_print(false, false));
    }
}
