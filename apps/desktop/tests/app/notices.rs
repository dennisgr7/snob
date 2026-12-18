//! What the system's notifications tell of the automations' runs
//! (`ui::notices`), on a scripted backend and a simulated system: a run
//! going and its end, what the start says, what a quiet automation and a
//! screen looked at keep silent, and what pressing one opens.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::common::{App, open_with};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use snob_core::Epoch;
use snob_core::automation::Automation;
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::backend::{Kept, KeptKind, Library, Next, Run, RunGoing as Going};
use snob_desktop::state::flow::Screen;
use snob_desktop::system::{Act, Event, Notice, Settings, Shows};
use snob_desktop::ui::notices::{Telling, follow_runs};

const AT: i64 = 1_790_000_000;

fn going(id: i64, automation: &str) -> Run {
    Run {
        id,
        automation: automation.to_string(),
        started_at: Epoch::new(AT),
        ended_at: None,
        outcome: None,
        requests: 0,
        summary: String::new(),
        running: true,
        found: None,
    }
}

fn reading(read: u64, of: Option<u64>) -> Going {
    Going {
        subject: Some("@someone".to_string()),
        list: Some("followers".to_string()),
        read,
        of,
    }
}

fn about(automation: &str) -> Notice {
    Notice::Run {
        automation: automation.to_string(),
    }
}

/// The app open on Home with `automations` kept, and its runs followed:
/// what answers whether the person looks at the automations is the cell.
async fn following(
    cx: &mut TestAppContext,
    automations: &[(&str, &str)],
    script: impl FnOnce(&mut snob_desktop::backend::scripted::Script<'_>),
) -> (App, Rc<Cell<bool>>, Telling) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|scripted| {
        scripted.introduced(42);
        scripted.next_run(Next::Never);
        for (id, name) in automations {
            scripted.automation(Automation::new(*id, *name));
        }
        script(scripted);
    });
    let app = open_with(
        cx,
        backend,
        Settings {
            reduce_motion: true,
            ..Settings::default()
        },
    );
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let looking = Rc::new(Cell::new(false));
    let telling = cx.update(|cx| {
        let looking = Rc::clone(&looking);
        follow_runs(
            Rc::new(app.system.clone()),
            Arc::new(app.backend.clone()),
            Rc::new(move |_| looking.get()),
            Rc::new(|_| false),
            cx,
        )
    });
    (app, looking, telling)
}

/// Lets the next look at the runs happen.
fn look(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(11));
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn a_run_is_told_with_a_bar_that_fills_and_its_end_takes_its_place(cx: &mut TestAppContext) {
    let (app, _, telling) = following(cx, &[("a1", "Daily lists")], |script| {
        script.run(going(7, "a1"));
        script.run_goes(7, reading(1_200, Some(4_800)));
    })
    .await;
    look(cx);

    let shown = app.system.notified();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].about, about("a1"));
    assert_eq!(shown[0].title, "Daily lists");
    assert_eq!(shown[0].body, "Running");
    let bar = shown[0].progress.clone().expect("a bar");
    assert_eq!(bar.done, Some(0.25));
    assert_eq!(bar.status, "Reading the followers of @someone");
    assert_eq!(bar.count.as_deref(), Some("1,200 of 4,800"));
    let buttons: Vec<_> = shown[0].actions.iter().map(|one| &one.label).collect();
    assert_eq!(buttons, ["Open"]);
    assert_eq!(shown[0].actions[0].does, Act::Open);

    // Further on: the same notification changed, none shown again.
    app.backend.script(|script| {
        script.run_goes(7, reading(2_400, Some(4_800)));
    });
    look(cx);
    assert_eq!(app.system.notified().len(), 1, "not shown again");
    let changed = app.system.changed();
    let bar = changed.last().and_then(|last| last.progress.clone());
    assert_eq!(bar.and_then(|bar| bar.done), Some(0.5));

    // Its end, with the picture it saved and where that is.
    let saved = PathBuf::from("saved").join("someone.jpg");
    app.backend.script(|script| {
        script.finish_run(7, "ok", None);
        script.library(Library {
            automation: "a1".to_string(),
            results: vec![Kept {
                id: 1,
                node: 2,
                kind: KeptKind::Picture,
                account: Some("someone".to_string()),
                at: Epoch::new(AT + 30),
                path: saved.to_string_lossy().into_owned(),
                owned: true,
                bytes: 2_048,
                count: None,
                available: true,
            }],
            bytes: 2_048,
            most_bytes: 1 << 30,
        });
    });
    look(cx);
    let shown = app.system.notified();
    assert_eq!(shown.len(), 2, "{shown:?}");
    let end = &shown[1];
    assert_eq!(end.about, about("a1"), "in the place of its progress");
    assert_eq!(end.title, "Daily lists");
    assert_eq!(end.body, "Finished");
    assert_eq!(end.progress, None);
    let picture = end.picture.clone().expect("the picture it saved");
    assert_eq!(picture.path, saved);
    assert!(picture.round, "an account's picture");
    let buttons: Vec<_> = end.actions.iter().map(|one| one.label.as_str()).collect();
    assert_eq!(buttons, ["Open", "Show in folder"]);
    assert_eq!(end.actions[1].does, Act::Reveal(saved), "one file: itself");

    look(cx);
    assert_eq!(app.system.notified().len(), 2, "told once");
    cx.update(|cx| telling.leave(cx));
    assert!(app.system.taken().is_empty(), "nothing was left going");
    assert_eq!(app.backend.asked().last(), Some(&Asked::TellOfRuns(false)));
}

