//! The pace's numbers a front may show or wait by: never a pacer to send
//! with (`crates/snob-core/tests/fronts.rs`,
//! `the_engine_reexports_values_and_never_a_way_to_send`).

pub use snob_ig::pace::{
    ACCOUNTS_PER_PAGE, COMMENT_STEP_MS, PAGES_PER_SITTING, SITTING_PAUSE_MS, STEP_MS,
};

/// The pacer another crate's test builds a client with by hand.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub use snob_ig::pace::Pacer;
