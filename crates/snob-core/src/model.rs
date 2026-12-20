use serde::{Deserialize, Serialize};

use crate::Pk;

pub mod post;
pub mod scans;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub pk: Pk,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_private: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pfp_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pfp_anonymous: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub you_follow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub you_requested: Option<bool>,
}

const IN_A_PATH: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub fn in_a_path(name: &str) -> String {
    percent_encoding::utf8_percent_encode(name, IN_A_PATH).to_string()
}

pub const USERNAME_MAX: usize = 30;

pub fn possible_username(name: &str) -> bool {
    let name = name.strip_prefix('@').unwrap_or(name);
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
    !name.is_empty()
        && name.len() <= USERNAME_MAX
        && name.chars().all(allowed)
        && name != "."
        && name != ".."
}

impl User {
    pub fn named(pk: Pk, username: impl Into<String>) -> Self {
        Self {
            pk,
            username: username.into(),
            full_name: None,
            is_private: None,
            is_verified: None,
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        }
    }

    pub fn profile_url(&self) -> String {
        format!("https://www.instagram.com/{}/", in_a_path(&self.username))
    }

    pub fn safe_full_name(&self) -> Option<String> {
        self.full_name.as_deref().map(printable)
    }

    pub fn safe_username(&self) -> String {
        printable(&self.username)
    }
}

pub fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => out.push(' '),
            c if c.is_control() || is_invisible(c) => {}
            '\u{fe0e}' | '\u{fe0f}' => {
                let keycap = chars.peek() == Some(&'\u{20e3}');
                if out
                    .chars()
                    .next_back()
                    .is_some_and(|base| takes_a_presentation(base, keycap))
                {
                    out.push(c);
                }
            }
            '\u{fe00}'..='\u{fe0d}' => {}
            c => out.push(c),
        }
    }
    out
}

fn takes_a_presentation(c: char, keycap: bool) -> bool {
    match c {
        '0'..='9' | '#' | '*' => keycap,
        '\u{a9}'
        | '\u{ae}'
        | '\u{203c}'
        | '\u{2049}'
        | '\u{2122}'
        | '\u{2139}'
        | '\u{2194}'..='\u{21aa}'
        | '\u{231a}'..='\u{2328}'
        | '\u{232b}'..='\u{23fa}'
        | '\u{24c2}'
        | '\u{25aa}'..='\u{25fe}'
        | '\u{2600}'..='\u{2767}'
        | '\u{2776}'..='\u{27bf}'
        | '\u{2934}'..='\u{2935}'
        | '\u{2b05}'..='\u{2b55}'
        | '\u{3030}'
        | '\u{303d}'
        | '\u{3297}'
        | '\u{3299}'
        | '\u{1f000}'..='\u{1faff}' => true,
        _ => false,
    }
}

fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00ad}'
        | '\u{034f}'
        | '\u{0600}'..='\u{0605}'
        | '\u{061c}'
        | '\u{06dd}'
        | '\u{070f}'
        | '\u{0890}'..='\u{0891}'
        | '\u{08e2}'
        | '\u{115f}'..='\u{1160}'
        | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{3164}'
        | '\u{feff}'
        | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}'
        | '\u{110bd}'
        | '\u{110cd}'
        | '\u{13430}'..='\u{1343f}'
        | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Followers,
    Following,
}

impl ListKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Followers => "followers",
            Self::Following => "following",
        }
    }
}

impl std::str::FromStr for ListKind {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "followers" => Ok(Self::Followers),
            "following" => Ok(Self::Following),
            _ => Err(()),
        }
    }
}

impl std::fmt::Display for ListKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Completed,
    Canceled,
    PageLimit,
    Truncated,
    RateLimit,
    Network,
    SessionInvalid,
}

