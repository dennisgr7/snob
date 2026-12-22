use serde::Serialize;

use super::schema::{Described, array, boolean, integer, nullable, object, string, tokens};
use super::{Document, json};
use crate::Epoch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheduler {
    Systemd,
    Cron,
    Launchd,
    Schtasks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitAsked {
    Print,
    Install,
    Remove,
    Status,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WatchUnit {
    pub scheduler: Scheduler,
    pub asked: UnitAsked,
    pub unit: Option<String>,
    pub installed: Option<bool>,
    pub unchanged: Option<bool>,
    pub started: Option<bool>,
    pub foreign: Option<bool>,
    pub said: Vec<String>,
    pub files: Vec<String>,
    pub notes: Vec<String>,
    pub removed: Vec<String>,
    pub left: Vec<String>,
    pub scheduler_last_asked: Option<Epoch>,
    pub warnings: Vec<String>,
}

impl WatchUnit {
    pub fn asked(scheduler: Scheduler, asked: UnitAsked) -> Self {
        Self {
            scheduler,
            asked,
            unit: None,
            installed: None,
            unchanged: None,
            started: None,
            foreign: None,
            said: Vec::new(),
            files: Vec::new(),
            notes: Vec::new(),
            removed: Vec::new(),
            left: Vec::new(),
            scheduler_last_asked: None,
            warnings: Vec::new(),
        }
    }
}

impl Document for WatchUnit {
    const NAME: &'static str = "watch_unit";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for WatchUnit {
    fn schema() -> serde_json::Value {
        let _: fn(&WatchUnit) = |WatchUnit {
                                     scheduler: _,
                                     asked: _,
                                     unit: _,
                                     installed: _,
                                     unchanged: _,
                                     started: _,
                                     foreign: _,
                                     said: _,
                                     files: _,
                                     notes: _,
                                     removed: _,
                                     left: _,
                                     scheduler_last_asked: _,
                                     warnings: _,
                                 }| {};
        let _: fn(Scheduler) = |scheduler| match scheduler {
            Scheduler::Systemd | Scheduler::Cron | Scheduler::Launchd | Scheduler::Schtasks => {}
        };
        let _: fn(UnitAsked) = |asked| match asked {
            UnitAsked::Print | UnitAsked::Install | UnitAsked::Remove | UnitAsked::Status => {}
        };
        object(&[
            (
                "scheduler",
                tokens(&[
                    Scheduler::Systemd,
                    Scheduler::Cron,
                    Scheduler::Launchd,
                    Scheduler::Schtasks,
                ]),
            ),
            (
                "asked",
                tokens(&[
                    UnitAsked::Print,
                    UnitAsked::Install,
                    UnitAsked::Remove,
                    UnitAsked::Status,
                ]),
            ),
            ("unit", nullable(string())),
            ("installed", nullable(boolean())),
            ("unchanged", nullable(boolean())),
            ("started", nullable(boolean())),
            ("foreign", nullable(boolean())),
            ("said", array(string())),
            ("files", array(string())),
            ("notes", array(string())),
            ("removed", array(string())),
            ("left", array(string())),
            ("scheduler_last_asked", nullable(integer())),
            ("warnings", array(string())),
        ])
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn printed() -> WatchUnit {
    WatchUnit {
        unit: Some("[Unit]\nDescription=snob watch".to_string()),
        warnings: vec!["watch.toml names no [webhook]".to_string()],
        ..WatchUnit::asked(Scheduler::Systemd, UnitAsked::Print)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn installed() -> WatchUnit {
    WatchUnit {
        installed: Some(true),
        unchanged: Some(false),
        started: Some(true),
        files: vec!["/home/someone/.config/systemd/user/snob-watch.timer".to_string()],
        notes: vec!["Enabled the timer.".to_string()],
        ..WatchUnit::asked(Scheduler::Systemd, UnitAsked::Install)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn removed() -> WatchUnit {
    WatchUnit {
        removed: vec!["snob-watch.timer".to_string()],
        left: vec!["snob-watch.service".to_string()],
        ..WatchUnit::asked(Scheduler::Systemd, UnitAsked::Remove)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn status() -> WatchUnit {
    WatchUnit {
        installed: Some(true),
        foreign: Some(false),
        said: vec!["active".to_string()],
        scheduler_last_asked: Some(Epoch::new(1_773_590_400)),
        ..WatchUnit::asked(Scheduler::Schtasks, UnitAsked::Status)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (WatchUnit::NAME, json(&printed())),
        ("watch_unit_install", json(&installed())),
        ("watch_unit_remove", json(&removed())),
        ("watch_unit_status", json(&status())),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::schema;
    use super::*;

    #[test]
    fn a_unit_serializes_to_the_contract_shape() {
        for (name, unit) in [
            ("watch_unit", printed()),
            ("watch_unit_install", installed()),
            ("watch_unit_remove", removed()),
            ("watch_unit_status", status()),
        ] {
            insta::assert_snapshot!(name, serde_json::to_string_pretty(&unit.to_json()).unwrap());
        }
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (name, sample) in samples() {
            assert_eq!(
                schema::accepts(&WatchUnit::schema(), &sample),
                Ok(()),
                "{name}: {sample}"
            );
        }
    }
}