#[gpui_kit::test]
async fn a_run_that_failed_says_how_and_what_its_history_says(cx: &mut TestAppContext) {
    let (app, _, _telling) = following(cx, &[("a1", "Daily lists")], |script| {
        script.run(going(7, "a1"));
    })
    .await;
    look(cx);
    let first = app.system.notified();
    let bar = first[0].progress.clone().expect("a bar");
    assert_eq!(bar.done, None, "nothing says how far");
    assert_eq!(bar.status, "Working");
    assert_eq!(bar.count, None);

    app.backend.script(|script| {
        script.finish_run(7, "rate_limited", None);
    });
    look(cx);
    let shown = app.system.notified();
    assert_eq!(shown[1].body, "Paused by Instagram");
    assert_eq!(shown[1].picture, None);
    assert_eq!(shown[1].actions.len(), 1, "nothing saved, nothing to show");
}

#[gpui_kit::test]
async fn where_no_bar_is_drawn_the_words_say_how_far_and_nothing_is_changed(
    cx: &mut TestAppContext,
) {
    let (app, _, _telling) = following(cx, &[("a1", "Daily lists")], |script| {
        script.run(going(7, "a1"));
        script.run_goes(7, reading(1_200, Some(4_800)));
    })
    .await;
    app.system.show_only(Shows::WORDS);
    look(cx);
    let shown = app.system.notified();
    assert_eq!(
        shown[0].body,
        "Reading the followers of @someone (1,200 of 4,800)"
    );
    assert!(shown[0].actions.is_empty(), "no buttons there");

    app.backend.script(|script| {
        script.run_goes(7, reading(2_400, Some(4_800)));
    });
    look(cx);
    assert!(app.system.changed().is_empty());
    assert_eq!(app.system.notified().len(), 1, "nor shown again");
}

#[gpui_kit::test]
async fn nothing_is_told_of_a_quiet_automation_nor_of_what_is_looked_at(cx: &mut TestAppContext) {
    let (app, looking, telling) =
        following(cx, &[("quiet", "Quiet"), ("seen", "Seen")], |script| {
            script.quiet_automation("quiet");
            script.run(going(1, "quiet"));
            script.run(going(2, "seen"));
        })
        .await;
    looking.set(true);
    look(cx);
    assert!(app.system.notified().is_empty(), "the screen shows it");

    // The person looks away: the run still going is told now.
    looking.set(false);
    look(cx);
    let shown = app.system.notified();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].about, about("seen"));

    // Made quiet while its notification is up: taken away.
    app.backend.script(|script| {
        script.quiet_automation("seen");
    });
    look(cx);
    assert_eq!(app.system.taken(), [about("seen")]);

    app.backend.script(|script| {
        script.finish_run(1, "error", None);
        script.finish_run(2, "ok", None);
    });
    look(cx);
    assert_eq!(app.system.notified().len(), 1, "their ends are not told");
    cx.update(|cx| telling.leave(cx));
}

