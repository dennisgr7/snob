//! One automation's page: its run history on the left, a summary of its
//! flow in words beside it, the pencil that opens its editor, and the trash
//! that deletes it once asked (`ui::automations_menu`).
//!
//! **The history is what the engine kept of the runs**
//! (`Backend::automation_runs`), the newest first, and nothing here sends
//! anything: "Run now" is `snob watch start`'s use case, which starts
//! `snob watch once` and refuses what cannot run in the words shown here.
//! **A run is said to be going only when the engine says so**
//! (`Run::running`, from its heartbeat), and what a run found is said in
//! the app's language from what it kept as data (`words::found_lines`),
//! else in the sentences it kept.

use gpui_kit::base::{ObservedElement, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div,
    px,
};
use snob_core::Epoch;
use snob_core::automation::Automation;
use snob_engine::automation::automations::found;

use super::automations::tool_button;
use super::words::{
    automation_name, found_lines, moment_words, next_run_words, outcome_words, problem_words,
    stage_name, step_detail, step_name,
};
use crate::backend::{Kept, KeptKind, Library, Next, Run, RunRefused};
use crate::state::profile::Showing;
use crate::theme::tokens::shape;
use crate::ui::assets;
use crate::ui::automations::{AutomationsPage, Item};
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts;
use crate::ui::shell::Phase;

pub fn page(
    page: &AutomationsPage,
    title: &FocusHandle,
    phase: Phase,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<AutomationsPage>,
) -> AnyElement {
    let palette = look.palette;
    let Some(open) = &page.open else {
        return div().into_any_element();
    };
    let Some(automation) = page.automations.iter().find(|one| one.id == open.id) else {
        return div().into_any_element();
    };
    let name = automation_name(automation, look);
    let runs = open.runs.clone();
    let next = open.next;
    let started = open.started;
    let unseen = open.unseen;
    let scroll = open.scroll.clone();
    let now = crate::ui::now::of(cx);
    // What keeps it from running, as the start refuses it: "Run now" waits
    // until nothing does.
    let unfinished = open
        .problems
        .as_ref()
        .and_then(|problems| problems.first())
        .map(|problem| problem_words(problem, automation, look));

    let run_now = parts::small_button(
        "automation-run",
        look.tr("automation-run"),
        unfinished.is_none(),
        look,
    )
    .on_click(cx.listener(|page, _, window, cx| page.run_the_automation(window, cx)));
    // As tall as "Run now" beside it; its tip comes with it.
    let pencil = parts::icon_button(
        "automation-edit",
        look.tr("automation-edit"),
        assets::EDIT,
        true,
        look,
    )
    .w(sp(30.))
    .h(sp(30.))
    .on_click(cx.listener(|page, _, window, cx| page.edit_the_automation(window, cx)));
    let trash = crate::ui::automations_menu::is_the_persons_own(&automation.id).then(|| {
        parts::icon_button(
            "automation-delete",
            look.tr("automation-delete"),
            assets::TRASH,
            true,
            look,
        )
        .w(sp(30.))
        .h(sp(30.))
        .on_click(cx.listener(|page, _, window, cx| page.ask_to_delete_the_open(window, cx)))
    });
    let back = tool_button(
        "automation-back",
        look.tr("automation-back"),
        assets::BACK,
        true,
        look,
    )
    .on_click(cx.listener(|page, _, window, cx| page.close_the_automation(window, cx)));

    let stays =
        crate::ui::scroll::stays("automation-heading", window, cx).at_the_panel_top(page.panel_top);
    let covered = stays.tall(sp(84.).to_pixels(window.rem_size()));
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(12.))
        .px(sp(32.))
        .pt(sp(26.))
        .pb(sp(16.))
        .child(back)
        .child(
            div()
                .flex_1()
                .min_w(sp(160.))
                .flex()
                .child(parts::title(title, name, look).text_left()),
        )
        .child(run_now)
        .child(pencil)
        .children(trash);

    let said = match started {
        Some(Ok(())) => Some(("automation-started", look.tr("automation-started"))),
        Some(Err(why)) => Some((
            "automation-not-started",
            look.tr(match why {
                RunRefused::CannotRun => "automation-not-started-cannot-run",
                RunRefused::NoSnob => "automation-not-started-no-snob",
                RunRefused::TestBuild => "automation-not-started-test-build",
                RunRefused::Failed => "automation-not-started-failed",
            }),
        )),
        None if unseen => Some(("automation-not-seen", look.tr("automation-not-seen"))),
        None => unfinished.map(|why| {
            (
                "automation-unfinished",
                look.tr_with("automation-unfinished", &[("why", &why)]),
            )
        }),
    };
    // Said as it changes, by a screen reader too.
    let said = said.map(|(id, text)| {
        div()
            .id(id)
            .test_support()
            .role(Role::Status)
            .aria_label(text.clone())
            .px(sp(32.))
            .pb(sp(8.))
            .text_size(sp(13.))
            .text_color(color(palette.secondary))
            .child(text)
    });

    let history = history(runs, now, look);
    let flow = flow(automation, next, open.scheduler_alive, now, look);
    let library = library(open.library.clone(), page.library_showing, now, look, cx);
    let body = div()
        .id("automation-body")
        .test_support()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .flex()
        .flex_wrap()
        .items_start()
        .gap(sp(24.))
        .px(sp(32.))
        // Under the heading that stays over it.
        .pt(covered)
        .pb(sp(32.))
        .child(history)
        .child(flow)
        .child(library);

    div()
        .id("automation-page")
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .relative()
        .top(px(phase.rise))
        .opacity(phase.presence)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .tab_group()
                .child(body),
        )
        .children(stays.edges(&scroll, look))
        .child(stays.over(div().flex().flex_col().child(header).children(said), look))
        .into_any_element()
}

