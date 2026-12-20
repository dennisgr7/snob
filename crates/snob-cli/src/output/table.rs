use comfy_table::{Attribute as Style, Cell, ContentArrangement, Table, presets};
use snob_core::filters::Attribute;
use snob_core::model::User;

use super::Presentation;

pub(crate) const HEADER: [&str; 4] = ["Username", "Full name", "Attributes", "With you"];

const PROFILE_NOTE: &str = "Profiles: https://www.instagram.com/<username>";

pub(crate) fn table(users: &[User], presentation: Presentation) -> String {
    if users.is_empty() {
        return String::new();
    }

    if presentation.hyperlinks {
        let linked = draw(users, presentation);
        if links_are_whole(&linked) {
            return linked;
        }
    }
    draw(
        users,
        Presentation {
            hyperlinks: false,
            ..presentation
        },
    )
}

fn links_are_whole(drawn: &str) -> bool {
    drawn.lines().all(|line| {
        let mut open = false;
        let mut rest = line;
        while let Some(at) = rest.find("\x1b]8;") {
            let after = &rest[at + "\x1b]8;".len()..];
            let Some(end) = after.find("\x1b\\") else {
                return false;
            };
            let address = after[..end].split_once(';').map_or("", |(_, uri)| uri);
            match (address.is_empty(), open) {
                (false, false) => open = true,
                (true, true) => open = false,
                _ => return false,
            }
            rest = &after[end + "\x1b\\".len()..];
        }
        !open
    })
}

