//! The home screen: the scans stored (`state::home`), the account in use's
//! own first, then the others', each a row that opens its profile with its
//! counts, what moved since the scan before and why it is not crossed, and
//! the scan going said with how far it is and its Stop; the search still to
//! come; each with its title at the top left as the settings have theirs;
//! the report of the last crash, which home and the settings show until
//! the person has dealt with it; and, once, the notice of what snob records
//! of its own use, under the way in's last step when it ends one; its title
//! greets the person (`state::greeting`).
//! **Nothing of it is sent anywhere**: the scans are read
//! from files, and the report can be read and copied here.

use gpui_kit::base::{Button, ObservedElement, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Div, FontWeight, Role, Stateful, Window, div, px};
use snob_core::Epoch;
use snob_core::sets::ScanSet;

use super::profile::grouped;
use super::{handle, scanning, words};
use crate::backend::{Account, Tally};
use crate::state::flow::Place;
use crate::state::greeting;
use crate::state::home::{self, AutomationSaid, Columns, Moved, Note, Part, Row};
use crate::state::profile::Side;
use crate::theme::fonts::MONO;
use crate::theme::tokens::{frame, shape};
use crate::ui::assets;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Kind, icon};
use crate::ui::shell::{Phase, Shell};

/// A card: something set apart inside the panel.
fn card(look: &Look) -> Div {
    div()
        .w_full()
        .max_w(sp(560.))
        .p(sp(20.))
        .flex()
        .flex_col()
        .gap(sp(12.))
        .rounded(px(shape::CARD_RADIUS))
        .border_1()
        .border_color(color(look.palette.line))
}

