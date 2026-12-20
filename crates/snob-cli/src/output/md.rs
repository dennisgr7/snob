use snob_core::model::User;

use super::table;

pub(crate) fn table(users: &[User]) -> String {
    let mut out = String::new();
    out.push_str(&row(&table::HEADER.map(String::from)));
    out.push_str(&row(&table::HEADER.map(|_| "---".to_string())));
    for user in users {
        out.push_str(&row(&[
            link(user),
            escape(&user.safe_full_name().unwrap_or_default()),
            table::attributes(user),
            table::standing(user).to_string(),
        ]));
    }
    out
}

fn row(cells: &[String; table::HEADER.len()]) -> String {
    format!("| {} |\n", cells.join(" | "))
}

pub(crate) fn summary(
    target: &str,
    filtered: bool,
    followed_by: Option<&str>,
    counts: &[(&str, usize)],
) -> String {
    let mut out = format!("# Account summary of @{}\n\n", escape(target));
    if let Some(line) = followed_by {
        out.push_str(&format!("{}\n\n", escape(line)));
    }
    if filtered {
        out.push_str("Filters are active: the counts reflect them.\n\n");
    }
    out.push_str("| Count | Accounts |\n| --- | --- |\n");
    for (label, value) in counts {
        out.push_str(&format!("| {label} | {value} |\n"));
    }
    out
}

fn link(user: &User) -> String {
    format!(
        "[{}]({})",
        escape(&user.safe_username()),
        user.profile_url()
    )
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "\\|")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace("\r\n", " ")
        .replace(['\n', '\r'], " ")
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
            is_verified: Some(true),
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        }
    }

    #[test]
    fn a_username_is_a_link_to_the_profile() {
        let out = table(&[user()]);
        assert!(
            out.contains("| [one](https://www.instagram.com/one/) | One Person | verified |  |"),
            "{out}"
        );
    }

    #[test]
    fn a_bracket_in_a_name_cannot_end_the_link_early() {
        let out = table(&[User {
            username: "one](http://evil.test)".into(),
            ..user()
        }]);

        assert_eq!(
            out.matches("](https://www.instagram.com/").count(),
            1,
            "{out}"
        );
        assert!(
            out.contains("\\](http://evil.test)"),
            "the name's own bracket has to be escaped, not left to close the label: {out}"
        );
        assert!(out.contains("%5D"), "and encoded in the destination: {out}");
    }

    #[test]
    fn the_header_matches_the_terminal_table() {
        let out = table(&[]);
        let lines: Vec<_> = out.lines().collect();
        assert_eq!(
            lines,
            vec![
                "| Username | Full name | Attributes | With you |",
                "| --- | --- | --- | --- |"
            ]
        );
    }

    #[test]
    fn a_pipe_in_a_name_does_not_split_the_row() {
        let awkward = User {
            full_name: Some("a|b".into()),
            ..user()
        };
        let out = table(&[awkward]);
        let row = out.lines().nth(2).unwrap();
        assert!(row.contains("a\\|b"), "{row}");
        assert_eq!(row.matches(" | ").count(), 3, "{row}");
    }

    #[test]
    fn a_backslash_is_doubled_before_the_pipe_is_escaped() {
        let awkward = User {
            full_name: Some("a\\|b".into()),
            ..user()
        };
        let out = table(&[awkward]);
        assert!(out.contains("a\\\\\\|b"), "{out}");
    }

    #[test]
    fn a_row_says_how_you_stand_in_the_fourth_cell() {
        let out = table(&[User {
            you_follow: Some(true),
            you_requested: Some(false),
            ..user()
        }]);
        assert!(
            out.lines()
                .nth(2)
                .unwrap()
                .ends_with("| verified | you follow them |"),
            "{out}"
        );
    }

    #[test]
    fn a_newline_becomes_a_space() {
        let awkward = User {
            full_name: Some("two\nlines".into()),
            ..user()
        };
        let out = table(&[awkward]);
        assert_eq!(out.lines().count(), 3, "{out}");
        assert!(out.contains("two lines"), "{out}");
    }

    #[test]
    fn the_summary_names_the_account_and_its_counts() {
        let out = summary(
            "someone",
            false,
            None,
            &[("Unfollowers", 32), ("Fans", 197)],
        );
        assert!(out.contains("# Account summary of @someone"), "{out}");
        assert!(out.contains("| Unfollowers | 32 |"), "{out}");
        assert!(out.contains("| Fans | 197 |"), "{out}");
        assert!(!out.contains("Filters are active"), "{out}");
    }

    #[test]
    fn the_summary_says_when_filters_shaped_it() {
        let out = summary("someone", true, None, &[("Fans", 1)]);
        assert!(out.contains("Filters are active"), "{out}");
    }

    #[test]
    fn the_summary_can_open_with_who_you_both_know() {
        let out = summary(
            "someone",
            false,
            Some("Followed by @ana and @lu|is"),
            &[("Fans", 1)],
        );
        let heading = out.find("# Account").unwrap();
        let line = out.find("Followed by").unwrap();
        let table = out.find("| Count").unwrap();
        assert!(heading < line && line < table, "{out}");
        assert!(out.contains("@lu\\|is"), "{out}");
    }

    #[test]
    fn html_in_a_name_is_shown_as_text_not_rendered() {
        let out = table(&[User {
            full_name: Some(r#"<img src="https://somewhere.test/t.png"> &#8238;"#.into()),
            ..user()
        }]);
        assert!(!out.contains('<') && !out.contains('>'), "{out}");
        assert!(
            out.contains(r#"&lt;img src="https://somewhere.test/t.png"&gt; &amp;#8238;"#),
            "{out}"
        );
    }

    #[test]
    fn a_missing_name_leaves_the_cell_empty() {
        let nameless = User {
            full_name: None,
            ..user()
        };
        let out = table(&[nameless]);
        assert!(out.lines().nth(2).unwrap().contains("|  |"), "{out}");
    }
}
