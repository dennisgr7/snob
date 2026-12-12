//! **The one clap-free reader of a stored, checked job command line**: what
//! a front that runs no job (the app) reads a job's walk with. The command
//! line's `argv::check` parses with clap and walks the tokens with these same
//! lists, and a test there holds the two to the same answer for every line it
//! accepts.

use snob_core::model::ListKind;
use snob_core::sets::Crossing;

use super::Walk;

/// The flags a job's command may carry, beside the account it names.
pub const ALLOWED: &[&str] = &[
    "--format",
    "--no-interactive",
    "--offline",
    "--refresh",
    "--limit",
    "--max-pages",
    "--max-age",
    "--hide",
    "--only",
    "-y",
    "--yes",
    "--confirmed-via",
    "--confirmed-for",
    "--confirmed-agent",
    "--no-progress",
    "--same-day",
];

/// Of [`ALLOWED`], the flags that take a value.
pub const TAKES_A_VALUE: &[&str] = &[
    "--format",
    "--limit",
    "--max-pages",
    "--max-age",
    "--hide",
    "--only",
    "--confirmed-via",
    "--confirmed-for",
    "--confirmed-agent",
];

/// The commands a job may run and the lists each walks, in order.
pub fn command(name: &str) -> Option<(&'static str, &'static [ListKind])> {
    const BOTH: &[ListKind] = &[ListKind::Followers, ListKind::Following];
    Some(match name {
        "followers" => ("followers", &[ListKind::Followers]),
        "following" => ("following", &[ListKind::Following]),
        "unfollowers" => ("unfollowers", Crossing::Unfollowers.walk_order()),
        "fans" => ("fans", Crossing::Fans.walk_order()),
        // The earlier name, a hidden alias of the command line's.
        "friends" | "mutuals" => ("friends", Crossing::Friends.walk_order()),
        "scan" => ("scan", BOTH),
        _ => return None,
    })
}

/// Reads `args`, a stored command line with no program name, as the walk it
/// runs: the command from its first token, the lists that command walks, the
/// account as the first token that is neither a flag nor a flag's value (less
/// a leading `@`), and `--max-pages`; the line less `--no-progress`, as it is
/// run. A flag outside [`ALLOWED`], a value missing, or a format other than
/// JSON is refused, as the command line's check refuses it.
pub fn read(args: &[String]) -> Result<Walk, String> {
    let first = args.first().ok_or("a job needs a command to run")?;
    let (command, kinds) = command(first)
        .ok_or("a job walks a list: followers, following, unfollowers, fans, friends or scan")?;
    let mut kept = vec![first.clone()];
    let mut target = None;
    let mut max_pages = None;
    let mut rest = args[1..].iter();
    while let Some(token) = rest.next() {
        if !token.starts_with('-') {
            if target.is_some() {
                return Err("a job names one account".into());
            }
            target = Some(token.strip_prefix('@').unwrap_or(token).to_string());
            kept.push(token.clone());
            continue;
        }
        let (flag, inline) = match token.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
            _ => (token.as_str(), None),
        };
        if !ALLOWED.contains(&flag) {
            return Err(format!(
                "a job does not take {}",
                snob_core::model::printable(flag)
            ));
        }
        let value = if TAKES_A_VALUE.contains(&flag) {
            match inline {
                Some(value) => Some(value.to_string()),
                None => Some(
                    rest.next()
                        .ok_or_else(|| format!("{flag} needs a value"))?
                        .clone(),
                ),
            }
        } else if inline.is_some() {
            return Err(format!("{flag} takes no value"));
        } else {
            None
        };
        match flag {
            "--format" if value.as_deref() != Some("json") => {
                return Err("a job's result is JSON, so --format can only be json".into());
            }
            "--max-pages" => {
                max_pages = Some(
                    value
                        .as_deref()
                        .and_then(|pages| pages.parse::<u32>().ok())
                        .ok_or("--max-pages takes a number of pages")?,
                );
            }
            "--no-progress" => continue,
            _ => {}
        }
        kept.push(token.clone());
        if inline.is_none()
            && let Some(value) = value
        {
            kept.push(value);
        }
    }
    Ok(Walk {
        args: kept,
        command,
        kinds,
        target,
        max_pages,
    })
}

/// Of [`ALLOWED`], the flags that change nothing of what a walk reads or
/// answers: how a yes to it was given, that nobody is asked, and that no
/// progress is drawn. `--format` is always `json` in a line [`read`] takes.
const NOT_THE_WALK: &[&str] = &[
    "-y",
    "--yes",
    "--confirmed-via",
    "--confirmed-for",
    "--confirmed-agent",
    "--no-interactive",
    "--no-progress",
    "--format",
];

