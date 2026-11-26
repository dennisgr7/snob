//! Safe credential-store facades and MCP key helpers.

use anyhow::Result;
use snob_core::secret::Secret;

pub use crate::store::secrets::{Backend, Kind, SecretStore, SecretsError, SessionStore, Stored};

/// Returns the stored MCP key state (`Found`, `Nothing`, or `Unreachable`).
pub fn mcp_key_stored(secrets: &SecretStore) -> Result<Stored, SecretsError> {
    secrets.load_secret(Kind::McpKey)
}

/// Returns whether an MCP key is currently present in the secret store.
pub fn has_mcp_key(secrets: &SecretStore) -> Result<bool, SecretsError> {
    Ok(matches!(
        secrets.load_secret(Kind::McpKey)?,
        Stored::Found(_)
    ))
}

/// Stores `key` under [`Kind::McpKey`].
pub fn save_mcp_key(secrets: &SecretStore, key: &str) -> Result<(), SecretsError> {
    secrets.save_secret(Kind::McpKey, &Secret::new(key))
}

/// Removes the stored MCP key, returning whether one existed.
pub fn revoke_mcp_key(secrets: &SecretStore) -> Result<bool, SecretsError> {
    let existed = matches!(secrets.load_secret(Kind::McpKey)?, Stored::Found(_));
    secrets.forget_secret(Kind::McpKey)?;
    Ok(existed)
}

/// Generates a new random `snob_mcp_` bearer key and stores it in `secrets`,
/// returning the stored key.
pub fn create_mcp_key(secrets: &SecretStore) -> Result<Secret> {
    use base64::Engine as _;
    use zeroize::Zeroize as _;

    let mut bytes = [0u8; 32];
    crate::platform::system::random::fill_random(&mut bytes)?;
    let mut text = String::with_capacity("snob_mcp_".len() + 43);
    text.push_str("snob_mcp_");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode_string(bytes, &mut text);
    bytes.zeroize();
    let secret = Secret::new(text);
    secrets.save_secret(Kind::McpKey, &secret)?;
    Ok(secret)
}
