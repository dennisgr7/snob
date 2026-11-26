//! File I/O for `watch.toml`: reading, writing under a private lock, and
//! wrapping pure `snob_core::watch::config` parsing errors alongside disk I/O
//! errors.

use std::path::PathBuf;

use super::fs_security::{create_private_dir, replace_private_alone};
use super::paths::{AppPaths, PathError};

pub use snob_core::automation::{VideoQuality, WebhookFormat};
pub use snob_core::watch::config::{
    AccountConfig, ConsentConfig, ParseError, PostsConfig, SCHEMA, WatchConfig, WebhookConfig,
    quote, template,
};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} could not be read: {message}")]
    Invalid { path: PathBuf, message: String },
    #[error(
        "{path} says it is schema {found}, and this version of snob understands up to {SCHEMA}.\n\
         It was probably written by a newer snob; update, or move that file aside."
    )]
    Unknown { path: PathBuf, found: u32 },
    #[error(transparent)]
    Paths(#[from] PathError),
}

impl From<ParseError> for ConfigError {
    fn from(error: ParseError) -> Self {
        match error {
            ParseError::Invalid { path, message } => Self::Invalid { path, message },
            ParseError::Unknown { path, found } => Self::Unknown { path, found },
        }
    }
}

/// Where the file lives.
pub fn path(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join("watch.toml")
}

/// Reads it, if it is there.
pub fn load(paths: &AppPaths) -> Result<Option<WatchConfig>, ConfigError> {
    let path = path(paths);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ConfigError::Read { path, source }),
    };
    parse(&text, &path).map(Some)
}

/// Parses `watch.toml` text, naming `path` in anything it complains about.
pub fn parse(text: &str, path: &std::path::Path) -> Result<WatchConfig, ConfigError> {
    Ok(snob_core::watch::config::parse(text, path)?)
}

/// Writes the file, creating the configuration directory if it is not there:
/// `AppPaths::ensure_dirs` leaves that directory to what writes there.
pub fn write(paths: &AppPaths, contents: &str) -> Result<PathBuf, ConfigError> {
    let path = path(paths);
    if let Some(parent) = path.parent() {
        // Private: this holds the webhook address, which for an n8n, Slack or
        // Discord hook *is* the credential, and the accounts being watched.
        create_private_dir(parent)?;
    }

    // One writer at a time: `watch setup` and the layout's move may both write.
    let temporary = path.with_extension("toml.new");
    replace_private_alone(&path, &temporary, contents.as_bytes())
        .map_err(|(path, source)| ConfigError::Write { path, source })?;
    Ok(path)
}