/// The report of the last crash, offered until it is dismissed.
pub(super) fn crash(shell: &mut Shell, look: &Look, cx: &mut Context<Shell>) -> Option<Div> {
    let palette = look.palette;
    let report = shell.crash.clone()?;
    let open = shell.crash_open;
    Some(
        card(look)
            .border_color(color(palette.control_line))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(sp(8.))
                    .child(icon(assets::ERROR, 18.).text_color(color(palette.error)))
                    .child(
                        div()
                            .id("crash-title")
                            .test_support()
                            .role(Role::Heading)
                            .aria_level(2)
                            .aria_label(look.tr("crash-title"))
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(sp(14.))
                            .text_color(color(palette.text))
                            .child(look.tr("crash-title")),
                    ),
            )
            .child(
                div()
                    .text_size(sp(13.5))
                    .line_height(sp(20.))
                    .text_color(color(palette.secondary))
                    .child(parts::said("crash-body", look.tr("crash-body"))),
            )
            .when(open, |card| {
                card.child(
                    div()
                        .id("crash-report")
                        .test_support()
                        .role(Role::Document)
                        .aria_label(look.tr("crash-view"))
                        .max_h(sp(180.))
                        .overflow_y_scroll()
                        .p(sp(10.))
                        .rounded(px(shape::CONTROL_RADIUS))
                        .bg(color(palette.frame))
                        .font_family(MONO)
                        .text_size(sp(12.))
                        .line_height(sp(17.))
                        .text_color(color(palette.text))
                        .children(report.lines().enumerate().map(|(at, line)| {
                            div().child(parts::said(("crash-line", at), line.to_string()))
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(sp(10.))
                    .child(
                        parts::small_button("crash-view", look.tr("crash-view"), true, look)
                            .aria_expanded(open)
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.crash_open = !shell.crash_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        parts::small_button("crash-copy", look.tr("crash-copy"), true, look)
                            .on_click(cx.listener(|shell, _, _, cx| shell.copy_the_crash(cx))),
                    )
                    .child(
                        parts::small_button("crash-dismiss", look.tr("crash-dismiss"), true, look)
                            .on_click(cx.listener(|shell, _, window, cx| {
                                shell.dismiss_the_crash(window, cx);
                            })),
                    ),
            ),
    )
}

/// What snob records of its own use, said once: read, or read with its
/// section of the settings opened.
fn notice(shell: &Shell, look: &Look, cx: &mut Context<Shell>) -> Option<Div> {
    if !shell.telemetry_notice {
        return None;
    }
    let palette = look.palette;
    Some(
        card(look)
            .child(
                div()
                    .id("notice-title")
                    .test_support()
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(look.tr("notice-title"))
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(sp(14.))
                    .text_color(color(palette.text))
                    .child(look.tr("notice-title")),
            )
            .child(
                div()
                    .text_size(sp(13.5))
                    .line_height(sp(20.))
                    .text_color(color(palette.secondary))
                    .child(parts::said("notice-body", look.tr("notice-body"))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(sp(10.))
                    .child(
                        parts::small_button("notice-ok", look.tr("notice-ok"), true, look)
                            .on_click(cx.listener(|shell, _, window, cx| {
                                shell.dismiss_the_notice(window, cx);
                            })),
                    )
                    .child(
                        parts::small_button(
                            "notice-settings",
                            look.tr("notice-settings"),
                            true,
                            look,
                        )
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.notice_to_settings(window, cx);
                        })),
                    ),
            ),
    )
}

/// A section's page: its title at the top left, where the settings have
/// theirs, and what it holds under it, at the place its coming or going has
/// it.
pub(super) fn page(shell: &mut Shell, title: String, phase: Phase, look: &Look) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_start()
        .gap(sp(16.))
        .px(sp(32.))
        .pt(sp(26.))
        .pb(sp(40.))
        .relative()
        .top(px(phase.rise))
        .opacity(phase.presence)
        .child(parts::title(&shell.title, title, look).text_left())
}

/// Home's title: a greeting of the hour and the day, for the first name of
/// the account in use when it has one (`state::greeting`).
fn greeting(shell: &Shell, look: &Look, cx: &Context<Shell>) -> String {
    let at = crate::ui::now::on_the_clock(crate::ui::now::steady(cx));
    let day = i64::from(at.year()) * 366 + i64::from(at.date().day_of_year());
    let account = shell.active();
    let name = greeting::first_name(account.and_then(|account| account.full_name.as_deref()));
    let seed = account.map_or(0, |account| account.named.pk.get());
    let chosen = greeting::pick(at.hour() as u8, day, name.as_deref(), seed);
    match &chosen.name {
        Some(name) => look.tr_with(&chosen.id, &[("name", name)]),
        None => look.tr(&chosen.id),
    }
}

pub fn home(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look::now(cx).clone();
    let title = greeting(shell, &look, cx);
    let scale = look.settings.text_scale();
    let room = f32::from(window.viewport_size().width) - frame::RAIL - frame::SIDE - 64.0 * scale;
    let columns = home::columns(room, scale);
    let with_feed = shell.home.read(cx).shows_the_feed();
    let summary = summary(shell, &look, cx);
    let page = page(shell, title, phase, &look)
        .children(crash(shell, &look, cx))
        .children(shell.onboarding().map(|progress| {
            div()
                .w_full()
                .max_w(sp(560.))
                .child(super::progress::bar(progress, &look))
        }))
        .children(notice(shell, &look, cx));
    if !with_feed {
        return page
            .child(summary.w_full().max_w(sp(560.)))
            .into_any_element();
    }
    let feed = super::feed::column(shell, &look, window, cx);
    let body = match columns {
        Columns::Beside => div()
            .w_full()
            .flex()
            .justify_center()
            .items_start()
            .gap(sp(home::COLUMNS_GAP))
            .child(feed.flex_1().min_w_0().max_w(sp(home::FEED_WIDTH)))
            .child(summary.flex_none().w(sp(home::SUMMARY_WIDTH))),
        Columns::Stacked => div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(sp(28.))
            .child(summary.w_full().max_w(sp(home::FEED_WIDTH)))
            .child(feed.w_full().max_w(sp(home::FEED_WIDTH))),
    };
    super::feed::read_on(
        shell,
        phase.presence >= 1.0,
        columns == Columns::Stacked,
        &look,
        window,
        cx,
    );
    page.child(body).into_any_element()
}

/// Home's summary: the account in use, its last scan, the automations and
/// the other accounts' scans.
fn summary(shell: &Shell, look: &Look, cx: &mut Context<Shell>) -> ObservedElement<Stateful<Div>> {
    let (own, others) = scans(shell, look, cx);
    div()
        .id("home-summary")
        .test_support()
        .role(Role::Complementary)
        .aria_label(look.tr("home-summary"))
        .flex()
        .flex_col()
        .gap(sp(14.))
        .children(profile_header(shell, look, cx))
        .children(own)
        .children(automations(shell, look, cx))
        .children(others)
}

/// The account in use: its picture, its name, its handle with its
/// followers as its profile's cache kept them, and the way to its profile.
fn profile_header(shell: &Shell, look: &Look, cx: &mut Context<Shell>) -> Option<Div> {
    let palette = look.palette;
    let account = shell.active()?.clone();
    let followers = shell
        .home
        .read(cx)
        .profile
        .as_ref()
        .filter(|profile| profile.named.pk == account.named.pk)
        .and_then(|profile| profile.followers);
    let shown = parts::shown_of(shell.pictures_shown(), &account);
    let at = handle(&account.named);
    let name = account
        .full_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| at.clone());
    let second = match followers {
        Some(count) => format!(
            "{at} \u{b7} {} {}",
            grouped(count, look.texts.language()),
            look.tr_count("profile-followers", count, &[])
        ),
        None => at,
    };
    let scale = look.settings.text_scale();
    Some(
        div()
            .flex()
            .items_center()
            .gap(sp(12.))
            .pt(sp(4.))
            .pb(sp(8.))
            .child(
                div()
                    .id("home-profile")
                    .test_support()
                    .role(Role::Group)
                    .aria_label(format!("{name}. {second}."))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(sp(12.))
                    .child(parts::avatar(&account, 52. * scale, look, shown))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(sp(15.))
                                    .line_height(sp(20.))
                                    .text_color(color(palette.text))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(sp(13.))
                                    .line_height(sp(18.))
                                    .text_color(color(palette.secondary))
                                    .child(second),
                            ),
                    ),
            )
            .child(
                parts::small_button(
                    "home-profile-open",
                    look.tr("home-profile-link"),
                    true,
                    look,
                )
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.open_own_profile(window, cx);
                })),
            ),
    )
}

