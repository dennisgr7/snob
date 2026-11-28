//! `jobs` and `watch automations`, against the jobs' tools and `snob_automations`.

use crate::client::Row;

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];
