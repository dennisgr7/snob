use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui_kit::base::{Button, ElementExt as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Div, FontWeight, Global, Role, Window, div, px};
use snob_core::Pk;
use snob_engine::api::CancelToken;

use super::comments::author_drawn;
use super::handle;
use super::profile::grouped;
use crate::backend::{Moves, Person};
use crate::state::changes::{self, Group, Key, Kind, Open, Pictures, Place};
use crate::state::flow::Named;
use crate::state::post::{self, Unfolded};
use crate::state::profile::Side;
use crate::theme::motion;
use crate::theme::tokens::shape;
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::{self, icon};
use crate::ui::shell::Shell;
use crate::ui::{assets, frames};

#[derive(Default)]
struct Held {
    open: Open,
    since: HashMap<Key, Instant>,
    wide: HashMap<Key, f32>,
    pictures: Pictures,
    details: HashMap<Pk, (i64, Option<[Moves; 2]>)>,
    asking: HashSet<(Pk, i64)>,
}

impl Global for Held {}

fn index(key: &Key) -> usize {
    let place = match key.place {
        Place::Home => 0,
        Place::Details => 4,
    };
    let side = match key.side {
        Side::Followers => 0,
        Side::Following => 2,
    };
    let kind = match key.kind {
        Kind::Gained => 0,
        Kind::Lost => 1,
    };
    place + side + kind
}

fn words(key: &Key, count: u64, look: &Look) -> String {
    let id = match (key.side, key.kind) {
        (Side::Followers, Kind::Gained) => "home-followers-gained",
        (Side::Followers, Kind::Lost) => "home-followers-lost",
        (Side::Following, Kind::Gained) => "home-following-gained",
        (Side::Following, Kind::Lost) => "home-following-lost",
    };
    look.tr_count(
        id,
        count,
        &[("count", &grouped(count, look.texts.language()))],
    )
}

fn lasts(look: &Look) -> Duration {
    motion::moved(look.settings.reduce_motion, motion::ENTER, 0.0, 1.0).lasts
}

fn through(since: Option<Instant>, lasts: Duration) -> f32 {
    since.map_or(1.0, |since| {
        motion::STANDARD.at(motion::progress(since.elapsed(), lasts))
    })
}

fn opened(key: &Key, look: &Look, window: &Window, cx: &mut Context<Shell>) -> f32 {
    let lasts = lasts(look);
    let held = cx.default_global::<Held>();
    let since = held.since.get(key).copied();
    if since.is_some_and(|since| motion::progress(since.elapsed(), lasts) < 1.0) {
        frames::ask(window);
    }
    held.open.at(key, through(since, lasts))
}

