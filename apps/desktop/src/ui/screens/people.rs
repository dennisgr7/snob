//! One of an account's lists: **what was stored of it shows at once**, and
//! it is read again behind it, its rows replaced once that read ends; a
//! list never stored has its rows come in as the walk reads them. A click
//! on a row opens that account's profile. The same list drawn in a window
//! of its own (`ui::detached`) is this one, and the way back is the band's.
//!
//! Only rows on screen are built (`uniform_list`): a list of thousands
//! costs what a screen of it costs. **A row on screen shows the small
//! picture the cache keeps, or one downloaded from the CDN at the address
//! its list answered**, asked for once the rows stay still
//! (`state::people`), none for one that keeps Instagram's default picture;
//! and how it stood with the account in use when it was read: **a friend
//! only on that account's own followers** (`state::people::row_mark`). Its
//! options choose rows to copy their usernames, or move it to a window of
//! its own: **nothing is sent for either, and no write is offered**.
//!
//! A scan's results are drawn here too: a set of the scan stored, **its rows
//! and counts the engine's, never read again** (`Backend::scan_set`), and a
//! Filters button that opens the sets at the list's right, the chosen one's
//! subfilters beneath it (`state::filters`). **A row is never drawn under
//! them**: where the list would be too narrow they are a sheet over it
//! (`state::panel::docks`). A list in a window of its own has no filters.

use std::rc::Rc;

use gpui_kit::base::{
    Align, Button, FocusTrapElement as _, POPUP_PRIORITY, Placement, Positioner, Scrollbar,
    ScrollbarMode, TestSupportExt as _,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, FocusHandle, FontWeight, MouseButton, Role,
    Stateful, Toggled, Window, anchored, deferred, div, point, px, relative, uniform_list,
};
use snob_core::Epoch;

use super::handle;
use super::words::{self, Day};
use crate::backend::{Crossable, Narrow, Person, Scan, ScanSet};
use crate::state::filters::{self, Offered};
use crate::state::flow::Named;
use crate::state::people::{self, RowMark, Said, Whose};
use crate::state::profile::{self, Side};
use crate::state::scan::{self as scan_state, Line};
use crate::theme::motion;
use crate::theme::tokens::shape;
use crate::ui::assets;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Tone};
use crate::ui::screens::profile::{as_account, grouped, unread_words};
use crate::ui::shell::{PeopleList, Phase, Results, Shell, eased};
use crate::ui::{MenuDown, MenuUp};

/// How tall a row is, at the default text size.
const ROW: f32 = 60.0;

/// What a click on a row does: opens the account's profile, wherever the
/// list is drawn.
pub type Open = Rc<dyn Fn(Named, &mut Window, &mut App)>;

/// Something a list does past itself, through the app's view.
pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a list does that reaches past it: open a row's profile, copy the
/// usernames chosen, move it to a window of its own, which a list already
/// in one does not offer, and for a scan's results choose their set, which
/// a list in a window of its own does not offer either.
pub struct Acts {
    pub open: Open,
    pub copy: Act,
    pub detach: Option<Act>,
    pub filters: Option<Filters>,
}

/// What choosing a set of a scan's results does, through the app's view.
pub type Choose = Rc<dyn Fn(ScanSet, &mut Window, &mut App)>;

/// A scan's results' filters, as the app's view draws them: how wide the
/// view is, and what choosing a set does, **in place, with no step**.
pub struct Filters {
    pub width: f32,
    pub choose: Choose,
}

/// What a list is called: whose, and which.
pub fn title(owner: &Named, side: Side, look: &Look) -> String {
    let account = handle(owner);
    match side {
        Side::Followers => look.tr_with("people-followers-title", &[("account", &account)]),
        Side::Following => look.tr_with("people-following-title", &[("account", &account)]),
    }
}

/// What `list` is called: whose, and which list or set of a scan; with
/// `narrowed`, a scan's subfilter too, where no filters say it.
pub fn list_title(list: &PeopleList, narrowed: bool, look: &Look) -> String {
    let Some(results) = &list.results else {
        return title(&list.owner, list.side, look);
    };
    let chosen = results.panel.chosen;
    let named = set_title(&list.owner, chosen.set, list.owner.pk == list.viewer, look);
    match chosen.narrow.filter(|_| narrowed) {
        Some(narrow) => look.tr_with(
            "people-title-narrowed",
            &[
                ("title", &named),
                ("narrow", &narrow_name(Some(narrow), look)),
            ],
        ),
        None => named,
    }
}

/// What a set of `owner`'s scan is called as a title, `own` when it is the
/// account in use's.
pub fn set_title(owner: &Named, set: ScanSet, own: bool, look: &Look) -> String {
    let account = handle(owner);
    let with = [("account", account.as_str())];
    match (set, own) {
        (ScanSet::Followers, _) => title(owner, Side::Followers, look),
        (ScanSet::Following, _) => title(owner, Side::Following, look),
        (ScanSet::Friends, true) => look.tr("people-friends-title"),
        (ScanSet::Friends, false) => look.tr_with("people-mutual-title", &with),
        (ScanSet::Fans, true) => look.tr("people-fans-title"),
        (ScanSet::Fans, false) => look.tr_with("people-fans-theirs-title", &with),
        (ScanSet::Unfollowers, true) => look.tr("people-unfollowers-title"),
        (ScanSet::Unfollowers, false) => look.tr_with("people-unfollowers-theirs-title", &with),
        (ScanSet::FollowedBy, _) => look.tr_with("people-followed-by-title", &with),
    }
}