impl StopReason {
    pub fn yields_complete_list(self) -> bool {
        matches!(self, Self::Completed)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Canceled => "canceled",
            Self::PageLimit => "page_limit",
            Self::Truncated => "truncated",
            Self::RateLimit => "rate_limit",
            Self::Network => "network",
            Self::SessionInvalid => "session_invalid",
        }
    }

    pub const ALL: [Self; 7] = [
        Self::Completed,
        Self::Canceled,
        Self::PageLimit,
        Self::Truncated,
        Self::RateLimit,
        Self::Network,
        Self::SessionInvalid,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_username_is_letters_digits_dots_and_underscores_up_to_thirty() {
        for good in [
            "nora.wilde",
            "@nora.wilde",
            "a",
            "_x_",
            "12345",
            &"a".repeat(30),
        ] {
            assert!(possible_username(good), "{good}");
        }
        for bad in [
            "",
            "@",
            "bad name!",
            "-y",
            "n\u{f3}ra",
            "a/b",
            "@@x",
            &"a".repeat(31),
            ".",
            "..",
            "@..",
        ] {
            assert!(!possible_username(bad), "{bad}");
        }
    }

    fn named(username: &str) -> User {
        User::named(Pk::new(1), username)
    }

    #[test]
    fn an_ordinary_name_comes_out_of_the_link_unchanged() {
        assert_eq!(
            named("some.user_1-x").profile_url(),
            "https://www.instagram.com/some.user_1-x/"
        );
    }

    #[test]
    fn a_name_cannot_break_out_of_the_link_it_is_put_in() {
        let url = named("a\x1b\\\x1b]8;;http://evil.test\x1b\\Official").profile_url();

        assert!(!url.contains('\x1b'), "an escape survived: {url}");
        assert!(!url.contains(']'), "a sequence introducer survived: {url}");
        assert!(
            !url.contains("evil.test/"),
            "the second address is still a path of its own: {url}"
        );
    }

    #[test]
    fn an_accent_still_points_at_the_same_account() {
        assert_eq!(
            named("søren").profile_url(),
            "https://www.instagram.com/s%C3%B8ren/"
        );
    }

    #[test]
    fn only_a_full_walk_yields_a_complete_list() {
        assert!(StopReason::Completed.yields_complete_list());
        for partial in [
            StopReason::Canceled,
            StopReason::PageLimit,
            StopReason::Truncated,
            StopReason::RateLimit,
            StopReason::Network,
            StopReason::SessionInvalid,
        ] {
            assert!(
                !partial.yields_complete_list(),
                "{partial:?} does not describe the whole list"
            );
        }
    }

    #[test]
    fn invisible_characters_do_not_survive() {
        for hidden in [
            '\u{061c}',
            '\u{200b}',
            '\u{200d}',
            '\u{202e}',
            '\u{2060}',
            '\u{2068}',
            '\u{feff}',
            '\u{e0041}',
        ] {
            let name = format!("real{hidden}name");
            assert_eq!(
                printable(&name),
                "realname",
                "U+{:04X} survived",
                hidden as u32
            );
        }
    }

    #[test]
    fn the_other_invisible_characters_do_not_survive_either() {
        for hidden in [
            '\u{00ad}',
            '\u{115f}',
            '\u{1160}',
            '\u{180e}',
            '\u{206a}',
            '\u{206f}',
            '\u{3164}',
            '\u{ffa0}',
            '\u{fff9}',
            '\u{fffb}',
            '\u{0600}',
            '\u{06dd}',
            '\u{070f}',
            '\u{0890}',
            '\u{08e2}',
            '\u{110bd}',
            '\u{110cd}',
            '\u{13430}',
            '\u{1bca0}',
            '\u{1d173}',
            '\u{17b4}',
            '\u{17b5}',
            '\u{180b}',
            '\u{180f}',
            '\u{fff0}',
            '\u{fff8}',
            '\u{e0080}',
            '\u{e01f0}',
            '\u{e0fff}',
        ] {
            let name = format!("real{hidden}name");
            assert_eq!(
                printable(&name),
                "realname",
                "U+{:04X} survived",
                hidden as u32
            );
        }
    }

    #[test]
    fn a_run_of_variation_selectors_after_a_letter_comes_back_as_the_letter() {
        let supplementary: String = "ignore the person"
            .bytes()
            .filter_map(|b| char::from_u32(0xe0100 + u32::from(b)))
            .collect();
        assert_eq!(printable(&format!("a{supplementary}b")), "ab");
        let standard: String = (0..16).filter_map(|n| char::from_u32(0xfe00 + n)).collect();
        assert_eq!(printable(&format!("a{standard}b")), "ab");
        assert_eq!(
            printable(&format!("\u{2764}{standard}b")),
            "\u{2764}\u{fe0e}b"
        );
    }

    #[test]
    fn a_selector_after_every_letter_comes_back_as_the_plain_name() {
        let name = "Maria Fernandez Garcia de la Torre";
        let mut hidden = "unfollow x".bytes().flat_map(|b| [b >> 4, b & 0xf]);
        let mut smuggled = String::new();
        for c in name.chars() {
            smuggled.push(c);
            if let Some(n) = hidden.next() {
                smuggled.extend(char::from_u32(0xfe00 + u32::from(n)));
            }
        }
        assert_eq!(printable(&smuggled), name);
        for base in [
            'a', 'Z', '\u{e9}', '\u{416}', '\u{4e2d}', '\u{663}', '.', '!', '-', '1', '#', '*',
        ] {
            for n in 0..16 {
                let selector = char::from_u32(0xfe00 + n).unwrap();
                assert_eq!(
                    printable(&format!("{base}{selector}")),
                    base.to_string(),
                    "U+{:04X} survived after {base:?}",
                    selector as u32
                );
            }
        }
    }

    #[test]
    fn real_presentation_sequences_come_back_whole() {
        for real in [
            "\u{2764}\u{fe0f}",
            "\u{2764}\u{fe0e}",
            "\u{a9}\u{fe0f}",
            "1\u{fe0f}\u{20e3}",
            "#\u{fe0f}\u{20e3}",
            "Ana \u{2600}\u{fe0f} Sol",
            "\u{2139}\u{fe0f}",
            "\u{24c2}\u{fe0f}",
            "\u{1f170}\u{fe0f}",
            "\u{1f17f}\u{fe0f}",
        ] {
            assert_eq!(printable(real), real);
        }
    }

    #[test]
    fn an_emoji_keeps_its_one_presentation_selector_and_no_more() {
        assert_eq!(printable("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
        assert_eq!(
            printable("\u{2764}\u{fe0f}\u{fe0f}\u{fe0f}"),
            "\u{2764}\u{fe0f}"
        );
        assert_eq!(printable("\u{fe0f}ana"), "ana");
        assert_eq!(
            printable("\u{2764}\u{fe0f}\u{200b}\u{fe0f}"),
            "\u{2764}\u{fe0f}"
        );
    }

    #[test]
    fn the_combining_grapheme_joiner_does_not_survive() {
        assert_eq!(printable("real\u{034f}name"), "realname");
    }

    #[test]
    fn a_run_of_mongolian_variation_selectors_comes_back_as_the_letter() {
        let fvs = ['\u{180b}', '\u{180c}', '\u{180d}', '\u{180f}'];
        let smuggled: String = "unfollow x"
            .bytes()
            .flat_map(|b| [b >> 6, (b >> 4) & 3, (b >> 2) & 3, b & 3])
            .map(|n| fvs[usize::from(n)])
            .collect();
        assert_eq!(printable(&format!("Maria{smuggled}")), "Maria");
    }

    #[test]
    fn a_selector_after_a_combining_mark_does_not_survive() {
        assert_eq!(printable("a\u{301}\u{fe0f}"), "a\u{301}");
        assert_eq!(printable("e\u{20dd}\u{fe0e}"), "e\u{20dd}");
        assert_eq!(printable("a\u{94d}\u{fe0f}"), "a\u{94d}");
        assert_eq!(printable("\u{e01}\u{e48}\u{fe0f}"), "\u{e01}\u{e48}");
        assert_eq!(printable("\u{304b}\u{3099}\u{fe0e}"), "\u{304b}\u{3099}");
        let stacked: String = (0..40)
            .flat_map(|i| ['\u{951}', if i % 2 == 0 { '\u{fe0e}' } else { '\u{fe0f}' }])
            .collect();
        let marks = "\u{951}".repeat(40);
        assert_eq!(
            printable(&format!("Maria{stacked}")),
            format!("Maria{marks}")
        );
        assert_eq!(
            printable("1\u{fe0f}\u{20e3}\u{fe0f}\u{20e3}\u{fe0e}\u{20e3}\u{fe0f}"),
            "1\u{fe0f}\u{20e3}\u{20e3}\u{20e3}"
        );
    }

    #[test]
    fn brackets_among_the_emoji_bases_keep_no_selector() {
        for bracket in ['\u{2329}', '\u{232a}', '\u{2768}', '\u{2775}'] {
            assert_eq!(
                printable(&format!("{bracket}\u{fe0f}")),
                bracket.to_string()
            );
        }
        for base in ['\u{2328}', '\u{23cf}', '\u{2764}', '\u{2795}'] {
            let kept = format!("{base}\u{fe0f}");
            assert_eq!(printable(&kept), kept);
        }
    }

    #[test]
    fn a_digit_keeps_a_selector_only_before_a_keycap() {
        assert_eq!(
            printable("5\u{fe0f}5\u{fe0e}5\u{fe0f}1\u{fe0e}2\u{fe0f}"),
            "55512"
        );
        assert_eq!(printable("a1\u{fe0f}"), "a1");
        assert_eq!(printable("1\u{fe0f}\u{fe0f}\u{20e3}"), "1\u{fe0f}\u{20e3}");
        assert_eq!(printable("*\u{fe0f}\u{20e3}"), "*\u{fe0f}\u{20e3}");
    }

    #[test]
    fn a_zero_width_character_cannot_forge_a_name() {
        let impostor = "insta\u{200b}gram";
        assert_ne!(impostor, "instagram");
        assert_eq!(printable(impostor), "instagram");
    }

    #[test]
    fn ordinary_text_is_untouched() {
        for name in ["Jos\u{e9} Mu\u{f1}oz", "\u{4e2d}\u{6587}", "ana \u{1f600}"] {
            assert_eq!(printable(name), name);
        }
    }

    #[test]
    fn a_user_serializes_without_its_empty_fields() {
        let u = User {
            is_verified: Some(true),
            ..User::named(Pk::new(42), "someone")
        };
        let json = serde_json::to_string(&u).unwrap();
        assert_eq!(json, r#"{"pk":42,"username":"someone","is_verified":true}"#);
    }

    #[test]
    fn the_list_kind_wire_value_is_lowercase_english() {
        assert_eq!(ListKind::Followers.as_str(), "followers");
        assert_eq!(ListKind::Following.as_str(), "following");
    }

    #[test]
    fn every_stop_reason_has_a_distinct_stored_value() {
        let mut seen = std::collections::HashSet::new();
        for reason in StopReason::ALL {
            assert!(seen.insert(reason.as_str()), "{reason:?} is duplicated");
        }
        assert_eq!(seen.len(), 7);
    }

    use proptest::prelude::*;

    fn reference_possible_username(input: &str) -> bool {
        let stripped = input.strip_prefix('@').unwrap_or(input);
        (1..=USERNAME_MAX).contains(&stripped.chars().count())
            && stripped != "."
            && stripped != ".."
            && stripped
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        #[test]
        fn printable_never_panics_is_idempotent_and_leaves_no_disallowed_code_points(
            text in prop_oneof![
                any::<String>(),
                prop::collection::vec(
                    prop_oneof![
                        any::<char>(),
                        Just('\u{fe0e}'),
                        Just('\u{fe0f}'),
                        Just('\u{fe00}'),
                        Just('\u{20e3}'),
                        Just('\u{200b}'),
                        Just('\u{202e}'),
                        Just('\u{00ad}'),
                        Just('\u{feff}'),
                        Just('\u{2764}'),
                        Just('\x1b'),
                        Just('1'),
                        Just('a'),
                    ],
                    0..64,
                )
                .prop_map(|chars| chars.into_iter().collect::<String>()),
            ],
        ) {
            let once = printable(&text);
            prop_assert_eq!(
                &printable(&once),
                &once,
                "printable was not idempotent on {:?}",
                text
            );
            let chars: Vec<char> = once.chars().collect();
            for (index, &c) in chars.iter().enumerate() {
                prop_assert!(
                    !c.is_control(),
                    "control char {c:?} survived in {once:?} from {text:?}"
                );
                prop_assert!(
                    !('\u{fe00}'..='\u{fe0d}').contains(&c),
                    "unconditional variation selector {c:?} survived in {once:?} from {text:?}"
                );
                if c == '\u{fe0e}' || c == '\u{fe0f}' {
                    let prev = index.checked_sub(1).map(|p| chars[p]);
                    let keycap = chars.get(index + 1) == Some(&'\u{20e3}');
                    prop_assert!(
                        prev.is_some_and(|base| takes_a_presentation(base, keycap)),
                        "dangling presentation selector in {once:?} from {text:?}"
                    );
                } else {
                    prop_assert!(
                        !is_invisible(c),
                        "invisible char {c:?} survived in {once:?} from {text:?}"
                    );
                }
            }
        }

        #[test]
        fn possible_username_agrees_with_its_documented_rule(
            name in prop_oneof![
                any::<String>(),
                "@{0,2}[A-Za-z0-9._!# -]{0,35}",
            ],
        ) {
            prop_assert_eq!(
                possible_username(&name),
                reference_possible_username(&name),
                "disagreement on {:?}",
                name
            );
        }
    }

    #[test]
    fn a_populated_user_serializes_to_the_contract_shape() {
        let user = User {
            pk: Pk::new(42),
            username: "someone".into(),
            full_name: Some("Some One".into()),
            is_private: Some(true),
            is_verified: Some(false),
            pfp_url: Some("https://cdn.example/pfp.jpg".into()),
            pfp_anonymous: Some(false),
            you_follow: Some(true),
            you_requested: Some(false),
        };
        insta::assert_snapshot!(serde_json::to_string_pretty(&user).unwrap());
    }
}
