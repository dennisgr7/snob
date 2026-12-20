pub use snob_ig::pace::{
    ACCOUNTS_PER_PAGE, COMMENT_STEP_MS, PAGES_PER_SITTING, SITTING_PAUSE_MS, STEP_MS,
};

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub use snob_ig::pace::Pacer;