/// What tells one walk from another ([`Walk::key`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    command: &'static str,
    target: Option<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Walk {
    /// What makes two walks the same walk, so that a start of one is handed
    /// the job already running the other: the command, the account in any
    /// case, and the flags that shape what is read or answered, in any order
    /// and either form of a value; **never how a yes was given**, which each
    /// front asks for itself before it starts, nor `--no-interactive`.
    pub fn key(&self) -> Key {
        let mut flags = Vec::new();
        let mut rest = self.args.iter().skip(1);
        while let Some(token) = rest.next() {
            if !token.starts_with('-') {
                continue;
            }
            let (flag, value) = match token.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_string())),
                _ if TAKES_A_VALUE.contains(&token.as_str()) => {
                    (token.as_str(), rest.next().cloned())
                }
                _ => (token.as_str(), None),
            };
            if !NOT_THE_WALK.contains(&flag) {
                flags.push((flag.to_string(), value));
            }
        }
        flags.sort();
        Key {
            command: self.command,
            target: self.target.as_ref().map(|t| t.to_ascii_lowercase()),
            flags,
        }
    }

    /// Whether the two walk a list in common: the same account, by name, and
    /// a list each of them walks.
    pub fn overlaps(&self, other: &Walk) -> bool {
        let same_account = match (&self.target, &other.target) {
            (None, None) => true,
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        };
        same_account && self.kinds.iter().any(|kind| other.kinds.contains(kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_stored_line_reads_as_its_command_kinds_target_and_max_pages() {
        let walk = read(&line(
            "scan @someone -y --format json --max-pages=3 --hide verified --no-progress",
        ))
        .unwrap();
        assert_eq!(walk.command, "scan");
        assert_eq!(walk.kinds, [ListKind::Followers, ListKind::Following]);
        assert_eq!(walk.target.as_deref(), Some("someone"));
        assert_eq!(walk.max_pages, Some(3));
        assert_eq!(
            walk.args,
            line("scan @someone -y --format json --max-pages=3 --hide verified")
        );

        // A flag's value is never the account.
        let walk = read(&line("followers --max-age 6h --limit 5")).unwrap();
        assert_eq!(walk.target, None);
        assert_eq!(walk.kinds, [ListKind::Followers]);
        assert_eq!(walk.max_pages, None);
        let walk = read(&line("following --max-pages 2 other")).unwrap();
        assert_eq!(walk.target.as_deref(), Some("other"));
        assert_eq!(walk.max_pages, Some(2));

        for refused in [
            "",
            "profile someone",
            "follow someone -y",
            "--account x followers",
            "followers --format csv",
            "followers -o out.json",
            "followers --limit",
            "followers --refresh=yes",
            "followers a b",
            "followers --max-pages lots",
        ] {
            assert!(read(&line(refused)).is_err(), "{refused}");
        }
    }

    fn key(text: &str) -> Key {
        read(&line(text)).unwrap().key()
    }

    /// The same walk whoever started it and however its yes was given; a
    /// flag that changes what is read or answered makes another.
    #[test]
    fn a_walk_s_key_is_what_it_reads_and_answers() {
        let desktop = key("scan someone -y --format json");
        for same in [
            "scan @Someone --format json --no-interactive -y --confirmed-via=elicitation",
            "scan someone --format=json --no-interactive --confirmed-via chat --confirmed-for x",
            "scan --no-interactive SOMEONE --yes --format json --no-progress",
        ] {
            assert_eq!(key(same), desktop, "{same}");
        }
        for other in [
            "scan --format json",
            "scan another -y --format json",
            "followers someone -y --format json",
            "scan someone -y --format json --refresh",
            "scan someone -y --format json --only private",
            "scan someone -y --format json --max-pages 2",
        ] {
            assert_ne!(key(other), desktop, "{other}");
        }
        assert_eq!(key("friends"), key("mutuals --format json"));
        assert_eq!(
            key("followers --max-age 6h --limit=3"),
            key("followers --limit 3 --max-age=6h")
        );
    }

    #[test]
    fn two_walks_overlap_when_they_walk_a_list_of_the_same_account() {
        let walk = |text: &str| read(&line(text)).unwrap();
        assert!(walk("followers").overlaps(&walk("unfollowers")));
        assert!(!walk("followers").overlaps(&walk("following")));
        assert!(walk("fans someone").overlaps(&walk("following @Someone")));
        assert!(!walk("fans someone").overlaps(&walk("fans")));
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

        /// A line read from a job's file, whatever it holds, is read or
        /// refused, never a panic.
        #[test]
        fn reading_a_stored_line_never_panics(
            tokens in proptest::collection::vec(
                prop_oneof![
                    any::<String>(),
                    "(--|-)?[a-z=@0-9-]{0,14}",
                    proptest::sample::select(ALLOWED.to_vec()).prop_map(String::from),
                ],
                0..8,
            ),
        ) {
            if let Ok(walk) = read(&tokens) {
                prop_assert_eq!(walk.args.first(), tokens.first());
                prop_assert!(!walk.kinds.is_empty());
            }
        }
    }
}
