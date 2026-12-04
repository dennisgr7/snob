//! What the settings hold, in sections, and which of it a search shows.
//! **A row is found by everything it is called**: its name, what it says
//! under it, its section's name and words a person might look for it by,
//! all in the app's language and handed in, so a search in Spanish finds
//! what the Spanish screen shows. Words are matched as the palette matches
//! commands (`commands::matches`), with accents folded away.

use snob_core::Pk;
use snob_engine::local::storage::Kind;

/// A section of the settings, with its heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    App,
    Storage,
    /// The MCP server agents reach snob through.
    Mcp,
    /// The diagnostic data: what snob records of its own use
    /// (`snob_engine::telemetry`) and the app's log, kept on this computer.
    Diagnostics,
}

/// One setting, or one line of what is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Theme,
    Language,
    /// Whether the app starts, hidden, with the person's sign-in.
    StartWithSystem,
    /// Whether closing the window leaves the app in the notification area.
    KeepInTray,
    /// The disk snob is on: what everything else, snob and nothing take.
    StorageDisk,
    StorageKind(Kind),
    /// The accounts' heading, with what clears or deletes for all of them.
    Accounts,
    /// What an account with a directory here holds, signed in or not.
    Account(Pk),
    /// The server itself: its version, the revisions it answers, its
    /// transports and whether something answers at its address.
    McpServer,
    /// The clients, each a tile that shows and copies what it adds to its
    /// configuration, or says how it reaches snob.
    McpClients,
    /// What agents may do: follow and unfollow, like a reel, each on its
    /// own, how many writes a day, which yeses the chat may give, and which
    /// accounts they can reach. Folded until opened.
    McpPermissions,
    /// Where downloads go, the address over HTTP, the public one, and the
    /// key, made, copied or revoked. Folded until opened.
    McpAdvanced,
    /// How much the diagnostic data handed over holds, the counts at
    /// least, and that none of it leaves this computer.
    DiagnosticsLevel,
    /// How much is kept, its folder, the view of the newest events, and
    /// under them the switch of the detailed log.
    DiagnosticsFiles,
    /// The export into a folder chosen, and the report copied.
    DiagnosticsExport,
}

/// The rows of the MCP section, in their order.
pub const MCP: [Row; 4] = [
    Row::McpServer,
    Row::McpClients,
    Row::McpPermissions,
    Row::McpAdvanced,
];

/// The rows of the diagnostic data's section, in their order. **Nothing
/// here removes**: forgetting it is the storage's, with its size.
pub const DIAGNOSTICS: [Row; 3] = [
    Row::DiagnosticsLevel,
    Row::DiagnosticsFiles,
    Row::DiagnosticsExport,
];

/// The sections as they read before a search: `storage`, the rows of what is
/// kept, once it was measured. What is kept comes last, so the controls that
/// delete are at the end of the page.
pub fn every(storage: Vec<Row>) -> Vec<(Section, Vec<Row>)> {
    let mut kept = vec![Row::StorageDisk];
    kept.extend(storage);
    vec![
        (
            Section::App,
            vec![
                Row::Theme,
                Row::Language,
                Row::StartWithSystem,
                Row::KeepInTray,
            ],
        ),
        (Section::Mcp, MCP.to_vec()),
        (Section::Diagnostics, DIAGNOSTICS.to_vec()),
        (Section::Storage, kept),
    ]
}

/// The sections and rows `typed` asks for: a row shows when every word
/// typed is somewhere in what it is called (`words`) or in its section's
/// name (`named`), whatever the case and the accents; a section shows when
/// one of its rows does. Nothing typed shows everything.
pub fn shown(
    sections: Vec<(Section, Vec<Row>)>,
    typed: &str,
    words: impl Fn(Row) -> String,
    named: impl Fn(Section) -> String,
) -> Vec<(Section, Vec<Row>)> {
    let wanted = fold(typed);
    sections
        .into_iter()
        .filter_map(|(section, rows)| {
            let heading = named(section);
            let rows: Vec<Row> = rows
                .into_iter()
                .filter(|row| {
                    let said = fold(&format!("{heading} {}", words(*row)));
                    super::commands::matches(&said, &wanted)
                })
                .collect();
            (!rows.is_empty()).then_some((section, rows))
        })
        .collect()
}