/// A card that holds one half of the page.
fn card(id: &'static str, heading: String, look: &Look) -> ObservedElement<Stateful<Div>> {
    let palette = look.palette;
    div()
        .id(id)
        .test_support()
        .role(Role::Region)
        .aria_label(heading.clone())
        .flex_1()
        .min_w(sp(300.))
        .flex()
        .flex_col()
        .gap(sp(10.))
        .p(sp(18.))
        .rounded(px(shape::CARD_RADIUS))
        .border_1()
        .border_color(color(palette.line))
        .bg(color(palette.panel))
        .child(
            div()
                .id((id, 1usize))
                .test_support()
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(heading.clone())
                .font_weight(FontWeight::BOLD)
                .text_size(sp(15.))
                .text_color(color(palette.text))
                .child(heading),
        )
}

/// A line of small print.
fn note(id: &'static str, text: String, look: &Look) -> Div {
    div()
        .text_size(sp(13.))
        .text_color(color(look.palette.secondary))
        .child(parts::said(id, text))
}

/// What a run found, in lines: in the app's words when it kept what it
/// found as data this build reads, else the sentences it kept.
fn summary_of(run: &Run, now: Epoch, look: &Look) -> Vec<String> {
    run.found
        .as_deref()
        .and_then(found::read)
        .and_then(|found| found_lines(&found, now, look))
        .unwrap_or_else(|| run.summary.lines().map(str::to_string).collect())
}

/// What the automation kept of its runs, newest first, as a grid of
/// squares with their pictures or as a list: each result opened in the
/// system's viewer, or its folder shown.
fn library(
    library: Option<Option<Library>>,
    showing: Showing,
    now: Epoch,
    look: &Look,
    cx: &mut Context<AutomationsPage>,
) -> AnyElement {
    let card = card("automation-library", look.tr("automation-library"), look);
    let Some(library) = library else {
        let reading = look.tr("automation-library-reading");
        return card
            .child(note("automation-library-reading", reading, look))
            .into_any_element();
    };
    let results = library.map(|library| library.results).unwrap_or_default();
    if results.is_empty() {
        let none = look.tr("automation-library-empty");
        return card
            .child(note("automation-library-empty", none, look))
            .into_any_element();
    }
    let grid = showing == Showing::Grid;
    let choice = |showing: Showing, on: bool| {
        let (id, drawing) = match showing {
            Showing::Grid => ("automation-library-grid", assets::GRID),
            Showing::List => ("automation-library-list", assets::LIST),
        };
        parts::icon_segment(id, look.tr(id), drawing, on, look).on_click(cx.listener(
            move |page, _, _, cx| {
                page.library_showing = showing;
                cx.notify();
            },
        ))
    };
    let showing_as = div().flex().justify_end().child(
        parts::segmented(
            "automation-library-showing",
            look.tr("automation-library-showing"),
            look,
        )
        .child(choice(Showing::Grid, grid))
        .child(choice(Showing::List, !grid)),
    );
    let shown = if grid {
        squares(results, now, look, cx)
    } else {
        rows(results, now, look, cx)
    };
    card.child(showing_as).child(shown).into_any_element()
}

