//! A stored scan as snob hands it out: the JSON of `snob scans`, one object
//! for each account whose lists are stored here, the viewer's own first.
//!
//! **A reader sees the keys in alphabetical order, not the fields'**: the
//! document goes out through a `serde_json::Value`, whose map is sorted.

use serde::Serialize;

use crate::Pk;

/// One account's stored scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoredScan {
    pub account: ScannedAccount,
    /// The account the scans were read as.
    pub own: bool,
    /// The newest whole capture of each list, `None` for one never read whole.
    pub followers: Option<ListRead>,
    pub following: Option<ListRead>,
    /// The two were read at one moment, so they are crossed.
    pub one_moment: bool,
    /// The moment the two describe, in seconds since the epoch: when a scan
    /// or a crossing last read them as one (their counters unchanged since
    /// they were taken), else the later capture; `None` when they are not
    /// crossed.
    pub crossed_at: Option<i64>,
    /// Its five counts, with the account's own writes standing; `None` when
    /// the lists are not crossed.
    pub counts: Option<ScanCounts>,
    /// What moved since the scan before, between two scans only.
    pub changes: Option<ScanChanges>,
    /// Later walks of its lists that did not finish.
    pub unfinished: Vec<UnfinishedRead>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScannedAccount {
    pub pk: Pk,
    pub username: Option<String>,
}

/// A list's whole capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ListRead {
    /// Seconds since the epoch.
    pub taken_at: i64,
    pub count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanCounts {
    pub followers: usize,
    pub following: usize,
    pub friends: usize,
    pub fans: usize,
    pub unfollowers: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanChanges {
    pub followers: Moved,
    pub following: Moved,
}

/// How many came and went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Moved {
    pub gained: usize,
    pub lost: usize,
}

/// A walk that did not finish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnfinishedRead {
    /// `followers` or `following`.
    pub list: String,
    /// Seconds since the epoch: when it stopped, else when it began.
    pub taken_at: i64,
    /// How it stopped (`StopReason`), when known.
    pub stopped_by: Option<String>,
    /// Instagram said it shows only part of the list.
    pub limited: bool,
}
