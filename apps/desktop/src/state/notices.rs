use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use snob_core::Epoch;
use snob_core::doc::automations::{Going, Kept, KeptKind, Library};
use snob_engine::automation::AutomationRun as Run;
use snob_engine::automation::automations::Next;

pub const LOOKS_EVERY: Duration = Duration::from_secs(10);

pub const LOOKS_EVERY_GOING: Duration = Duration::from_secs(2);

pub const LOOKS_EVERY_AT_REST: Duration = Duration::from_secs(60);

pub fn looks_in(going: bool, resting: bool) -> Duration {
    match (going, resting) {
        (true, _) => LOOKS_EVERY_GOING,
        (false, false) => LOOKS_EVERY,
        (false, true) => LOOKS_EVERY_AT_REST,
    }
}

pub const FIRST_LOOK_AFTER: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tell {
    Goes { automation: String, run: i64 },
    Ended { automation: String, run: Box<Run> },
    Gone { automation: String },
}

#[derive(Debug, Default)]
pub struct Follows {
    seen: HashMap<String, (i64, bool)>,
    looked: bool,
}

impl Follows {
    pub fn look(&mut self, newest: &[(String, Option<Run>)]) -> Vec<Tell> {
        let mut tells = Vec::new();
        let mut seen = HashMap::new();
        for (automation, run) in newest {
            let before = self.seen.get(automation).copied();
            let Some(run) = run else {
                continue;
            };
            let ended = run.outcome.is_some() || run.ended_at.is_some();
            if run.running {
                tells.push(Tell::Goes {
                    automation: automation.clone(),
                    run: run.id,
                });
            } else if ended {
                let new = before.is_none_or(|(id, went)| id != run.id || went);
                if self.looked && new {
                    tells.push(Tell::Ended {
                        automation: automation.clone(),
                        run: Box::new(run.clone()),
                    });
                }
            } else if before.is_some_and(|(_, went)| went) {
                tells.push(Tell::Gone {
                    automation: automation.clone(),
                });
            }
            seen.insert(automation.clone(), (run.id, run.running));
        }
        for (automation, (_, went)) in &self.seen {
            if *went && !seen.contains_key(automation) {
                tells.push(Tell::Gone {
                    automation: automation.clone(),
                });
            }
        }
        self.seen = seen;
        self.looked = true;
        tells
    }

