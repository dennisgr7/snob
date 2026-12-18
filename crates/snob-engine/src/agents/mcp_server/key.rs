//! The one key a client presents to reach `snob mcp` over the network, kept in
//! the system keyring (`secrets::Kind::McpKey`) or given in [`ENV`].
//!
//! **Only a key in snob's own form is taken**, from the keyring and from
//! [`ENV`] alike: [`PREFIX`] and 43 base64url characters that decode to
//! exactly 32 bytes ([`Key::parse`]). **Keyring only, by design**
//! (`SecretStore::save_secret` says why).

use std::ffi::OsStr;

use anyhow::Result;
use base64::Engine as _;
use snob_core::doc::mcp::KeyHeld;
use snob_core::secret::Secret;
use zeroize::Zeroize as _;

use crate::foundations::exit::ExitError;
use crate::local::secrets::{Kind, SecretStore, Stored};
use snob_core::outcome::Outcome;

/// The variable a server reads its key from instead of the keyring.
pub const ENV: &str = "SNOB_MCP_KEY";

/// What every key starts with, so that one found in a file or a log says
/// whose it is.
pub const PREFIX: &str = "snob_mcp_";

/// The random bytes in a key.
const BYTES: usize = 32;

/// The characters after [`PREFIX`]: 32 bytes in base64 without padding.
pub const ENCODED: usize = 43;

/// How much of the fingerprint is shown: 48 bits, enough to tell two keys
/// apart at a glance and far too few to search for one.
pub const FINGERPRINT: usize = 12;

/// A key in snob's form. The text is the key, as a client sends it.
pub struct Key(Secret);

/// Why a text is not a key.
#[derive(Debug, PartialEq, Eq)]
pub struct Malformed;

impl Key {
    /// The text, if it is a key in snob's form.
    pub fn parse(text: &str) -> Result<Self, Malformed> {
        let encoded = text.strip_prefix(PREFIX).ok_or(Malformed)?;
        if encoded.len() != ENCODED {
            return Err(Malformed);
        }
        let mut bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| Malformed)?;
        let length = bytes.len();
        bytes.zeroize();
        if length != BYTES {
            return Err(Malformed);
        }
        Ok(Self(Secret::new(text)))
    }

    /// A new key, from 256 random bits of the operating system's.
    pub fn generate() -> Result<Self> {
        let mut bytes = [0u8; BYTES];
        crate::platform::system::random::fill_random(&mut bytes)?;
        // Written straight into the text that becomes the key: an encoded
        // copy made on the way would be freed with the key still in it.
        let mut text = String::with_capacity(PREFIX.len() + ENCODED);
        text.push_str(PREFIX);
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode_string(bytes, &mut text);
        bytes.zeroize();
        Ok(Self(Secret::new(text)))
    }

    /// The key, as it is stored and sent.
    pub fn expose(&self) -> &str {
        self.0.expose()
    }

    /// The key as a [`Secret`], for a person to copy.
    pub fn secret(&self) -> Secret {
        self.0.clone()
    }

    /// The first characters of an HMAC under the key, to name it by where
    /// the key itself must not be shown.
    pub fn fingerprint(&self) -> String {
        let signed = snob_core::watch::sign::sign("fingerprint", &self.0);
        let hex = signed.strip_prefix("sha256=").unwrap_or(&signed);
        hex[..FINGERPRINT].to_string()
    }
}

/// Where the key a server would take came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// [`ENV`].
    Environment,
    Keyring,
}

impl Source {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Environment => ENV,
            Self::Keyring => "the system keyring",
        }
    }

    /// What to do with a key from here that may have been read, as a
    /// clause. **By where it came from**: `revoke` touches only the keyring,
    /// so for a key in [`ENV`] it would leave the one in force as it was.
    pub fn replace_it(self) -> &'static str {
        match self {
            Self::Keyring => "revoke the key (\"snob mcp key revoke\") and make a new one",
            Self::Environment => {
                "replace SNOB_MCP_KEY with a new key (\"snob mcp key new --env\", which \
                 leaves the keyring alone) wherever the server is started, and give the clients \
                 the new one"
            }
        }
    }

    pub fn held(self) -> KeyHeld {
        match self {
            Self::Environment => KeyHeld::Environment,
            Self::Keyring => KeyHeld::Keyring,
        }
    }
}

/// The key a server started now would take: [`ENV`] when it is set and not
/// empty, otherwise the keyring's. `None` is no key anywhere.
///
/// **A malformed key is refused, never passed over**: falling back to the
/// keyring past a variable somebody set on purpose would have the server
/// take a key they did not mean, and say nothing about it.
pub fn load(store: &SecretStore) -> Result<Option<(Key, Source)>> {
    match look(store)? {
        Looked::Found(key, source) => Ok(Some((key, source))),
        Looked::Nothing => Ok(None),
        Looked::NoKeyring => Err(no_keyring().into()),
    }
}

/// What [`look`] found.
pub enum Looked {
    Found(Key, Source),
    /// No key anywhere.
    Nothing,
    /// No key in [`ENV`], and no keyring to look in.
    NoKeyring,
}

/// [`load`], with a machine that has no keyring told apart from one that
/// has no key, and neither an error.
pub fn look(store: &SecretStore) -> Result<Looked> {
    if let Some(key) = from_env(std::env::var_os(ENV).as_deref())? {
        return Ok(Looked::Found(key, Source::Environment));
    }
    Ok(match from_store(store)? {
        InStore::Found(key) => Looked::Found(key, Source::Keyring),
        InStore::Nothing => Looked::Nothing,
        InStore::Unreachable => Looked::NoKeyring,
    })
}