/// The scans stored: the account in use's last as a card, or how to make
/// its first, and the other accounts' as rows; nothing while they are
/// read.
fn scans(shell: &Shell, look: &Look, cx: &mut Context<Shell>) -> (Option<AnyElement>, Option<Div>) {
    let Some((stored, going, stoppable, focused_row)) = ({
        let scans = shell.scans.read(cx);
        scans.home.clone().map(|stored| {
            let viewer = shell.active().map(|account| account.named.pk);
            let work = scans
                .work
                .as_ref()
                .filter(|work| Some(work.scanning.viewer) == viewer && !work.ended());
            let going = work.map(|work| (work.scanning.clone(), work.progress.clone()));
            let stoppable = work.map(|work| work.scanning.owner.pk);
            // The row of the scan going, or of the one that last ended, holds
            // the scan's own focus: Stop's while it goes, its button's after.
            let focused_row = stoppable.or_else(|| scans.told.as_ref().map(|(pk, _)| *pk));
            (stored, going, stoppable, focused_row)
        })
    }) else {
        return (None, None);
    };
    let (own, others) = home::rows(
        stored,
        going
            .as_ref()
            .map(|(scanning, progress)| (scanning, progress.as_ref())),
    );
    let now = crate::ui::now::of(cx);
    let mut at = 0;
    let own = match own {
        Some(row) => {
            let stop = stoppable == Some(row.owner.pk) && row.going.is_some();
            let card = last_scan(shell, at, &row, stop, now, look, cx);
            at += 1;
            card.into_any_element()
        }
        None => no_scan_yet(look, cx).into_any_element(),
    };
    if others.is_empty() {
        return (Some(own), None);
    }
    let mut column = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(sp(10.))
        .mt(sp(6.))
        .child(group_heading("home-others", look));
    for row in others {
        let stop = stoppable == Some(row.owner.pk) && row.going.is_some();
        let tracks = focused_row == Some(row.owner.pk);
        column = column.child(scan_row(shell, at, &row, stop, tracks, now, look, cx));
        at += 1;
    }
    (Some(own), Some(column))
}

