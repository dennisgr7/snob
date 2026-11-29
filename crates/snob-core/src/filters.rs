//! Filtering of account lists.

use std::borrow::Cow;
use std::collections::HashSet;

use crate::model::User;

/// URL fragments that identify Instagram's default avatar, which the API
/// hands back as if it were the account's own picture. The address tells it
/// where no answer flagged it ([`no_pfp`]), a list stored before the flag
/// was kept included. When Instagram changes it, add the new one.
///
/// The third is the file of the captures of 2026-11-13, 11-14 and 11-21,
/// whatever its size or path: 40 of 40 followers rows that said
/// `has_anonymous_profile_picture` pointed at it, and none of the 160 that
/// did not. The two before it are older, and kept for the lists stored then.
pub const DEFAULT_AVATAR_HASHES: [&str; 3] = [
    "44884218_345707102882519_2446069589734326272_n",
    "464760996_1254146839119862_3605321457742435801_n",
    "573323465_1219825463302212_7278921664109726296_n",
];

/// Whether `url` is the address of Instagram's default avatar.
pub fn is_default_avatar(url: &str) -> bool {
    DEFAULT_AVATAR_HASHES.iter().any(|d| url.contains(d))
}

/// Whether an account keeps Instagram's default picture: its flag where
/// Instagram said it, its address otherwise.
pub fn no_pfp(u: &User) -> bool {
    u.pfp_anonymous
        .unwrap_or_else(|| u.pfp_url.as_deref().is_some_and(is_default_avatar))
}

/// Attributes an account can be filtered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribute {
    Verified,
    Private,
    NoPfp,
}

impl Attribute {
    /// Whether an account has it. **`false` when the data is unknown**:
    /// hiding someone over an attribute they may not have is worse than
    /// showing them needlessly.
    pub fn matches(self, u: &User) -> bool {
        match self {
            Self::Verified => u.is_verified.unwrap_or(false),
            Self::Private => u.is_private.unwrap_or(false),
            Self::NoPfp => no_pfp(u),
        }
    }
}

/// What to let through. Written in one order whatever the set's, so two
/// equal filters bind an agent's yes and a held page alike.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Filter {
    /// Anyone matching any of these is dropped.
    pub hide: Vec<Attribute>,
    /// If non-empty, only accounts matching **all** of these pass.
    pub only: Vec<Attribute>,
    /// Usernames that never show up, lowercased.
    #[serde(serialize_with = "sorted")]
    pub excluded: HashSet<String>,
}

fn sorted<S: serde::Serializer>(names: &HashSet<String>, serializer: S) -> Result<S::Ok, S::Error> {
    let mut names: Vec<&String> = names.iter().collect();
    names.sort();
    serializer.collect_seq(names)
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.hide.is_empty() && self.only.is_empty() && self.excluded.is_empty()
    }

    pub fn allows(&self, u: &User) -> bool {
        !self.excludes(&u.username)
            && !self.hide.iter().any(|a| a.matches(u))
            && self.only.iter().all(|a| a.matches(u))
    }

    /// Asked per account of every list, so a name already in lowercase (as
    /// Instagram's are) is looked up as it is, with no copy made.
    fn excludes(&self, username: &str) -> bool {
        if self.excluded.is_empty() {
            return false;
        }
        let lowercased = if username
            .bytes()
            .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
        {
            Cow::Borrowed(username)
        } else {
            Cow::Owned(username.to_lowercase())
        };
        self.excluded.contains(&*lowercased)
    }

    pub fn apply(&self, users: Vec<User>) -> Vec<User> {
        if self.is_empty() {
            return users;
        }
        users.into_iter().filter(|u| self.allows(u)).collect()
    }
}

/// One narrowing of a list by one attribute, as a scan's sets are narrowed:
/// the five the command line spells with `--hide` and `--only`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Narrow {
    Verified,
    NotVerified,
    Public,
    Private,
    NoPfp,
}

impl Narrow {
    pub const ALL: [Self; 5] = [
        Self::Verified,
        Self::NotVerified,
        Self::Public,
        Self::Private,
        Self::NoPfp,
    ];

    /// The filter it is. **An account whose privacy is not known counts as
    /// public, never as private** ([`Attribute::matches`]).
    pub fn filter(self) -> Filter {
        let (hide, only) = match self {
            Self::Verified => (vec![], vec![Attribute::Verified]),
            Self::NotVerified => (vec![Attribute::Verified], vec![]),
            Self::Public => (vec![Attribute::Private], vec![]),
            Self::Private => (vec![], vec![Attribute::Private]),
            Self::NoPfp => (vec![], vec![Attribute::NoPfp]),
        };
        Filter {
            hide,
            only,
            excluded: HashSet::new(),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::NotVerified => "not-verified",
            Self::Public => "public",
            Self::Private => "private",
            Self::NoPfp => "no-pfp",
        }
    }
}

