//! What the settings hold, in sections, and which of it a search shows.
//! **A row is found by everything it is called**: its name, what it says
//! under it, its section's name and words a person might look for it by,
//! all in the app's language and handed in, so a search in Spanish finds
//! what the Spanish screen shows. Words are matched as the palette matches
//! commands (`commands::matches`), with accents folded away.
//!
//! Beside the list, its sections as categories ([`categories`]): named
//! where the window has room for them and the list ([`named_categories`]),
//! and the one read as the list scrolls marked ([`read`]).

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
    /// The server itself: its version, its
    /// transports and whether something answers at its address.
    McpServer,
    /// The clients, each a tile that shows and copies what it adds to its
    /// configuration, or says how it reaches snob.
    McpClients,
    /// The clients allowed over OAuth (`snob mcp --listen --oauth`), each
    /// revocable, and those asking, each allowed with the code its page
    /// shows or refused.
    McpGrants,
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
pub const MCP: [Row; 5] = [
    Row::McpServer,
    Row::McpClients,
    Row::McpGrants,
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

/// How wide the categories are when named, in points of the text.
pub const CATEGORIES: f32 = 196.0;

/// How wide the list stays at least beside named categories, in points of
/// the text: narrower, a setting's control and what it says under it start
/// to wrap.
pub const LIST_LEAST: f32 = 560.0;

/// The room on each side of the list, in points of the text.
pub const GUTTER: f32 = 32.0;

/// The categories listed beside the list: the sections `shown` holds, in
/// its order, so a search narrows them with the list.
pub fn categories(shown: &[(Section, Vec<Row>)]) -> Vec<Section> {
    shown.iter().map(|(section, _)| *section).collect()
}

/// Whether the categories show their names, or their drawings alone: names
/// when `room`, the panel's width in logical pixels, holds them and a list
/// [`LIST_LEAST`] wide with its gutters, at the text's `scale`.
pub fn named_categories(room: f32, scale: f32) -> bool {
    room >= (CATEGORIES + LIST_LEAST + 2.0 * GUTTER) * scale
}

/// Which section is read: the last whose top has scrolled to the list's
/// top, or the last once the list is scrolled to its end, where a short
/// last section never reaches the top. `tops` are each section's top in
/// the list, `offset` how far it is scrolled and `end` how far it can be.
/// None with no section.
pub fn read(tops: &[f32], offset: f32, end: f32) -> Option<usize> {
    if tops.is_empty() {
        return None;
    }
    // Half a line of slack, so the heading just reached already counts.
    let at_the_end = end > 0.0 && offset >= end - 1.0;
    let read = if at_the_end {
        Some(tops.len() - 1)
    } else {
        tops.iter().rposition(|top| *top <= offset + 12.0)
    };
    read.or(Some(0))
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
            Row::McpGrants => "Allowed clients OAuth Allow Deny Revoke",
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
        assert_eq!(
            shown(all(), "revoke", words, named),
            [(Section::Mcp, vec![Row::McpGrants])]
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

    #[test]
    fn the_categories_are_the_sections_shown_in_their_order() {
        assert_eq!(
            categories(&shown(all(), "", words, named)),
            [
                Section::App,
                Section::Mcp,
                Section::Diagnostics,
                Section::Storage
            ]
        );
        assert_eq!(
            categories(&shown(all(), "cach", words, named)),
            [Section::Storage]
        );
        assert!(categories(&shown(all(), "printer", words, named)).is_empty());
    }

    #[test]
    fn names_show_where_the_categories_and_the_list_fit() {
        // A window 1100 wide less the rail and the side: names.
        assert!(named_categories(1022.0, 1.0));
        // 800 wide: drawings alone.
        assert!(!named_categories(722.0, 1.0));
        // Twice the text in the wide window: drawings alone.
        assert!(!named_categories(1022.0, 2.0));
    }

    #[test]
    fn the_section_read_is_the_last_scrolled_to_or_the_last_at_the_end() {
        let tops = [0.0, 600.0, 1400.0];
        assert_eq!(read(&tops, 0.0, 2000.0), Some(0));
        assert_eq!(read(&tops, 600.0, 2000.0), Some(1), "scrolled to it");
        assert_eq!(read(&tops, 590.0, 2000.0), Some(1), "nearly there counts");
        assert_eq!(read(&tops, 700.0, 2000.0), Some(1), "still in it");
        assert_eq!(read(&tops, 1000.0, 1000.0), Some(2), "at the end, the last");
        assert_eq!(
            read(&tops, 0.0, 0.0),
            Some(0),
            "a list that does not scroll reads its first"
        );
        assert_eq!(read(&[], 0.0, 100.0), None);
    }
}