/// A card's heading, with what it says beside it on the right.
fn card_heading(id: &'static str, look: &Look) -> Div {
    let text = look.tr(id);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(sp(8.))
        .child(
            div()
                .id(id)
                .test_support()
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(text.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(sp(14.))
                .text_color(color(look.palette.text))
                .child(text),
        )
}

/// The summary's card: as Home's other cards, its padding a little less.
fn summary_card(look: &Look) -> Div {
    card(look).max_w_full().p(sp(16.))
}

/// No scan of the account in use yet: what Home has always said, and the
/// way to its profile.
fn no_scan_yet(look: &Look, cx: &mut Context<Shell>) -> Div {
    summary_card(look)
        .child(card_heading("home-last-scan", look))
        .child(parts::paragraph("home-empty", look.tr("home-empty"), look).text_left())
        .child(
            div().flex().child(
                parts::small_button(
                    "home-open-profile",
                    look.tr("home-open-profile"),
                    true,
                    look,
                )
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.open_own_profile(window, cx);
                })),
            ),
        )
}

/// The account in use's last scan: when it was, its followers, following
/// and those not following back, each opening its set, what moved since
/// the scan before, its scan going with its Stop, and Scan and See changes.
#[allow(clippy::too_many_arguments)]
fn last_scan(
    shell: &Shell,
    at: usize,
    row: &Row,
    stop: bool,
    now: Epoch,
    look: &Look,
    cx: &mut Context<Shell>,
) -> ObservedElement<Stateful<Div>> {
    let palette = look.palette;
    let language = look.texts.language();
    let small = |text: String| {
        div()
            .text_size(sp(13.))
            .line_height(sp(18.))
            .text_color(color(palette.secondary))
            .child(text)
    };
    let mut heading = card_heading("home-last-scan", look);
    if let Some(when) = row.when {
        heading = heading.child(
            div()
                .text_size(sp(12.))
                .text_color(color(palette.secondary))
                .child(words::moment_words(when, now, look)),
        );
    }
    let mut card = summary_card(look)
        .id(("home-scan", at))
        .test_support()
        .role(Role::Group)
        .aria_label(label(row, now, look))
        .child(heading);

    if let Some(tally) = &row.counts {
        // A set opens from what was stored only when both lists are of one
        // moment, as the profile's counters do.
        let opens = row.note.is_none();
        let cells = [
            (
                ScanSet::Followers,
                "profile-followers",
                "profile-followers-open",
                tally.followers,
            ),
            (
                ScanSet::Following,
                "profile-following",
                "profile-following-open",
                tally.following,
            ),
            (
                ScanSet::Unfollowers,
                "profile-unfollowers",
                "profile-unfollowers-open",
                tally.unfollowers,
            ),
        ];
        let mut grid = div().w_full().flex().items_start().gap(sp(8.)).ml(sp(-4.));
        for (n, (set, word, open, count)) in cells.into_iter().enumerate() {
            let number = grouped(count, language);
            let cell = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .text_left()
                .child(
                    div()
                        .text_size(sp(20.))
                        .line_height(sp(26.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(palette.text))
                        .child(number.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(sp(12.))
                        .line_height(sp(16.))
                        .text_color(color(palette.secondary))
                        .child(look.tr_count(word, count, &[])),
                );
            let owner = row.owner.clone();
            grid = grid.child(
                Button::new(("home-count", n))
                    .accessibility_label(look.tr_count(open, count, &[("count", &number)]))
                    .disabled(!opens)
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .flex()
                    .items_start()
                    .justify_start()
                    .p(sp(4.))
                    .rounded(px(shape::CONTROL_RADIUS))
                    .focus_visible(parts::focus_ring(&palette))
                    .when(opens, |button| {
                        button
                            .cursor_pointer()
                            .hover(|style| style.bg(color_at(palette.text, 0.06)))
                    })
                    .child(cell)
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.open_own_set(owner.clone(), set, window, cx);
                    })),
            );
        }
        card = card.child(grid);
    }

    let mut moved = div()
        .flex()
        .flex_col()
        .gap(sp(6.))
        .pt(sp(10.))
        .border_t_1()
        .border_color(color(palette.line));
    match &row.moved {
        Moved::Changed(changes) => {
            for (side, gained, lost) in changes {
                let (came, went) = match side {
                    Side::Followers => ("home-followers-gained", "home-followers-lost"),
                    Side::Following => ("home-following-gained", "home-following-lost"),
                };
                for (id, count, ink) in
                    [(came, *gained, palette.text), (went, *lost, palette.error)]
                {
                    if count > 0 {
                        moved = moved.child(
                            div()
                                .text_size(sp(13.))
                                .line_height(sp(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(ink))
                                .child(look.tr_count(
                                    id,
                                    count,
                                    &[("count", &grouped(count, language))],
                                )),
                        );
                    }
                }
            }
        }
        other => moved = moved.child(small(moved_words(other, look))),
    }
    card = card.child(moved);

    if let Some(note) = row.note {
        card = card.child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(sp(6.))
                .child(
                    div()
                        .flex_none()
                        .pt(sp(2.))
                        .child(icon(assets::ERROR, 14.).text_color(color(palette.error))),
                )
                .child(small(note_words(note, look)).flex_1().min_w_0()),
        );
    }

    let (button_focus, stop_focus) = {
        let focus = &shell.scans.read(cx).focus;
        (focus.button.clone(), focus.stop.clone())
    };
    let state = shell.scan_row(&row.owner, None, None, cx).button;
    if let Some(going) = &row.going {
        card = card.child(small(going_words(going, now, look)));
    } else if let Some(reason) = scanning::button_reason(&state, now, look) {
        card = card.child(small(reason));
    }
    let scans = shell.scans.clone();
    let mut buttons = div().w_full().flex().flex_wrap().gap(sp(8.));
    if stop {
        let name = look.tr_with("home-scan-stop", &[("account", &handle(&row.owner))]);
        buttons = buttons.child(
            parts::small_button(
                ("home-scan-stop", at),
                look.tr("profile-scan-stop"),
                true,
                look,
            )
            .accessibility_label(name.clone())
            .tooltip(parts::tip(name))
            .track_focus(&stop_focus)
            .flex_1()
            .min_h(px(shape::MIN_TARGET))
            .on_click(move |_, window, cx| {
                scans.update(cx, |scans, cx| scans.stop_the_scan(window, cx));
            }),
        );
    } else {
        buttons = buttons.child(
            parts::small_button(
                "home-scan-own",
                look.tr("profile-scan"),
                state.starts(),
                look,
            )
            .accessibility_label(look.tr("profile-scan-own-open"))
            .track_focus(&button_focus)
            .flex_1()
            .min_h(px(shape::MIN_TARGET))
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.scan_from_home(window, cx);
            })),
        );
    }
    buttons = buttons.child(
        parts::small_button("home-see-changes", look.tr("home-see-changes"), true, look)
            .accessibility_label(look.tr("home-see-changes-open"))
            .flex_1()
            .min_h(px(shape::MIN_TARGET))
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.open_own_profile(window, cx);
            })),
    );
    card.child(buttons)
}

