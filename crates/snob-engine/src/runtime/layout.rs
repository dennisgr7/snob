//! Safe single-account-to-per-account layout migration facades.

pub use crate::store::layout::{
    LayoutError, Settled, adopt, pending, pending as pending_layout, settle,
    settle as settle_layout, unadopt,
};

/// Test-only database fixture helpers for integration tests (`tests/layout.rs`)
/// so `store::db` and `rusqlite` stay private to `snob-engine`.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub mod testing {
    use std::path::Path;

    use snob_core::Pk;

    use crate::store::db::Store;

    /// An open SQLite handle held by a test to simulate contention without
    /// exposing `Store` or `rusqlite::Connection`.
    pub struct HeldConnection {
        _store: Option<Store>,
        _raw: Option<rusqlite::Connection>,
    }

    pub fn write_marker(path: &Path, marker: &str) {
        Store::open_at(path)
            .unwrap()
            .remember("marker", marker)
            .unwrap();
    }

    pub fn read_marker(path: &Path) -> Option<String> {
        Store::open_at(path).unwrap().remembered("marker").unwrap()
    }

    pub fn hold_reader_and_write_marker(path: &Path, marker: &str) -> HeldConnection {
        let writer = Store::open_at(path).unwrap();
        let reader = rusqlite::Connection::open(path).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let _: i64 = reader
            .query_row("SELECT count(*) FROM meta", [], |row| row.get(0))
            .unwrap();
        writer.remember("marker", marker).unwrap();
        HeldConnection {
            _store: Some(writer),
            _raw: Some(reader),
        }
    }

    pub fn hold_idle_connection(path: &Path) -> HeldConnection {
        let store = Store::open_at(path).unwrap();
        HeldConnection {
            _store: Some(store),
            _raw: None,
        }
    }

    pub fn insert_account(path: &Path, owner: Pk) {
        Store::open_at(path)
            .unwrap()
            .conn()
            .execute_batch(&format!(
                "INSERT INTO users (pk, username, first_seen, last_seen) VALUES ({owner}, 'x', 1, 1);
                 INSERT INTO accounts (pk, is_self, added_at) VALUES ({owner}, 1, 1);"
            ))
            .unwrap();
    }
}