/// What a set is called in the filters, `own` when it is the account in
/// use's.
pub fn set_name(set: ScanSet, own: bool, look: &Look) -> String {
    match (set, own) {
        (ScanSet::Followers, _) => look.tr("set-followers"),
        (ScanSet::Following, _) => look.tr("set-following"),
        (ScanSet::Friends, true) => look.tr("set-friends"),
        (ScanSet::Friends, false) => look.tr("set-mutual"),
        (ScanSet::Fans, _) => look.tr("set-fans"),
        (ScanSet::Unfollowers, true) => look.tr("set-unfollowers"),
        (ScanSet::Unfollowers, false) => look.tr("set-unfollowers-theirs"),
        (ScanSet::FollowedBy, _) => look.tr("set-followed-by"),
    }
}

/// What a set is, said under its name: none for the two lists themselves.
fn set_note(set: ScanSet, owner: &Named, own: bool, look: &Look) -> Option<String> {
    let account = handle(owner);
    let with = [("account", account.as_str())];
    Some(match (set, own) {
        (ScanSet::Followers | ScanSet::Following, _) => return None,
        (ScanSet::Friends, true) => look.tr("set-friends-note"),
        (ScanSet::Friends, false) => look.tr_with("set-mutual-note", &with),
        (ScanSet::Fans, true) => look.tr("set-fans-note"),
        (ScanSet::Fans, false) => look.tr_with("set-fans-theirs-note", &with),
        (ScanSet::Unfollowers, true) => look.tr("set-unfollowers-note"),
        (ScanSet::Unfollowers, false) => look.tr_with("set-unfollowers-theirs-note", &with),
        (ScanSet::FollowedBy, _) => look.tr_with("set-followed-by-note", &with),
    })
}

/// Why a set is not offered, in words.
fn not_offered_words(offered: Offered, look: &Look) -> Option<String> {
    Some(match offered {
        Offered::Count(_) => return None,
        Offered::Apart => look.tr("set-apart"),
        Offered::Missing(Side::Followers) => look.tr("set-missing-followers"),
        Offered::Missing(Side::Following) => look.tr("set-missing-following"),
        Offered::FollowedByStale => look.tr("set-followed-by-stale"),
        Offered::FollowedByNothing => look.tr("set-followed-by-nothing"),
    })
}

/// What a subfilter is called, none being all of the set.
pub fn narrow_name(narrow: Option<Narrow>, look: &Look) -> String {
    match narrow {
        None => look.tr("narrow-all"),
        Some(Narrow::Verified) => look.tr("narrow-verified"),
        Some(Narrow::NotVerified) => look.tr("narrow-not-verified"),
        Some(Narrow::Public) => look.tr("narrow-public"),
        Some(Narrow::Private) => look.tr("narrow-private"),
        Some(Narrow::NoPfp) => look.tr("narrow-no-pfp"),
    }
}

/// Where a scan's results stand, in words: how many of the set are shown,
/// and of how many when a subfilter narrows it; when the scan was made, or
/// the last whole one beside why the latest did not finish; or why the
/// scan stored offers no such set.
fn results_words(list: &PeopleList, results: &Results, now: Epoch, look: &Look) -> String {
    let language = look.texts.language();
    let Some(crossed) = results.crossed else {
        return String::new();
    };
    let kept = results.kept.as_ref();
    if !crossed {
        return match kept.map(|kept| kept.crossable) {
            None => look.tr("people-scan-none"),
            Some(Crossable::Apart | Crossable::Yes) => look.tr("scan-short-apart"),
            Some(Crossable::Missing(Side::Followers)) => look.tr("people-scan-missing-followers"),
            Some(Crossable::Missing(Side::Following)) => look.tr("people-scan-missing-following"),
        };
    }
    let chosen = results.panel.chosen;
    let shown = list.people.len() as u64;
    let mut said = vec![match (chosen.narrow, kept) {
        (Some(narrow), Some(kept)) => {
            let total = match filters::offered(chosen.set, kept) {
                Offered::Count(total) => total,
                _ => shown,
            };
            look.tr_count(
                "people-narrowed",
                shown,
                &[
                    ("shown", &grouped(shown, language)),
                    ("total", &grouped(total, language)),
                    ("narrow", &narrow_name(Some(narrow), look)),
                ],
            )
        }
        _ => look.tr_count(
            "people-accounts",
            shown,
            &[("count", &grouped(shown, language))],
        ),
    }];
    match scan_state::line(kept) {
        Line::Whole { at, .. } => said.push(scan_words(at, now, look)),
        Line::WholeBefore { at, latest } => {
            said.push(look.tr_with(
                "profile-scan-whole-before",
                &[("when", &words::when_words(at, now, look))],
            ));
            let (side, _, why) = latest;
            said.push(look.tr("scan-latest-unfinished"));
            said.push(words::short_words(side, why, now, look));
        }
        Line::Nothing | Line::Apart | Line::Missing(_) => {}
    }
    said.join(" ")
}

/// Where the list stands, in words: how many accounts and when they were
/// last scanned against `now` (`ui::now`), and the read behind them; or as
/// far as a first read is.
pub fn progress_words(list: &PeopleList, now: Epoch, look: &Look) -> String {
    if let Some(results) = &list.results {
        return results_words(list, results, now, look);
    }
    let language = look.texts.language();
    let reading_words = |going: people::Going, of: &'static str, alone: &'static str| {
        let read = grouped(going.read as u64, language);
        match going.expected {
            Some(expected) => look.tr_with(
                of,
                &[("count", &read), ("total", &grouped(expected, language))],
            ),
            None => look.tr_with(alone, &[("count", &read)]),
        }
    };
    let why = || list.failed.as_ref().map(|why| unread_words(why, look));
    let said = match list.said() {
        Said::Nothing => String::new(),
        Said::Reading(going) => reading_words(going, "people-reading-of", "people-reading"),
        Said::Failed => why().unwrap_or_default(),
        Said::Answered {
            answered,
            updating,
            failed,
        } => {
            let count = answered.count as u64;
            let mut said = vec![
                look.tr_count(
                    "people-accounts",
                    count,
                    &[("count", &grouped(count, language))],
                ),
                scan_words(answered.taken_at, now, look),
            ];
            said.extend(not_whole_words(&answered, look));
            if let Some(going) = updating {
                said.push(match going.expected {
                    Some(_) => reading_words(going, "people-updating-of", "people-updating"),
                    None => look.tr("people-updating"),
                });
            }
            if failed {
                said.extend(why());
            }
            said.join(" ")
        }
    };
    // **A list a scan's job reads is not read here**: what is stored is
    // shown, and said so.
    if list.claimed {
        let going = look.tr("people-scan-going");
        return if said.is_empty() {
            going
        } else {
            format!("{said} {going}")
        };
    }
    said
}