/// The automations the summary names: one whose run goes, with how far it
/// is, the one due next and one that failed, and the way to all of them.
fn automations(shell: &Shell, look: &Look, cx: &mut Context<Shell>) -> Option<Div> {
    let palette = look.palette;
    let lines = shell.home.read(cx).automations.clone()?;
    if lines.is_empty() {
        return None;
    }
    let now = crate::ui::now::of(cx);
    let mut card = summary_card(look).child(
        card_heading("home-automations", look).child(
            parts::small_button("home-automations-all", look.tr("home-see-all"), true, look)
                .accessibility_label(look.tr("home-see-all-automations"))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.go(Place::Automations, window, cx);
                })),
        ),
    );
    for (n, line) in lines.iter().enumerate() {
        let name = words::stored_name(&line.name, look);
        let (said, dot, share) = match &line.said {
            AutomationSaid::Running { read, of } => {
                let share = home::run_share(*read, *of);
                let said = match share {
                    Some(share) => look.tr_with(
                        "home-automation-running",
                        &[("percent", &format!("{}", (share * 100.0).round() as u32))],
                    ),
                    None => look.tr("run-running"),
                };
                (said, palette.accent, share)
            }
            AutomationSaid::Next(next) => (
                look.tr_with(
                    "home-automation-next",
                    &[("when", &words::next_run_words(next, now, look))],
                ),
                palette.secondary,
                None,
            ),
            AutomationSaid::Failed(outcome) => (
                words::outcome_words(outcome.as_deref(), look),
                palette.error,
                None,
            ),
        };
        card = card.child(
            div()
                .id(("home-automation", n))
                .test_support()
                .role(Role::Group)
                .aria_label(format!("{name}: {said}"))
                .flex()
                .flex_col()
                .gap(sp(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(sp(8.))
                        .text_size(sp(13.))
                        .child(div().flex_none().size(sp(8.)).rounded_full().bg(color(dot)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color(palette.text))
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(sp(12.))
                                .text_color(color(palette.secondary))
                                .child(said),
                        ),
                )
                .children(share.map(|share| {
                    div()
                        .ml(sp(16.))
                        .h(sp(4.))
                        .rounded_full()
                        .bg(color(palette.line))
                        .child(
                            div()
                                .h_full()
                                .w(gpui_kit::relative(share.max(0.02)))
                                .rounded_full()
                                .bg(color(palette.accent)),
                        )
                })),
        );
    }
    Some(card)
}