fn ask_for_pictures(shell: &Shell, shown: &[Person], cx: &mut Context<Shell>) {
    let wanted = cx.default_global::<Held>().pictures.wanted(shown);
    if wanted.is_empty() {
        return;
    }
    let Some(viewer) = shell.active().map(|account| account.named.pk) else {
        return;
    };
    let (came, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let answer = shell
        .backend()
        .pictures(wanted, viewer, came, CancelToken::default());
    cx.spawn(async move |this, cx| {
        while let Some((pk, picture, _)) = heard.recv().await {
            let told = this.update(cx, |_, cx| {
                cx.default_global::<Held>().pictures.arrived(pk, picture);
                cx.notify();
            });
            if told.is_err() {
                return;
            }
        }
        let _ = answer.await;
    })
    .detach();
}

fn circle(person: &Person, size: f32, look: &Look, cx: &Context<Shell>) -> Div {
    let picture = cx
        .try_global::<Held>()
        .and_then(|held| held.pictures.of(person))
        .map(|picture| (picture, 1.0));
    author_drawn(
        person.named.username.as_deref(),
        picture.as_ref(),
        size,
        look,
    )
}

fn stack(people: &[Person], look: &Look, cx: &Context<Shell>) -> Div {
    let palette = look.palette;
    let shown = changes::stacked(people);
    div()
        .relative()
        .flex_none()
        .w(sp(changes::stack_wide(shown.len())))
        .h(sp(changes::PICTURE_CIRCLE))
        .children(shown.iter().enumerate().rev().map(|(n, person)| {
            div()
                .absolute()
                .left(sp(changes::stacked_at(n)))
                .top_0()
                .size(sp(changes::PICTURE_CIRCLE))
                .p(sp(changes::RING))
                .rounded_full()
                .bg(color(palette.panel))
                .child(circle(
                    person,
                    changes::PICTURE_CIRCLE - 2.0 * changes::RING,
                    look,
                    cx,
                ))
        }))
}

fn rows(
    group: &Group,
    flown: usize,
    unfolded: Unfolded,
    look: &Look,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let language = look.texts.language();
    let place = group.key.place;
    let shown = changes::listed(group.people);
    let mut list = div()
        .id(("changes-list", index(&group.key)))
        .test_support()
        .role(Role::List)
        .aria_label(look.tr_with(
            "changes-list",
            &[("what", &words(&group.key, group.people.len() as u64, look))],
        ))
        .w_full()
        .flex()
        .flex_col()
        .pt(sp(changes::LIST_PAD));
    for (at, person) in shown.iter().enumerate() {
        let named = person.named.clone();
        let who = handle(&named);
        let label = who.clone();
        let full = person.full_name.clone();
        let stacked = at < flown;
        let picture = if stacked && unfolded.flying {
            div().size(sp(changes::ROW_CIRCLE)).flex_none()
        } else {
            circle(person, changes::ROW_CIRCLE, look, cx)
        }
        .opacity(if stacked { 1.0 } else { unfolded.rest });
        list = list.child(
            Button::new(("changes-person", index(&group.key) * 1_000 + at))
                .accessibility_label(label)
                .w_full()
                .h(sp(changes::ROW))
                .flex()
                .items_center()
                .gap(sp(changes::GAP))
                .px(sp(changes::TOGGLE_PAD))
                .rounded(px(shape::CONTROL_RADIUS))
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .relative()
                .child(crate::ui::lively::Lively::tint(&palette, 0.06))
                .child(picture)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .opacity(unfolded.names)
                        .child(
                            parts::username(look)
                                .truncate()
                                .text_size(sp(13.))
                                .line_height(sp(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(who),
                        )
                        .children(full.map(|full| {
                            div()
                                .truncate()
                                .text_size(sp(12.))
                                .line_height(sp(16.))
                                .text_color(color(palette.secondary))
                                .child(full)
                        })),
                )
                .on_click(cx.listener(move |shell, _, window, cx| {
                    open_person(shell, place, named.clone(), window, cx);
                })),
        );
    }
    let left = changes::left_out(group.people);
    if left > 0 {
        list = list.child(
            div()
                .h(sp(changes::LEFT_OUT))
                .flex()
                .items_center()
                .px(sp(changes::TOGGLE_PAD))
                .opacity(unfolded.rest)
                .text_size(sp(12.))
                .line_height(sp(16.))
                .text_color(color(palette.secondary))
                .child(look.tr_with(
                    "changes-left-out",
                    &[("count", &grouped(left as u64, language))],
                )),
        );
    }
    div()
        .w_full()
        .flex_none()
        .h(sp(unfolded.tall))
        .opacity(unfolded.list)
        .overflow_hidden()
        .child(list)
        .into_any_element()
}

fn open_person(
    shell: &mut Shell,
    place: Place,
    named: Named,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if place == Place::Details {
        shell.close_the_scan_details(window, cx);
    }
    shell.open_profile(named, window, cx);
}

pub(crate) fn group(
    shell: &Shell,
    group: &Group,
    ink: gpui_kit::Hsla,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Div {
    let palette = look.palette;
    let language = look.texts.language();
    let key = group.key;
    let open = opened(&key, look, window, cx);
    let unfolded = post::unfolded(
        open,
        look.settings.reduce_motion,
        changes::list_tall(group.people),
    );
    let listing = open > 0.0;
    let shown = if listing {
        changes::listed(group.people)
    } else {
        changes::stacked(group.people)
    };
    ask_for_pictures(shell, shown, cx);
    let said = words(&key, group.people.len() as u64, look);
    let more = changes::more(group.people);
    let stacked = changes::stacked(group.people);
    let flown = stacked.len();
    let held = cx.default_global::<Held>();
    let expanded = held.open.is_open(&key);
    let wide = held.wide.get(&key).copied();
    let lasts = lasts(look);
    let turn = -std::f32::consts::FRAC_PI_2 * (1.0 - open);
    let toggle = Button::new(("changes-toggle", index(&key)))
        .accessibility_label(said.clone())
        .aria_expanded(expanded)
        .w_full()
        .h(sp(changes::TOGGLE))
        .flex_none()
        .flex()
        .items_center()
        .gap(sp(changes::GAP))
        .px(sp(changes::TOGGLE_PAD))
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        .relative()
        .child(crate::ui::lively::Lively::tint(&palette, 0.06))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(sp(13.))
                .line_height(sp(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(said),
        )
        .when(more > 0, |button| {
            button.child(
                div()
                    .flex_none()
                    .opacity(1.0 - open)
                    .text_size(sp(12.))
                    .line_height(sp(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(palette.secondary))
                    .child(look.tr_with(
                        "changes-more",
                        &[("count", &grouped(more as u64, language))],
                    )),
            )
        })
        .child(stack(group.people, look, cx).opacity(if listing { 0.0 } else { 1.0 }))
        .child(
            div().flex_none().size(sp(changes::CHEVRON)).child(
                icon(assets::CHEVRON, changes::CHEVRON)
                    .text_color(color(palette.secondary))
                    .with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(turn))),
            ),
        )
        .on_click(cx.listener(move |_, _, _, cx| {
            let held = cx.default_global::<Held>();
            let through = through(held.since.get(&key).copied(), lasts);
            held.open.toggle(key, through);
            held.since.insert(key, Instant::now());
            cx.notify();
        }));
    let list = listing.then(|| rows(group, flown, unfolded, look, cx));
    let fliers = wide.filter(|_| unfolded.flying).map(|wide| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(sp(changes::TOGGLE + unfolded.tall))
            .overflow_hidden()
            .children(stacked.iter().enumerate().rev().map(|(n, person)| {
                let at =
                    changes::stacked_circle(n, flown, wide).toward(changes::row_circle(n), open);
                div()
                    .absolute()
                    .left(sp(at.x))
                    .top(sp(at.y))
                    .child(circle(person, at.size, look, cx))
            }))
    });
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .on_prepaint(move |bounds, window, cx| {
            let unit = f32::from(window.rem_size()) / 16.0;
            let wide = f32::from(bounds.size.width) / unit;
            if cx.default_global::<Held>().wide.insert(key, wide) != Some(wide) {
                frames::ask(window);
            }
        })
        .child(toggle)
        .children(list)
        .children(fliers)
}

pub(crate) fn groups(
    shell: &Shell,
    place: Place,
    owner: Pk,
    moves: &[Moves; 2],
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Vec<Div> {
    let palette = look.palette;
    changes::groups(place, owner, moves)
        .iter()
        .map(|found| {
            let ink = match found.key.kind {
                Kind::Gained => palette.text,
                Kind::Lost => palette.error,
            };
            group(shell, found, color(ink), look, window, cx)
        })
        .collect()
}

pub(crate) fn details(
    shell: &Shell,
    owner: Pk,
    stamp: i64,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let held = cx.default_global::<Held>();
    let known = held.details.get(&owner).filter(|(at, _)| *at == stamp);
    if known.is_none() && held.asking.insert((owner, stamp)) {
        let viewer = shell.active().map(|account| account.named.pk)?;
        let reading = shell.backend().scans(viewer);
        cx.spawn(async move |this, cx| {
            let rows = reading.await.unwrap_or_default();
            let moves = rows
                .into_iter()
                .find(|row| row.owner.pk == owner)
                .and_then(|row| row.moves);
            this.update(cx, |_, cx| {
                cx.default_global::<Held>()
                    .details
                    .insert(owner, (stamp, moves));
                cx.notify();
            })
            .ok();
        })
        .detach();
        return None;
    }
    let moves = known?.1.clone()?;
    let found = groups(shell, Place::Details, owner, &moves, look, window, cx);
    if found.is_empty() {
        return None;
    }
    let palette = look.palette;
    Some(
        div()
            .id("scan-details-changes")
            .test_support()
            .role(Role::Group)
            .aria_label(look.tr("changes-title"))
            .flex_none()
            .flex()
            .flex_col()
            .gap(sp(2.))
            .p(sp(10.))
            .rounded(px(shape::CARD_RADIUS))
            .border_1()
            .border_color(parts::glass::edge(look))
            .child(
                div()
                    .px(sp(4.))
                    .pb(sp(4.))
                    .text_size(sp(13.))
                    .line_height(sp(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(palette.text))
                    .child(look.tr("changes-title")),
            )
            .children(found)
            .into_any_element(),
    )
}