/// Why an answer is not the whole list, when it is not: Instagram's word
/// that it shows only part of it, or a read that did not reach its end.
fn not_whole_words(answered: &people::Answered, look: &Look) -> Option<String> {
    match answered.limited {
        Some(limited) => Some(match limited.declared {
            Some(declared) => look.tr_with(
                "people-limited",
                &[("total", &grouped(declared, look.texts.language()))],
            ),
            None => look.tr("people-limited-unknown"),
        }),
        None if !answered.whole => Some(look.tr("people-not-whole")),
        None => None,
    }
}

/// When a list was last scanned: its time alone today, yesterday's said so,
/// and its day before that.
fn scan_words(at: Epoch, now: Epoch, look: &Look) -> String {
    let time = words::clock_words(at, look);
    let hour = hour_written(&time);
    match words::day_of(at, now) {
        Day::Today => look.tr_count("people-scanned-today", hour, &[("time", &time)]),
        Day::Yesterday => look.tr_count("people-scanned-yesterday", hour, &[("time", &time)]),
        day => look.tr_count(
            "people-scanned-on",
            hour,
            &[("time", &time), ("date", &words::day_words(&day, look))],
        ),
    }
}

/// The hour a time of day is written with, which some languages say in the
/// singular at one.
fn hour_written(time: &str) -> u64 {
    let digits: String = time.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// The list shown in the panel.
pub fn render(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look::now(cx).clone();
    let Some(list) = shell.people_list() else {
        return div().into_any_element();
    };
    let shell_entity = cx.entity().downgrade();
    let open: Open = {
        let shell = shell_entity.clone();
        Rc::new(move |who, window, cx| {
            shell
                .update(cx, |shell, cx| shell.open_profile(who, window, cx))
                .ok();
        })
    };
    let copy = {
        let (shell, list) = (shell_entity.clone(), list.clone());
        Rc::new(move |_: &mut Window, cx: &mut App| {
            shell
                .update(cx, |shell, cx| shell.copy_the_usernames(&list, cx))
                .ok();
        })
    };
    let detach = {
        let shell = shell_entity.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            shell
                .update(cx, |shell, cx| shell.detach_the_list(window, cx))
                .ok();
        })
    };
    let filters = list.read(cx).results.is_some().then(|| Filters {
        width: shell.panel_width(window, cx),
        choose: Rc::new(move |set, window: &mut Window, cx: &mut App| {
            shell_entity
                .update(cx, |shell, cx| shell.choose_a_set(set, window, cx))
                .ok();
        }),
    });
    let acts = Acts {
        open,
        copy,
        detach: Some(detach),
        filters,
    };
    let stays = crate::ui::scroll::stays("people-heading", window, cx);
    body(&list, acts, &shell.title, stays, &look, window, cx)
        .relative()
        .top(px(phase.rise))
        .opacity(phase.presence)
        .into_any_element()
}

