//! An account is its numeric `pk`, never its username (`snob_core::Pk`).
//!
//! A username can be given up and taken by somebody else between two walks, so
//! a table, a set or a map keyed by one eventually holds two accounts as one.
//! The `Pk` newtype keeps a `pk` apart from a `String`; it does not stop a
//! `String` from being used as a key. This reads for the three ways one gets
//! in:
//!
//! - **A table of the store** (`no_table_of_the_store_keys_an_account_by_a_username`):
//!   in every `.sql` file, no primary key, no unique constraint or unique index,
//!   and no foreign key (either side) is on a column called [`NAMES`]. A plain
//!   index on `username` is a lookup, and passes.
//! - **A collection keyed by a string** (`a_string_keyed_collection_is_listed_with_what_it_holds`):
//!   production code, comments and tests aside, names each file in [`HOLDS`]
//!   at most as many `HashSet<String>`, `HashMap<String, _>` (and the `BTree`
//!   and `&str` forms) as the row says, with what they hold. A file or a count
//!   not there fails; a count that went down is lowered in the row. If a new one
//!   holds usernames, key it by `Pk`; if it holds something else, add a row that
//!   says what.
//! - **A store query that matches a username** (`a_store_query_that_matches_a_name_is_a_listed_lookup`):
//!   a `username =` or `username >=` in the engine's store is a lookup of a typed
//!   name for its `pk`, listed in [`LOOKUPS`]. The `pk` found is what the caller
//!   keeps.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};
use std::collections::BTreeMap;

/// Column names that hold an account's name. Compared case-insensitively.
const NAMES: [&str; 4] = ["username", "user_name", "handle", "screen_name"];

