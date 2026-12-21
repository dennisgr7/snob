use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::App;
use snob_core::Epoch;
use snob_engine::automation::automations::found;

use super::look::Look;
use super::screens::profile::grouped;
use super::screens::words::{automation_name, found_lines, outcome_words};
use crate::backend::{Automation, Backend, Next, Run, RunGoing as Going};
use crate::state::notices::{self, Away, Follows, Saved, Tell};
use crate::system::{Act, Action, Notice, Notification, Picture, Progress, Shows, System};

const SAYS_IT_IS_OPEN_EVERY: Duration = Duration::from_secs(60);

const LINES: usize = 3;

const NAMED: usize = 3;

pub struct Telling {
    system: Rc<dyn System>,
    backend: Arc<dyn Backend>,
    going: Rc<RefCell<HashSet<String>>>,
}

impl Telling {
    pub fn leave(&self, cx: &mut App) {
        for automation in self.going.borrow_mut().drain() {
            self.system.unnotify(&Notice::Run { automation }, cx);
        }
        drop(self.backend.tell_of_runs(false));
    }
}

pub fn follow_runs(
    system: Rc<dyn System>,
    backend: Arc<dyn Backend>,
    looking: Rc<dyn Fn(&mut App) -> bool>,
    resting: Rc<dyn Fn(&mut App) -> bool>,
    changed: Rc<dyn Fn(&mut App)>,
    cx: &mut App,
) -> Telling {
    let going: Rc<RefCell<HashSet<String>>> = Rc::default();
    let telling = Telling {
        system: Rc::clone(&system),
        backend: Arc::clone(&backend),
        going: Rc::clone(&going),
    };
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(notices::FIRST_LOOK_AFTER)
            .await;
        let last_open = backend.tell_of_runs(true).await.ok().flatten();
        let mut follows = Follows::default();
        let mut said_open = Duration::ZERO;
        let mut first = true;
        loop {
            let looked = backend.runs_looked_at().await.unwrap_or_default();
            let mut automations = Vec::with_capacity(looked.len());
            let mut newest = Vec::with_capacity(looked.len());
            for (automation, run) in looked {
                newest.push((automation.id.clone(), run));
                automations.push(automation);
            }
            let quiet = backend.quiet_automations().await.unwrap_or_default();

            if std::mem::take(&mut first) {
                let mut seen = Vec::with_capacity(automations.len());
                for (automation, (id, run)) in automations.iter().zip(&newest) {
                    let next = backend.next_automation_run(automation.clone()).await;
                    seen.push((id.clone(), run.clone(), next.unwrap_or(Next::Never)));
                }
                if let Some(away) = notices::while_away(last_open, &seen, &quiet) {
                    cx.update(|cx| {
                        if !looking(cx) {
                            let said = away_words(&away, &automations, Look::now(cx));
                            system.notify(said, cx);
                        }
                    });
                }
            }

            let tells = follows.look(&newest);
            if !tells.is_empty() {
                cx.update(|cx| changed(cx));
            }
            for tell in tells {
                let (Tell::Goes { automation, .. }
                | Tell::Ended { automation, .. }
                | Tell::Gone { automation }) = &tell;
                let about = Notice::Run {
                    automation: automation.clone(),
                };
                let was_up = going.borrow().contains(automation);
                let kept = automations.iter().find(|kept| kept.id == *automation);
                let (Some(kept), false) = (kept, quiet.contains(automation)) else {
                    if going.borrow_mut().remove(automation) {
                        cx.update(|cx| system.unnotify(&about, cx));
                    }
                    continue;
                };
                match tell {
                    Tell::Goes { automation, run } => {
                        let said = backend.run_going(run).await.ok().flatten();
                        cx.update(|cx| {
                            let notification =
                                going_words(kept, said.as_ref(), system.shows(), Look::now(cx));
                            if was_up {
                                if system.shows().changes {
                                    system.renotify(notification, cx);
                                }
                            } else if !looking(cx) {
                                system.notify(notification, cx);
                                going.borrow_mut().insert(automation);
                            }
                        });
                    }
                    Tell::Ended { automation, run } => {
                        going.borrow_mut().remove(&automation);
                        if cx.update(|cx| looking(cx)) {
                            if was_up {
                                cx.update(|cx| system.unnotify(&about, cx));
                            }
                            continue;
                        }
                        let saved = match backend.automation_library(automation).await {
                            Ok(Some(library)) => notices::saved_by(&run, &library),
                            _ => Saved::default(),
                        };
                        let picture = match (&saved.picture, system.pictures_kept_in()) {
                            (Some((picture, round)), Some(kept)) => {
                                let (picture, round) = (picture.clone(), *round);
                                cx.background_executor()
                                    .spawn(async move {
                                        let small = crate::system::notices::small(&picture, &kept);
                                        crate::system::notices::tidy(&kept);
                                        small.map(|path| Picture { path, round })
                                    })
                                    .await
                            }
                            (Some((picture, round)), None) => Some(Picture {
                                path: picture.clone(),
                                round: *round,
                            }),
                            (None, _) => None,
                        };
                        cx.update(|cx| {
                            let now = super::now::of(cx);
                            let said = ended_words(
                                kept,
                                &run,
                                &saved,
                                picture,
                                system.shows(),
                                now,
                                Look::now(cx),
                            );
                            system.notify(said, cx);
                        });
                    }
                    Tell::Gone { .. } => {
                        if going.borrow_mut().remove(automation) {
                            cx.update(|cx| system.unnotify(&about, cx));
                        }
                    }
                }
            }

            let wait = notices::looks_in(follows.any_going(), cx.update(|cx| resting(cx)));
            cx.background_executor().timer(wait).await;
            said_open += wait;
            if said_open >= SAYS_IT_IS_OPEN_EVERY {
                said_open = Duration::ZERO;
                drop(backend.tell_of_runs(true));
            }
        }
    })
    .detach();
    telling
}