fn without_styling(drawn: &str) -> String {
    let mut out = String::with_capacity(drawn.len());
    let mut rest = drawn;
    while let Some(at) = rest.find("\x1b[") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        match after.find(|c: char| ('@'..='~').contains(&c)) {
            Some(end) if after.as_bytes()[end] == b'm' => rest = &after[end + 1..],
            _ => {
                out.push_str("\x1b[");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn header_cells(names: &[&str], presentation: Presentation) -> Vec<Cell> {
    names
        .iter()
        .map(|name| {
            let cell = Cell::new(name);
            if presentation.color {
                cell.add_attribute(Style::Bold)
            } else {
                cell
            }
        })
        .collect()
}

fn draw(users: &[User], presentation: Presentation) -> String {
    let mut table = Table::new();
    table.load_style(presets::UTF8_FULL_CONDENSED);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    if let Some(width) = presentation.width {
        table.set_width(width);
    }

    table.set_header(header_cells(&HEADER, presentation));

    if presentation.color {
        table.enforce_styling();
    }

    for user in users {
        let name = user.safe_username();
        let username = if presentation.hyperlinks {
            hyperlink(&name, &user.profile_url())
        } else {
            name
        };
        table.add_row(vec![
            username,
            user.safe_full_name().unwrap_or_default(),
            attributes(user),
            standing(user).to_string(),
        ]);
    }

    let mut out = table.to_string();
    if !presentation.color {
        out = without_styling(&out);
    }
    out.push('\n');
    if !presentation.hyperlinks {
        out.push_str(PROFILE_NOTE);
        out.push('\n');
    }
    out
}

fn hyperlink(text: &str, url: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
}

pub(crate) fn attributes(user: &User) -> String {
    [
        (Attribute::Verified, "verified"),
        (Attribute::Private, "private"),
        (Attribute::NoPfp, "no-pfp"),
    ]
    .into_iter()
    .filter(|(attribute, _)| attribute.matches(user))
    .map(|(_, name)| name)
    .collect::<Vec<_>>()
    .join(", ")
}

pub(crate) fn standing(user: &User) -> &'static str {
    if user.you_follow == Some(true) {
        "you follow them"
    } else if user.you_requested == Some(true) {
        "you requested"
    } else {
        ""
    }
}

pub(crate) fn plain(users: &[User]) -> String {
    let mut out = String::new();
    for user in users {
        out.push_str(&user.safe_username());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Pk;

    fn user() -> User {
        User {
            pk: Pk::new(1),
            username: "one".into(),
            full_name: Some("One Person".into()),
            is_private: None,
            is_verified: None,
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        }
    }

    #[test]
    fn an_account_with_nothing_to_say_has_no_marks() {
        assert_eq!(attributes(&user()), "");
    }

    #[test]
    fn the_marks_are_spelled_the_way_the_filters_take_them() {
        let flagged = User {
            is_verified: Some(true),
            is_private: Some(true),
            ..user()
        };
        assert_eq!(attributes(&flagged), "verified, private");
    }

    #[test]
    fn a_default_avatar_counts_as_no_picture() {
        let hash = snob_core::filters::DEFAULT_AVATAR_HASHES[0];
        let plain_avatar = User {
            pfp_url: Some(format!("https://example.test/{hash}.jpg")),
            ..user()
        };
        assert_eq!(attributes(&plain_avatar), "no-pfp");
    }

    #[test]
    fn the_flag_marks_no_picture_whatever_the_address() {
        let flagged = User {
            pfp_url: Some("https://example.test/someone.jpg".into()),
            pfp_anonymous: Some(true),
            ..user()
        };
        assert_eq!(attributes(&flagged), "no-pfp");
        let hash = snob_core::filters::DEFAULT_AVATAR_HASHES[0];
        let said_not = User {
            pfp_url: Some(format!("https://example.test/{hash}.jpg")),
            pfp_anonymous: Some(false),
            ..user()
        };
        assert_eq!(attributes(&said_not), "");
    }

    #[test]
    fn a_row_says_how_you_stand_in_the_profile_views_words() {
        let follows = User {
            you_follow: Some(true),
            you_requested: Some(false),
            ..user()
        };
        assert_eq!(standing(&follows), "you follow them");
        let requested = User {
            you_follow: Some(false),
            you_requested: Some(true),
            ..user()
        };
        assert_eq!(standing(&requested), "you requested");
        let out = table(&[follows, requested], looking_at_a_terminal());
        assert!(out.contains("With you"), "{out}");
        assert!(out.contains("you follow them"), "{out}");
        assert!(out.contains("you requested"), "{out}");
        assert!(!out.to_lowercase().contains("friend"), "{out}");
    }

    #[test]
    fn what_is_not_known_leaves_the_cell_empty() {
        assert_eq!(standing(&user()), "");
        let neither = User {
            you_follow: Some(false),
            you_requested: Some(false),
            ..user()
        };
        assert_eq!(standing(&neither), "");
    }

    #[test]
    fn plain_is_one_name_per_line() {
        let two = vec![
            user(),
            User {
                username: "two".into(),
                ..user()
            },
        ];
        assert_eq!(plain(&two), "one\ntwo\n");
        assert_eq!(plain(&[]), "");
    }

    fn looking_at_a_terminal() -> Presentation {
        Presentation {
            interactive: true,
            hyperlinks: true,
            color: true,
            width: Some(80),
        }
    }

    #[test]
    fn the_table_has_headers_and_a_frame() {
        let out = table(&[user()], looking_at_a_terminal());
        assert!(out.contains("Username"), "{out}");
        assert!(out.contains("Attributes"), "{out}");
        assert!(out.contains('─'), "{out}");
    }

    #[test]
    fn a_username_carries_a_link_when_the_terminal_takes_one() {
        let out = table(&[user()], looking_at_a_terminal());
        assert!(
            out.contains("\x1b]8;;https://www.instagram.com/one/\x1b\\one\x1b]8;;\x1b\\"),
            "{out:?}"
        );
        assert!(
            !out.contains(PROFILE_NOTE),
            "spelling the address out is redundant here"
        );
    }

    #[test]
    fn without_link_support_the_address_is_named_once() {
        let presentation = Presentation {
            hyperlinks: false,
            ..looking_at_a_terminal()
        };
        let out = table(&[user()], presentation);
        assert!(out.contains(PROFILE_NOTE), "{out}");
        assert_eq!(out.matches("instagram.com").count(), 1, "{out}");
        assert!(!out.contains("\x1b]8"), "{out:?}");
    }

    #[test]
    fn without_color_the_links_and_the_frame_stay() {
        let presentation = Presentation {
            color: false,
            ..looking_at_a_terminal()
        };
        let out = table(&[user()], presentation);
        assert!(!out.contains("\x1b["), "{out:?}");
        assert!(out.contains("\x1b]8"), "{out:?}");
        assert!(out.contains('─'), "{out}");
    }

    #[test]
    fn with_color_the_header_is_styled() {
        let out = table(&[user()], looking_at_a_terminal());
        assert!(out.contains("\x1b["), "{out:?}");
    }

    #[test]
    fn a_wrapped_column_never_cuts_a_link_in_half() {
        let long = User {
            username: "a_long_but_ordinary_name".into(),
            full_name: Some("A very long name that will not fit on one line at all".into()),
            is_verified: Some(true),
            is_private: Some(true),
            ..user()
        };

        let mut fell_back = 0;
        for width in [40, 50, 60, 70, 80, 100, 120] {
            let out = table(
                std::slice::from_ref(&long),
                Presentation {
                    width: Some(width),
                    ..looking_at_a_terminal()
                },
            );

            assert!(
                links_are_whole(&out),
                "at {width} columns a link runs off the end of its line: {out:?}"
            );

            if out.contains(PROFILE_NOTE) {
                fell_back += 1;
                assert!(
                    !out.contains("\x1b]8"),
                    "the fallback says the address once instead of linking it: {out:?}"
                );
                let plainly = table(
                    std::slice::from_ref(&long),
                    Presentation {
                        hyperlinks: false,
                        width: Some(width),
                        ..looking_at_a_terminal()
                    },
                );
                assert_eq!(out, plainly, "at {width} columns");
            }
        }

        assert!(
            fell_back > 0,
            "the narrow widths are the ones this test is about"
        );
    }

    #[test]
    fn a_column_wide_enough_still_links() {
        let out = table(&[user()], looking_at_a_terminal());
        assert!(out.contains("\x1b]8;;"), "{out:?}");
        assert!(!out.contains(PROFILE_NOTE), "{out}");
    }

    #[test]
    fn an_empty_list_draws_nothing() {
        assert_eq!(table(&[], looking_at_a_terminal()), "");
    }

    #[test]
    fn a_narrow_terminal_is_respected_even_with_links() {
        let long = User {
            username: "a".repeat(60),
            full_name: Some("A very long name that will not fit on one line".into()),
            ..user()
        };
        let presentation = Presentation {
            width: Some(40),
            ..looking_at_a_terminal()
        };
        let out = table(&[long], presentation);
        for line in out.lines().filter(|l| !l.starts_with("Profiles:")) {
            let visible = strip_escapes(line).chars().count();
            assert!(visible <= 40, "{visible} columns: {line:?}");
        }
    }

    fn strip_escapes(line: &str) -> String {
        let mut out = String::new();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '\x1b' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some(']') => {
                    while let Some(inner) = chars.next() {
                        if inner == '\x07' || (inner == '\x1b' && chars.next_if_eq(&'\\').is_some())
                        {
                            break;
                        }
                    }
                }
                Some('[') => {
                    for inner in chars.by_ref() {
                        if ('@'..='~').contains(&inner) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn a_link_left_open_at_the_end_of_a_line_is_not_whole() {
        let link = |uri: &str| format!("\x1b]8;;{uri}\x1b\\");
        let whole = format!("│ {}name{} │ x │", link("https://a/"), link(""));
        assert!(links_are_whole(&whole));
        let left_open = format!(
            "│ {}na\x1b[0m │ x │\n│ {}me{} │",
            link("https://a/"),
            link("https://a/"),
            link("")
        );
        assert!(!links_are_whole(&left_open));
        let stray_closer = format!("│ me{} │", link(""));
        assert!(!links_are_whole(&stray_closer));
    }

    #[test]
    fn styling_is_taken_out_and_nothing_else() {
        let drawn = "│ \x1b]8;;https://a/\x1b\\name\x1b]8;;\x1b\\\x1b[0m │ \x1b[1mbold\x1b[22m │";
        assert_eq!(
            without_styling(drawn),
            "│ \x1b]8;;https://a/\x1b\\name\x1b]8;;\x1b\\ │ bold │"
        );
    }

    #[test]
    fn a_hostile_name_cannot_drive_the_terminal() {
        let link_in_a_name = User {
            username: "someone".into(),
            full_name: Some(format!(
                "{esc}]8;;http://evil.test{esc}\\Official{esc}]8;;{esc}\\",
                esc = '\x1b'
            )),
            ..user()
        };
        let out = table(&[link_in_a_name], looking_at_a_terminal());
        assert!(!out.contains("\x1b]8;;http://evil.test"), "{out:?}");
        assert_eq!(out.matches("\x1b]8").count(), 2, "{out:?}");

        let erases_the_line_above = User {
            full_name: Some(format!("clean{esc}[2K{esc}[A", esc = '\x1b')),
            ..user()
        };
        let plain = Presentation {
            hyperlinks: false,
            color: false,
            ..looking_at_a_terminal()
        };
        let out = table(&[erases_the_line_above], plain);
        assert!(!out.contains('\x1b'), "{out:?}");
        assert!(out.contains("clean"), "{out}");
    }

    #[test]
    fn a_hostile_username_cannot_drive_the_terminal_through_its_link() {
        let link_in_a_username = User {
            username: format!(
                "a{esc}\\{esc}]8;;http://evil.test{esc}\\Official",
                esc = '\x1b'
            ),
            ..user()
        };
        let out = table(&[link_in_a_username], looking_at_a_terminal());

        assert!(!out.contains("\x1b]8;;http://evil.test"), "{out:?}");
        assert_eq!(
            out.matches("\x1b]8").count(),
            2,
            "the only link in the row is the one this table put there: {out:?}"
        );
    }

    #[test]
    fn ordinary_names_survive_untouched() {
        let accented = User {
            username: "jose".into(),
            full_name: Some("Jos\u{e9} Mu\u{f1}oz \u{4e2d}\u{6587}".into()),
            ..user()
        };
        let out = table(&[accented], looking_at_a_terminal());
        assert!(
            out.contains("Jos\u{e9} Mu\u{f1}oz \u{4e2d}\u{6587}"),
            "{out}"
        );
    }

    #[test]
    fn wide_characters_do_not_panic() {
        let cjk = User {
            full_name: Some("\u{4e2d}\u{6587}\u{540d}\u{5b57}".into()),
            ..user()
        };
        let out = table(&[cjk], looking_at_a_terminal());
        assert!(out.contains('─'), "{out}");
    }
}