/// `text` in lower case and without its accents, so "lenguaje" finds
/// "Lenguaje" and "espanol" finds the word with its tilde. Only the letters
/// of the languages the app speaks.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            '\u{e0}'..='\u{e4}' => 'a',
            '\u{e8}'..='\u{eb}' => 'e',
            '\u{ec}'..='\u{ef}' => 'i',
            '\u{f2}'..='\u{f6}' => 'o',
            '\u{f9}'..='\u{fc}' => 'u',
            '\u{f1}' => 'n',
            '\u{e7}' => 'c',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(row: Row) -> String {
        match row {
            Row::Theme => "Theme appearance dark light mode",
            Row::Language => "Language English Espa\u{f1}ol",
            Row::StartWithSystem => "Start with the system automations background",
            Row::KeepInTray => "Keep running when the window closes notification area",
            Row::StorageDisk => "snob keeps 18.4 MB on this computer",
            Row::StorageKind(Kind::Cache) => "Cache What a view shows at once",
            Row::StorageKind(_) => "Databases Lists and walks",
            Row::Accounts => "Accounts Clear all cache Delete all history",
            Row::Account(_) => "@me Clear cache Delete history",
            Row::McpServer => "Server Version Protocol HTTP standard input",
            Row::McpClients => "Connect an app Claude ChatGPT Codex Cursor Grok Bot",
            Row::McpPermissions => "Permissions Follow and unfollow Like reels Writes a day",
            Row::McpAdvanced => "Advanced Downloads HTTP Copy address Key",
            Row::DiagnosticsLevel => "Level Counts Failures Everything Stays on this computer",
            Row::DiagnosticsFiles => "Files Open folder See events Detailed logging",
            Row::DiagnosticsExport => "Export Copy the report",
        }
        .to_string()
    }

    fn named(section: Section) -> String {
        match section {
            Section::App => "Application",
            Section::Storage => "Storage",
            Section::Mcp => "Agents (MCP)",
            Section::Diagnostics => "Diagnostic data",
        }
        .to_string()
    }

    fn all() -> Vec<(Section, Vec<Row>)> {
        every(vec![
            Row::StorageKind(Kind::Databases),
            Row::StorageKind(Kind::Cache),
            Row::Accounts,
            Row::Account(Pk::new(42)),
        ])
    }

    #[test]
    fn nothing_typed_shows_every_section_in_its_order() {
        let shown = shown(all(), "  ", words, named);
        assert_eq!(shown, all());
        assert_eq!(shown[0].1[0], Row::Theme);
        assert_eq!(shown[1], (Section::Mcp, MCP.to_vec()));
        assert_eq!(shown[2], (Section::Diagnostics, DIAGNOSTICS.to_vec()));
        assert_eq!(shown[3].1[0], Row::StorageDisk);
    }

    #[test]
    fn a_row_is_found_by_its_words_and_its_keywords_whatever_the_case() {
        assert_eq!(
            shown(all(), "DARK", words, named),
            [(Section::App, vec![Row::Theme])]
        );
        assert_eq!(
            shown(all(), "cach clear", words, named),
            [(
                Section::Storage,
                vec![Row::Accounts, Row::Account(Pk::new(42))]
            )]
        );
        assert_eq!(
            shown(all(), "detailed", words, named),
            [(Section::Diagnostics, vec![Row::DiagnosticsFiles])]
        );
    }

    #[test]
    fn a_section_s_name_finds_every_row_in_it() {
        let found = shown(all(), "storage", words, named);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1.len(), 5);
    }

    #[test]
    fn the_agents_section_is_found_by_its_name() {
        assert_eq!(
            shown(all(), "mcp", words, named),
            [(Section::Mcp, MCP.to_vec())]
        );
        assert_eq!(
            shown(all(), "codex", words, named),
            [(Section::Mcp, vec![Row::McpClients])]
        );
    }

    #[test]
    fn the_diagnostic_data_is_found_by_its_name() {
        assert_eq!(
            shown(all(), "diagnostic", words, named),
            [(Section::Diagnostics, DIAGNOSTICS.to_vec())]
        );
    }

    #[test]
    fn a_search_that_matches_nothing_shows_nothing() {
        assert!(shown(all(), "printer", words, named).is_empty());
        assert!(shown(all(), "theme printer", words, named).is_empty());
    }

    #[test]
    fn accents_need_not_be_typed_and_may_be() {
        assert_eq!(
            shown(all(), "espanol", words, named),
            [(Section::App, vec![Row::Language])]
        );
        assert_eq!(
            shown(all(), "ESPA\u{d1}OL", words, named),
            [(Section::App, vec![Row::Language])]
        );
        assert_eq!(fold("Caf\u{e9} \u{c9}XITO"), "cafe exito");
    }
}
