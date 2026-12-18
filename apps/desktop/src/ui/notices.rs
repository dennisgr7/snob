//! What the app tells of the automations' runs through the system's
//! notifications, for as long as it runs, its window open or not: a run
//! going, with a bar where the system draws one; a run's end, with a
//! picture it saved and a button that shows it in its folder; and at the
//! start, once, what became of the automations while the app was closed.
//!
//! **What is told, and when, is decided in `state::notices`**; here are
//! the words, and the looks at the runs. **Nothing is told of what the
//! person is looking at** (`looking`): the automations' own screen shows a
//! run going and its end, so a run is told while the window is behind, in
//! the tray, or on another section. A notification already up goes on
//! being changed, quietly, whatever is looked at.
//!
//! **An automation made quiet is told nothing of**, from its card's menu
//! (`ui::automations_menu`): neither its runs nor in what the start says.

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

/// How often the app says it is open and tells of the runs itself
/// (`Backend::tell_of_runs`): well inside the two and a half minutes a run
/// takes its word for.
const SAYS_IT_IS_OPEN_EVERY: Duration = Duration::from_secs(60);

/// The most lines of what a run found a notification says: what every
/// system shows of a body before it cuts it.
const LINES: usize = 3;

/// The most automations what the start says names.
const NAMED: usize = 3;

/// What follows the runs, kept by the app to say it leaves.
pub struct Telling {
    system: Rc<dyn System>,
    backend: Arc<dyn Backend>,
    /// The automations with a notification of a run going up.
    going: Rc<RefCell<HashSet<String>>>,
}

impl Telling {
    /// The app leaves: nothing is left saying a run goes, which nobody
    /// would change again, and a run tells what it found by itself again.
    pub fn leave(&self, cx: &mut App) {
        for automation in self.going.borrow_mut().drain() {
            self.system.unnotify(&Notice::Run { automation }, cx);
        }
        drop(self.backend.tell_of_runs(false));
    }
}

/// Follows the automations' runs from now until the app leaves, telling of
/// them through `system`. `looking` answers whether the person is looking
/// at the automations in the app right now.
pub fn follow_runs(
    system: Rc<dyn System>,
    backend: Arc<dyn Backend>,
    looking: Rc<dyn Fn(&mut App) -> bool>,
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
            let automations = backend.automations().await.unwrap_or_default();
            let mut newest = Vec::with_capacity(automations.len());
            for automation in &automations {
                let runs = backend.automation_runs(automation.id.clone()).await;
                let run = runs.ok().and_then(|runs| runs.into_iter().next());
                newest.push((automation.id.clone(), run));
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

            for tell in follows.look(&newest) {
                let (Tell::Goes { automation, .. }
                | Tell::Ended { automation, .. }
                | Tell::Gone { automation }) = &tell;
                let about = Notice::Run {
                    automation: automation.clone(),
                };
                let was_up = going.borrow().contains(automation);
                let kept = automations.iter().find(|kept| kept.id == *automation);
                let (Some(kept), false) = (kept, quiet.contains(automation)) else {
                    // Removed, killed or made quiet: nothing more to say.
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

            let wait = if follows.any_going() {
                notices::LOOKS_EVERY_GOING
            } else {
                notices::LOOKS_EVERY
            };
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

/// "Open", where the system shows buttons.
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

/// What a run going is doing, in a line: the list it reads and whose.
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

/// How far a run going is, in its own numbers: "1,200 of 5,400", or what
/// it has read when the list does not say how long it is.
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

/// The notification of a run of `automation` going, which says `going` of
/// itself. **Where no bar is drawn the words say what the bar would.**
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

/// The notification of the end of `run`: how it came out when not well,
/// and the first lines of what it found, as its history says them.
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

/// What the start says of the time the app was closed.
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
        // A system that shows no button leaves it out.
        actions: open(Shows::ALL, look),
        ..Notification::words(
            Notice::WhileAway,
            look.tr("notify-away-title"),
            lines.join("\n"),
        )
    }
}