#[gpui_kit::test]
async fn an_end_the_person_is_looking_at_takes_the_progress_away_and_says_nothing(
    cx: &mut TestAppContext,
) {
    let (app, looking, telling) = following(cx, &[("a1", "Daily lists")], |script| {
        script.run(going(7, "a1"));
    })
    .await;
    look(cx);
    assert_eq!(app.system.notified().len(), 1);

    // Leaving while it goes takes it away too: nobody would end it.
    cx.update(|cx| telling.leave(cx));
    assert_eq!(app.system.taken(), [about("a1")]);

    looking.set(true);
    app.backend.script(|script| {
        script.finish_run(7, "ok", None);
    });
    look(cx);
    assert_eq!(app.system.notified().len(), 1, "no end told");
}

#[gpui_kit::test]
async fn the_start_says_once_what_failed_and_what_waits_since_the_app_was_closed(
    cx: &mut TestAppContext,
) {
    let (app, _, _telling) = following(
        cx,
        &[("a1", "Daily lists"), ("a2", "Weekly"), ("a3", "Pictures")],
        |script| {
            script.last_open(Epoch::new(AT - 3_600));
            script.next_run(Next::Now);
            script.quiet_automation("a3");
            script.run(Run {
                ended_at: Some(Epoch::new(AT + 60)),
                outcome: Some("no_session".to_string()),
                running: false,
                ..going(7, "a1")
            });
            script.run(Run {
                ended_at: Some(Epoch::new(AT + 60)),
                outcome: Some("error".to_string()),
                running: false,
                ..going(9, "a3")
            });
        },
    )
    .await;
    look(cx);
    assert!(app.backend.asked().contains(&Asked::TellOfRuns(true)));
    let shown = app.system.notified();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].about, Notice::WhileAway);
    assert_eq!(shown[0].title, "While snob was closed");
    assert_eq!(
        shown[0].body,
        "Daily lists did not go well.\n\
         2 automations were due and run now: Daily lists, Weekly."
    );

    look(cx);
    look(cx);
    assert_eq!(app.system.notified().len(), 1, "said once");
}

#[gpui_kit::test]
async fn pressing_a_notification_of_a_run_opens_its_automation_and_a_button_its_file(
    cx: &mut TestAppContext,
) {
    let (app, _, _telling) = following(cx, &[("a1", "Daily lists"), ("a2", "Weekly")], |script| {
        script.run(Run {
            ended_at: Some(Epoch::new(AT + 60)),
            outcome: Some("ok".to_string()),
            running: false,
            ..going(7, "a2")
        });
    })
    .await;

    let file = PathBuf::from("saved").join("someone.jpg");
    app.system.say(Event::Opened {
        about: about("a2"),
        act: Act::Reveal(file.clone()),
    });
    cx.run_until_parked();
    assert_eq!(app.system.revealed(), [file]);
    assert_eq!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Home,
        "a file shown moves nothing in the app"
    );

    app.system.say(Event::Opened {
        about: about("a2"),
        act: Act::Open,
    });
    app.until_screen(cx, |screen| *screen == Screen::Automations)
        .await;
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(app.title(cx).0, "Weekly");
    app.in_window(cx, |window, _| {
        assert!(window.find("automation-body").visible(), "its history");
    });

    // What the start said opens the automations, on no one of them.
    app.click(cx, "automation-back");
    app.click(cx, "rail-home");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.system.say(Event::Opened {
        about: Notice::WhileAway,
        act: Act::Open,
    });
    app.until_screen(cx, |screen| *screen == Screen::Automations)
        .await;
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(app.title(cx).0, "Automations");
}