    pub fn any_going(&self) -> bool {
        self.seen.values().any(|(_, went)| *went)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Away {
    pub failed: Vec<String>,
    pub done: usize,
    pub due: Vec<String>,
}

pub fn while_away(
    last_open: Option<Epoch>,
    automations: &[(String, Option<Run>, Next)],
    quiet: &[String],
) -> Option<Away> {
    let mut away = Away::default();
    for (automation, run, next) in automations {
        if quiet.contains(automation) {
            continue;
        }
        let going = run.as_ref().is_some_and(|run| run.running);
        if *next == Next::Now && !going {
            away.due.push(automation.clone());
        }
        let (Some(run), Some(last_open)) = (run, last_open) else {
            continue;
        };
        match run.ended_at {
            Some(ended) if ended > last_open => {
                if run.outcome.as_deref() == Some("ok") {
                    away.done += 1;
                } else {
                    away.failed.push(automation.clone());
                }
            }
            None if !run.running && run.started_at > last_open => {
                away.failed.push(automation.clone());
            }
            _ => {}
        }
    }
    (!away.failed.is_empty() || !away.due.is_empty()).then_some(away)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Saved {
    pub files: Vec<PathBuf>,
    pub picture: Option<(PathBuf, bool)>,
}

impl Saved {
    pub fn shown(&self) -> Option<PathBuf> {
        match self.files.as_slice() {
            [] => None,
            [one] => Some(one.clone()),
            [newest, ..] => newest.parent().map(Path::to_path_buf),
        }
    }
}

pub fn saved_by(run: &Run, library: &Library) -> Saved {
    let during = |kept: &&Kept| {
        kept.at >= run.started_at && run.ended_at.is_none_or(|ended| kept.at <= ended)
    };
    let kept: Vec<&Kept> = library
        .results
        .iter()
        .filter(|kept| matches!(kept.kind, KeptKind::Picture | KeptKind::Media))
        .filter(|kept| kept.available)
        .filter(during)
        .collect();
    Saved {
        files: kept.iter().map(|kept| PathBuf::from(&kept.path)).collect(),
        picture: kept
            .iter()
            .find(|kept| is_a_picture(Path::new(&kept.path)))
            .map(|kept| (PathBuf::from(&kept.path), kept.kind == KeptKind::Picture)),
    }
}

fn is_a_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["jpg", "jpeg", "png", "webp"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

pub fn how_far(going: &Going) -> Option<f32> {
    let of = going.of.filter(|of| *of > 0)?;
    #[allow(clippy::cast_precision_loss)]
    Some((going.read as f32 / of as f32).clamp(0.0, 1.0))
}

pub fn quieted(quiet: &mut Vec<String>, automation: &str, on: bool) {
    quiet.retain(|id| id != automation);
    if on {
        quiet.push(automation.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_at_rest_looks_less_often_unless_a_run_goes() {
        assert_eq!(looks_in(true, false), LOOKS_EVERY_GOING);
        assert_eq!(looks_in(true, true), LOOKS_EVERY_GOING);
        assert_eq!(looks_in(false, false), LOOKS_EVERY);
        assert_eq!(looks_in(false, true), LOOKS_EVERY_AT_REST);
        assert!(LOOKS_EVERY_AT_REST > LOOKS_EVERY);
    }

    fn run(id: i64, automation: &str) -> Run {
        Run {
            id,
            automation: automation.to_string(),
            started_at: Epoch::new(1_790_000_000),
            ended_at: None,
            outcome: None,
            requests: 0,
            summary: String::new(),
            running: true,
            found: None,
        }
    }

    fn ended(id: i64, automation: &str, outcome: &str) -> Run {
        Run {
            ended_at: Some(Epoch::new(1_790_000_060)),
            outcome: Some(outcome.to_string()),
            running: false,
            ..run(id, automation)
        }
    }

    fn killed(id: i64, automation: &str) -> Run {
        Run {
            running: false,
            ..run(id, automation)
        }
    }

    fn newest(runs: &[Run]) -> Vec<(String, Option<Run>)> {
        runs.iter()
            .map(|run| (run.automation.clone(), Some(run.clone())))
            .collect()
    }

    #[test]
    fn a_run_is_told_while_it_goes_and_once_when_it_ends() {
        let mut follows = Follows::default();
        assert!(follows.look(&[("a".into(), None)]).is_empty());
        assert!(!follows.any_going());

        let goes = Tell::Goes {
            automation: "a".into(),
            run: 1,
        };
        assert_eq!(follows.look(&newest(&[run(1, "a")])), [goes]);
        let again = follows.look(&newest(&[run(1, "a")]));
        assert_eq!(again.len(), 1, "and at every look while it does");
        assert!(follows.any_going());

        let end = ended(1, "a", "ok");
        assert_eq!(
            follows.look(&newest(std::slice::from_ref(&end))),
            [Tell::Ended {
                automation: "a".into(),
                run: Box::new(end.clone()),
            }]
        );
        assert!(follows.look(&newest(&[end])).is_empty(), "told once");
        assert!(!follows.any_going());
    }

    #[test]
    fn what_ended_before_the_first_look_is_not_told_one_by_one() {
        let mut follows = Follows::default();
        let tells = follows.look(&newest(&[ended(4, "a", "error"), run(9, "b")]));
        assert_eq!(
            tells,
            [Tell::Goes {
                automation: "b".into(),
                run: 9,
            }],
            "a run found going is"
        );
    }

    #[test]
    fn a_run_that_began_and_ended_between_two_looks_is_told_by_its_end() {
        let mut follows = Follows::default();
        follows.look(&newest(&[ended(4, "a", "ok")]));
        let quick = ended(5, "a", "rate_limited");
        assert_eq!(
            follows.look(&newest(std::slice::from_ref(&quick))),
            [Tell::Ended {
                automation: "a".into(),
                run: Box::new(quick),
            }]
        );

        let first = ended(6, "new", "ok");
        let mut both = newest(&[ended(5, "a", "rate_limited")]);
        both.push(("new".into(), Some(first.clone())));
        assert_eq!(
            follows.look(&both),
            [Tell::Ended {
                automation: "new".into(),
                run: Box::new(first),
            }]
        );
    }

    #[test]
    fn a_run_killed_or_an_automation_removed_leaves_nothing_going() {
        let mut follows = Follows::default();
        follows.look(&newest(&[run(1, "a"), run(2, "b")]));
        let tells = follows.look(&newest(&[killed(1, "a")]));
        assert!(tells.contains(&Tell::Gone {
            automation: "a".into()
        }));
        assert!(
            tells.contains(&Tell::Gone {
                automation: "b".into()
            }),
            "removed while it went"
        );
        assert_eq!(tells.len(), 2);
        assert!(follows.look(&newest(&[killed(1, "a")])).is_empty());

        assert_eq!(
            follows.look(&newest(&[run(1, "a")])),
            [Tell::Goes {
                automation: "a".into(),
                run: 1,
            }]
        );
    }

    #[test]
    fn the_start_says_what_failed_and_what_waits_and_nothing_when_all_went_well() {
        let last_open = Some(Epoch::new(1_790_000_030));
        let fine = [("a".to_string(), Some(ended(1, "a", "ok")), Next::ByHand)];
        assert_eq!(while_away(last_open, &fine, &[]), None);

        let before = Run {
            ended_at: Some(Epoch::new(1_790_000_010)),
            ..ended(2, "old", "error")
        };
        let cut = Run {
            started_at: Epoch::new(1_790_000_040),
            ..killed(5, "cut")
        };
        let all = [
            ("a".to_string(), Some(ended(1, "a", "ok")), Next::ByHand),
            (
                "b".to_string(),
                Some(ended(3, "b", "no_session")),
                Next::Now,
            ),
            ("old".to_string(), Some(before), Next::Never),
            ("cut".to_string(), Some(cut), Next::At(Epoch::new(1))),
            ("due".to_string(), None, Next::Now),
            ("going".to_string(), Some(run(7, "going")), Next::Now),
            (
                "muted".to_string(),
                Some(ended(8, "muted", "error")),
                Next::Now,
            ),
        ];
        let away = while_away(last_open, &all, &["muted".to_string()]).unwrap();
        assert_eq!(away.failed, ["b", "cut"]);
        assert_eq!(away.done, 1);
        assert_eq!(away.due, ["b", "due"], "one going is not waiting");

        let never_open = while_away(None, &all, &[]).unwrap();
        assert!(never_open.failed.is_empty(), "it missed nothing");
        assert_eq!(never_open.due, ["b", "due", "muted"]);
    }

    fn kept(id: i64, kind: KeptKind, path: &str, at: i64, available: bool) -> Kept {
        Kept {
            id,
            node: 1,
            kind,
            account: None,
            at: Epoch::new(at),
            path: path.to_string(),
            owned: true,
            bytes: 10,
            count: None,
            available,
        }
    }

    fn library(results: Vec<Kept>) -> Library {
        Library {
            automation: "a".into(),
            results,
            bytes: 0,
            most_bytes: 0,
        }
    }

    #[test]
    fn what_a_run_saved_is_what_was_kept_while_it_ran_and_is_still_there() {
        let run = ended(1, "a", "ok");
        let saved = saved_by(
            &run,
            &library(vec![
                kept(9, KeptKind::Media, "/s/later.jpg", 1_790_000_061, true),
                kept(8, KeptKind::Media, "/s/clip.mp4", 1_790_000_050, true),
                kept(7, KeptKind::Media, "/s/photo.JPG", 1_790_000_040, true),
                kept(6, KeptKind::Picture, "/s/gone.png", 1_790_000_030, false),
                kept(5, KeptKind::Accounts, "/s/list.json", 1_790_000_020, true),
                kept(4, KeptKind::Picture, "/s/before.png", 1_789_999_999, true),
            ]),
        );
        assert_eq!(
            saved.files,
            [PathBuf::from("/s/clip.mp4"), PathBuf::from("/s/photo.JPG")]
        );
        assert_eq!(
            saved.picture,
            Some((PathBuf::from("/s/photo.JPG"), false)),
            "a video is not a picture to show"
        );
        assert_eq!(
            saved.shown(),
            Some(PathBuf::from("/s")),
            "several: a folder"
        );

        let one = saved_by(
            &run,
            &library(vec![kept(
                3,
                KeptKind::Picture,
                "/s/someone.png",
                1_790_000_010,
                true,
            )]),
        );
        assert_eq!(one.picture, Some((PathBuf::from("/s/someone.png"), true)));
        assert_eq!(one.shown(), Some(PathBuf::from("/s/someone.png")));
        assert_eq!(saved_by(&run, &library(Vec::new())).shown(), None);
    }

    #[test]
    fn a_bar_fills_only_when_the_list_says_how_long_it_is() {
        let going = |read, of| Going {
            subject: None,
            list: None,
            read,
            of,
        };
        assert_eq!(how_far(&going(250, Some(1_000))), Some(0.25));
        assert_eq!(how_far(&going(1_200, Some(1_000))), Some(1.0));
        assert_eq!(how_far(&going(250, None)), None);
        assert_eq!(how_far(&going(0, Some(0))), None);
    }

    #[test]
    fn an_automation_is_made_quiet_once_and_told_again() {
        let mut quiet = vec!["a".to_string()];
        quieted(&mut quiet, "b", true);
        quieted(&mut quiet, "b", true);
        assert_eq!(quiet, ["a", "b"]);
        quieted(&mut quiet, "a", false);
        assert_eq!(quiet, ["b"]);
    }
}