/// The list's title and its options, where it stands, the rows chosen while
/// choosing, and its rows: what the panel and a window of its own both
/// draw. The title and what is with it stay over the rows (`stays`), which
/// show through them as they scroll under.
pub fn body(
    list: &Entity<PeopleList>,
    acts: Acts,
    title_focus: &FocusHandle,
    stays: crate::ui::scroll::Stays,
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> Stateful<Div> {
    let palette = look.palette;
    let read = list.read(cx);
    let named = list_title(read, acts.filters.is_none(), look);
    let said = progress_words(read, crate::ui::now::of(cx), look);
    let going = read.reading.as_ref();
    let failed = read.failed.is_some() && going.is_none();
    let share = going.and_then(|walked| profile::share_read(walked.people.len(), walked.expected));
    let count = read.people.len();
    let whose = whose(read);
    let handle = read.scroll.clone();
    let now = std::time::Instant::now();

    // The bar fills to what was read, smoothly, and leaves once the end
    // came.
    let progress = going.map(|_| {
        div()
            .id("people-bar")
            .test_support()
            .role(Role::ProgressIndicator)
            .aria_label(said.clone())
            .w_full()
            .h(px(3.))
            .rounded_full()
            .bg(color_at(palette.text, 0.08))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(share.unwrap_or(0.0).max(0.02)))
                    .rounded_full()
                    .bg(color(palette.accent)),
            )
    });

    let heading = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(16.))
        .child(
            div().flex_1().min_w_0().child(
                div()
                    .id("title")
                    .test_support()
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(named.clone())
                    .track_focus(title_focus)
                    .font_weight(FontWeight::BOLD)
                    .text_size(sp(26.))
                    .line_height(sp(34.))
                    .text_color(color(palette.text))
                    .child(named),
            ),
        )
        .children(
            acts.filters
                .as_ref()
                .and(read.results.as_ref())
                .map(|results| filters_button(list, results, look)),
        )
        .child(options(list, &acts, look, window, cx));

    // Over the rows, which show through it as they scroll under.
    let covered = stays.tall(sp(104.).to_pixels(window.rem_size()));
    let header = div()
        .flex()
        .flex_col()
        .gap(sp(10.))
        .px(sp(32.))
        .pt(sp(26.))
        .pb(sp(14.))
        .child(heading)
        .child(
            div()
                .flex()
                .items_center()
                .gap(sp(10.))
                .children(going.map(|_| parts::ring(16., look, window)))
                .child(
                    div()
                        .id("people-progress")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(said.clone())
                        // Wrapped in the room the rows have, never under
                        // the filters beside them.
                        .flex_1()
                        .min_w_0()
                        .text_size(sp(14.))
                        .line_height(sp(20.))
                        .text_color(color(if failed {
                            palette.error
                        } else {
                            palette.secondary
                        }))
                        .child(said),
                ),
        )
        .children(
            read.selection
                .choosing()
                .then(|| selection_bar(list, &acts, look, cx)),
        )
        .children(progress);

    let moved = look.moved(motion::ENTER, 10.0, 1.0);
    let arrives = look.moved(motion::PICTURE_ARRIVES, 0.0, 1.0).lasts;
    let rows = {
        let list = list.clone();
        let look = look.clone();
        let drawn = read.drawn.clone();
        let open = acts.open.clone();
        uniform_list("people-rows", count, move |range, window, cx| {
            // The list lays its first row out alone before those in sight:
            // that is a measure, not what is drawn.
            let measured = range == (0..1) && count > 1;
            if !measured && drawn.replace(range.clone()) != range {
                let list = list.clone();
                cx.defer(move |cx| list.update(cx, |list, cx| list.look_for_pictures(cx)));
            }
            let read = list.read(cx);
            let choosing = read.selection.choosing();
            range
                .filter_map(|at| {
                    let person = read.people.get(at)?;
                    // A row comes in as its page arrived.
                    let here = read.arrived_at(at).map_or(1.0, |since| {
                        let since = since + std::time::Duration::from_millis(18) * (at % 12) as u32;
                        if now < since {
                            crate::ui::frames::ask(window);
                            0.0
                        } else {
                            eased(since, moved.lasts, window)
                        }
                    });
                    let shown = read
                        .came
                        .get(&person.named.pk)
                        .map_or(1.0, |since| eased(*since, arrives, window));
                    let chosen = choosing.then(|| read.selection.is_chosen(person.named.pk));
                    let drawn = Drawn {
                        here,
                        travels: moved.travels,
                        shown,
                        chosen,
                    };
                    Some(row(at, person, whose, drawn, &look, &list, open.clone()))
                })
                .collect::<Vec<_>>()
        })
        .size_full()
        .track_scroll(&handle)
        .px(sp(24.))
        // Under the heading that stays over the rows, with room for the
        // first row's focus ring.
        .pt(covered + px(shape::FOCUS_ROOM))
        .pb(sp(24.))
    };
    let bar = Scrollbar::vertical(&stays.under(&handle))
        .id("people-scrollbar")
        // Shown while there is more than is in sight, never only while
        // scrolled: what is out of sight is never cut off without a sign.
        .mode(ScrollbarMode::Always)
        .viewport_from_layout()
        .styles(move |styles| {
            styles
                .thumb(move |thumb| thumb.bg(color(palette.control_line)))
                .thumb_hover(move |thumb| thumb.bg(color(palette.secondary)))
                .thumb_active(move |thumb| thumb.bg(color(palette.secondary)))
        });

    let edges = stays.edges(&handle.0.borrow().base_handle, look);

    // The filters, when open: beside the rows while they keep room enough,
    // else a sheet over them.
    let scale = look.settings.text_scale();
    let panel = acts.filters.as_ref().and_then(|filters| {
        let results = read.results.as_ref().filter(|results| results.panel.open)?;
        let docked = crate::state::panel::docks(filters.width, scale);
        results.docked.set(docked);
        let was_a_sheet = results.sheet_drawn.replace(!docked);
        if !docked
            && !was_a_sheet
            && let Some(focus) = results.set_focus(results.panel.chosen.set).cloned()
        {
            window
                .spawn(cx, async move |cx| {
                    cx.update(|window, cx| window.focus(&focus, cx)).ok();
                })
                .detach();
        }
        let width = crate::state::panel::panel_width(filters.width, scale);
        Some((
            docked,
            filters_panel(list, results, filters, docked, width, look, window, cx),
        ))
    });
    if let Some(results) = read.results.as_ref().filter(|_| panel.is_none()) {
        results.docked.set(true);
        results.sheet_drawn.set(false);
    }
    let (docked, sheet) = match panel {
        Some((true, panel)) => (Some(panel), None),
        Some((false, panel)) => (None, Some(panel)),
        None => (None, None),
    };

    let column = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .min_h_0()
        .relative()
        .child(
            div()
                .id("people-list")
                .test_support()
                .role(Role::List)
                .aria_label(look.tr("people-list"))
                .size_full()
                .flex()
                .flex_col()
                .relative()
                .tab_group()
                .child(rows)
                .children(edges)
                .child(
                    div()
                        .absolute()
                        .top(covered)
                        .bottom_0()
                        .left_0()
                        .right(px(6.))
                        .child(bar),
                ),
        )
        .child(stays.over(header, look));

    div()
        .id("people")
        .size_full()
        .min_h_0()
        .flex()
        .relative()
        .child(column)
        .children(docked)
        .children(sheet)
}

/// The button that opens a scan's results' filters, or closes them.
fn filters_button(list: &Entity<PeopleList>, results: &Results, look: &Look) -> Button {
    let open = results.panel.open;
    let palette = look.palette;
    parts::small_button("people-filters", look.tr("people-filters"), true, look)
        .track_focus(&results.filters_button)
        .aria_expanded(open)
        .when(open, |button| {
            button
                .bg(color_at(palette.accent, 0.1))
                .border_color(color(palette.accent))
        })
        .on_click({
            let list = list.clone();
            move |_, window, cx| list.update(cx, |list, cx| list.toggle_the_filters(window, cx))
        })
}

