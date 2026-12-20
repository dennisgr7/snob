use snob_core::{EpochMs, Pk};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    pub pk: Pk,
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub until_ms: EpochMs,
    pub braked: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConsentInAdvance {
    #[default]
    Flag,
    WatchConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    Walked,
    CounterVerified,
    Cooldown,
    PollFailed,
    CacheFlag,
    WalkedRecently,
}

impl Provenance {
    pub fn describes_now(self) -> bool {
        matches!(self, Self::Walked | Self::CounterVerified)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Walked => "walked",
            Self::CounterVerified => "stored_unchanged",
            Self::Cooldown => "stored_in_cooldown",
            Self::PollFailed => "stored_after_failed_poll",
            Self::CacheFlag => "stored",
            Self::WalkedRecently => "stored_walked_recently",
        }
    }
}
