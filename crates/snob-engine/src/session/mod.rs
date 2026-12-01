//! One account in use: the [`app::App`] every call that acts as an account
//! hangs off, which account that is (`account`), what it may still spend and
//! until when it is held (`budget`), and what it was last shown (`cache`).
//!
//! **What belongs here** lives as long as a call acting as one account, and
//! reaches Instagram or that account's database only through an `App`.

pub mod account;
pub mod app;
pub mod budget;
pub mod cache;
