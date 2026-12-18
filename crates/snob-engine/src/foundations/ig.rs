//! The values of Instagram's protocol a front may name, so it never depends
//! on `snob-ig`: never a client, a pacer or a page to send with
//! (`crates/snob-core/tests/fronts.rs`,
//! `the_engine_reexports_values_and_never_a_way_to_send`). The client is
//! there for other crates' tests alone, and the rest of `snob-ig` for the
//! `testing` seam.

pub use snob_ig::client::page::a_client_would_use_a_page;
pub use snob_ig::client::{Direction, ProfileTab};
pub use snob_ig::error::{IgError, Reaction};
pub use snob_ig::login::BrowserCookies;
pub use snob_ig::model::post::Media as PostMedia;
pub use snob_ig::model::{FriendshipStatus, WebProfileInfo};

/// The client another crate's test builds by hand and wires an app around
/// (`Acting::for_test_in_memory`).
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub use snob_ig::client::IgClient;

#[cfg(feature = "testing")]
pub use snob_ig::client::page::{
    Method, Page, PageError, PageFactory, PageRequest, send_every_request_from,
    use_the_page_off_instagram,
};
#[cfg(feature = "testing")]
pub use snob_ig::client::point_every_client_at;

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod allowlist {
    pub use snob_ig::allowlist::Operation;
}

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod client {
    pub use snob_ig::client::{Direction, IgClient, ProfileTab};

    pub mod page {
        pub use snob_ig::client::page::{
            Method, Page, PageError, PageFactory, PageRequest, a_client_would_use_a_page,
            send_every_request_from, use_the_page_off_instagram,
        };
    }
}

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod error {
    pub use snob_ig::error::{IgError, Reaction};
}

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod graphql {
    pub use snob_ig::graphql::{DocIds, Mutation, PROFILE_ROUTE};
}

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod pace {
    pub use snob_ig::pace::{CancelToken, Pacer};
}

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod page_values {
    pub use snob_ig::page_values::PageValues;
}

#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod web {
    pub use snob_ig::web::{Ask, Call, Told};
}