/// The key in the variable's value, when there is one.
pub fn from_env(value: Option<&OsStr>) -> Result<Option<Key>> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    value
        .to_str()
        .and_then(|text| Key::parse(text).ok())
        .map(Some)
        .ok_or_else(|| {
            ExitError::new(
                Outcome::Error,
                format!("{ENV} is set to something that is not a key snob made"),
            )
            .with_hint(
                "set it to a key \"snob mcp key new\" printed, or unset it to use the keyring's",
            )
            .into()
        })
}

/// What the keyring holds.
pub enum InStore {
    Found(Key),
    Nothing,
    Unreachable,
}

pub fn from_store(store: &SecretStore) -> Result<InStore> {
    Ok(match store.load_secret(Kind::McpKey)? {
        Stored::Found(secret) => InStore::Found(Key::parse(secret.expose()).map_err(|_| {
            ExitError::new(
                Outcome::Error,
                "the MCP key in the system keyring is not one snob made",
            )
            .with_hint("replace it with \"snob mcp key new --force\"")
        })?),
        Stored::Nothing => InStore::Nothing,
        Stored::Unreachable => InStore::Unreachable,
    })
}

/// A machine with no keyring to keep the key in, said with the way past it.
pub fn no_keyring() -> ExitError {
    ExitError::new(
        Outcome::Error,
        "there is no system keyring on this machine to keep the MCP key in",
    )
    .with_hint(format!(
        "\"snob mcp key new\" prints a key it cannot keep; set {ENV} to it in the server's \
         environment"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key made here, in the form it is stored and sent.
    fn made() -> String {
        Key::generate().unwrap().expose().to_string()
    }

    /// A key that may have been read is told to be replaced where it came
    /// from: revoking touches only the keyring, and would leave a key from
    /// the environment in force.
    #[test]
    fn a_key_is_told_to_be_replaced_where_it_came_from() {
        assert!(Source::Keyring.replace_it().contains("snob mcp key revoke"));
        let environment = Source::Environment.replace_it();
        assert!(environment.contains(ENV), "{environment}");
        assert!(!environment.contains("revoke"), "{environment}");
        assert!(environment.contains("new --env"), "{environment}");
    }

    #[test]
    fn only_a_key_in_snobs_format_is_accepted() {
        let key = made();
        assert!(key.starts_with(PREFIX));
        assert_eq!(key.len(), PREFIX.len() + ENCODED);
        assert!(Key::parse(&key).is_ok());

        let zeros = format!("{PREFIX}{}", "A".repeat(ENCODED));
        assert!(
            Key::parse(&zeros).is_ok(),
            "32 zero bytes are still 32 bytes"
        );

        let encoded = &key[PREFIX.len()..];
        for refused in [
            String::new(),
            encoded.to_string(),
            format!("snob_mcp{encoded}"),
            format!("SNOB_MCP_{encoded}"),
            format!("{PREFIX}{}", &encoded[1..]),
            format!("{key}A"),
            format!("{key}\n"),
            format!(" {key}"),
            // Standard base64's characters are not base64url's.
            format!("{PREFIX}{}+", &encoded[1..]),
            format!("{PREFIX}{}/", &encoded[1..]),
            // Padded, which this form never is.
            format!("{PREFIX}{}=", &encoded[1..]),
            // 43 characters whose last two bits are not zero: the same 32
            // bytes as some other spelling, so not a spelling of its own.
            format!("{PREFIX}{}B", "A".repeat(ENCODED - 1)),
            // The right length, with a space no key has.
            format!("{PREFIX}{} ", &encoded[1..]),
        ] {
            assert!(
                Key::parse(&refused).is_err(),
                "{refused:?} was taken for a key"
            );
        }
    }

    #[test]
    fn two_keys_made_are_two_keys_with_two_fingerprints() {
        let (a, b) = (made(), made());
        assert_ne!(a, b);
        let (a, b) = (Key::parse(&a).unwrap(), Key::parse(&b).unwrap());
        assert_eq!(a.fingerprint().len(), FINGERPRINT);
        assert!(a.fingerprint().chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a.fingerprint(), b.fingerprint());
        assert_eq!(
            a.fingerprint(),
            Key::parse(a.expose()).unwrap().fingerprint(),
            "a fingerprint is the key's, not the moment's"
        );
        assert!(!a.expose().contains(&a.fingerprint()));
    }

    /// The variable is the key when it is set, an empty one is not set, and
    /// one set to anything else is refused rather than passed over, without
    /// saying what it was set to.
    #[test]
    fn the_environment_holds_a_key_or_is_refused() {
        assert!(from_env(None).unwrap().is_none());
        assert!(from_env(Some(OsStr::new(""))).unwrap().is_none());

        let key = made();
        let read = from_env(Some(OsStr::new(&key))).unwrap().unwrap();
        assert_eq!(read.expose(), key);

        let typo = format!("{key}x");
        let refused = from_env(Some(OsStr::new(&typo))).err().unwrap();
        let said = format!("{refused:#}");
        assert!(said.contains(ENV), "{said}");
        assert!(!said.contains(&key), "the value was repeated: {said}");
        assert_eq!(
            crate::foundations::exit::exit_code_for(&refused),
            Outcome::Error
        );
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        /// An environment variable or keyring value never panics `Key::parse`.
        #[test]
        fn parsing_a_key_never_panics_on_any_text(
            text in prop_oneof![
                any::<String>(),
                "snob_mcp_[A-Za-z0-9_=-]{0,60}",
            ],
        ) {
            let _ = Key::parse(&text);
        }
    }
}
