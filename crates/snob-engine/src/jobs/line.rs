use std::time::Duration;

use snob_core::filters::Attribute;
use snob_core::model::ListKind;
use snob_core::sets::Crossing;

use super::Walk;

pub const NOT_A_WALK: &str =
    "a job walks a list: followers, following, unfollowers, fans, friends or scan";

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

pub fn command(name: &str) -> Option<(&'static str, &'static [ListKind])> {
    const BOTH: &[ListKind] = &[ListKind::Followers, ListKind::Following];
    Some(match name {
        "followers" => ("followers", &[ListKind::Followers]),
        "following" => ("following", &[ListKind::Following]),
        "unfollowers" => ("unfollowers", Crossing::Unfollowers.walk_order()),
        "fans" => ("fans", Crossing::Fans.walk_order()),
        "friends" | "mutuals" => ("friends", Crossing::Friends.walk_order()),
        "scan" => ("scan", BOTH),
        _ => return None,
    })
}

pub fn kinds(name: &str) -> &'static [ListKind] {
    command(name).map_or(&[], |(_, kinds)| kinds)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Delivery {
    #[default]
    AsTyped,
    Json,
    ToAnAgent,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted<'a> {
    pub target: Option<&'a str>,
    pub yes: bool,
    pub hide: &'a [Attribute],
    pub only: &'a [Attribute],
    pub delivery: Delivery,
    pub refresh: bool,
    pub offline: bool,
    pub max_age: Option<Duration>,
    pub limit: Option<usize>,
    pub max_pages: Option<u32>,
    pub same_day: bool,
}

pub fn build(name: &str, wanted: &Wanted<'_>) -> Vec<String> {
    debug_assert!(command(name).is_some(), "{name} walks no list");
    let mut line = vec![name.to_string()];
    line.extend(wanted.target.map(str::to_string));
    if wanted.yes {
        line.push("-y".into());
    }
    line.extend(attributes("--hide", wanted.hide));
    line.extend(attributes("--only", wanted.only));
    let delivery: &[&str] = match wanted.delivery {
        Delivery::AsTyped => &[],
        Delivery::Json => &["--format", "json"],
        Delivery::ToAnAgent => &["--format", "json", "--no-interactive", "--no-progress"],
    };
    line.extend(delivery.iter().map(|arg| arg.to_string()));
    if wanted.refresh {
        line.push("--refresh".into());
    }
    if wanted.offline {
        line.push("--offline".into());
    }
    if let Some(age) = wanted.max_age {
        line.push(format!("--max-age={}", snob_core::duration::format(age)));
    }
    if let Some(limit) = wanted.limit {
        line.push(format!("--limit={limit}"));
    }
    if let Some(pages) = wanted.max_pages {
        line.push(format!("--max-pages={pages}"));
    }
    if wanted.same_day {
        line.push("--same-day".into());
    }
    line
}

fn attributes(flag: &str, given: &[Attribute]) -> Option<String> {
    let mut named: Vec<&str> = Vec::new();
    for name in given.iter().map(|attribute| match attribute {
        Attribute::Verified => "verified",
        Attribute::Private => "private",
        Attribute::NoPfp => "no-pfp",
    }) {
        if !named.contains(&name) {
            named.push(name);
        }
    }
    (!named.is_empty()).then(|| format!("{flag}={}", named.join(",")))
}

