//! Schema migrations. A published one is never edited; the next is added.
//!
//! - **No `PRAGMA foreign_keys` inside a migration**: it is a no-op in the
//!   chain's transaction. [`super::migrate`] turns it off around the run.
//! - **Rebuild a table by create-copy-drop-rename**: `writable_schema` is
//!   forbidden by `SQLITE_DBCONFIG_DEFENSIVE`.
//! - `foreign_key_check` misreports on `snapshot_members` (`WITHOUT ROWID`,
//!   so a NULL rowid): a dangling row surfaces as `InvalidColumnType`.

use std::sync::LazyLock;

use rusqlite_migration::{M, Migrations};

/// Every migration, in the order they are applied.
pub(crate) const CHAIN: [&str; 28] = [
    include_str!("sql/001_initial.sql"),
    include_str!("sql/002_watch.sql"),
    include_str!("sql/003_deliveries.sql"),
    include_str!("sql/004_claims.sql"),
    include_str!("sql/005_destination.sql"),
    include_str!("sql/006_rename_cursor.sql"),
    include_str!("sql/007_renames_sent.sql"),
    include_str!("sql/008_watch_state.sql"),
    include_str!("sql/009_newest_run.sql"),
    include_str!("sql/010_drop_member_index.sql"),
    include_str!("sql/011_newest_run_seeks.sql"),
    include_str!("sql/012_account_reads.sql"),
    include_str!("sql/013_mcp_acts.sql"),
    include_str!("sql/014_sitting.sql"),
    include_str!("sql/015_answers.sql"),
    include_str!("sql/016_own_writes.sql"),
    include_str!("sql/017_delivery_form.sql"),
    include_str!("sql/018_watch_posts.sql"),
    include_str!("sql/019_run_posts.sql"),
    include_str!("sql/020_run_times.sql"),
    include_str!("sql/021_lookup_indexes.sql"),
    include_str!("sql/022_automation_marks.sql"),
    include_str!("sql/023_list_row_facts.sql"),
    include_str!("sql/024_own_requests.sql"),
    include_str!("sql/025_page_times.sql"),
    include_str!("sql/026_limited_lists.sql"),
    include_str!("sql/027_scan_pairs.sql"),
    include_str!("sql/028_act_agent.sql"),
];

/// What `user_version` counts up to.
pub const COUNT: usize = CHAIN.len();

