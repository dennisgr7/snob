use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct MediaPk(u64);

impl MediaPk {
    pub const fn new(pk: u64) -> Self {
        Self(pk)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for MediaPk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<'de> Deserialize<'de> for MediaPk {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(u64),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Number(n) => Ok(Self(n)),
            Raw::Text(text) => text.parse().map(Self).map_err(D::Error::custom),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CommentPk(u64);

pub const MOST_COMMENT_PK_DIGITS: usize = 20;

impl CommentPk {
    pub const fn new(pk: u64) -> Self {
        Self(pk)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn parse(text: &str) -> Option<Self> {
        let digits = (1..=MOST_COMMENT_PK_DIGITS).contains(&text.len())
            && text.bytes().all(|b| b.is_ascii_digit());
        if !digits {
            return None;
        }
        text.parse::<u64>().ok().filter(|n| *n != 0).map(Self)
    }
}

impl fmt::Display for CommentPk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Opens {
    Post,
    Reel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcode {
    code: String,
    opens: Opens,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotALink {
    #[error("that is not an Instagram address")]
    Host,
    #[error("that address names no post or reel")]
    Path,
    #[error("that is not a post's code")]
    Code,
}

const PK_CHARS: usize = 11;

const LONGEST: usize = 64;

fn known_tail(tail: &[&str]) -> bool {
    let digits = |pk: &str| !pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit());
    match tail {
        [] | ["liked_by"] => true,
        ["c", comment] => digits(comment),
        ["c", comment, "r", reply] => digits(comment) && digits(reply),
        _ => false,
    }
}

impl Shortcode {
    pub fn parse(input: &str) -> Result<Self, NotALink> {
        let input = input.trim();
        if !input.contains('/') && !input.contains('.') {
            return Self::of(input, Opens::Post);
        }
        let with_scheme = if input.contains("://") {
            input.to_string()
        } else {
            format!("https://{input}")
        };
        let url = url::Url::parse(&with_scheme).map_err(|_| NotALink::Host)?;
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        if !matches!(url.scheme(), "http" | "https")
            || !(host == "instagram.com" || host.ends_with(".instagram.com"))
        {
            return Err(NotALink::Host);
        }
        let segments: Vec<&str> = url
            .path_segments()
            .map(|s| s.filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let opens_of = |kind: &str| match kind {
            "p" | "tv" => Some(Opens::Post),
            "reel" | "reels" => Some(Opens::Reel),
            _ => None,
        };
        let (opens, code) = match segments.as_slice() {
            [kind, code, tail @ ..] if opens_of(kind).is_some() && known_tail(tail) => {
                (opens_of(kind), *code)
            }
            [_, kind, code, tail @ ..] if opens_of(kind).is_some() && known_tail(tail) => {
                (opens_of(kind), *code)
            }
            _ => return Err(NotALink::Path),
        };
        Self::of(code, opens.unwrap_or(Opens::Post))
    }

    pub fn of_code(code: &str, opens: Opens) -> Result<Self, NotALink> {
        Self::of(code, opens)
    }

    fn of(code: &str, opens: Opens) -> Result<Self, NotALink> {
        if code.starts_with('-') {
            return Err(NotALink::Code);
        }
        let valid = (PK_CHARS..=LONGEST).contains(&code.len())
            && code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !valid || pk_of(code).is_none() {
            return Err(NotALink::Code);
        }
        Ok(Self {
            code: code.to_string(),
            opens,
        })
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn opens(&self) -> Opens {
        self.opens
    }

    pub fn pk(&self) -> MediaPk {
        pk_of(&self.code).unwrap_or(MediaPk(0))
    }

    pub fn page(&self) -> String {
        page_of(&self.code, self.opens)
    }
}

pub fn page_of(code: &str, opens: Opens) -> String {
    match opens {
        Opens::Post => format!("/p/{code}/"),
        Opens::Reel => format!("/reel/{code}/"),
    }
}

pub fn code_of(pk: MediaPk) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    (0..PK_CHARS)
        .rev()
        .map(|i| ALPHABET[((u128::from(pk.0) >> (6 * i)) & 63) as usize] as char)
        .collect()
}

pub fn pk_of(code: &str) -> Option<MediaPk> {
    let head = code.get(..PK_CHARS)?;
    let mut n: u128 = 0;
    for byte in head.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        n = n * 64 + u128::from(digit);
    }
    u64::try_from(n).ok().filter(|n| *n != 0).map(MediaPk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_pk_is_digits_and_nothing_else() {
        assert_eq!(
            CommentPk::parse("18012345678901234"),
            Some(CommentPk::new(18_012_345_678_901_234))
        );
        assert_eq!(CommentPk::parse("7"), Some(CommentPk::new(7)));
        for bad in [
            "",
            "0",
            "00",
            "-1",
            "+1",
            " 1",
            "1 ",
            "12a",
            "1/2",
            "\u{ff11}\u{ff12}",
            "99999999999999999999",
            "123456789012345678901",
        ] {
            assert_eq!(CommentPk::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_code_is_its_pk_in_base64() {
        for (code, pk) in [
            ("DTYHCKvDNxy", 3_807_824_420_233_075_826),
            ("DYflVZABgAL", 3_900_000_000_000_000_011),
            ("DdzD6j1xc7w", 3_995_554_512_760_065_776),
            (
                "DdzEShhEWCRnxelCuqsxG5vhMRx3FuF81XXoEM0",
                3_995_556_159_532_654_737,
            ),
        ] {
            assert_eq!(pk_of(code), Some(MediaPk::new(pk)), "{code}");
            assert_eq!(code_of(MediaPk::new(pk)), code[..PK_CHARS], "{code}");
        }
    }

    #[test]
    fn a_link_is_read_by_its_path_alone() {
        for (link, code, opens) in [
            (
                "https://www.instagram.com/p/DTYHCKvDNxy/",
                "DTYHCKvDNxy",
                Opens::Post,
            ),
            (
                "https://www.instagram.com/reel/DYflVZABgAL/?utm_source=ig_web_copy_link&igsh=x",
                "DYflVZABgAL",
                Opens::Reel,
            ),
            (
                "instagram.com/reels/DYflVZABgAL",
                "DYflVZABgAL",
                Opens::Reel,
            ),
            (
                "https://www.instagram.com/someone/p/DTYHCKvDNxy/?img_index=2#top",
                "DTYHCKvDNxy",
                Opens::Post,
            ),
            ("  DTYHCKvDNxy  ", "DTYHCKvDNxy", Opens::Post),
            (
                "http://m.instagram.com/tv/DTYHCKvDNxy/",
                "DTYHCKvDNxy",
                Opens::Post,
            ),
        ] {
            let parsed = Shortcode::parse(link).unwrap();
            assert_eq!(parsed.code(), code, "{link}");
            assert_eq!(parsed.opens(), opens, "{link}");
        }
        let reel = Shortcode::parse("https://www.instagram.com/reel/DYflVZABgAL/?a=b").unwrap();
        assert_eq!(reel.page(), "/reel/DYflVZABgAL/");
        assert_eq!(reel.pk(), MediaPk::new(3_900_000_000_000_000_011));
        let post = Shortcode::parse("DTYHCKvDNxy").unwrap();
        assert_eq!(post.page(), "/p/DTYHCKvDNxy/");
    }

    #[test]
    fn a_bare_code_opens_on_the_page_named_and_nothing_else_is_one() {
        let reel = Shortcode::of_code("DYflVZABgAL", Opens::Reel).unwrap();
        assert_eq!(reel.page(), "/reel/DYflVZABgAL/");
        assert_eq!(reel.pk(), MediaPk::new(3_900_000_000_000_000_011));
        let post = Shortcode::of_code("DYflVZABgAL", Opens::Post).unwrap();
        assert_eq!(post.page(), "/p/DYflVZABgAL/");
        for bad in [
            "",
            "DYflVZABgA",
            "instagram.com/p/DYflVZABgAL/",
            "/p/DYflVZABgAL/",
            "DYflVZABgAL/..",
            "DYflVZABgAL?a=b",
            "-YflVZABgAL",
            "AAAAAAAAAAA",
            " DYflVZABgAL",
        ] {
            assert_eq!(
                Shortcode::of_code(bad, Opens::Reel),
                Err(NotALink::Code),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_likers_link_is_read_for_its_code() {
        for link in [
            "https://www.instagram.com/p/DTYHCKvDNxy/liked_by/",
            "https://www.instagram.com/p/DTYHCKvDNxy/c/18000000000000001/",
            "https://www.instagram.com/p/DTYHCKvDNxy/c/18000000000000001/r/18000000000000002/",
            "https://www.instagram.com/someone/p/DTYHCKvDNxy/liked_by/",
        ] {
            let parsed = Shortcode::parse(link).unwrap();
            assert_eq!(parsed.code(), "DTYHCKvDNxy", "{link}");
            assert_eq!(parsed.page(), "/p/DTYHCKvDNxy/", "{link}");
        }
    }

    #[test]
    fn anything_else_names_no_post() {
        for (link, why) in [
            ("https://example.com/p/DTYHCKvDNxy/", NotALink::Host),
            (
                "https://instagram.com.example.com/p/DTYHCKvDNxy/",
                NotALink::Host,
            ),
            ("ftp://www.instagram.com/p/DTYHCKvDNxy/", NotALink::Host),
            ("https://www.instagram.com/someone/", NotALink::Path),
            (
                "https://www.instagram.com/stories/someone/1/",
                NotALink::Path,
            ),
            (
                "https://www.instagram.com/p/DTYHCKvDNxy/a/b/",
                NotALink::Path,
            ),
            (
                "https://www.instagram.com/p/DTYHCKvDNxy/liked_by/more/",
                NotALink::Path,
            ),
            (
                "https://www.instagram.com/p/DTYHCKvDNxy/c/abc/",
                NotALink::Path,
            ),
            (
                "https://www.instagram.com/p/DTYHCKvDNxy/c/1/r/",
                NotALink::Path,
            ),
            (
                "https://www.instagram.com/p/DTYHCKvDNxy/permalink/",
                NotALink::Path,
            ),
            ("https://www.instagram.com/p/short/", NotALink::Code),
            ("-TYHCKvDNxy", NotALink::Code),
            ("https://www.instagram.com/p/-TYHCKvDNxy/", NotALink::Code),
            ("https://www.instagram.com/p/DTYHCKv%2FNxy/", NotALink::Code),
            ("DTYHCK", NotALink::Code),
            ("AAAAAAAAAAA", NotALink::Code),
            ("zzzzzzzzzzz", NotALink::Code),
        ] {
            assert_eq!(Shortcode::parse(link), Err(why.clone()), "{link}");
        }
    }

    #[test]
    fn a_pk_reads_from_a_number_or_its_digits() {
        let pk: MediaPk = serde_json::from_str("3807824420233075826").unwrap();
        assert_eq!(pk, MediaPk::new(3_807_824_420_233_075_826));
        let pk: MediaPk = serde_json::from_str(r#""3807824420233075826""#).unwrap();
        assert_eq!(pk.to_string(), "3807824420233075826");
        assert!(serde_json::from_str::<MediaPk>(r#""x""#).is_err());
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        #[test]
        fn parsing_a_shortcode_or_comment_pk_never_panics_on_any_text(
            text in prop_oneof![
                any::<String>(),
                "[A-Za-z0-9_/:.?=&%#-]{0,80}",
                (
                    prop::sample::select(&[
                        "https://www.instagram.com/p/",
                        "https://instagram.com/reel/",
                        "https://www.instagram.com/u/tv/",
                    ][..]),
                    any::<String>(),
                )
                    .prop_map(|(prefix, rest)| format!("{prefix}{rest}")),
            ],
        ) {
            let _ = Shortcode::parse(&text);
            let _ = CommentPk::parse(&text);
        }
    }
}