/// A group's heading, under the screen's title.
fn group_heading(id: &'static str, look: &Look) -> impl IntoElement {
    let text = look.tr(id);
    div()
        .id(id)
        .test_support()
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(text.clone())
        .font_weight(FontWeight::MEDIUM)
        .text_size(sp(14.))
        .text_color(color(look.palette.secondary))
        .child(text)
}

/// One account's row: a button that opens its profile, named with all it
/// says, and beside it the Stop of its scan going.
#[allow(clippy::too_many_arguments)]
fn scan_row(
    shell: &Shell,
    at: usize,
    row: &Row,
    stop: bool,
    tracks: bool,
    now: Epoch,
    look: &Look,
    cx: &mut Context<Shell>,
) -> Div {
    let palette = look.palette;
    let said = label(row, now, look);
    // A picture only as the app keeps it for an account signed in here.
    let account = shell
        .accounts()
        .iter()
        .find(|account| account.named.pk == row.owner.pk)
        .cloned()
        .unwrap_or_else(|| Account {
            named: row.owner.clone(),
            full_name: None,
            biography: None,
            picture: None,
            picture_kept_at: None,
            active: false,
        });
    let shown = parts::shown_of(shell.pictures_shown(), &account);
    let small = |text: String| {
        div()
            .w_full()
            .text_size(sp(13.))
            .line_height(sp(18.))
            .font_weight(FontWeight::NORMAL)
            .text_color(color(palette.secondary))
            .child(text)
    };
    let mut lines = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(sp(3.))
        .text_left()
        .child(
            div()
                .w_full()
                .text_size(sp(15.))
                .line_height(sp(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(palette.text))
                .truncate()
                .child(handle(&row.owner)),
        );
    if let Some(when) = row.when {
        lines = lines.child(small(when_words(row, when, now, look)));
    }
    if let Some(tally) = &row.counts {
        lines = lines
            .child(
                div()
                    .w_full()
                    .text_size(sp(13.5))
                    .line_height(sp(19.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(color(palette.text))
                    .child(counts_words(tally, row.own, look).join(" \u{b7} ")),
            )
            .child(small(moved_words(&row.moved, look)));
    }
    if let Some(note) = row.note {
        lines = lines.child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(sp(6.))
                .child(
                    div()
                        .flex_none()
                        .pt(sp(2.))
                        .child(icon(assets::ERROR, 14.).text_color(color(palette.error))),
                )
                .child(small(note_words(note, look)).flex_1().min_w_0()),
        );
    }
    if let Some(going) = &row.going {
        lines = lines.child(small(going_words(going, now, look)));
    }
    let owner = row.owner.clone();
    let (button_focus, stop_focus) = {
        let focus = &shell.scans.read(cx).focus;
        (focus.button.clone(), focus.stop.clone())
    };
    let scans = shell.scans.clone();
    let opens = parts::plain_button(("home-scan", at), said, Kind::Secondary, true, look)
        .flex_1()
        .min_w_0()
        .h_auto()
        .p(sp(14.))
        .items_start()
        .justify_start()
        .gap(sp(12.))
        .rounded(px(shape::CARD_RADIUS))
        .child(parts::avatar(&account, 36., look, shown))
        .child(lines)
        .when(tracks, |opens| opens.track_focus(&button_focus))
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.open_profile(owner.clone(), window, cx);
        }));
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(sp(8.))
        .child(opens)
        .when(stop, |line| {
            let name = look.tr_with("home-scan-stop", &[("account", &handle(&row.owner))]);
            line.child(
                parts::small_button(
                    ("home-scan-stop", at),
                    look.tr("profile-scan-stop"),
                    true,
                    look,
                )
                .accessibility_label(name.clone())
                .tooltip(parts::tip(name))
                .track_focus(&stop_focus)
                .min_h(px(shape::MIN_TARGET))
                .on_click(move |_, window, cx| {
                    scans.update(cx, |scans, cx| scans.stop_the_scan(window, cx));
                }),
            )
        })
}

