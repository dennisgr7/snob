use std::rc::Rc;

use gpui_kit::base::{
    Align, Button, FocusTrapElement as _, POPUP_PRIORITY, Placement, Scrollbar, ScrollbarMode,
    TestSupportExt as _,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, FocusHandle, FontWeight, MouseButton, Role,
    Stateful, Toggled, Window, anchored, deferred, div, point, px, relative, uniform_list,
};
use snob_core::Epoch;

use super::handle;
use super::scanning::scanned_words;
use super::words;
use crate::backend::{Crossable, Narrow, Person, Scan, ScanSet};
use crate::state::filters::{self, Offered};
use crate::state::flow::Named;
use crate::state::people::{self, RowMark, Said, Whose};
use crate::state::profile::{self, Side};
use crate::state::scan::{self as scan_state, Line};
use crate::theme::motion;
use crate::theme::tokens::{page, shape, text};
use crate::ui::assets;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Tone};
use crate::ui::screens::profile::{as_account, grouped, unread_words};
use crate::ui::shell::{PeopleList, Phase, Results, Shell, eased};
use crate::ui::{MenuDown, MenuUp};

const ROW: f32 = 60.0;

pub type Open = Rc<dyn Fn(Named, &mut Window, &mut App)>;

pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct Acts {
    pub open: Open,
    pub copy: Act,
    pub detach: Option<Act>,
    pub filters: Option<Filters>,
}

pub type Choose = Rc<dyn Fn(ScanSet, &mut Window, &mut App)>;

pub struct Filters {
    pub width: f32,
    pub choose: Choose,
}

pub fn title(owner: &Named, side: Side, look: &Look) -> String {
    let account = handle(owner);
    match side {
        Side::Followers => look.tr_with("people-followers-title", &[("account", &account)]),
        Side::Following => look.tr_with("people-following-title", &[("account", &account)]),
    }
}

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
        Line::Whole { at, .. } => said.push(scanned_words(at, now, look)),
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
                scanned_words(answered.taken_at, now, look),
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
    let stays = crate::ui::scroll::stays("people-heading", window, cx)
        .at_the_panel_top(shell.panel_top_corners(cx));
    body(&list, acts, &shell.title, stays, &look, window, cx)
        .relative()
        .top(px(phase.rise))
        .opacity(phase.presence)
        .into_any_element()
}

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
                    .text_size(sp(text::TITLE))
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

    let covered = stays.tall(sp(104.).to_pixels(window.rem_size()));
    let header = div()
        .flex()
        .flex_col()
        .gap(sp(10.))
        .w_full()
        .max_w(sp(page::LIST + 2. * page::SIDE - 2. * page::ROW_PAD))
        .px(sp(page::SIDE))
        .pt(sp(page::TOP))
        .pb(sp(14.))
        .child(heading)
        .child(
            div()
                .flex()
                .items_center()
                .gap(sp(10.))
                .children(going.map(|_| parts::ring(shape::RING_SMALL, look, window)))
                .child(
                    div()
                        .id("people-progress")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(said.clone())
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
        .px(sp(page::SIDE - page::ROW_PAD))
        .pt(covered + px(shape::FOCUS_ROOM))
        .pb(sp(24.))
    };
    let bar = Scrollbar::vertical(&stays.under(&handle))
        .id("people-scrollbar")
        .mode(ScrollbarMode::Always)
        .viewport_from_layout()
        .styles(move |styles| {
            styles
                .thumb(move |thumb| thumb.bg(color(palette.control_line)))
                .thumb_hover(move |thumb| thumb.bg(color(palette.secondary)))
                .thumb_active(move |thumb| thumb.bg(color(palette.secondary)))
        });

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

fn menu(
    list: &Entity<PeopleList>,
    acts: &Acts,
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> Vec<AnyElement> {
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
    let shown = parts::menu("people-menu", look.tr("people-options-menu"), 250., look);
    let shown = parts::menu_arrows(
        shown,
        move |_: &MenuUp, window, cx| up(window, cx),
        move |_: &MenuDown, window, cx| down(window, cx),
    )
    .relative()
    .top(px(-moved.travels * (1.0 - came)))
    .opacity(came)
    .child(parts::menu_items("people-menu-items", items, &open.focus));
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
        parts::menu_beside(
            read.options_drawn.get(),
            Placement::Bottom,
            Align::End,
            6.,
            POPUP_PRIORITY,
            shown,
        ),
    ]
}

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

struct Drawn {
    here: f32,
    travels: f32,
    shown: f32,
    chosen: Option<bool>,
}

fn whose(list: &PeopleList) -> Whose {
    match (list.owner.pk == list.viewer, list.side) {
        (true, Side::Followers) => Whose::OwnFollowers,
        (true, Side::Following) => Whose::OwnFollowing,
        (false, _) => Whose::Another,
    }
}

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
        .max_w(sp(page::LIST))
        .h(sp(ROW))
        .px(sp(page::ROW_PAD))
        .flex()
        .items_center()
        .justify_start()
        .gap(sp(12.))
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
    #[cfg(feature = "testing")]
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
}
