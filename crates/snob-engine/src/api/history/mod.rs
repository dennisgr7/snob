pub mod changes;
pub mod scans;
pub mod snapshots;

pub use changes::Changes;
pub use scans::Scans;
pub use snapshots::Snapshots;

use snob_core::model::ListKind;

use crate::api::{Cx, Failure};
use crate::store::paths::AccountPaths;

fn account(cx: &Cx) -> Result<AccountPaths, Failure> {
    Ok(cx
        .account_paths()
        .ok_or_else(crate::foundations::sentences::no_session)?)
}

fn list_token<S: serde::Serializer>(
    list: &Option<ListKind>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&list.map(|kind| kind.as_str()), serializer)
}