/// **A row's whole name**, `state::home::label` part by part, each a
/// sentence.
fn label(row: &Row, now: Epoch, look: &Look) -> String {
    let said: Vec<String> = home::label(row)
        .into_iter()
        .map(|part| match part {
            Part::Who(who) => handle(&who),
            Part::When(at) => when_words(row, at, now, look),
            Part::Counts { tally, own } => counts_words(&tally, own, look).join(", "),
            Part::Moved(moved) => moved_words(&moved, look),
            Part::Note(note) => note_words(note, look),
            Part::Going(phase) => going_words(&phase, now, look),
        })
        .map(sentence)
        .collect();
    said.join(" ")
}

/// `text` ending as a sentence does.
fn sentence(mut text: String) -> String {
    if !text.ends_with(['.', '\u{2026}']) {
        text.push('.');
    }
    text
}

/// Where a row's scan going is.
fn going_words(phase: &crate::state::scan::Phase, now: Epoch, look: &Look) -> String {
    format!(
        "{} {}",
        look.tr("profile-scanning"),
        scanning::phase_words(phase, now, look)
    )
}

/// When a row's lists were read: its scan's moment, or when the one list of
/// it read whole was, both said by one family of words so the rows read
/// alike.
fn when_words(row: &Row, at: Epoch, now: Epoch, look: &Look) -> String {
    match row.note {
        Some(Note::Missing(_)) => {
            look.tr_with("home-read", &[("when", &words::when_words(at, now, look))])
        }
        _ => look.tr_with(
            "home-scanned",
            &[("when", &words::when_words(at, now, look))],
        ),
    }
}

/// A scan's counts, each as its profile says it: friends and those not
/// following back of the account in use's own, mutual and those not
/// following them back of another's.
fn counts_words(tally: &Tally, own: bool, look: &Look) -> Vec<String> {
    let language = look.texts.language();
    let (friends, unfollowers) = if own {
        ("profile-friends", "profile-unfollowers")
    } else {
        ("profile-mutual", "profile-unfollowers-theirs")
    };
    [
        ("profile-followers", tally.followers),
        ("profile-following", tally.following),
        (friends, tally.friends),
        ("profile-fans", tally.fans),
        (unfollowers, tally.unfollowers),
    ]
    .into_iter()
    .map(|(word, count)| {
        format!(
            "{} {}",
            grouped(count, language),
            look.tr_count(word, count, &[])
        )
    })
    .collect()
}