/// Reads a list of usernames, one per line, tolerating a leading at sign,
/// surrounding space, blank lines and `#` comments.
///
/// **And a byte-order mark**, which `str::trim` does not remove (U+FEFF is
/// `Cf`, not `White_Space`): the first name of a file written by Notepad or
/// PowerShell 5.1 would otherwise match nobody, silently. The `@` comes off
/// before the last trim, so `@ alice` is `alice`.
pub fn parse_username_list(contents: &str) -> HashSet<String> {
    contents
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|l| l.trim().trim_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.trim_start_matches('@').trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pk;

    fn user(name: &str) -> User {
        User::named(Pk::new(1), name)
    }

    fn verified() -> User {
        User {
            is_verified: Some(true),
            ..user("celebrity")
        }
    }

    fn private() -> User {
        User {
            is_private: Some(true),
            ..user("reserved")
        }
    }

    fn without_picture() -> User {
        User {
            pfp_url: Some(format!(
                "https://scontent.cdninstagram.com/v/{}.jpg",
                DEFAULT_AVATAR_HASHES[0]
            )),
            ..user("faceless")
        }
    }

    #[test]
    fn an_empty_filter_drops_nobody() {
        let f = Filter::default();
        let list = vec![verified(), private(), user("plain")];
        assert_eq!(f.apply(list).len(), 3);
    }

    #[test]
    fn hide_drops_whoever_matches() {
        let f = Filter {
            hide: vec![Attribute::Verified],
            ..Default::default()
        };
        let left = f.apply(vec![verified(), user("plain")]);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].username, "plain");
    }

    #[test]
    fn only_requires_every_attribute() {
        let f = Filter {
            only: vec![Attribute::Verified, Attribute::Private],
            ..Default::default()
        };
        let both = User {
            is_private: Some(true),
            ..verified()
        };
        assert!(f.allows(&both));
        assert!(!f.allows(&verified()));
        assert!(!f.allows(&private()));
    }

    #[test]
    fn the_default_avatar_is_recognized() {
        assert!(Attribute::NoPfp.matches(&without_picture()));
        assert!(!Attribute::NoPfp.matches(&user("has_a_picture")));

        let own_picture = User {
            pfp_url: Some("https://scontent.cdninstagram.com/v/their_own.jpg".into()),
            ..user("has_a_picture")
        };
        assert!(!Attribute::NoPfp.matches(&own_picture));
    }

    /// The two addresses the captures of 2026-11-13 and 11-21 served it
    /// under: unsized on a list row and the profile query, sized on explore.
    #[test]
    fn todays_default_avatar_is_recognized_whatever_its_size_and_path() {
        for url in [
            "https://scontent.cdninstagram.com/v/t51.89012-19/573323465_1219825463302212_7278921664109726296_n.png?stp=dst-jpg_tt6",
            "https://scontent.cdninstagram.com/v/t51.2885-19/573323465_1219825463302212_7278921664109726296_n.png?stp=dst-jpg_e0_s150x150_tt6",
        ] {
            let faceless = User {
                pfp_url: Some(url.into()),
                ..user("faceless")
            };
            assert!(Attribute::NoPfp.matches(&faceless), "{url}");
            assert!(is_default_avatar(url));
        }
        let own = "https://scontent.cdninstagram.com/v/t51.82787-19/700000001_18000000000000001_1000000000000000001_n.jpg?stp=dst-jpg_s150x150_tt6";
        assert!(!is_default_avatar(own));
    }

    #[test]
    fn the_flag_decides_where_instagram_said_it_and_the_address_where_it_did_not() {
        let flagged_with_its_own = User {
            pfp_anonymous: Some(true),
            pfp_url: Some("https://scontent.cdninstagram.com/v/their_own.jpg".into()),
            ..user("flagged")
        };
        assert!(Attribute::NoPfp.matches(&flagged_with_its_own));

        let unflagged_with_the_default = User {
            pfp_anonymous: Some(false),
            ..without_picture()
        };
        assert!(!Attribute::NoPfp.matches(&unflagged_with_the_default));

        assert!(without_picture().pfp_anonymous.is_none());
        assert!(Attribute::NoPfp.matches(&without_picture()));
    }

    /// Data we do not have cannot make anyone disappear from the list.
    #[test]
    fn unknown_does_not_count_as_matching() {
        let no_data = user("mystery");
        assert!(!Attribute::Verified.matches(&no_data));
        assert!(!Attribute::Private.matches(&no_data));
        assert!(!Attribute::NoPfp.matches(&no_data));

        let f = Filter {
            hide: vec![Attribute::Verified],
            ..Default::default()
        };
        assert!(f.allows(&no_data), "not hidden just in case");
    }

    #[test]
    fn exclusion_ignores_case_and_the_at_sign() {
        let f = Filter {
            excluded: parse_username_list("@Friend\nother"),
            ..Default::default()
        };
        assert!(!f.allows(&user("friend")));
        assert!(!f.allows(&user("FRIEND")));
        assert!(!f.allows(&user("other")));
        assert!(f.allows(&user("stranger")));
    }

    #[test]
    fn the_username_list_tolerates_how_people_write_it() {
        let read = parse_username_list(
            "# people I keep\n\
             @one\n\
             \n\
               two  \n\
             THREE\n\
             @ four\n\
             @\n",
        );
        assert_eq!(read.len(), 4, "{read:?}");
        assert!(read.contains("one"));
        assert!(read.contains("two"));
        assert!(read.contains("three"));
        // A space after the sign is how it is typed when the sign is an
        // afterthought; stripped after the trim, the key would be " four".
        assert!(read.contains("four"), "{read:?}");
        assert!(!read.contains(""), "a bare sign is not an account");
    }

    /// The file the tool is handed on Windows most of the time.
    ///
    /// `str::trim` goes by `White_Space`, which does not contain U+FEFF, so a
    /// plain trim leaves the first key as `"\u{feff}alice"` — a string no
    /// username equals. Only the first line is affected, so the file looks
    /// read: the exclusion applies to everyone in it except line one.
    #[test]
    fn a_byte_order_mark_does_not_hide_the_first_name() {
        let read = parse_username_list("\u{feff}alice\nbob\n");

        assert!(read.contains("alice"), "{read:?}");
        assert!(read.contains("bob"), "{read:?}");
        assert_eq!(read.len(), 2);

        let f = Filter {
            excluded: read,
            ..Default::default()
        };
        assert!(
            !f.allows(&user("alice")),
            "the name the file exists to hide"
        );
    }

    #[test]
    fn each_narrowing_is_the_filter_the_command_line_spells() {
        let spelled = |narrow: Narrow| {
            let filter = narrow.filter();
            (filter.hide, filter.only)
        };
        assert_eq!(
            spelled(Narrow::Verified),
            (vec![], vec![Attribute::Verified])
        );
        assert_eq!(
            spelled(Narrow::NotVerified),
            (vec![Attribute::Verified], vec![])
        );
        assert_eq!(spelled(Narrow::Public), (vec![Attribute::Private], vec![]));
        assert_eq!(spelled(Narrow::Private), (vec![], vec![Attribute::Private]));
        assert_eq!(spelled(Narrow::NoPfp), (vec![], vec![Attribute::NoPfp]));
        let names: Vec<&str> = Narrow::ALL.iter().map(|narrow| narrow.as_str()).collect();
        assert_eq!(
            names,
            ["verified", "not-verified", "public", "private", "no-pfp"]
        );
        for narrow in Narrow::ALL {
            assert!(narrow.filter().excluded.is_empty());
        }
    }

    #[test]
    fn an_account_whose_privacy_is_not_known_is_public_and_never_private() {
        let unknown = user("mystery");
        assert!(Narrow::Public.filter().allows(&unknown));
        assert!(!Narrow::Private.filter().allows(&unknown));
        assert!(Narrow::Private.filter().allows(&private()));
        assert!(!Narrow::Public.filter().allows(&private()));
        // Every account is in exactly one of the two.
        for u in [unknown, private(), verified(), user("plain")] {
            assert_ne!(
                Narrow::Public.filter().allows(&u),
                Narrow::Private.filter().allows(&u)
            );
            assert_ne!(
                Narrow::Verified.filter().allows(&u),
                Narrow::NotVerified.filter().allows(&u)
            );
        }
    }

    #[test]
    fn hide_beats_only() {
        // If something is on both lists it does not show up: hiding is an
        // explicit refusal and should weigh more.
        let f = Filter {
            hide: vec![Attribute::Verified],
            only: vec![Attribute::Verified],
            ..Default::default()
        };
        assert!(!f.allows(&verified()));
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        /// Any exclusion file contents can be read without panicking.
        #[test]
        fn parsing_a_username_list_never_panics_on_any_text(
            text in prop_oneof![
                any::<String>(),
                "[\u{feff}#A-Za-z0-9._! -]{0,80}",
            ],
        ) {
            let _ = parse_username_list(&text);
        }

        /// A name read from a list is compared as it is stored: lowercased and
        /// trimmed. A line that cannot be a username is kept, and matches nobody.
        #[test]
        fn every_name_read_from_a_list_is_trimmed_and_lowercased(
            text in prop_oneof![
                any::<String>(),
                "[\u{feff}#@A-Za-z0-9._! -]{0,80}",
            ],
        ) {
            for name in parse_username_list(&text) {
                prop_assert!(!name.is_empty(), "from {:?}", text);
                prop_assert_eq!(name.trim(), name.as_str(), "from {:?}", text);
                prop_assert_eq!(name.to_lowercase(), name.clone(), "from {:?}", text);
            }
        }
    }
}