fn open(shows: Shows, look: &Look) -> Vec<Action> {
    if shows.buttons {
        vec![Action {
            does: Act::Open,
            label: look.tr("notify-open"),
        }]
    } else {
        Vec::new()
    }
}

fn doing(going: Option<&Going>, look: &Look) -> String {
    let reading = going.and_then(|going| {
        let account = going.subject.as_deref()?;
        let id = match going.list.as_deref()? {
            "followers" => "notify-run-reading-followers",
            "following" => "notify-run-reading-following",
            _ => "notify-run-reading",
        };
        Some(look.tr_with(id, &[("account", account)]))
    });
    reading.unwrap_or_else(|| look.tr("notify-run-working"))
}

fn counted(going: Option<&Going>, look: &Look) -> Option<String> {
    let going = going.filter(|going| going.list.is_some())?;
    let language = look.texts.language();
    let read = grouped(going.read, language);
    match going.of.filter(|of| *of > 0) {
        Some(of) => Some(look.tr_with(
            "notify-run-count",
            &[("read", &read), ("of", &grouped(of, language))],
        )),
        None if going.read > 0 => Some(look.tr_with("notify-run-read", &[("read", &read)])),
        None => None,
    }
}

pub fn going_words(
    automation: &Automation,
    going: Option<&Going>,
    shows: Shows,
    look: &Look,
) -> Notification {
    let (status, count) = (doing(going, look), counted(going, look));
    let body = if shows.progress {
        look.tr("notify-run-going")
    } else {
        match (going.is_some(), &count) {
            (true, Some(count)) => format!("{status} ({count})"),
            (true, None) => status.clone(),
            (false, _) => look.tr("notify-run-going"),
        }
    };
    Notification {
        about: Notice::Run {
            automation: automation.id.clone(),
        },
        title: automation_name(automation, look),
        body,
        progress: Some(Progress {
            done: going.and_then(notices::how_far),
            status,
            count,
        }),
        picture: None,
        actions: open(shows, look),
    }
}

pub fn ended_words(
    automation: &Automation,
    run: &Run,
    saved: &Saved,
    picture: Option<Picture>,
    shows: Shows,
    now: Epoch,
    look: &Look,
) -> Notification {
    let well = run.outcome.as_deref() == Some("ok");
    let found = run
        .found
        .as_deref()
        .and_then(found::read)
        .and_then(|found| found_lines(&found, now, look))
        .unwrap_or_else(|| run.summary.lines().map(str::to_string).collect());
    let mut lines: Vec<String> = Vec::new();
    if !well {
        lines.push(outcome_words(run.outcome.as_deref(), look));
    }
    lines.extend(
        found
            .iter()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .take(LINES),
    );
    if lines.is_empty() {
        lines.push(outcome_words(run.outcome.as_deref(), look));
    }
    let mut actions = open(shows, look);
    if let Some(shown) = saved.shown().filter(|_| shows.buttons) {
        actions.push(Action {
            does: Act::Reveal(shown),
            label: look.tr("notify-show-in-folder"),
        });
    }
    Notification {
        about: Notice::Run {
            automation: automation.id.clone(),
        },
        title: automation_name(automation, look),
        body: lines.join("\n"),
        progress: None,
        picture: picture.filter(|_| shows.pictures),
        actions,
    }
}

pub fn away_words(away: &Away, automations: &[Automation], look: &Look) -> Notification {
    let named = |ids: &[String]| {
        let names: Vec<String> = ids
            .iter()
            .filter_map(|id| automations.iter().find(|kept| kept.id == *id))
            .map(|kept| automation_name(kept, look))
            .take(NAMED)
            .collect();
        let more = if ids.len() > names.len() {
            ", \u{2026}"
        } else {
            ""
        };
        format!("{}{more}", names.join(", "))
    };
    let said = |id: &'static str, ids: &[String]| {
        let count = ids.len() as u64;
        look.tr_count(
            id,
            count,
            &[("count", &count.to_string()), ("names", &named(ids))],
        )
    };
    let mut lines = Vec::new();
    if !away.failed.is_empty() {
        lines.push(said("notify-away-failed", &away.failed));
    }
    if !away.due.is_empty() {
        lines.push(said("notify-away-due", &away.due));
    }
    if away.done > 0 {
        let done = away.done as u64;
        lines.push(look.tr_count("notify-away-done", done, &[("count", &done.to_string())]));
    }
    Notification {
        actions: open(Shows::ALL, look),
        ..Notification::words(
            Notice::WhileAway,
            look.tr("notify-away-title"),
            lines.join("\n"),
        )
    }
}