/// What a result says to a screen reader: when, what, and whether it is
/// gone.
fn result_words(kept: &Kept, now: Epoch, look: &Look) -> (String, String, String) {
    let when = moment_words(kept.at, now, look);
    let what = kept_words(kept, look);
    let said = if kept.available {
        format!("{when}. {what}")
    } else {
        format!("{when}. {what}. {}", look.tr("automation-result-gone"))
    };
    (when, what, said)
}

/// Whether the system's viewer is not needed to draw `path` here: a still
/// picture of a kind the app reads. A video is drawn as its kind.
fn is_a_picture(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".webp", ".gif"]
        .iter()
        .any(|end| lower.ends_with(end))
}

/// How wide a square of the grid is, at the default text size.
const SQUARE: f32 = 112.0;

/// The results as a grid of rounded squares: a picture shows itself, a
/// video and a list of accounts their drawing, one gone is faded; under
/// each, when it was kept. A press opens it; the corner shows its folder.
fn squares(
    results: Vec<Kept>,
    now: Epoch,
    look: &Look,
    cx: &mut Context<AutomationsPage>,
) -> AnyElement {
    let palette = look.palette;
    div()
        .id("automation-results")
        .test_support()
        .role(Role::List)
        .aria_label(look.tr("automation-library"))
        .flex()
        .flex_wrap()
        .gap(sp(12.))
        .children(results.into_iter().enumerate().map(|(at, kept)| {
            let (when, what, said) = result_words(&kept, now, look);
            let path = std::path::PathBuf::from(&kept.path);
            let in_folder = path.clone();
            let available = kept.available;
            let face = match kept.kind {
                KeptKind::Picture | KeptKind::Media if available && is_a_picture(&kept.path) => {
                    crate::ui::pictures::of(&path)
                        .size_full()
                        .object_fit(gpui_kit::ObjectFit::Cover)
                        .with_fallback(|| div().into_any_element())
                        .into_any_element()
                }
                kind => {
                    let drawing = match kind {
                        KeptKind::Accounts => assets::FOLLOWERS,
                        KeptKind::Media => assets::VIDEO,
                        _ => assets::PHOTO,
                    };
                    let count = kept
                        .count
                        .filter(|_| kind == KeptKind::Accounts)
                        .map(|count| {
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_size(sp(18.))
                                .text_color(color(palette.text))
                                .child(count.to_string())
                        });
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(sp(6.))
                        .child(parts::icon(drawing, 26.).text_color(color(palette.secondary)))
                        .children(count)
                        .into_any_element()
                }
            };
            let square = gpui_kit::base::Button::new(("automation-result-open", at))
                .accessibility_label(format!("{}: {said}", look.tr("automation-result-open")))
                .disabled(!available)
                .focus_visible(parts::focus_ring(&palette))
                .relative()
                .size(sp(SQUARE))
                .overflow_hidden()
                .rounded(px(shape::CARD_RADIUS))
                .bg(color_at(palette.text, 0.06))
                .border_1()
                .border_color(color(palette.line))
                .when(!available, |square| square.opacity(0.45))
                .when(available, |square| {
                    square
                        .cursor_pointer()
                        .hover(|style| style.border_color(color(palette.control_line)))
                        .on_click(cx.listener(move |page, _, _, cx| {
                            page.open_a_result(path.clone(), false, cx);
                        }))
                })
                .child(face);
            let folder = parts::icon_button(
                ("automation-result-folder", at),
                look.tr("automation-result-folder"),
                assets::FOLDER,
                available,
                look,
            )
            .size(sp(26.))
            .on_click(cx.listener(move |page, _, _, cx| {
                page.open_a_result(in_folder.clone(), true, cx);
            }));
            let caption = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(sp(12.))
                        .line_height(sp(16.))
                        .text_color(color(palette.text))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(when),
                )
                .child(
                    div()
                        .text_size(sp(11.5))
                        .line_height(sp(15.))
                        .text_color(color(palette.secondary))
                        .truncate()
                        .child(if available {
                            what
                        } else {
                            look.tr("automation-result-gone")
                        }),
                );
            div()
                .id(("automation-result", at))
                .test_support()
                .role(Role::ListItem)
                .aria_label(said)
                .w(sp(SQUARE))
                .flex()
                .flex_col()
                .gap(sp(4.))
                .child(square)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(sp(2.))
                        .child(caption)
                        .child(folder),
                )
        }))
        .into_any_element()
}