/// The filters of a scan's results: the sets, one chosen, and beneath the
/// chosen one its subfilters, each with what the engine counts of it.
/// Docked, a column at the list's right; else a sheet over the rows, which
/// keeps focus inside it and closes on a choice.
#[allow(clippy::too_many_arguments)]
fn filters_panel(
    list: &Entity<PeopleList>,
    results: &Results,
    acts: &Filters,
    docked: bool,
    width: f32,
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let palette = look.palette;
    let read = list.read(cx);
    let own = read.owner.pk == read.viewer;
    let named = look.tr("people-filters");
    let sets = filters::sets(own);
    let kept = results.kept.as_ref();

    let mut choices: Vec<AnyElement> = Vec::new();
    let shown = ScanSet::ALL.iter().filter(|set| sets.contains(set)).count();
    let mut position = 0;
    for (at, set) in ScanSet::ALL.into_iter().enumerate() {
        if !sets.contains(&set) {
            continue;
        }
        position += 1;
        let offered = kept.map_or(Offered::Apart, |kept| filters::offered(set, kept));
        let chosen = results.panel.chosen.set == set;
        let name = set_name(set, own, look);
        let why = not_offered_words(offered, look);
        let label = match (offered, &why) {
            (Offered::Count(count), _) => look.tr_with(
                "set-label",
                &[
                    ("set", &name),
                    ("count", &grouped(count, look.texts.language())),
                ],
            ),
            (_, Some(why)) => look.tr_with("set-label-why", &[("set", &name), ("why", why)]),
            (_, None) => name.clone(),
        };
        let count = match offered {
            Offered::Count(count) => Some(grouped(count, look.texts.language())),
            _ => None,
        };
        let note = why.or_else(|| set_note(set, &read.owner, own, look));
        let choose = Rc::clone(&acts.choose);
        // Their group is a plain one, which the chosen set's subfilters sit
        // in beside them: each says where it is among the sets.
        let mut choice = choice_row(("people-set", at), label, name, note, count, chosen, look)
            .aria_position_in_set(position)
            .aria_size_of_set(shown)
            .disabled(!offered.can_be_chosen())
            .on_click(move |_, window, cx| choose(set, window, cx));
        if let Some(focus) = results.sets.get(at) {
            choice = choice.track_focus(focus);
        }
        choices.push(choice.into_any_element());
        if let (true, Some(kept)) = (chosen, kept) {
            choices.push(narrows(list, results, set, own, kept, look, window).into_any_element());
        }
    }

    let close = parts::icon_button(
        "people-filters-close",
        look.tr("people-filters-close"),
        assets::CLOSE,
        true,
        look,
    )
    .w(sp(30.))
    .h(sp(30.))
    .track_focus(&results.close)
    .on_click({
        let list = list.clone();
        move |_, window, cx| {
            list.update(cx, |list, cx| list.close_the_filters(window, cx));
        }
    });
    let heading = div()
        .flex()
        .items_center()
        .gap(sp(10.))
        .px(sp(16.))
        .pt(sp(22.))
        .pb(sp(10.))
        .child(
            div()
                .id("people-filters-title")
                .test_support()
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(named.clone())
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::BOLD)
                .text_size(sp(17.))
                .line_height(sp(24.))
                .text_color(color(palette.text))
                .child(named.clone()),
        )
        .child(close);
    let group = div()
        .id("people-sets")
        .test_support()
        .role(Role::Group)
        .aria_label(look.tr("people-sets"))
        .flex()
        .flex_col()
        .gap(sp(2.))
        .children(choices);
    let scroll = results.scroll.clone();
    let inside = div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(heading)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("people-filters-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .overflow_x_hidden()
                        .track_scroll(&scroll)
                        .px(sp(10.))
                        .pb(sp(18.))
                        .child(parts::room_for_focus(div().child(group))),
                )
                .child(parts::scrollbar(
                    "people-filters-scrollbar",
                    &scroll,
                    sp(0.),
                    look,
                )),
        );
    let panel = div()
        .id("people-filters-panel")
        .test_support()
        .role(if docked {
            Role::Complementary
        } else {
            Role::Dialog
        })
        .aria_label(named)
        .flex_none()
        .w(px(width))
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .bg(color(palette.panel))
        .border_l_1()
        .border_color(color(palette.line));
    if docked {
        return panel.child(inside).into_any_element();
    }
    // A sheet: over the rows, everything under it out of reach until it
    // closes; a press beside it closes it.
    let trap = results.trap.clone();
    let close_beside = {
        let list = list.clone();
        move |_: &gpui_kit::MouseDownEvent, window: &mut Window, cx: &mut App| {
            list.update(cx, |list, cx| list.close_the_filters(window, cx));
        }
    };
    div()
        .id("people-filters-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .justify_end()
        .bg(color_at(palette.frame, 0.6))
        .on_mouse_down(MouseButton::Left, close_beside)
        .child(
            panel
                .occlude()
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(inside.focus_trap("people-filters-items", &trap)),
        )
        .into_any_element()
}