/// Where a collection keyed by a string is, and what it holds. Each row is the
/// count of today and its reason: **no row keys an account in the store**.
/// Rows marked "under review" key accounts by a name on purpose today, and are
/// the places to move to `Pk`.
const HOLDS: [(&str, usize, &str); 36] = [
    (
        "apps/desktop/src/backend/engine/stories.rs",
        1,
        "the title of each reel a story viewer's visit read, by the reel's id (an account's pk as text, or \
         `highlight:<id>`)",
    ),
    (
        "apps/desktop/src/background.rs",
        1,
        "the clients asking over OAuth a notification was shown for, by the request's id",
    ),
    (
        "apps/desktop/src/backend/scripted/mod.rs",
        1,
        "what each automation kept of its runs, by the automation's id, in the scripted backend",
    ),
    (
        "apps/desktop/src/backend/scripted/posts.rs",
        2,
        "what the scripted post viewer's invented posts hold, by the post's code",
    ),
    (
        "apps/desktop/src/backend/scripted/stories.rs",
        2,
        "the scripted story viewer's highlights and their titles, by the highlight's id",
    ),
    (
        "apps/desktop/src/report.rs",
        2,
        "the diagnostic report's stand-ins: a name or an id is replaced by the same number through one report; \
         a redaction map, not a store",
    ),
    (
        "apps/desktop/src/state/prefs.rs",
        1,
        "what the app's file holds that this app does not read, by key, kept through a write",
    ),
    (
        "apps/desktop/src/state/notices.rs",
        1,
        "the last run seen of each automation and whether it went, by the automation's id",
    ),
    (
        "apps/desktop/src/state/steps.rs",
        1,
        "the header rows of a webhook as typed, by header name",
    ),
    (
        "apps/desktop/src/system/linux.rs",
        1,
        "the properties of a D-Bus answer, by property name",
    ),
    (
        "apps/desktop/src/system/notices.rs",
        2,
        "what each notification shown is about and what its buttons do, by the notification's tag",
    ),
    (
        "apps/desktop/src/system/notices/linux.rs",
        2,
        "the number the notification daemon gave each notification, by its tag; and the hints of one, by \
         hint name",
    ),
    (
        "apps/desktop/src/system/notices/macos.rs",
        1,
        "the tags of the notifications that tell of something going on, taken away when the app goes",
    ),
    (
        "apps/desktop/src/system/notices/windows.rs",
        1,
        "how many times each notification's data was handed to the system, by the notification's tag",
    ),
    (
        "apps/desktop/src/ui/automations.rs",
        1,
        "where each automation's card was last drawn, by the automation's id",
    ),
    (
        "apps/desktop/src/ui/glow.rs",
        1,
        "the frost each dialog's glass last painted, by the dialog's id",
    ),
    (
        "apps/desktop/src/ui/notices.rs",
        2,
        "the automations whose run going is being told, by the automation's id",
    ),
    (
        "apps/desktop/src/ui/screens/feed.rs",
        3,
        "Home's feed by its posts' codes: each one's heart, repost and bookmark, as drawn",
    ),
    (
        "apps/desktop/src/ui/shell/home.rs",
        6,
        "Home's feed by its posts' codes: each one's heart, repost and bookmark, the copies being \
         kept, each one's focus",
    ),
    (
        "apps/desktop/src/ui/shell/pages.rs",
        2,
        "a profile's highlight covers: each one's focus and where it was last drawn, by the highlight's id",
    ),
    (
        "apps/desktop/src/ui/shell/stories.rs",
        2,
        "the story viewer's highlight covers and their blurred copies, by the highlight's id",
    ),
    (
        "crates/snob-cli/src/ui/preview.rs",
        1,
        "the pictures fetched for the terminal, by address",
    ),
    (
        "crates/snob-core/src/automation.rs",
        1,
        "a webhook step's headers, by header name",
    ),
    (
        "crates/snob-core/src/doc/status.rs",
        1,
        "an account's own stored lists, by kind (`followers`, `following`)",
    ),
    (
        "crates/snob-core/src/filters.rs",
        3,
        "a person's exclusion list: usernames typed or read from a file, lowercased, matched by name against \
         each row; under review, a rename or a name given up slips past it",
    ),
    (
        "crates/snob-core/src/flags.rs",
        1,
        "the development flags a person set, by flag id",
    ),
    (
        "crates/snob-core/src/watch/config.rs",
        1,
        "a webhook's headers in `watch.toml`, by header name",
    ),
    (
        "crates/snob-engine/src/accounts/relay/http.rs",
        1,
        "one request's headers as the sign-in relay reads them, by lowercase name",
    ),
    (
        "crates/snob-engine/src/actions/import.rs",
        2,
        "the followers and the following of one Instagram data export, which names accounts by username alone; \
         `analyze` says why crossing them by name is safe here: both lists were written at one instant",
    ),
    (
        "crates/snob-engine/src/automation/monitor/webhook.rs",
        1,
        "a webhook's headers as it signs them, by header name",
    ),
    (
        "crates/snob-engine/src/browser/cdp/connection.rs",
        5,
        "the protocol's sessions and targets, by their ids, and the refusals told and warned of, by reason",
    ),
    (
        "crates/snob-engine/src/browser/headless/listen.rs",
        1,
        "the requests a tab followed, by request id",
    ),
    (
        "crates/snob-ig/src/model.rs",
        1,
        "the reels of an answer, by media id",
    ),
    (
        "crates/snob-ig/src/model/post.rs",
        1,
        "the names of an answer's other keys, logged and never read",
    ),
    (
        "crates/snob-mcp/src/card.rs",
        2,
        "the writes waiting on a card, by their ids",
    ),
    (
        "crates/snob-mcp/src/http/oauth.rs",
        2,
        "OAuth clients' redirect addresses by their client id, and the fields of one request by name",
    ),
];

/// Where a store query matches a typed name, with what it is for.
const LOOKUPS: [(&str, usize, &str); 2] = [
    (
        "crates/snob-engine/src/store/db/accounts.rs",
        1,
        "resolves a name a person typed to the account that holds it; the `pk` found is what the caller keeps",
    ),
    (
        "crates/snob-engine/src/store/db/users.rs",
        2,
        "`pk_named` and `named_from` resolve a typed name, or the start of one, to a `pk` through the \
         non-unique `users_username_nocase`; the most recently seen account wins and the caller checks \
         the answer by its `pk`",
    ),
];

/// How a collection keyed by a string is spelled.
const COLLECTIONS: [&str; 4] = ["HashSet<", "HashMap<", "BTreeSet<", "BTreeMap<"];

