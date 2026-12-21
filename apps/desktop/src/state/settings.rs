use snob_core::Pk;
use snob_engine::local::storage::Kind;

use super::about::Credit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    App,
    Storage,
    Mcp,
    Diagnostics,
    About,
    Thanks,
}

pub const SECTIONS: [Section; 5] = [
    Section::App,
    Section::Mcp,
    Section::Diagnostics,
    Section::Storage,
    Section::About,
];

pub fn opened_from(section: Section) -> Option<Section> {
    match section {
        Section::Thanks => Some(Section::About),
        Section::App | Section::Storage | Section::Mcp | Section::Diagnostics | Section::About => {
            None
        }
    }
}

pub fn category(section: Section) -> Section {
    opened_from(section).unwrap_or(section)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Theme,
    Language,
    StartWithSystem,
    KeepInTray,
    Incognito,
    AskOwnScan,
    Update,
    StorageDisk,
    StorageKind(Kind),
    Accounts,
    Account(Pk),
    McpServer,
    McpClients,
    McpGrants,
    McpPermissions,
    McpAdvanced,
    DiagnosticsLevel,
    DiagnosticsFiles,
    DiagnosticsExport,
    About,
    Developer,
    Thanks,
    Credit(Credit),
    Credits,
}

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

pub fn group(row: Row) -> Group {
    match row {
        Row::Theme | Row::Language => Group::Appearance,
        Row::StartWithSystem | Row::KeepInTray => Group::Background,
        Row::Incognito | Row::AskOwnScan => Group::Privacy,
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

pub const MCP: [Row; 5] = [
    Row::McpServer,
    Row::McpClients,
    Row::McpGrants,
    Row::McpPermissions,
    Row::McpAdvanced,
];

pub const DIAGNOSTICS: [Row; 3] = [
    Row::DiagnosticsLevel,
    Row::DiagnosticsFiles,
    Row::DiagnosticsExport,
];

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
                Row::AskOwnScan,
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

pub fn before_signing_in(sections: Vec<(Section, Vec<Row>)>) -> Vec<(Section, Vec<Row>)> {
    sections
        .into_iter()
        .filter(|(section, _)| {
            matches!(
                section,
                Section::App | Section::Diagnostics | Section::About | Section::Thanks
            )
        })
        .collect()
}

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

pub const WIDE: f32 = 880.0;
pub const TALL: f32 = 640.0;

pub const SHARE_WIDE: f32 = 0.58;
pub const SHARE_TALL: f32 = 0.78;
pub const WIDEST: f32 = 1080.0;
pub const TALLEST: f32 = 800.0;

pub fn size(window: (f32, f32), scale: f32) -> (f32, f32) {
    (
        (window.0 * SHARE_WIDE / scale).clamp(WIDE, WIDEST),
        (window.1 * SHARE_TALL / scale).clamp(TALL, TALLEST),
    )
}

pub const COLUMN: f32 = 216.0;

pub const PANE_LEAST: f32 = 500.0;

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

pub fn two_panes(room: f32, scale: f32) -> bool {
    room >= (COLUMN + PANE_LEAST) * scale
}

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

    #[test]
    fn before_anyone_signs_in_only_the_general_the_diagnostics_and_about_are_offered() {
        let sections: Vec<Section> = before_signing_in(every(Vec::new()))
            .into_iter()
            .map(|(section, _)| section)
            .collect();
        assert_eq!(
            sections,
            [
                Section::App,
                Section::Diagnostics,
                Section::About,
                Section::Thanks
            ]
        );
    }

    fn words(row: Row) -> String {
        match row {
            Row::Theme => "Theme appearance dark light mode",
            Row::Language => "Language English Espa\u{f1}ol",
            Row::StartWithSystem => "Start with the system automations background",
            Row::KeepInTray => "Keep running when the window closes notification area",
            Row::Incognito => "Incognito privacy seen stories",
            Row::AskOwnScan => "Ask before scanning your account",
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
                (Group::Privacy, vec![Row::Incognito, Row::AskOwnScan]),
                (Group::Updates, vec![Row::Update]),
            ]
        );
        let thanks = &all()[5].1;
        let cards = grouped(thanks);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].1.len(), Credit::ALL.len());
        assert_eq!(cards[1], (Group::Whole, vec![Row::Credits]));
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
        let named_so = shown(all(), "acknowledgments", words, named);
        assert_eq!(named_so[0], (Section::About, vec![Row::Thanks]));
        assert_eq!(categories(&named_so), [Section::About]);
    }

    #[test]
    fn the_settings_grow_with_the_window_between_their_least_and_their_most() {
        assert_eq!(size((1100.0, 760.0), 1.0), (WIDE, TALL));
        assert_eq!(size((800.0, 600.0), 1.0), (WIDE, TALL));
        assert_eq!(size((1920.0, 1040.0), 1.0), (WIDEST, TALLEST));
        let (wide, tall) = size((1600.0, 900.0), 1.0);
        assert!((wide - 928.0).abs() < 0.01 && (tall - 702.0).abs() < 0.01);
        assert_eq!(size((1920.0, 1040.0), 2.0), (WIDE, TALL));
    }

    #[test]
    fn the_categories_are_a_column_where_it_and_a_pane_fit() {
        assert!(two_panes(744.0, 1.0));
        assert!(two_panes(WIDE, 1.0));
        assert!(!two_panes(744.0, 1.25));
        assert!(!two_panes(744.0, 2.0));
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
