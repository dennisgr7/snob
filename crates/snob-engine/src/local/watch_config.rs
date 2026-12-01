//! Safe `watch.toml` configuration facades (pure types/parsing from
//! `snob-core` plus disk load/write from `store::config`).

pub use crate::store::config::{
    AccountConfig, ConfigError, ConsentConfig, ParseError, PostsConfig, SCHEMA, VideoQuality,
    WatchConfig, WebhookConfig, WebhookFormat, load, parse, path, quote, template, write,
};
