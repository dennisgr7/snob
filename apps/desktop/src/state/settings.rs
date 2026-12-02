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
    /// What snob records of its own use (`snob_engine::telemetry`).
    Telemetry,
}

/// One setting, or one line of what is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Theme,
    Language,
    /// The log's folder and the diagnostic report, and under them the
    /// switch of the detailed level.
    Logs,
    /// Whether the app runs the automations' schedules while it is open.
    Schedules,
    /// The disk snob is on: what everything else, snob and nothing take.
    StorageDisk,
    StorageKind(Kind),
    /// The accounts' heading, with what clears or deletes for all of them.
    Accounts,
    /// What an account with a directory here holds, signed in or not.
    Account(Pk),
    /// Whether agents may write, and how many writes a day.
    McpWrites,
    /// What a yes in the chat may confirm.
    McpChat,
    /// Whether a call may say which account it acts as.
    McpAccounts,
    /// Whether a client that draws MCP Apps is shown the card.
    McpCard,
    /// Where downloads go, and the address over HTTP.
    McpPlaces,
    /// The key HTTP clients present.
    McpKey,
    /// What each client adds to its configuration.
    McpClients,
    /// Whether snob records how it runs.
    TelemetryOn,
    /// How much is recorded, since when, and the view of the newest events.
    TelemetryKept,
    /// How much an export holds, and the export into a folder chosen.
    TelemetryExport,
    /// Removing everything recorded.
    TelemetryForget,
}

/// The rows of the MCP section, in their order.
pub const MCP: [Row; 7] = [
    Row::McpWrites,
    Row::McpChat,
    Row::McpAccounts,
    Row::McpCard,
    Row::McpPlaces,
    Row::McpKey,
    Row::McpClients,
];

/// The rows of the usage record's section, in their order: what removes
/// last.
pub const TELEMETRY: [Row; 4] = [
    Row::TelemetryOn,
    Row::TelemetryKept,
    Row::TelemetryExport,
    Row::TelemetryForget,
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
            vec![Row::Theme, Row::Language, Row::Logs, Row::Schedules],
        ),
        (Section::Mcp, MCP.to_vec()),
        (Section::Telemetry, TELEMETRY.to_vec()),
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
            Row::Logs => "Open the logs folder Copy the diagnostic report Detailed logging",
            Row::Schedules => "Run scheduled automations while snob is open",
            Row::StorageDisk => "snob keeps 18.4 MB on this computer",
            Row::StorageKind(Kind::Cache) => "Cache What a view shows at once",
            Row::StorageKind(_) => "Databases Lists and walks",
            Row::Accounts => "Accounts Clear all cache Delete all history",
            Row::Account(_) => "@me Clear cache Delete history",
            Row::McpWrites => "Follows unfollows and likes Writes a day",
            Row::McpChat => "A yes in the chat",
            Row::McpAccounts => "Any account signed in here",
            Row::McpCard => "Confirmation card",
            Row::McpPlaces => "Downloads and HTTP Copy address",
            Row::McpKey => "Key for HTTP clients Copy key",
            Row::McpClients => "Client configuration Claude Code Codex Cursor",
            Row::TelemetryOn => "Record how snob runs Kept on this computer only",
            Row::TelemetryKept => "What is recorded See what is recorded",
            Row::TelemetryExport => "Export Counts Failures Everything",
            Row::TelemetryForget => "Forget what is recorded",
        }
        .to_string()
    }

    fn named(section: Section) -> String {
        match section {
            Section::App => "Application",
            Section::Storage => "Storage",
            Section::Mcp => "Agents (MCP)",
            Section::Telemetry => "Usage record",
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
        assert_eq!(shown[2], (Section::Telemetry, TELEMETRY.to_vec()));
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
            [(Section::App, vec![Row::Logs])]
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
    fn the_usage_record_is_found_by_its_name() {
        assert_eq!(
            shown(all(), "usage", words, named),
            [(Section::Telemetry, TELEMETRY.to_vec())]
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
