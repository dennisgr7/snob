//! Nothing: this crate is its manifest, the features every test build of the
//! workspace gives its dependencies.
//!
//! Every crate above `snob-core` names it under `[dev-dependencies]`, and no
//! build that ships links it (`layers.rs`). `xtask/src/features.rs` says what
//! it is for and fails when a changed dependency or feature left the manifest
//! stale; `cargo hakari generate` writes it again (`cargo install --locked
//! cargo-hakari@0.9.39`; its settings are `.config/hakari.toml`).
