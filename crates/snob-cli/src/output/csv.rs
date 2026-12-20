use anyhow::{Context, Result};
use snob_core::model::{User, printable};

use crate::output::USER_COLUMNS as HEADER;

pub(crate) fn rows(users: &[User]) -> Result<String> {
    let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
    writer
        .write_record(HEADER)
        .context("could not write the csv header")?;

    for user in users {
        let fields: [String; HEADER.len()] = [
            user.pk.to_string(),
            clean(&user.username),
            optional(user.full_name.as_deref()),
            flag(user.is_private),
            flag(user.is_verified),
            optional(user.pfp_url.as_deref()),
            flag(user.pfp_anonymous),
            flag(user.you_follow),
            flag(user.you_requested),
        ];
        writer
            .write_record(&fields)
            .with_context(|| format!("could not write the row for {}", user.safe_username()))?;
    }

    finish(writer)
}

pub(crate) fn single_row(header: &[&str], row: &[String]) -> Result<String> {
    many_rows(header, &[row.to_vec()])
}

pub(crate) fn many_rows(header: &[&str], rows: &[Vec<String>]) -> Result<String> {
    let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
    writer
        .write_record(header)
        .context("could not write the csv header")?;
    for row in rows {
        let fields: Vec<String> = row.iter().map(|field| clean(field)).collect();
        writer
            .write_record(&fields)
            .context("could not write a csv row")?;
    }
    finish(writer)
}

fn finish(writer: csv::Writer<Vec<u8>>) -> Result<String> {
    let bytes = writer
        .into_inner()
        .context("could not finish the csv")?
        .to_vec();
    String::from_utf8(bytes).context("the csv came out as invalid UTF-8")
}

fn flag(value: Option<bool>) -> String {
    match value {
        Some(true) => "true".into(),
        Some(false) => "false".into(),
        None => String::new(),
    }
}

fn optional(value: Option<&str>) -> String {
    value.map(clean).unwrap_or_default()
}

fn clean(field: &str) -> String {
    let field = printable(field);
    match field.chars().find(|c| !c.is_whitespace()) {
        Some('=' | '+' | '-' | '@') => format!("'{field}"),
        _ => field,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Pk;

    fn users() -> Vec<User> {
        vec![
            User {
                pk: Pk::new(1),
                username: "one".into(),
                full_name: Some("One Person".into()),
                is_private: Some(false),
                is_verified: Some(true),
                pfp_url: Some("https://example.test/a.jpg".into()),
                pfp_anonymous: Some(false),
                you_follow: Some(true),
                you_requested: Some(false),
            },
            User {
                pk: Pk::new(2),
                username: "two".into(),
                full_name: None,
                is_private: None,
                is_verified: None,
                pfp_url: None,
                pfp_anonymous: None,
                you_follow: None,
                you_requested: None,
            },
        ]
    }

    fn parse(text: &str) -> Vec<Vec<String>> {
        csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(text.as_bytes())
            .records()
            .map(|record| record.unwrap().iter().map(str::to_string).collect())
            .collect()
    }

    #[test]
    fn the_first_six_columns_stay_where_they_were_and_three_follow() {
        let out = rows(&users()).unwrap();
        assert_eq!(
            out.lines().next().unwrap(),
            "pk,username,full_name,is_private,is_verified,pfp_url,\
             pfp_anonymous,you_follow,you_requested"
        );
        let records = parse(&out);
        assert_eq!(
            records[1],
            [
                "1",
                "one",
                "One Person",
                "false",
                "true",
                "https://example.test/a.jpg",
                "false",
                "true",
                "false"
            ]
        );
    }

    #[test]
    fn an_unknown_attribute_is_empty_not_false() {
        let records = parse(&rows(&users()).unwrap());
        assert!(records.iter().all(|r| r.len() == 9), "{records:?}");

        let known = &records[1];
        assert_eq!(known[3], "false");
        assert_eq!(known[4], "true");

        let unknown = &records[2];
        assert_eq!(unknown[2], "");
        assert_eq!(unknown[3], "");
        assert_eq!(unknown[5], "");
        assert_eq!(&unknown[6..], ["", "", ""], "how it stands is not known");
    }

    #[test]
    fn commas_and_quotes_survive_but_a_newline_becomes_a_space() {
        let awkward = "Comma, \"quote\" and\na newline";
        let user = User {
            full_name: Some(awkward.into()),
            ..users()[0].clone()
        };
        let out = rows(&[user]).unwrap();
        assert_eq!(out.lines().count(), 2, "one account, one row: {out:?}");

        let records = parse(&out);
        assert_eq!(records[1][2], "Comma, \"quote\" and a newline");
    }

    #[test]
    fn a_name_that_looks_like_a_formula_is_defused() {
        for dangerous in ["=1+1", "+1", "-1", "@SUM(A1)"] {
            let user = User {
                full_name: Some(dangerous.into()),
                ..users()[0].clone()
            };
            let records = parse(&rows(&[user]).unwrap());
            assert_eq!(records[1][2], format!("'{dangerous}"), "{dangerous}");
        }
    }

    #[test]
    fn a_hostile_name_cannot_drive_the_terminal() {
        let user = User {
            username: "someone".into(),
            full_name: Some(format!(
                "{esc}]8;;http://evil.test{esc}\\Official{esc}]8;;{esc}\\",
                esc = '\x1b'
            )),
            pfp_url: Some(format!("https://example.test/a.jpg{}[2K", '\x1b')),
            ..users()[0].clone()
        };
        let out = rows(&[user]).unwrap();
        assert!(!out.contains('\x1b'), "{out:?}");
        assert!(out.contains("evil.test"), "{out}");
    }

    #[test]
    fn the_single_row_is_filtered_too() {
        let out = single_row(&["a"], &[format!("x{}[2K", '\x1b')]).unwrap();
        assert!(!out.contains('\x1b'), "{out:?}");
    }

    #[test]
    fn a_formula_behind_a_control_character_is_still_defused() {
        let user = User {
            full_name: Some(format!("{}=1+1", '\x1b')),
            ..users()[0].clone()
        };
        let records = parse(&rows(&[user]).unwrap());
        assert_eq!(records[1][2], "'=1+1");
    }

    #[test]
    fn a_formula_behind_whitespace_is_defused_too() {
        for hidden in ['\t', '\r', '\n', ' '] {
            let user = User {
                full_name: Some(format!("{hidden}=1+1")),
                ..users()[0].clone()
            };
            let records = parse(&rows(&[user]).unwrap());
            assert_eq!(
                records[1][2], "' =1+1",
                "a formula behind {hidden:?} reached the spreadsheet"
            );
        }
    }

    #[test]
    fn an_ordinary_name_is_left_alone() {
        let records = parse(&rows(&users()).unwrap());
        assert_eq!(records[1][2], "One Person");
    }

    #[test]
    fn an_empty_list_is_just_the_header() {
        let out = rows(&[]).unwrap();
        assert_eq!(out.lines().count(), 1);
    }

    #[test]
    fn a_single_row_carries_its_own_header() {
        let out = single_row(&["a", "b"], &["1".into(), "2".into()]).unwrap();
        assert_eq!(out.lines().collect::<Vec<_>>(), vec!["a,b", "1,2"]);
    }
}