/// What moved since the scan before, or that there is none to say.
fn moved_words(moved: &Moved, look: &Look) -> String {
    let language = look.texts.language();
    match moved {
        Moved::NoScanBefore => look.tr("home-no-scan-before"),
        Moved::Same => look.tr("home-same"),
        Moved::Changed(changes) => {
            let mut said = Vec::new();
            for (side, gained, lost) in changes {
                let (came, went) = match side {
                    Side::Followers => ("home-followers-gained", "home-followers-lost"),
                    Side::Following => ("home-following-gained", "home-following-lost"),
                };
                for (id, count) in [(came, *gained), (went, *lost)] {
                    if count > 0 {
                        said.push(look.tr_count(
                            id,
                            count,
                            &[("count", &grouped(count, language))],
                        ));
                    }
                }
            }
            format!("{} {}", look.tr("home-since"), said.join(", "))
        }
    }
}

/// Why a row shows no crossing, or not its latest scan's.
fn note_words(note: Note, look: &Look) -> String {
    look.tr(match note {
        Note::Apart => "home-apart",
        Note::Missing(Side::Followers) => "set-missing-followers",
        Note::Missing(Side::Following) => "set-missing-following",
        Note::Unfinished => "home-unfinished",
    })
}

pub fn search(shell: &mut Shell, phase: Phase, cx: &mut Context<Shell>) -> AnyElement {
    let look = Look::now(cx).clone();
    let title = super::section_title(Place::Search, &look);
    page(shell, title, phase, &look)
        .child(
            parts::paragraph("section-note", look.tr("search-note"), &look)
                .max_w(sp(560.))
                .text_left(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::flow::Named;
    use crate::system::Settings;

    fn speaking(locale: &str) -> Look {
        Look::of(
            Settings {
                locale: locale.to_string(),
                ..Settings::default()
            },
            false,
        )
    }

    fn row(own: bool, moved: Moved) -> Row {
        Row {
            owner: Named {
                pk: 42.into(),
                username: Some("me".into()),
            },
            own,
            when: None,
            counts: Some(Tally {
                followers: 1_204,
                following: 380,
                friends: 120,
                fans: 1_084,
                unfollowers: 1,
                followed_by: None,
            }),
            moved,
            note: None,
            going: None,
        }
    }

    #[test]
    fn a_row_s_name_says_its_counts_and_what_moved_in_both_languages() {
        let now = Epoch::new(1_790_000_000);
        let moved = Moved::Changed(vec![(Side::Followers, 12, 1), (Side::Following, 0, 3)]);
        assert_eq!(
            label(&row(true, moved.clone()), now, &speaking("en")),
            "@me. 1,204 followers, 380 following, 120 friends, 1,084 fans, 1 not following \
             you back. Since the scan before: +12 followers, \u{2212}1 follower, \u{2212}3 \
             following."
        );
        let es = [
            "@me. 1204 seguidores, 380 seguidos, 120 mutuos, 1084 que no sigues,", // i18n-allow
            "1 no sigue de vuelta.",                                               // i18n-allow
            "Desde el escaneo anterior: +12 seguidores, \u{2212}1 seguidor,",      // i18n-allow
            "\u{2212}3 seguidos.",                                                 // i18n-allow
        ]
        .join(" ");
        assert_eq!(label(&row(false, moved), now, &speaking("es")), es);
        assert!(
            label(&row(true, Moved::NoScanBefore), now, &speaking("en"))
                .ends_with("No earlier scan to compare with.")
        );
        let one_list = Row {
            counts: None,
            note: Some(Note::Missing(Side::Following)),
            ..row(false, Moved::NoScanBefore)
        };
        assert_eq!(
            label(&one_list, now, &speaking("en")),
            "@me. The following was never read whole."
        );
    }
}