/// The results as a list: when, what, and the two buttons.
fn rows(
    results: Vec<Kept>,
    now: Epoch,
    look: &Look,
    cx: &mut Context<AutomationsPage>,
) -> AnyElement {
    let palette = look.palette;
    div()
        .id("automation-results")
        .test_support()
        .role(Role::List)
        .aria_label(look.tr("automation-library"))
        .flex()
        .flex_col()
        .gap(sp(8.))
        .children(results.into_iter().enumerate().map(|(at, kept)| {
            let (when, what, said) = result_words(&kept, now, look);
            let path = std::path::PathBuf::from(&kept.path);
            let in_folder = path.clone();
            let open = parts::small_button(
                ("automation-result-open", at),
                look.tr("automation-result-open"),
                kept.available,
                look,
            )
            .on_click(cx.listener(move |page, _, _, cx| {
                page.open_a_result(path.clone(), false, cx);
            }));
            let folder = parts::small_button(
                ("automation-result-folder", at),
                look.tr("automation-result-folder"),
                kept.available,
                look,
            )
            .on_click(cx.listener(move |page, _, _, cx| {
                page.open_a_result(in_folder.clone(), true, cx);
            }));
            div()
                .id(("automation-result", at))
                .test_support()
                .role(Role::ListItem)
                .aria_label(said)
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(sp(8.))
                .p(sp(10.))
                .rounded(px(shape::CONTROL_RADIUS))
                .bg(color_at(palette.text, 0.04))
                .when(look.settings.more_contrast, |row| {
                    row.border_1().border_color(color(palette.line))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .text_size(sp(13.))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(palette.text))
                                .child(when),
                        )
                        .child(
                            div().text_color(color(palette.secondary)).child(what).when(
                                !kept.available,
                                |row| {
                                    row.child(format!(" · {}", look.tr("automation-result-gone")))
                                },
                            ),
                        ),
                )
                .child(div().flex().gap(sp(6.)).child(open).child(folder))
        }))
        .into_any_element()
}

/// What a result holds, and whose.
fn kept_words(kept: &Kept, look: &Look) -> String {
    let whose = kept
        .account
        .clone()
        .unwrap_or_else(|| look.tr("automation-result-yours"));
    match kept.kind {
        KeptKind::Picture => look.tr_with("automation-result-picture", &[("account", &whose)]),
        KeptKind::Media => look.tr_with("automation-result-media", &[("account", &whose)]),
        KeptKind::Accounts => {
            let count = kept.count.unwrap_or(0).to_string();
            look.tr_with(
                "automation-result-accounts",
                &[("count", &count), ("account", &whose)],
            )
        }
    }
}