pub static MIGRATIONS: LazyLock<Migrations<'static>> =
    LazyLock::new(|| Migrations::new(CHAIN.iter().map(|sql| M::up(sql)).collect()));

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs every migration from scratch against an empty database. It is the
    /// safety net that makes adding migrations cheap.
    #[test]
    fn the_migration_chain_is_valid() {
        MIGRATIONS.validate().unwrap();
    }

    /// The SHA-256 of every migration as it was published, of its lines ended
    /// by `\n`, in every chain (the main one, `shared/` and `telemetry/`). **A
    /// published migration is never edited**: a database that ran it is not run
    /// through it again, so an edit reaches new databases alone and the two
    /// differ for good. A change is a new numbered file, and with it a row here.
    const PUBLISHED: [(&str, &str); 34] = [
        (
            "001_initial.sql",
            "610f447a7a6721eb2ee35ca09501142472acdac4a4b8b055b26f466d5f518be1",
        ),
        (
            "002_watch.sql",
            "56e2ec41a26495536f380b3eaed9da38541966eae30705800c2897e6bfc7dec7",
        ),
        (
            "003_deliveries.sql",
            "a0ba6680de07c68760adeb62f080259b930dc458e90b86c4433cddfa9d6ade24",
        ),
        (
            "004_claims.sql",
            "f95a368dbc902c13b33cf0b1cd322ada77ebfb6985c4fcf63cce16ed30991ca5",
        ),
        (
            "005_destination.sql",
            "df990f00d2c80547f725950662a7b8973973740860ef27767a3822b15f53b9a6",
        ),
        (
            "006_rename_cursor.sql",
            "c82a58c54afa04d2bcc06266ab4223c5bce505fe72a73c579211d81b8e4a166a",
        ),
        (
            "007_renames_sent.sql",
            "c7b08e639d1d835863039a9b164e419bee6316d1e65d0daf812d4ed23a35f71a",
        ),
        (
            "008_watch_state.sql",
            "ecf1c1be3e155c2d3e9e4d4327dcc74bb0790530efa25803493b13c096eff867",
        ),
        (
            "009_newest_run.sql",
            "a630a64f4b984f4bd2794fcf4325102a99089704ae500fe05cc78efd058143af",
        ),
        (
            "010_drop_member_index.sql",
            "2fb0391df9d751f06bcdf33a1df3c994acd1e368b828b27c6a192c5bf6873c6e",
        ),
        (
            "011_newest_run_seeks.sql",
            "955665a08327488d775adecfd91efdd0c61bff7143cce87a184bd3ffef60e4a9",
        ),
        (
            "012_account_reads.sql",
            "ae2c41fd20e4a17497c50e121f105cd8ecd0d43bbb4f5c4788e3bb2e2e437c7b",
        ),
        (
            "013_mcp_acts.sql",
            "4f27f6e24d374a215cf09a4b14a8ef6973a664d24fb88648045457bcd1c17406",
        ),
        (
            "014_sitting.sql",
            "74a8260091b3482f353fcd50c379d5e9936306258438c90bc9276295676b2948",
        ),
        (
            "015_answers.sql",
            "71f9feafc07bd76ec0eecf8418cbcd327ba0592cd075ccdc726f33b761ac94f5",
        ),
        (
            "016_own_writes.sql",
            "3d0ae60ef9bea4a124f43f36abf981dc91cba5122030993600e487d86168cac0",
        ),
        (
            "017_delivery_form.sql",
            "8ee01b12bd6945f70f3d02902ed83ec24645b5584114cf7fb07f227b2ea4cfbd",
        ),
        (
            "018_watch_posts.sql",
            "000a70460327db817c0b5fdb4818e40407c0924cf6e2900629736a83815a7d9e",
        ),
        (
            "019_run_posts.sql",
            "1521ac75ee4453bedd96aad8541ca5fa7083439551841991d5b7c1e127a933cf",
        ),
        (
            "020_run_times.sql",
            "585c4a78fe88dfa6fc9d1913829347c2c78a4373dae7519964b514a17836152a",
        ),
        (
            "021_lookup_indexes.sql",
            "7054f81e7718799ab66e5c672e819249b6b2257f798c260c530a69f10914b58c",
        ),
        (
            "022_automation_marks.sql",
            "52f3e3b1396a23222b626be63cf6a985f17e95b931dcb73ad73e71423f13e305",
        ),
        (
            "023_list_row_facts.sql",
            "400b268d49f20541661bb9251e8ae5bb761b84d29dbf87c12ed1a19c6e2b80fd",
        ),
        (
            "024_own_requests.sql",
            "0ffe4ddc54b51c2ed980c74f6b75887f2ce086331f4fa5e3012d8340d56afb74",
        ),
        (
            "025_page_times.sql",
            "4096ff51883274c4a0d69c82c38c20afcc4c116e0f772c469f508ab88e4af42d",
        ),
        (
            "026_limited_lists.sql",
            "4b5cd98db53a85ed8432a7d2f764b09651262040da3c7b9e5885a237a7ea4403",
        ),
        (
            "027_scan_pairs.sql",
            "afa939ae6232974c525d3d81ec439a774d0b8efe72b563db21d808ae8db53b4e",
        ),
        (
            "028_act_agent.sql",
            "ae3585eb5e6fdca6f2ff656b13ace4b899a9c41e3602c563fb03805a66a692a8",
        ),
        (
            "shared/001_pushbacks.sql",
            "baf50f596485426833083d6f427fcf87801b5f44d31ef5f93c4dd65cf0e664e9",
        ),
        (
            "shared/002_automation_runs.sql",
            "df8a0e98ebd408006fbf7401b6aa62f6fc3d4d84c3ff620395723939afeeb092",
        ),
        (
            "shared/003_automation_found.sql",
            "702b2f26375d523af76d0caf4e3c1f28d4a782ef4b779ad83c4d1d0d3eb1ec81",
        ),
        (
            "shared/004_automation_library.sql",
            "5ad529db4fcc92a98fef1d342563095b38b9cd876ddf653ede1dbeb13f769778",
        ),
        (
            "shared/005_automation_offline.sql",
            "f1a9419bc0f14a805414c80503405df6fe0f4ec87dd8cc1c01071f702c337d9b",
        ),
        (
            "telemetry/001_events.sql",
            "fdf6d608c941c1eea2fe048a3651ce168c9cc50d3508f9c8fa5a7767b06394ba",
        ),
    ];

    fn sql_files(dir: &std::path::Path, below: &str, into: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let at = if below.is_empty() {
                name.clone()
            } else {
                format!("{below}/{name}")
            };
            if path.is_dir() {
                sql_files(&path, &at, into);
            } else if name.ends_with(".sql") {
                let text = std::fs::read_to_string(&path).unwrap().replace('\r', "");
                into.push((at, text));
            }
        }
    }

    fn digest(text: &str) -> String {
        use sha2::{Digest as _, Sha256};
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// What differs between the migration files and [`PUBLISHED`].
    fn unpublished_or_edited(
        files: &[(String, String)],
        published: &[(&str, &str)],
    ) -> Vec<String> {
        let mut found = Vec::new();
        for (name, text) in files {
            match published.iter().find(|(file, _)| file == name) {
                None => found.push(format!("{name} is not in PUBLISHED")),
                Some((_, wanted)) if *wanted != digest(text) => {
                    found.push(format!("{name} was edited"));
                }
                Some(_) => {}
            }
        }
        for (file, _) in published {
            if !files.iter().any(|(name, _)| name == file) {
                found.push(format!("{file} is in PUBLISHED and gone"));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_published_migration_is_never_edited() {
        let mut files = Vec::new();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store/db/sql");
        sql_files(&dir, "", &mut files);
        let found = unpublished_or_edited(&files, &PUBLISHED);
        assert!(
            found.is_empty(),
            "{}\n\nA published migration is never edited: undo the change and add the next \
             numbered file. A new migration adds its row to PUBLISHED, with the digest that \
             this test reports for it.",
            found.join("\n")
        );
    }

    /// `PRAGMA foreign_keys` is a no-op inside the chain's transaction;
    /// `super::super::migrate` turns it off around the run.
    #[test]
    fn no_migration_sets_foreign_keys() {
        let mut files = Vec::new();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store/db/sql");
        sql_files(&dir, "", &mut files);
        assert!(files.len() > 30, "{} migrations were read", files.len());
        for (name, text) in files {
            let lower = text
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            assert!(
                !lower.contains("pragma foreign_keys"),
                "{name} sets PRAGMA foreign_keys, which does nothing inside a migration"
            );
        }
    }

    #[test]
    fn an_edited_added_or_removed_migration_is_caught() {
        let published = [
            ("001_a.sql", digest("create table a(x);\n")),
            ("002_b.sql", digest("x")),
        ];
        let published: Vec<(&str, &str)> = published
            .iter()
            .map(|(file, sum)| (*file, sum.as_str()))
            .collect();
        let same = [
            ("001_a.sql".to_string(), "create table a(x);\n".to_string()),
            ("002_b.sql".to_string(), "x".to_string()),
        ];
        assert!(unpublished_or_edited(&same, &published).is_empty());
        let changed = [
            (
                "001_a.sql".to_string(),
                "create table a(x, y);\n".to_string(),
            ),
            ("003_c.sql".to_string(), "y".to_string()),
        ];
        assert_eq!(
            unpublished_or_edited(&changed, &published),
            [
                "001_a.sql was edited",
                "002_b.sql is in PUBLISHED and gone",
                "003_c.sql is not in PUBLISHED"
            ]
        );
    }
}
