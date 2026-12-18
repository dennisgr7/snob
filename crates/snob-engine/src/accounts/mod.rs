//! The accounts of this computer coming and going: signing in (`login`, and
//! from another machine `relay`), whose session is stored and whether
//! Instagram still takes it (`session`), the card each keeps (`viewer`), what
//! `status` reports of one, and signing out of one or every one (`logout`,
//! `purge`).
//!
//! **What belongs here** changes or reports which accounts are signed in, as
//! a sequence of its own, never the work of one call acting as an account.

pub mod login;
pub mod logout;
pub mod purge;
pub mod relay;
pub mod session;
pub mod status;
pub mod viewer;