/// The subfilters of the set chosen, beneath it as a branch of a tree, one
/// on: all of it first, each with how many of the set the engine left
/// under it. They come in when the set chosen changes.
fn narrows(
    list: &Entity<PeopleList>,
    results: &Results,
    set: ScanSet,
    own: bool,
    kept: &Scan,
    look: &Look,
    window: &mut Window,
) -> impl IntoElement + use<> {
    let palette = look.palette;
    let language = look.texts.language();
    let moved = look.moved(motion::ENTER, 6.0, 1.0);
    let came = eased(results.narrows_since, moved.lasts, window);
    let all = match filters::offered(set, kept) {
        Offered::Count(count) => count,
        _ => 0,
    };
    let offered = filters::narrows();
    let last = offered.len().saturating_sub(1);
    let rows = offered.into_iter().enumerate().map(|(at, narrow)| {
        let count = narrow.map_or(all, |narrow| filters::narrowed(set, kept, narrow));
        let name = narrow_name(narrow, look);
        let label = look.tr_with(
            "set-label",
            &[("set", &name), ("count", &grouped(count, language))],
        );
        let on = results.panel.chosen.narrow == narrow;
        let list = list.clone();
        let mut choice = choice_row(
            ("people-narrow", at),
            label,
            name,
            None,
            Some(grouped(count, language)),
            on,
            look,
        )
        .aria_position_in_set(at + 1)
        .aria_size_of_set(last + 1)
        .flex_1()
        .min_w_0()
        .on_click(move |_, window, cx| {
            list.update(cx, |list, cx| list.narrow_the_set(narrow, window, cx));
        });
        if let Some(focus) = results.narrows.get(at) {
            choice = choice.track_focus(focus);
        }
        // The tree's line down to this row and across to it: down past it
        // but for the last.
        let line = color(palette.line);
        let branch = div()
            .flex_none()
            .w(sp(16.))
            .relative()
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(1.))
                    .when(at == last, |down| down.h(relative(0.5)))
                    .when(at != last, |down| down.bottom(px(0.)))
                    .bg(line),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(relative(0.5))
                    .w(sp(12.))
                    .h(px(1.))
                    .bg(line),
            );
        div().flex().items_stretch().child(branch).child(choice)
    });
    let set_named = set_name(set, own, look);
    div()
        .id("people-narrows")
        .test_support()
        .role(Role::RadioGroup)
        .aria_label(look.tr_with("narrows-label", &[("set", &set_named)]))
        .ml(sp(19.))
        .mb(sp(4.))
        .flex()
        .flex_col()
        .relative()
        .top(px(-moved.travels * (1.0 - came)))
        .opacity(came)
        .children(rows)
}

/// One choice of the filters, a set or a subfilter: its mark, its name and
/// what is said of it under, and its count at the right. **The one on is
/// told apart by more than its color**: its mark is filled and its words
/// are heavier.
fn choice_row(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    name: String,
    note: Option<String>,
    count: Option<String>,
    on: bool,
    look: &Look,
) -> Button {
    let palette = look.palette;
    let mark = div()
        .flex_none()
        .size(sp(16.))
        .rounded_full()
        .border_1()
        .border_color(color(if on {
            palette.accent
        } else {
            palette.control_line
        }))
        .flex()
        .items_center()
        .justify_center()
        .when(on, |mark| {
            mark.child(div().size(sp(8.)).rounded_full().bg(color(palette.accent)))
        });
    Button::new(id)
        .role(Role::RadioButton)
        .accessibility_label(label)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .w_full()
        .min_h(sp(36.))
        .px(sp(8.))
        .py(sp(6.))
        .flex()
        .items_center()
        .justify_start()
        .gap(sp(10.))
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        .child(Lively::on_panel(&palette))
        .child(mark)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(sp(1.))
                .child(
                    div()
                        .text_size(sp(14.))
                        .line_height(sp(20.))
                        .text_color(color(palette.text))
                        .when(on, |name| name.font_weight(FontWeight::MEDIUM))
                        .child(name),
                )
                .children(note.map(|note| {
                    div()
                        .text_size(sp(12.))
                        .line_height(sp(17.))
                        .text_color(color(palette.secondary))
                        .child(note)
                })),
        )
        .children(count.map(|count| {
            div()
                .flex_none()
                .text_size(sp(13.))
                .line_height(sp(20.))
                .text_color(color(palette.secondary))
                .when(on, |count| count.text_color(color(palette.text)))
                .child(count)
        }))
}

