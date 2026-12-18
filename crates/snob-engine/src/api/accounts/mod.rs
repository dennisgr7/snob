//! Who is signed in here, and signing in and out: the account's own actions.

// Named after its use case, as every file here is.
#[allow(clippy::module_inception)]
pub mod accounts;
pub mod purge;
pub mod sign_in;
pub mod sign_out;
pub mod status;
pub mod storage;
pub mod use_account;
pub mod whoami;

pub use accounts::Accounts;
pub use purge::Purge;
pub use sign_in::SignIn;
pub use sign_out::SignOut;
pub use status::Status;
pub use storage::Storage;
pub use use_account::UseAccount;
pub use whoami::Whoami;
