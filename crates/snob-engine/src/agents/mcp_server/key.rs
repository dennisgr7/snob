use std::ffi::OsStr;

use anyhow::Result;
use base64::Engine as _;
use snob_core::doc::mcp::KeyHeld;
use snob_core::secret::Secret;
use zeroize::Zeroize as _;

use crate::foundations::exit::ExitError;
use crate::local::secrets::{Kind, SecretStore, Stored};
use snob_core::outcome::Outcome;

pub const ENV: &str = "SNOB_MCP_KEY";

pub const PREFIX: &str = "snob_mcp_";

const BYTES: usize = 32;

pub const ENCODED: usize = 43;

pub const FINGERPRINT: usize = 12;

pub struct Key(Secret);

#[derive(Debug, PartialEq, Eq)]
pub struct Malformed;

impl Key {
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

    pub fn generate() -> Result<Self> {
        let mut bytes = [0u8; BYTES];
        crate::platform::system::random::fill_random(&mut bytes)?;
        let mut text = String::with_capacity(PREFIX.len() + ENCODED);
        text.push_str(PREFIX);
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode_string(bytes, &mut text);
        bytes.zeroize();
        Ok(Self(Secret::new(text)))
    }

    pub fn expose(&self) -> &str {
        self.0.expose()
    }

    pub fn secret(&self) -> Secret {
        self.0.clone()
    }

    pub fn fingerprint(&self) -> String {
        let signed = snob_core::watch::sign::sign("fingerprint", &self.0);
        let hex = signed.strip_prefix("sha256=").unwrap_or(&signed);
        hex[..FINGERPRINT].to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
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

pub fn load(store: &SecretStore) -> Result<Option<(Key, Source)>> {
    match look(store)? {
        Looked::Found(key, source) => Ok(Some((key, source))),
        Looked::Nothing => Ok(None),
        Looked::NoKeyring => Err(no_keyring().into()),
    }
}

pub enum Looked {
    Found(Key, Source),
    Nothing,
    NoKeyring,
}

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

    fn made() -> String {
        Key::generate().unwrap().expose().to_string()
    }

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
            format!("{PREFIX}{}+", &encoded[1..]),
            format!("{PREFIX}{}/", &encoded[1..]),
            format!("{PREFIX}{}=", &encoded[1..]),
            format!("{PREFIX}{}B", "A".repeat(ENCODED - 1)),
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
