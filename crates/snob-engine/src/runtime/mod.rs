//! Runtime, accounts, sessions, `App`, host interfaces, caching, storage,
//! status, purge and safe value/config/path/secret/TLS/pacing facades, which
//! re-export values and never a way to send.

pub mod account;
pub mod app;
pub mod budget;
pub mod cache;
pub mod disk;
pub mod exit;
pub mod facts;
pub mod fs_security;
pub mod host;
pub mod ig;
pub mod layout;
pub mod login;
pub mod logout;
pub mod mcp_acts;
pub mod mcp_server;
pub mod pace;
pub mod pager;
pub mod paths;
pub mod purge;
pub mod relay;
pub mod secrets;
pub mod sentences;
pub mod session;
pub mod shortcode;
pub mod status;
pub mod storage;
pub mod tls;
pub mod viewer;
pub mod watch_config;

pub use ig::{IgError, ProfileTab, Reaction};
pub use layout::{LayoutError, Settled, pending_layout, settle_layout};
pub use paths::{AccountPaths, AppPaths, JobId, PathError};
pub use secrets::{Backend, Kind, SecretStore, SecretsError, SessionStore, Stored};
pub use snob_ig::pace::CancelToken;
pub use tls::Trust;
pub use watch_config::{
    AccountConfig, ConsentConfig, PostsConfig, VideoQuality, WatchConfig, WebhookConfig,
    WebhookFormat,
};
