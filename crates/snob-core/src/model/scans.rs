use serde::Serialize;

use crate::Pk;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoredScan {
    pub account: ScannedAccount,
    pub own: bool,
    pub followers: Option<ListRead>,
    pub following: Option<ListRead>,
    pub one_moment: bool,
    pub crossed_at: Option<i64>,
    pub counts: Option<ScanCounts>,
    pub changes: Option<ScanChanges>,
    pub unfinished: Vec<UnfinishedRead>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScannedAccount {
    pub pk: Pk,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ListRead {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Moved {
    pub gained: usize,
    pub lost: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnfinishedRead {
    pub list: String,
    pub taken_at: i64,
    pub stopped_by: Option<String>,
    pub limited: bool,
}
