//! The tests of the window, in one binary: the app opened in process on a
//! scripted backend and a simulated system (`common`), and the player on the
//! simulated audio sink. One binary links the app once where each file made
//! a binary of its own and linked it again.
//!
//! **They share a process**, as the tests of one file always did: none sets
//! anything process-wide but counters, and each opens its own window on its
//! own `TestAppContext`. The tests on the engine (`engine.rs`,
//! `engine_reads.rs`) stay binaries of their own: each points every client
//! at its own fake Instagram, one sends through a page and the other does
//! not, and each starts the process's log, none of which can be undone or
//! set twice in a process.

#![cfg(feature = "testing")]

mod common;

mod account;
mod automation_flow;
mod automations;
mod clients;
mod glow;
mod home;
mod notices;
mod parts;
mod player;
mod post;
mod profile;
mod reels;
mod results;
mod scan;
mod settings;
mod stories;
mod telemetry;
mod ui;