pub fn read(args: &[String]) -> Result<Walk, String> {
    let first = args.first().ok_or("a job needs a command to run")?;
    let (command, kinds) = command(first).ok_or(NOT_A_WALK)?;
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    command: &'static str,
    target: Option<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Walk {
    fn flags(&self) -> Vec<(&str, Option<String>)> {
        let mut flags = Vec::new();
        let mut rest = self.args.iter().skip(1);
        while let Some(token) = rest.next() {
            if !token.starts_with('-') {
                continue;
            }
            flags.push(match token.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_string())),
                _ if TAKES_A_VALUE.contains(&token.as_str()) => {
                    (token.as_str(), rest.next().cloned())
                }
                _ => (token.as_str(), None),
            });
        }
        flags
    }

    pub fn query(&self) -> Result<crate::actions::lists::ListQuery, String> {
        let flags = self.flags();
        let given = |name: &str| flags.iter().any(|(flag, _)| *flag == name);
        let max_age = match flags.iter().find(|(flag, _)| *flag == "--max-age") {
            Some((_, value)) => snob_core::duration::parse(value.as_deref().unwrap_or_default())?,
            None => crate::actions::lists::DEFAULT_MAX_AGE,
        };
        Ok(crate::actions::lists::ListQuery {
            target: self.target.clone(),
            yes: given("-y") || given("--yes"),
            refresh: given("--refresh"),
            cache: given("--offline"),
            max_age,
            no_resume: false,
            max_pages: self.max_pages,
            over_budget: given("--same-day").then_some(snob_ig::pager::OverBudget::Continue),
            walk_at_most_every: None,
        })
    }

    pub fn key(&self) -> Key {
        let mut flags: Vec<(String, Option<String>)> = self
            .flags()
            .into_iter()
            .filter(|(flag, _)| !NOT_THE_WALK.contains(flag))
            .map(|(flag, value)| (flag.to_string(), value))
            .collect();
        flags.sort();
        Key {
            command: self.command,
            target: self.target.as_ref().map(|t| t.to_ascii_lowercase()),
            flags,
        }
    }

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

    #[test]
    fn a_built_line_reads_back_as_the_walk_it_was_built_for() {
        let full = Wanted {
            target: Some("@Someone"),
            yes: true,
            hide: &[Attribute::NoPfp, Attribute::Verified, Attribute::NoPfp],
            only: &[Attribute::Private],
            delivery: Delivery::ToAnAgent,
            refresh: true,
            offline: false,
            max_age: Some(Duration::from_secs(6 * 3600)),
            limit: Some(5),
            max_pages: Some(3),
            same_day: true,
        };
        assert_eq!(
            build("fans", &full),
            line(
                "fans @Someone -y --hide=no-pfp,verified --only=private --format json \
                 --no-interactive --no-progress --refresh --max-age=6h --limit=5 \
                 --max-pages=3 --same-day"
            )
        );
        assert_eq!(build("followers", &Wanted::default()), ["followers"]);
        assert_eq!(
            build(
                "scan",
                &Wanted {
                    delivery: Delivery::Json,
                    offline: true,
                    ..Default::default()
                }
            ),
            line("scan --format json --offline")
        );

        for name in [
            "followers",
            "following",
            "unfollowers",
            "fans",
            "friends",
            "mutuals",
            "scan",
        ] {
            for wanted in [Wanted::default(), full.clone()] {
                let built = build(name, &wanted);
                let walk = read(&built).unwrap();
                let (command, kinds) = command(name).unwrap();
                assert_eq!(walk.command, command, "{name}");
                assert_eq!(walk.kinds, kinds, "{name}");
                assert_eq!(walk.kinds, super::kinds(name), "{name}");
                assert_eq!(
                    walk.target.as_deref(),
                    wanted.target.map(|t| t.trim_start_matches('@'))
                );
                assert_eq!(walk.max_pages, wanted.max_pages);
                assert_eq!(walk.args.first().map(String::as_str), Some(name));
                assert!(!walk.args.iter().any(|arg| arg == "--no-progress"));
                assert_eq!(read(&walk.args).unwrap().key(), walk.key(), "{name}");
            }
        }
        assert_eq!(super::kinds("mutuals"), super::kinds("friends"));
        assert_eq!(super::kinds("friends"), Crossing::Friends.walk_order());
        assert_eq!(
            super::kinds("scan"),
            [ListKind::Followers, ListKind::Following]
        );
        assert!(super::kinds("profile").is_empty());
        assert_eq!(
            read(&line("profile someone")).unwrap_err(),
            NOT_A_WALK.to_string()
        );
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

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