/// The runs, newest first.
fn history(runs: Option<Vec<Run>>, now: Epoch, look: &Look) -> AnyElement {
    let palette = look.palette;
    let card = card("automation-history", look.tr("automation-history"), look);
    let Some(runs) = runs else {
        let reading = look.tr("automation-reading");
        return card
            .child(note("automation-reading", reading, look))
            .into_any_element();
    };
    if runs.is_empty() {
        let none = look.tr("automation-no-runs");
        return card
            .child(note("automation-no-runs", none, look))
            .into_any_element();
    }
    card.child(
        div()
            .id("automation-runs")
            .test_support()
            .role(Role::List)
            .aria_label(look.tr("automation-history"))
            .flex()
            .flex_col()
            .gap(sp(8.))
            .children(runs.into_iter().enumerate().map(|(at, run)| {
                let when = moment_words(run.started_at, now, look);
                let lines = summary_of(&run, now, look);
                let (outcome, requests) = if run.running {
                    (look.tr("run-running"), None)
                } else {
                    let count = run.requests.to_string();
                    (
                        outcome_words(run.outcome.as_deref(), look),
                        Some(look.tr_with("run-requests", &[("count", &count)])),
                    )
                };
                let said = match &requests {
                    Some(requests) => format!("{when}. {outcome}. {requests}"),
                    None => format!("{when}. {outcome}"),
                };
                let ink = if run.outcome.as_deref() == Some("ok") {
                    palette.text
                } else {
                    palette.secondary
                };
                // Going, it stands out as every emphasis does: underlined in
                // pink.
                let outcome = if run.running {
                    parts::username(look).font_weight(FontWeight::MEDIUM)
                } else {
                    div().text_color(color(ink))
                }
                .child(outcome);
                div()
                    .id(("automation-run-row", at))
                    .test_support()
                    .role(Role::ListItem)
                    .aria_label(said)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(sp(10.))
                    .rounded(px(shape::CONTROL_RADIUS))
                    .bg(color_at(palette.text, 0.04))
                    // A wash alone is lost under more contrast.
                    .when(look.settings.more_contrast, |row| {
                        row.border_1().border_color(color(palette.line))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_between()
                            .gap(sp(8.))
                            .text_size(sp(13.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color(palette.text))
                                    .child(when),
                            )
                            .child(outcome),
                    )
                    .children(requests.map(|requests| {
                        div()
                            .text_size(sp(12.))
                            .text_color(color(palette.secondary))
                            .child(requests)
                    }))
                    .children(lines.into_iter().enumerate().map(|(line_at, line)| {
                        let id = (
                            SharedString::from(format!("automation-run-{at}-said")),
                            line_at,
                        );
                        div()
                            .id(id)
                            .test_support()
                            .role(Role::Label)
                            .aria_label(line.clone())
                            .text_size(sp(12.))
                            .line_height(sp(17.))
                            .text_color(color(palette.secondary))
                            .child(line)
                    }))
            })),
    )
    .into_any_element()
}

/// One step of the flow, in words.
fn step_row(at: usize, node: &snob_core::automation::Node, look: &Look) -> AnyElement {
    let palette = look.palette;
    let name = step_name(&node.step, look);
    let detail = step_detail(&node.step, look);
    let stage = stage_name(node.step.stage(), look);
    let off = (!node.enabled).then(|| look.tr("node-disabled"));
    let said = [
        Some(stage.clone()),
        Some(name.clone()),
        detail.clone(),
        off.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(". ");
    let small = |text: String, size: f32| {
        div()
            .text_size(sp(size))
            .text_color(color(palette.secondary))
            .child(text)
    };
    div()
        .id(("automation-step", at))
        .test_support()
        .role(Role::ListItem)
        .aria_label(said)
        .flex()
        .items_start()
        .gap(sp(10.))
        .opacity(if node.enabled { 1.0 } else { 0.55 })
        .child(
            div()
                .flex_none()
                .size(sp(30.))
                .rounded(px(shape::CONTROL_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .bg(color_at(palette.accent, 0.12))
                .child(
                    parts::icon(Item::of(&node.step).drawing(), 16.)
                        .text_color(color(palette.text)),
                ),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .child(small(stage, 12.))
                .child(
                    div()
                        .text_size(sp(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(palette.text))
                        .child(name),
                )
                .children(detail.map(|detail| small(detail, 12.5)))
                .children(off.map(|off| small(off, 12.))),
        )
        .into_any_element()
}

/// The flow in words, a column of the run at a time, and when it is next
/// due.
fn flow(
    automation: &Automation,
    next: Option<Next>,
    alive: Option<bool>,
    now: Epoch,
    look: &Look,
) -> AnyElement {
    let palette = look.palette;
    let rows: Vec<AnyElement> = automation
        .columns()
        .into_iter()
        .flatten()
        .filter_map(|id| automation.node(id))
        .enumerate()
        .map(|(at, node)| step_row(at, node, look))
        .collect();
    let card = card("automation-flow", look.tr("automation-flow"), look);
    let after = next.map(|next| {
        let mut when = next_run_words(&next, now, look);
        // Due with nothing to run it: it waits until snob is running.
        if matches!(next, Next::Now | Next::At(_)) && alive == Some(false) {
            when = look.tr_with("next-run-when-running", &[("when", &when)]);
        }
        look.tr_with("automation-next-at", &[("when", &when)])
    });
    let card = if rows.is_empty() {
        let none = look.tr("automation-empty-flow");
        card.child(note("automation-empty-flow", none, look))
    } else {
        card.child(
            div()
                .id("automation-steps")
                .test_support()
                .role(Role::List)
                .aria_label(look.tr("automation-flow"))
                .flex()
                .flex_col()
                .gap(sp(12.))
                .children(rows),
        )
    };
    card.children(after.map(|after| {
        div()
            .id("automation-next")
            .test_support()
            .role(Role::Status)
            .aria_label(after.clone())
            .pt(sp(6.))
            .text_size(sp(13.))
            .text_color(color(palette.secondary))
            .child(after)
    }))
    .into_any_element()
}