/// What a column is called, as a constraint writes it: no quotes, no collation,
/// no direction, lowercase.
fn column_name(part: &str) -> String {
    part.split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_matches(['"', '`', '[', ']'])
        .to_ascii_lowercase()
}

/// The column names inside the first pair of parentheses of `text`.
fn columns_in(text: &str) -> Vec<String> {
    let Some(open) = text.find('(') else {
        return Vec::new();
    };
    let inner = &text[open + 1..];
    let close = inner.find(')').unwrap_or(inner.len());
    inner[..close].split(',').map(column_name).collect()
}

fn is_a_name(column: &str) -> bool {
    NAMES.contains(&column)
}

/// `text` with its `--` comments removed, and its whitespace made single spaces.
fn without_comments(sql: &str) -> String {
    sql.lines()
        .map(|line| line.split("--").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Splits `body` at the commas that are not inside parentheses.
fn top_level_items(body: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (at, c) in body.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(body[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    items.push(body[start..].trim());
    items
}

/// What an item of a `CREATE TABLE`, or the column of an `ALTER TABLE ... ADD`,
/// makes of a name a key: a primary key, a unique constraint, a foreign key.
fn name_keyed_in(item: &str) -> Option<String> {
    let lower = item.to_ascii_lowercase();
    let lower = match lower.strip_prefix("constraint ") {
        Some(rest) => rest
            .split_once(' ')
            .map_or("", |(_, after)| after)
            .to_string(),
        None => lower,
    };

    if let Some(rest) = lower
        .strip_prefix("primary key")
        .or_else(|| lower.strip_prefix("unique"))
    {
        let on = columns_in(rest).into_iter().find(|c| is_a_name(c))?;
        let kind = if lower.starts_with("primary") {
            "primary key"
        } else {
            "unique constraint"
        };
        return Some(format!("a {kind} on `{on}`"));
    }
    if lower.starts_with("foreign key") {
        let (own, to) = lower.split_once("references").unwrap_or((&lower, ""));
        let own = columns_in(own);
        let target = columns_in(to);
        let on = own.iter().chain(&target).find(|c| is_a_name(c))?;
        return Some(format!("a foreign key on `{on}`"));
    }

    // A column: its name first, then what it says of itself.
    let (name, tail) = lower.split_once(' ').unwrap_or((&lower, ""));
    let name = column_name(name);
    for (keyword, kind) in [
        ("primary key", "a primary key"),
        ("unique", "a unique constraint"),
    ] {
        if is_a_name(&name) && tail.contains(keyword) {
            return Some(format!("{kind} on `{name}`"));
        }
    }
    if let Some((_, to)) = tail.split_once("references") {
        let target = columns_in(to);
        if is_a_name(&name) {
            return Some(format!("a foreign key on `{name}`"));
        }
        if let Some(on) = target.iter().find(|c| is_a_name(c)) {
            return Some(format!("a foreign key to `{on}`"));
        }
    }
    None
}

/// Every table, unique index and added column of `sql` that keys by a name,
/// each as one sentence.
fn keyed_by_a_name(sql: &str) -> Vec<String> {
    let text = without_comments(sql);
    let mut found = Vec::new();
    for statement in text.split(';').map(str::trim) {
        let lower = statement.to_ascii_lowercase();
        if lower.starts_with("create table") {
            let Some(open) = statement.find('(') else {
                continue;
            };
            let table = statement[..open].split_whitespace().last().unwrap_or("?");
            let body = statement[open + 1..]
                .rsplit_once(')')
                .map_or(&statement[open + 1..], |(body, _)| body);
            for item in top_level_items(body) {
                if let Some(what) = name_keyed_in(item) {
                    found.push(format!("table `{table}` has {what}"));
                }
            }
        } else if lower.starts_with("create unique index") {
            let on = columns_in(&lower[lower.find(" on ").unwrap_or(0)..]);
            if let Some(name) = on.iter().find(|c| is_a_name(c)) {
                found.push(format!("a unique index on `{name}`"));
            }
        } else if lower.starts_with("alter table") && lower.contains(" add ") {
            let added = statement
                .split_once(" ADD ")
                .or_else(|| statement.split_once(" add "));
            if let Some((_, column)) = added {
                let column = column
                    .strip_prefix("COLUMN ")
                    .or_else(|| column.strip_prefix("column "))
                    .unwrap_or(column);
                if let Some(what) = name_keyed_in(column) {
                    found.push(format!("an added column has {what}"));
                }
            }
        }
    }
    found
}

#[test]
fn no_table_of_the_store_keys_an_account_by_a_username() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = source_files(&root, &["sql"]);
    assert!(
        files.len() >= 20,
        "the walk found {} .sql files: it is not reading the migrations",
        files.len()
    );
    let mut violations = Vec::new();
    for file in files {
        let Ok(sql) = std::fs::read_to_string(&file) else {
            continue;
        };
        for what in keyed_by_a_name(&sql) {
            violations.push(format!("{}: {what}", relative(&root, &file)));
        }
    }
    assert!(
        violations.is_empty(),
        "{} place(s) key an account by its name, which another account can take over. Key by \
         the numeric `pk` and keep the name as an ordinary column (a plain index on it is \
         fine):\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// How many collections keyed by a string `line` declares.
fn string_keyed_in(line: &str) -> usize {
    COLLECTIONS
        .iter()
        .flat_map(|name| {
            line.match_indices(name)
                .map(move |(at, _)| &line[at + name.len()..])
        })
        .filter(|rest| {
            rest.starts_with("String")
                || rest.starts_with("&str")
                || rest.starts_with("&'")
                || rest.starts_with("&String")
        })
        .count()
}

/// Every non-test source file of the crates and the app, with its text.
fn production_sources(root: &std::path::Path) -> Vec<(String, String)> {
    let files: Vec<(String, String)> = source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            let in_src = (name.starts_with("crates/") || name.starts_with("apps/"))
                && name.split('/').nth(2) == Some("src");
            in_src.then(|| Some((name, std::fs::read_to_string(&file).ok()?)))?
        })
        .collect();
    assert!(files.len() > 100, "the walk read {} files", files.len());
    files
}

fn counted_by_file(
    sources: &[(String, String)],
    count: impl Fn(&str) -> usize,
) -> BTreeMap<String, usize> {
    let tests = test_modules(sources);
    let mut found = BTreeMap::new();
    for (name, contents) in sources {
        if is_test_file(name, &tests) {
            continue;
        }
        let n: usize = production_lines(contents)
            .iter()
            .map(|(_, line)| count(line))
            .sum();
        if n > 0 {
            found.insert(name.clone(), n);
        }
    }
    found
}

/// The failures of `found` against `table`: a file not there, more than its
/// row says, or fewer (the row is lowered).
fn against_table(found: &BTreeMap<String, usize>, table: &[(&str, usize, &str)]) -> Vec<String> {
    let mut wrong = Vec::new();
    for (file, n) in found {
        match table.iter().find(|(name, _, _)| name == file) {
            None => wrong.push(format!("{file}: {n}, and no row")),
            Some((_, bound, _)) if n > bound => {
                wrong.push(format!("{file}: {n}, over its {bound}"))
            }
            Some((_, bound, _)) if n < bound => {
                wrong.push(format!(
                    "{file}: {n}, under its {bound}: lower the row to {n}"
                ));
            }
            Some(_) => {}
        }
    }
    for (file, _, _) in table {
        if !found.contains_key(*file) {
            wrong.push(format!("{file}: none left, delete its row"));
        }
    }
    wrong
}

#[test]
fn a_string_keyed_collection_is_listed_with_what_it_holds() {
    let Some(root) = repo_root() else {
        return;
    };
    let sources = production_sources(&root);
    let found = counted_by_file(&sources, string_keyed_in);
    let wrong = against_table(&found, &HOLDS);
    assert!(
        wrong.is_empty(),
        "a set or a map keyed by a string is a place an account may be keyed by its username, \
         and a username can change hands. If it holds accounts, key it by `Pk`; if it holds \
         something else, add a row to HOLDS saying what:\n{}",
        wrong.join("\n")
    );
}

/// How many lines of `line` compare a username column with a bound name.
fn name_match_in(line: &str) -> usize {
    let lower = line.to_ascii_lowercase();
    ["username = ?", "username >= ?", "username in ("]
        .iter()
        .map(|pattern| lower.matches(pattern).count())
        .sum()
}

#[test]
fn a_store_query_that_matches_a_name_is_a_listed_lookup() {
    let Some(root) = repo_root() else {
        return;
    };
    let sources: Vec<(String, String)> = production_sources(&root)
        .into_iter()
        .filter(|(name, _)| name.starts_with("crates/snob-engine/src/store/"))
        .collect();
    assert!(!sources.is_empty(), "the walk read no file of the store");
    let found = counted_by_file(&sources, name_match_in);
    let wrong = against_table(&found, &LOOKUPS);
    assert!(
        wrong.is_empty(),
        "a query of the store matches a username. A name typed by a person is resolved to its \
         `pk` once and the `pk` is what is kept; if this is such a lookup, add a row to \
         LOOKUPS saying so, otherwise match by `pk`:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn a_name_made_a_key_is_caught_and_a_lookup_passes() {
    for sql in [
        "CREATE TABLE notes (username TEXT PRIMARY KEY, body TEXT);",
        "CREATE TABLE notes (id INTEGER PRIMARY KEY, username TEXT NOT NULL UNIQUE);",
        "CREATE TABLE notes (id INTEGER, username TEXT, PRIMARY KEY (username, id));",
        "CREATE TABLE notes (id INTEGER, handle TEXT, CONSTRAINT one UNIQUE (id, handle));",
        "CREATE TABLE notes (pk INTEGER, owner TEXT REFERENCES users(username));",
        "CREATE TABLE notes (pk INTEGER, owner TEXT, FOREIGN KEY (owner) REFERENCES users (username));",
        "CREATE TABLE notes (username TEXT REFERENCES users);",
        "CREATE UNIQUE INDEX notes_name ON notes (username COLLATE NOCASE);",
        "ALTER TABLE notes ADD COLUMN username TEXT UNIQUE;",
    ] {
        assert_eq!(keyed_by_a_name(sql).len(), 1, "{sql}");
    }

    for sql in [
        "CREATE TABLE users (\n  pk INTEGER PRIMARY KEY,   -- never the username\n  username TEXT NOT NULL,\n  last_seen INTEGER\n) STRICT;",
        "CREATE INDEX users_username_nocase ON users(username COLLATE NOCASE);",
        "CREATE TABLE history (pk INTEGER NOT NULL REFERENCES users(pk), username TEXT NOT NULL, PRIMARY KEY (pk, changed_at));",
        "ALTER TABLE notes ADD COLUMN username TEXT;",
    ] {
        assert_eq!(keyed_by_a_name(sql), Vec::<String>::new(), "{sql}");
    }
}

#[test]
fn a_collection_keyed_by_a_string_is_counted_and_a_pk_one_is_not() {
    assert_eq!(string_keyed_in("followers: HashSet<String>,"), 1);
    assert_eq!(
        string_keyed_in("let m: BTreeMap<String, BTreeSet<String>> = x;"),
        2
    );
    assert_eq!(
        string_keyed_in("let m: HashMap<&str, u8> = x; let s: HashSet<&'a str>;"),
        2
    );
    assert_eq!(
        string_keyed_in("seen: HashSet<Pk>, by: HashMap<u64, String>,"),
        0
    );
    assert_eq!(name_match_in("WHERE username = ?1 COLLATE NOCASE"), 1);
    assert_eq!(name_match_in("WHERE pk = ?1"), 0);

    let table = [("a.rs", 2, "what")];
    let found = |n| BTreeMap::from([("a.rs".to_string(), n)]);
    assert!(against_table(&found(2), &table).is_empty());
    assert_eq!(against_table(&found(3), &table).len(), 1);
    assert_eq!(against_table(&found(1), &table).len(), 1);
    assert_eq!(against_table(&BTreeMap::new(), &table).len(), 1);
    assert_eq!(
        against_table(&BTreeMap::from([("b.rs".to_string(), 1)]), &table).len(),
        2
    );
}
