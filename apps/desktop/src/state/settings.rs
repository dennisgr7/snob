//! What the settings hold, in sections of groups of rows, and which of it
//! a search shows. **One section is shown at a time** ([`Section`]), its
//! rows in small groups ([`group`]); a search shows what it found in every
//! section. **A row is found by everything it is called**: its name, what
//! it says under it, its section's name and words a person might look for
//! it by, all in the app's language and handed in, so a search in Spanish
//! finds what the Spanish window shows. Words are matched as the palette
//! matches commands (`commands::matches`), with accents folded away.
//!
//! Beside the rows, the sections as categories ([`categories`]): a column
//! of names where the window holds it and a pane wide enough for a row
//! ([`two_panes`]), a row of drawings over the pane where it does not.

use snob_core::Pk;
use snob_engine::local::storage::Kind;

use super::about::Credit;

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
    /// What snob is, its version and who makes it.
    About,
    /// Whose work snob carries, each with its license: a page of About's,
    /// reached from its row ([`Row::Thanks`]), with no category of its own.
    Thanks,
}

/// Every section, in the order the column lists them.
pub const SECTIONS: [Section; 5] = [
    Section::App,
    Section::Mcp,
    Section::Diagnostics,
    Section::Storage,
    Section::About,
];

/// The section a page of another's is reached from, or none for one the
/// column lists.
pub fn opened_from(section: Section) -> Option<Section> {
    match section {
        Section::Thanks => Some(Section::About),
        Section::App | Section::Storage | Section::Mcp | Section::Diagnostics | Section::About => {
            None
        }
    }
}

/// The category marked while `section` is shown: its own, or that of the
/// section it is a page of.
pub fn category(section: Section) -> Section {
    opened_from(section).unwrap_or(section)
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
    /// Whether the app keeps what its person looks at to itself
    /// (`snob_engine::looked`): on unless turned off.
    Incognito,
    /// The version, whether a newer one is out, and the one button that
    /// looks for it, fetches it or starts the app again into it
    /// (`state::updates`).
    Update,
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
    /// The app's name, its version, what it is and its license.
    About,
    /// Who develops snob, with the ways to its repository and to them.
    Developer,
    /// The way to the page of whose work snob carries ([`Section::Thanks`]).
    Thanks,
    /// One project snob carries, with its license and the way to it.
    Credit(Credit),
    /// The way to the whole list of them.
    Credits,
}

/// A group of rows inside a section: one card, under a small heading where
/// the heading says what no row of it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Appearance,
    Background,
    Privacy,
    Updates,
    Server,
    Apps,
    Limits,
    Diagnostics,
    Disk,
    Kept,
    Accounts,
    Snob,
    Developer,
    Thanks,
    Credits,
    Whole,
}

/// The group `row` is in: rows that follow one another in a section and
/// share a group share a card.
pub fn group(row: Row) -> Group {
    match row {
        Row::Theme | Row::Language => Group::Appearance,
        Row::StartWithSystem | Row::KeepInTray => Group::Background,
        Row::Incognito => Group::Privacy,
        Row::Update => Group::Updates,
        Row::McpServer => Group::Server,
        Row::McpClients | Row::McpGrants => Group::Apps,
        Row::McpPermissions | Row::McpAdvanced => Group::Limits,
        Row::DiagnosticsLevel | Row::DiagnosticsFiles | Row::DiagnosticsExport => {
            Group::Diagnostics
        }
        Row::StorageDisk => Group::Disk,
        Row::StorageKind(_) => Group::Kept,
        Row::Accounts | Row::Account(_) => Group::Accounts,
        Row::About => Group::Snob,
        Row::Developer => Group::Developer,
        Row::Thanks => Group::Thanks,
        Row::Credit(_) => Group::Credits,
        Row::Credits => Group::Whole,
    }
}