/// The options' button, kept where it was drawn, with its menu under it
/// while open: choose rows, and move the list to a window of its own.
fn options(
    list: &Entity<PeopleList>,
    acts: &Acts,
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> Div {
    let read = list.read(cx);
    let open = read.menu.is_some();
    let button = parts::small_icon_button(
        "people-options",
        look.tr("people-options"),
        assets::MORE,
        look,
    )
    .track_focus(&read.options_button)
    .aria_expanded(open)
    .on_click({
        let list = list.clone();
        move |_, window, cx| list.update(cx, |list, cx| list.toggle_the_menu(window, cx))
    });
    parts::drawn_at(&read.options_drawn, open, button).children(menu(list, acts, look, window, cx))
}

/// The list's options, over everything else and walked with the arrows,
/// with a backdrop a press on which closes them.
fn menu(
    list: &Entity<PeopleList>,
    acts: &Acts,
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> Vec<AnyElement> {
    let palette = look.palette;
    let read = list.read(cx);
    let Some(open) = &read.menu else {
        return Vec::new();
    };
    let moved = look.moved(motion::INTERACTION, 6.0, 1.0);
    let came = eased(open.since, moved.lasts, window);
    let on = |act: fn(&mut PeopleList, &mut Window, &mut Context<PeopleList>)| {
        let list = list.clone();
        move |window: &mut Window, cx: &mut App| list.update(cx, |list, cx| act(list, window, cx))
    };
    let mut items = vec![
        parts::menu_item(
            "people-select",
            look.tr("people-select"),
            assets::SELECT,
            look,
        )
        .on_click({
            let choose = on(PeopleList::choose);
            move |_, window, cx| choose(window, cx)
        })
        .into_any_element(),
    ];
    if let Some(detach) = acts.detach.clone() {
        items.push(
            parts::menu_item(
                "people-detach",
                look.tr("people-detach"),
                assets::NEW_WINDOW,
                look,
            )
            .on_click(move |_, window, cx| detach(window, cx))
            .into_any_element(),
        );
    }
    let close = on(PeopleList::close_the_menu);
    let up = on(|list, window, cx| list.move_in_the_menu(false, window, cx));
    let down = on(|list, window, cx| list.move_in_the_menu(true, window, cx));
    let shown = div()
        .id("people-menu")
        .test_support()
        .role(Role::Menu)
        .aria_label(look.tr("people-options-menu"))
        .key_context("SnobMenu")
        .on_action(move |_: &MenuUp, window, cx| up(window, cx))
        .on_action(move |_: &MenuDown, window, cx| down(window, cx))
        .occlude()
        .w(sp(250.))
        .p(sp(6.))
        .bg(color(palette.panel))
        .border_1()
        .border_color(color(palette.control_line))
        .rounded(px(shape::CARD_RADIUS))
        .shadow_lg()
        .relative()
        .top(px(-moved.travels * (1.0 - came)))
        .opacity(came)
        .child(
            div()
                .flex()
                .flex_col()
                .children(items)
                .focus_trap("people-menu-items", &open.focus),
        );
    let seen = window.viewport_size();
    let backdrop = div()
        .id("people-menu-backdrop")
        .w(seen.width)
        .h(seen.height)
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| close(window, cx));
    vec![
        deferred(anchored().position(point(px(0.), px(0.))).child(backdrop))
            .with_priority(POPUP_PRIORITY - 1)
            .into_any_element(),
        deferred(
            Positioner::side(read.options_drawn.get())
                .placement(Placement::Bottom)
                .align(Align::End)
                .offset(px(6.))
                .margin(px(8.))
                .child(shown),
        )
        .with_priority(POPUP_PRIORITY)
        .into_any_element(),
    ]
}

/// While rows are chosen: how many, and choosing all, copying their
/// usernames and stopping. **Nothing is sent for any of it.**
fn selection_bar(
    list: &Entity<PeopleList>,
    acts: &Acts,
    look: &Look,
    cx: &App,
) -> impl IntoElement + use<> {
    let palette = look.palette;
    let read = list.read(cx);
    let chosen = read.selection.count();
    let all = read
        .selection
        .has_all(read.people.iter().map(|person| person.named.pk));
    let language = look.texts.language();
    let (key, count) = match read.copied {
        Some(copied) => ("people-copied", copied as u64),
        None => ("people-selected", chosen as u64),
    };
    let counted = look.tr_count(key, count, &[("count", &grouped(count, language))]);
    let copy = acts.copy.clone();
    div()
        .id("people-selection")
        .test_support()
        .role(Role::Group)
        .aria_label(look.tr("people-selection"))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(10.))
        .child(
            div()
                .id("people-selected")
                .test_support()
                .role(Role::Status)
                .aria_label(counted.clone())
                .text_size(sp(14.))
                .line_height(sp(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(palette.text))
                .child(counted),
        )
        .child(div().flex_1())
        .child(
            parts::small_button(
                "people-select-all",
                look.tr("people-select-all"),
                !all,
                look,
            )
            .on_click({
                let list = list.clone();
                move |_, _, cx| list.update(cx, |list, cx| list.choose_all(cx))
            }),
        )
        .child(
            parts::small_button("people-copy", look.tr("people-copy"), chosen > 0, look)
                .on_click(move |_, window, cx| copy(window, cx)),
        )
        .child(
            parts::small_button("people-cancel", look.tr("people-cancel"), true, look).on_click({
                let list = list.clone();
                move |_, window, cx| list.update(cx, |list, cx| list.stop_choosing(window, cx))
            }),
        )
}

/// How a row is drawn on this frame.
struct Drawn {
    /// How far it has come in.
    here: f32,
    travels: f32,
    /// How far its picture has come in.
    shown: f32,
    /// Whether it is chosen, while rows are.
    chosen: Option<bool>,
}

/// Whose list it is to the account it is shown to.
fn whose(list: &PeopleList) -> Whose {
    match (list.owner.pk == list.viewer, list.side) {
        (true, Side::Followers) => Whose::OwnFollowers,
        (true, Side::Following) => Whose::OwnFollowing,
        (false, _) => Whose::Another,
    }
}

/// One account of the list: its picture, its username, its names and its
/// marks. A click opens its profile, or while rows are chosen chooses it.
fn row(
    at: usize,
    person: &Person,
    whose: Whose,
    drawn: Drawn,
    look: &Look,
    list: &Entity<PeopleList>,
    open: Open,
) -> AnyElement {
    let palette = look.palette;
    let username = person
        .named
        .username
        .clone()
        .unwrap_or_else(|| person.named.pk.to_string());
    let account = as_account(
        &person.named,
        person.full_name.as_deref(),
        person.picture.clone(),
    );
    let mut marks = Vec::new();
    if person.is_verified {
        marks.push(parts::badge(
            ("person-verified", at),
            look.tr("profile-verified"),
            Tone::Verified,
            look,
        ));
    }
    if person.is_private {
        marks.push(parts::badge(
            ("person-private", at),
            look.tr("profile-private-mark"),
            Tone::Plain,
            look,
        ));
    }
    if let Some(mark) = people::row_mark(whose, person.you_follow, person.you_requested) {
        let (words, tone) = match mark {
            RowMark::Friend => ("profile-friend", Tone::Friend),
            RowMark::YouFollow => ("people-you-follow", Tone::Plain),
            RowMark::Requested => ("people-requested", Tone::Plain),
        };
        marks.push(parts::badge(
            ("person-standing", at),
            look.tr(words),
            tone,
            look,
        ));
    }
    let who = person.named.clone();
    // The wash of a chosen row: stronger on the dark panel, where a faint
    // pink is near black.
    let wash = match look.scheme {
        crate::theme::tokens::Scheme::Light => 0.1,
        crate::theme::tokens::Scheme::Dark => 0.2,
    };
    let button = Button::new(("person", at));
    let button = match drawn.chosen {
        Some(chosen) => {
            let (list, pk) = (list.clone(), who.pk);
            button
                .role(Role::CheckBox)
                .aria_toggled(if chosen {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .accessibility_label(look.tr_with("people-choose", &[("username", &username)]))
                .when(chosen, |row| row.bg(color_at(palette.accent, wash)))
                .on_click(move |_, _, cx| list.update(cx, |list, cx| list.toggle(pk, cx)))
        }
        None => button
            .accessibility_label(look.tr_with("people-open", &[("username", &username)]))
            .on_click(move |_, window, cx| open(who.clone(), window, cx)),
    };
    button
        .w_full()
        .h(sp(ROW))
        .px(sp(10.))
        .flex()
        .items_center()
        .justify_start()
        .gap(sp(12.))
        // Square when chosen, so chosen rows side by side make one band.
        .rounded(px(if drawn.chosen == Some(true) {
            0.
        } else {
            shape::CONTROL_RADIUS
        }))
        .relative()
        .top(px(drawn.travels * (1.0 - drawn.here)))
        .opacity(drawn.here)
        .hover(move |style| {
            style.bg(if drawn.chosen == Some(true) {
                color_at(palette.accent, wash + 0.06)
            } else {
                color(palette.frame)
            })
        })
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        // Under an id of the person's own: rows are keyed by where they
        // are, and a tick kept by place would turn when the filter moves
        // someone else there.
        .children(drawn.chosen.map(|chosen| {
            div()
                .id(ElementId::Name(
                    format!("person-tick-{}", person.named.pk).into(),
                ))
                .flex_none()
                .child(parts::tick_box(chosen, look))
        }))
        .child(parts::avatar(
            &account,
            40. * look.settings.text_scale(),
            look,
            drawn.shown,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(sp(2.))
                .line_height(sp(20.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(sp(8.))
                        .child(
                            parts::username(look)
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(sp(14.))
                                .line_height(sp(20.))
                                .truncate()
                                .child(format!("@{username}")),
                        )
                        // As tall as the username's line with its border
                        // and padding, so a marked row lines up with the
                        // others.
                        .children(marks.into_iter().map(|mark| mark.line_height(sp(14.)))),
                )
                .children(person.full_name.clone().map(|name| {
                    div()
                        .text_size(sp(13.))
                        .line_height(sp(18.))
                        .text_color(color(palette.secondary))
                        .truncate()
                        .child(name)
                })),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "testing")]
    fn speaking(locale: &str) -> Look {
        use crate::system::Settings;
        Look::of(
            Settings {
                locale: locale.to_string(),
                ..Settings::default()
            },
            false,
        )
    }

    #[cfg(feature = "testing")]
    fn at(moment: &str) -> Epoch {
        let at = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", moment).unwrap();
        Epoch::new(
            jiff::tz::TimeZone::UTC
                .to_timestamp(at)
                .unwrap()
                .as_second(),
        )
    }

    #[cfg(feature = "testing")]
    #[test]
    fn a_scan_of_today_says_its_time_alone_and_one_of_another_day_its_day_too_in_both_languages() {
        // A Thursday.
        let now = at("2026-09-17 10:00");
        let (en, es) = (speaking("en"), speaking("es"));
        for (scanned, english, spanish) in [
            (
                "2026-09-17 15:05",
                "Last scan at 15:05.",
                "Último escaneo a las 15:05.", // i18n-allow
            ),
            (
                "2026-09-17 01:05",
                "Last scan at 01:05.",
                "Último escaneo a la 01:05.", // i18n-allow
            ),
            (
                "2026-09-16 01:05",
                "Last scan yesterday at 01:05.",
                "Último escaneo ayer a la 01:05.", // i18n-allow
            ),
            (
                "2026-09-14 09:30",
                "Last scan on Monday at 09:30.",
                "Último escaneo el lunes a las 09:30.", // i18n-allow
            ),
            (
                "2026-09-10 12:00",
                "Last scan on September 10 at 12:00.",
                "Último escaneo el 10 de septiembre a las 12:00.", // i18n-allow
            ),
            (
                "2025-12-31 23:59",
                "Last scan on December 31, 2025 at 23:59.",
                "Último escaneo el 31 de diciembre de 2025 a las 23:59.", // i18n-allow
            ),
        ] {
            assert_eq!(scan_words(at(scanned), now, &en), english);
            assert_eq!(scan_words(at(scanned), now, &es), spanish);
        }
    }

    #[cfg(feature = "testing")]
    #[test]
    fn a_list_instagram_shows_only_part_of_says_so_in_place_of_not_read_to_its_end() {
        let (en, es) = (speaking("en"), speaking("es"));
        let answered = |whole, limited| people::Answered {
            count: 49,
            whole,
            taken_at: at("2026-11-21 21:00"),
            limited,
        };
        let declared = answered(
            false,
            Some(people::Limited {
                shown: 49,
                declared: Some(60),
            }),
        );
        assert_eq!(
            not_whole_words(&declared, &en).as_deref(),
            Some(
                "Instagram shows only part of this list (60 declared), so it was not read to its end."
            )
        );
        assert_eq!(
            not_whole_words(&declared, &es).as_deref(),
            Some(
                "Instagram solo muestra una parte de esta lista (60 declaradas), así que no se ha leído hasta el final." // i18n-allow
            )
        );
        let unknown = answered(
            false,
            Some(people::Limited {
                shown: 49,
                declared: None,
            }),
        );
        assert_eq!(
            not_whole_words(&unknown, &en).as_deref(),
            Some("Instagram shows only part of this list, so it was not read to its end.")
        );
        assert_eq!(
            not_whole_words(&unknown, &es).as_deref(),
            Some(
                "Instagram solo muestra una parte de esta lista, así que no se ha leído hasta el final." // i18n-allow
            )
        );
        assert_eq!(
            not_whole_words(&answered(false, None), &en).as_deref(),
            Some("The list was not read to its end.")
        );
        assert_eq!(not_whole_words(&answered(true, None), &en), None);
    }

    #[test]
    fn the_hour_is_the_digits_a_time_begins_with() {
        assert_eq!(hour_written("01:05"), 1);
        assert_eq!(hour_written("1:05 AM"), 1);
        assert_eq!(hour_written("14:13"), 14);
        assert_eq!(hour_written(""), 0);
    }
}
