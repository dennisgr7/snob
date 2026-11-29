//! Followers, following and their crossings, walked or stored: the tools of this area that run as use cases.

pub mod dry_run;
pub mod list;
pub mod scan;
pub mod stored_list;
pub mod stored_scan;

use std::time::Duration;

use serde_json::{Map, Value};
use snob_core::filters::{Attribute, Filter};
use snob_engine::api;

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, count, echoed, flag, wait_seconds};

const LEAST_MAX_AGE: Duration = Duration::from_secs(60);
const MOST_MAX_AGE: Duration = Duration::from_secs(365 * 24 * 3600);

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    list::parse(name, args, offer)
        .or_else(|| stored_list::parse(name, args, offer))
        .or_else(|| dry_run::parse(name, args, offer))
        .or_else(|| scan::parse(name, args, offer))
        .or_else(|| stored_scan::parse(name, args, offer))
}

/// How a list or a scan is to be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// What is stored while it still answers, else a walk.
    Auto,
    /// What is stored alone, nothing sent.
    Stored,
    /// A walk whatever is stored.
    Refresh,
}

/// What `snob_list` and `snob_scan` take alike: how the lists are walked,
/// what is kept of them, and how long the call waits.
#[derive(Debug, Clone)]
pub(crate) struct Common {
    pub mode: Mode,
    /// As it was given, for the walk's command, and as a length of time.
    pub max_age: Option<(String, Duration)>,
    pub same_day: bool,
    pub max_pages: Option<u32>,
    pub dry_run: bool,
    pub filter: Filter,
    /// `hide` and `only` as the walk's command takes them.
    pub hide_flag: Option<String>,
    pub only_flag: Option<String>,
    pub wait: u64,
}

impl Common {
    /// How the engine is asked to walk the lists of `target`.
    pub(crate) fn walk(&self, target: Option<String>) -> api::lists::Walk {
        api::lists::Walk {
            refresh: self.mode == Mode::Refresh,
            max_age: self
                .max_age
                .as_ref()
                .map_or(snob_engine::actions::lists::DEFAULT_MAX_AGE, |(_, age)| {
                    *age
                }),
            max_pages: self.max_pages,
            same_day: self.same_day,
            ..api::lists::Walk::of(target)
        }
    }

    /// How `command`, a walk of `target`'s lists as a job, begins: the
    /// account, what is kept of the lists, and its answer as JSON with
    /// nothing drawn and nobody asked.
    pub(crate) fn line(&self, command: &str, target: Option<&str>) -> Vec<String> {
        let mut line = vec![command.to_string()];
        line.extend(target.map(str::to_string));
        line.extend(self.hide_flag.clone());
        line.extend(self.only_flag.clone());
        line.extend(["--format", "json", "--no-interactive", "--no-progress"].map(String::from));
        if self.mode == Mode::Refresh {
            line.push("--refresh".into());
        }
        line
    }
}

pub(crate) fn common(args: &Map<String, Value>) -> Result<Common, String> {
    let (mode, named) = match args.get("mode") {
        None | Some(Value::Null) => (Mode::Auto, "auto"),
        Some(Value::String(mode)) => match mode.as_str() {
            "auto" => (Mode::Auto, "auto"),
            "stored" => (Mode::Stored, "stored"),
            "refresh" => (Mode::Refresh, "refresh"),
            _ => {
                return Err(format!(
                    "mode {} is not auto, stored or refresh",
                    echoed(mode)
                ));
            }
        },
        Some(other) => {
            return Err(format!(
                "mode {} is not auto, stored or refresh",
                echoed(other)
            ));
        }
    };
    let max_age = max_age(args, named)?;
    let same_day = flag(args, "same_day")?;
    if same_day && mode == Mode::Stored {
        return Err("same_day is for a walk, not with mode \"stored\"".into());
    }
    let max_pages = count(args, "max_pages")?
        .map(|n| u32::try_from(n).map_err(|_| "max_pages is too large".to_string()))
        .transpose()?;
    let dry_run = flag(args, "dry_run")?;
    let (hide, hide_flag) = attributes(args, "hide")?;
    let (only, only_flag) = attributes(args, "only")?;
    if dry_run {
        if mode == Mode::Stored {
            return Err("dry_run says what a walk would cost; it takes no mode \"stored\"".into());
        }
        if hide_flag.is_some() || only_flag.is_some() {
            return Err("dry_run estimates a walk; hide and only filter its result".into());
        }
    }
    if mode == Mode::Stored && max_pages.is_some() {
        return Err("max_pages shapes a walk, and mode \"stored\" walks nothing".into());
    }
    let wait = wait_seconds(args)?;
    Ok(Common {
        mode,
        max_age,
        same_day,
        max_pages,
        dry_run,
        filter: Filter {
            hide,
            only,
            excluded: Default::default(),
        },
        hide_flag,
        only_flag,
        wait,
    })
}

fn max_age(args: &Map<String, Value>, mode: &str) -> Result<Option<(String, Duration)>, String> {
    let given = match args.get("max_age") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(given)) => given,
        Some(other) => {
            return Err(format!(
                "max_age {} is not a length of time, as 6h or 2d",
                echoed(other)
            ));
        }
    };
    let plain = (2..=7).contains(&given.len())
        && given
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase());
    let age = plain
        .then(|| snob_core::duration::parse(given).ok())
        .flatten()
        .ok_or_else(|| {
            format!(
                "max_age {} is not a length of time, as 30m, 6h or 2d",
                echoed(given)
            )
        })?;
    if !(LEAST_MAX_AGE..=MOST_MAX_AGE).contains(&age) {
        return Err(
            "max_age is from a minute to a year; to walk regardless, give mode \"refresh\"".into(),
        );
    }
    if mode != "auto" {
        return Err(format!(
            "max_age says how old a stored list may be and still be used, which only mode \
             \"auto\" decides; mode \"{mode}\" does not"
        ));
    }
    Ok(Some((given.clone(), age)))
}

fn attributes(
    args: &Map<String, Value>,
    key: &str,
) -> Result<(Vec<Attribute>, Option<String>), String> {
    let given = match args.get(key) {
        None | Some(Value::Null) => return Ok((Vec::new(), None)),
        Some(Value::Array(items)) if !items.is_empty() => items,
        Some(Value::Array(_)) => return Err(format!("{key} must not be empty")),
        Some(other) => {
            return Err(format!(
                "{key} {} is not a list of attributes",
                echoed(other)
            ));
        }
    };
    let mut kept = Vec::new();
    let mut attrs = Vec::new();
    for item in given {
        let Some(name) = item.as_str() else {
            return Err(format!("{key} takes strings, not {}", echoed(item)));
        };
        let (flag_name, attr) = match name {
            "verified" => ("verified", Attribute::Verified),
            "private" => ("private", Attribute::Private),
            "no_pfp" => ("no-pfp", Attribute::NoPfp),
            _ => {
                return Err(format!(
                    "{key} {} is not verified, private or no_pfp",
                    echoed(name)
                ));
            }
        };
        if !kept.contains(&flag_name) {
            kept.push(flag_name);
            attrs.push(attr);
        }
    }
    Ok((attrs, Some(format!("--{key}={}", kept.join(",")))))
}