/// `rows` as the cards they are drawn in: each run of rows of one group.
pub fn grouped(rows: &[Row]) -> Vec<(Group, Vec<Row>)> {
    let mut cards: Vec<(Group, Vec<Row>)> = Vec::new();
    for row in rows {
        let of = group(*row);
        match cards.last_mut() {
            Some((last, held)) if *last == of => held.push(*row),
            _ => cards.push((of, vec![*row])),
        }
    }
    cards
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

/// The sections as they read before a search, in the order of
/// [`SECTIONS`]: `storage`, the rows of what is kept, once it was measured.
pub fn every(storage: Vec<Row>) -> Vec<(Section, Vec<Row>)> {
    let mut kept = vec![Row::StorageDisk];
    kept.extend(storage);
    let mut thanks: Vec<Row> = Credit::ALL.into_iter().map(Row::Credit).collect();
    thanks.push(Row::Credits);
    vec![
        (
            Section::App,
            vec![
                Row::Theme,
                Row::Language,
                Row::StartWithSystem,
                Row::KeepInTray,
                Row::Incognito,
                Row::Update,
            ],
        ),
        (Section::Mcp, MCP.to_vec()),
        (Section::Diagnostics, DIAGNOSTICS.to_vec()),
        (Section::Storage, kept),
        (
            Section::About,
            vec![Row::About, Row::Developer, Row::Thanks],
        ),
        (Section::Thanks, thanks),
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

/// How wide and how tall the settings' window is at least where the app's
/// window leaves it the room, in points of the text.
pub const WIDE: f32 = 880.0;
pub const TALL: f32 = 640.0;

/// How much of the app's window the settings take where that is more than
/// [`WIDE`] by [`TALL`], and the most they grow to: in a maximized window
/// they are not a small card in its middle, and past [`WIDEST`] a row's
/// control would be too far from its name to be read as one line.
pub const SHARE_WIDE: f32 = 0.58;
pub const SHARE_TALL: f32 = 0.78;
pub const WIDEST: f32 = 1080.0;
pub const TALLEST: f32 = 800.0;

/// How wide and how tall the settings' window is in an app's window of
/// `window` logical pixels at the text's `scale`, in points of the text.
/// The card itself stops at the window's edges (`dialog::Card`).
pub fn size(window: (f32, f32), scale: f32) -> (f32, f32) {
    (
        (window.0 * SHARE_WIDE / scale).clamp(WIDE, WIDEST),
        (window.1 * SHARE_TALL / scale).clamp(TALL, TALLEST),
    )
}

/// How wide the column of categories is, in points of the text.
pub const COLUMN: f32 = 216.0;

/// How wide the pane of rows stays at least beside the column, in points
/// of the text: narrower, a row's control and what it says under it start
/// to wrap.
pub const PANE_LEAST: f32 = 500.0;

/// The categories listed beside the rows: the sections `shown` holds, in
/// its order, so a search narrows them with what it found; a page of
/// another section's under that section's category.
pub fn categories(shown: &[(Section, Vec<Row>)]) -> Vec<Section> {
    let mut listed: Vec<Section> = Vec::new();
    for (section, _) in shown {
        let category = category(*section);
        if !listed.contains(&category) {
            listed.push(category);
        }
    }
    listed
}

/// Whether the categories are a column of names beside the pane, or a row
/// of drawings over it: a column when `room`, the settings' width in
/// logical pixels, holds it and a pane [`PANE_LEAST`] wide, at the text's
/// `scale`.
pub fn two_panes(room: f32, scale: f32) -> bool {
    room >= (COLUMN + PANE_LEAST) * scale
}

/// The section shown: `chosen`, or none while something is typed, where
/// what was found in every section is listed.
pub fn section_shown(
    shown: &[(Section, Vec<Row>)],
    chosen: Section,
    searching: bool,
) -> Option<Section> {
    if searching {
        None
    } else {
        shown
            .iter()
            .map(|(section, _)| *section)
            .find(|section| *section == chosen)
    }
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
            Row::Incognito => "Incognito privacy seen stories",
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
            Row::Update => "Version 1.4.2 Check for updates download install restart",
            Row::About => "snob Version 1.4.2 MIT License",
            Row::Developer => "Developed by Dennis GitHub repository profile",
            Row::Thanks => "Acknowledgments thanks credits licenses",
            Row::Credit(credit) => return format!("{} {}", credit.name(), credit.license()),
            Row::Credits => "Everything else CREDITS.md",
        }
        .to_string()
    }

    fn named(section: Section) -> String {
        match section {
            Section::App => "General",
            Section::Storage => "Storage",
            Section::Mcp => "Agents (MCP)",
            Section::Diagnostics => "Diagnostic data",
            Section::About => "About",
            Section::Thanks => "Acknowledgments",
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
        let sections: Vec<Section> = shown.iter().map(|(section, _)| *section).collect();
        assert_eq!(sections[..SECTIONS.len()], SECTIONS);
        assert_eq!(sections[SECTIONS.len()..], [Section::Thanks]);
    }

    #[test]
    fn rows_that_follow_one_another_in_a_group_share_a_card() {
        let general = &all()[0].1;
        assert_eq!(
            grouped(general),
            [
                (Group::Appearance, vec![Row::Theme, Row::Language]),
                (
                    Group::Background,
                    vec![Row::StartWithSystem, Row::KeepInTray]
                ),
                (Group::Privacy, vec![Row::Incognito]),
                (Group::Updates, vec![Row::Update]),
            ]
        );
        let thanks = &all()[5].1;
        let cards = grouped(thanks);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].1.len(), Credit::ALL.len());
        assert_eq!(cards[1], (Group::Whole, vec![Row::Credits]));
        // What a search leaves of a group is still one card.
        assert_eq!(
            grouped(&[Row::Theme, Row::KeepInTray, Row::Update]).len(),
            3
        );
        assert!(grouped(&[]).is_empty());
    }

    #[test]
    fn the_new_rows_are_found_by_what_they_are_called() {
        assert_eq!(
            shown(all(), "restart", words, named),
            [(Section::App, vec![Row::Update])]
        );
        assert_eq!(
            shown(all(), "dennis", words, named),
            [(Section::About, vec![Row::Developer])]
        );
        assert_eq!(
            shown(all(), "ffmpeg", words, named),
            [(Section::Thanks, vec![Row::Credit(Credit::Ffmpeg)])]
        );
        // The row to the acknowledgments, and the page of them whole.
        let thanked = shown(all(), "acknowledgments", words, named);
        assert_eq!(thanked.len(), 2);
        assert_eq!(thanked[0], (Section::About, vec![Row::Thanks]));
        assert_eq!(thanked[1].1.len(), Credit::ALL.len() + 1);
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
        assert_eq!(categories(&shown(all(), "", words, named)), SECTIONS);
        assert_eq!(
            categories(&shown(all(), "cach", words, named)),
            [Section::Storage]
        );
        assert!(categories(&shown(all(), "printer", words, named)).is_empty());
    }

    #[test]
    fn the_acknowledgments_are_a_page_of_about_and_found_under_it() {
        assert_eq!(category(Section::Thanks), Section::About);
        assert_eq!(opened_from(Section::About), None);
        assert_eq!(
            all()[4],
            (
                Section::About,
                vec![Row::About, Row::Developer, Row::Thanks]
            )
        );
        let found = shown(all(), "ffmpeg", words, named);
        assert_eq!(
            found,
            [(Section::Thanks, vec![Row::Credit(Credit::Ffmpeg)])]
        );
        assert_eq!(categories(&found), [Section::About]);
        // Found by their row's name and their page's, under one category.
        let named_so = shown(all(), "acknowledgments", words, named);
        assert_eq!(named_so[0], (Section::About, vec![Row::Thanks]));
        assert_eq!(categories(&named_so), [Section::About]);
    }

    #[test]
    fn the_settings_grow_with_the_window_between_their_least_and_their_most() {
        // The first window and the smallest: as small as they come.
        assert_eq!(size((1100.0, 760.0), 1.0), (WIDE, TALL));
        assert_eq!(size((800.0, 600.0), 1.0), (WIDE, TALL));
        // A window maximized on a 1920 by 1080 screen: their most.
        assert_eq!(size((1920.0, 1040.0), 1.0), (WIDEST, TALLEST));
        // Between them, a share of the window.
        let (wide, tall) = size((1600.0, 900.0), 1.0);
        assert!((wide - 928.0).abs() < 0.01 && (tall - 702.0).abs() < 0.01);
        // In points of the text: twice the text, half the points.
        assert_eq!(size((1920.0, 1040.0), 2.0), (WIDE, TALL));
    }

    #[test]
    fn the_categories_are_a_column_where_it_and_a_pane_fit() {
        // The smallest window, 800 wide, leaves the settings 744.
        assert!(two_panes(744.0, 1.0));
        assert!(two_panes(WIDE, 1.0));
        // Larger text in the smallest window: a row of drawings.
        assert!(!two_panes(744.0, 1.25));
        assert!(!two_panes(744.0, 2.0));
        // Twice the text where the window is wide: the column again.
        assert!(two_panes(2.0 * WIDE, 2.0));
    }

    #[test]
    fn one_section_is_shown_unless_something_is_typed() {
        let every = all();
        assert_eq!(
            section_shown(&every, Section::Storage, false),
            Some(Section::Storage)
        );
        assert_eq!(section_shown(&every, Section::Storage, true), None);
        assert_eq!(section_shown(&[], Section::App, false), None);
    }
}
