use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::ElementExt as _;
use gpui_kit::base::{Button, TestSupportExt as _};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, ContentMask, Context, Corners, Div, FocusHandle, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, Role, Window, canvas, div, fill, point, px, size,
};

use crate::state::automations::{self as state, Stage};
use crate::theme::motion;
use crate::theme::tokens::{Scheme, page, shape};
use crate::ui::assets;
use crate::ui::automations::{AutomationsPage, Item};
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Kind, Tone, icon};
use crate::ui::shell::{Phase, Shell};

fn stage_phase(page: &AutomationsPage, now: Instant, look: &Look, window: &mut Window) -> Phase {
    if page.left.is_none() {
        return Phase::THERE;
    }
    let moved = look.moved(motion::ENTER, 14.0, 1.0);
    let at = now.saturating_duration_since(page.since).as_secs_f32() / moved.lasts.as_secs_f32();
    if at < 1.0 {
        crate::ui::frames::ask(window);
    }
    let eased = motion::ease_out(at.min(1.0));
    Phase {
        presence: eased,
        rise: moved.travels * (1.0 - eased),
        scale: 1.0,
    }
}

fn within(screen: Phase, stage: Phase) -> Phase {
    Phase {
        presence: screen.presence * stage.presence,
        rise: screen.rise + stage.rise,
        scale: screen.scale,
    }
}

pub fn render(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look::now(cx).clone();
    let owed = shell
        .introduced
        .owed_to(shell.active().map(|account| account.named.pk));
    let off_center = shell.panel_off_center(cx);
    let resting = shell.is_resting();
    let panel_width = shell.panel_width(window, cx);
    let panel_top = shell.panel_top_corners(cx);
    let title = shell.title.clone();
    let Some(page_entity) = shell.automations.clone() else {
        return div().into_any_element();
    };
    page_entity.update(cx, |page, cx| {
        page.panel_top = panel_top;
        render_page(
            page,
            &title,
            owed,
            off_center,
            resting,
            panel_width,
            phase,
            &look,
            window,
            cx,
        )
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "screen phase, shell chrome measurements, and page state"
)]
fn render_page(
    page: &mut AutomationsPage,
    title: &FocusHandle,
    owed: bool,
    off_center: f32,
    resting: bool,
    panel_width: f32,
    phase: Phase,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<AutomationsPage>,
) -> AnyElement {
    let now = cx.background_executor().now();
    let owed = owed && !(page.loaded && (page.unreadable || !page.automations.is_empty()));
    let stage = state::stage(owed, page.open.is_some(), page.edit.is_some());
    if page.shown != Some(stage) {
        page.left = page.shown;
        page.shown = Some(stage);
        page.since = now;
    }
    let came = stage_phase(page, now, look, window);

    let fading = page.left == Some(Stage::Intro) && came.presence < 1.0;
    let grid = (stage == Stage::Intro || fading).then(|| {
        let clock = now.saturating_duration_since(page.born);
        let ambient = crate::ui::frames::ambient(look, resting, window, cx);
        let looked = stage == Stage::Intro && ambient != crate::ui::frames::Ambient::Still;
        let drifted = if look.settings.reduce_motion {
            page.drift.halt(clock)
        } else {
            page.drift.at(clock, looked)
        };
        if drifted.moving() {
            let ambient = if ambient == crate::ui::frames::Ambient::Full {
                ambient
            } else {
                crate::ui::frames::Ambient::Paced
            };
            crate::ui::frames::keep(ambient, window, cx);
        }
        let shown = if stage == Stage::Intro {
            phase.presence
        } else {
            phase.presence * (1.0 - came.presence)
        };
        drifting_grid(page.grid.clone(), off_center, drifted.travel, shown, look)
    });

    let phase = within(phase, came);
    let body = match stage {
        Stage::Intro => intro(title, phase, off_center, look, cx),
        Stage::List => list(page, title, panel_width, phase, look, window, cx),
        Stage::Page => super::automation_page::page(page, title, phase, look, window, cx),
        Stage::Editor => super::automation_editor::editor(page, title, phase, look, window, cx),
    };
    div()
        .id("automations")
        .size_full()
        .relative()
        .overflow_hidden()
        .children(grid)
        .child(body)
        .into_any_element()
}

fn drifting_grid(
    grid: Rc<RefCell<state::DriftingGrid>>,
    off_center: f32,
    travel: Duration,
    shown: f32,
    look: &Look,
) -> AnyElement {
    let palette = look.palette;
    let ink = match (look.scheme, look.settings.more_contrast) {
        (_, true) => 0.22,
        (Scheme::Light, false) => 0.11,
        (Scheme::Dark, false) => 0.17,
    } * shown;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let placed = state::Placement {
                size: (f32::from(bounds.size.width), f32::from(bounds.size.height)),
                middle: (
                    f32::from(bounds.size.width) / 2.0 - off_center,
                    f32::from(bounds.size.height) / 2.0,
                ),
                origin: (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
                scale: window.scale_factor(),
            };
            let mut grid = grid.borrow_mut();
            let drawn = grid.draw(placed, travel);
            let quad = |x: f32, y: f32, width: f32, height: f32| {
                Bounds::new(
                    point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                    size(px(width), px(height)),
                )
            };
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for stroke in drawn.strokes {
                    window.paint_quad(fill(
                        quad(stroke.x, stroke.y, stroke.width, stroke.height),
                        color_at(palette.text, ink * stroke.ink),
                    ));
                }
                for trail in drawn.trails {
                    window.paint_quad(fill(
                        quad(trail.x, trail.y, trail.width, trail.height),
                        color_at(palette.accent, 0.9 * shown * trail.ink),
                    ));
                }
                for spark in drawn.sparks {
                    let mut dot = fill(
                        quad(spark.x - 1.5, spark.y - 1.5, 3.0, 3.0),
                        color_at(palette.accent, 0.9 * shown * spark.ink),
                    );
                    dot.corner_radii = Corners::all(px(1.5));
                    window.paint_quad(dot);
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

fn intro(
    title: &FocusHandle,
    phase: Phase,
    off_center: f32,
    look: &Look,
    cx: &mut Context<AutomationsPage>,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .pr(px(2.0 * off_center))
        .flex()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(sp(18.))
                .px(sp(32.))
                .py(sp(40.))
                .relative()
                .top(px(phase.rise))
                .opacity(phase.presence)
                .child(parts::title(title, look.tr("automations-title"), look))
                .child(
                    parts::paragraph("automations-intro", look.tr("automations-intro"), look)
                        .w_full()
                        .max_w(sp(520.)),
                )
                .child(
                    div().pt(sp(6.)).child(
                        parts::button(
                            "automations-begin",
                            look.tr("automations-begin"),
                            Kind::Primary,
                            true,
                            look,
                        )
                        .on_click(cx.listener(|page, _, window, cx| {
                            page.begin_the_automations(window, cx);
                        })),
                    ),
                ),
        )
        .into_any_element()
}

struct Card {
    id: String,
    name: String,
    steps: String,
    when: String,
    drawing: &'static str,
    running: bool,
}

impl Card {
    fn of(automation: &snob_core::automation::Automation, running: bool, look: &Look) -> Self {
        Self {
            running,
            id: automation.id.clone(),
            name: super::words::automation_name(automation, look),
            steps: super::words::card_steps_words(automation, look),
            when: super::words::card_when_words(automation, look),
            drawing: state::card_step(automation)
                .map_or(assets::AUTOMATIONS, |step| Item::of(step).drawing()),
        }
    }
}

const SEARCH_FROM: usize = 6;
const SEARCH_HEIGHT: f32 = 32.0;

const CARD_WIDTH: f32 = 280.0;
const CARD_GAP: f32 = 12.0;
const LIST_SIDE: f32 = 32.0;

fn list(
    page: &AutomationsPage,
    title: &FocusHandle,
    panel_width: f32,
    phase: Phase,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<AutomationsPage>,
) -> AnyElement {
    let palette = look.palette;
    let search = page.search.clone();
    let typed = search.read(cx).value().to_string();
    let found: Vec<Card> = state::shown(&page.automations, &typed, |automation| {
        super::words::automation_name(automation, look)
    })
    .into_iter()
    .map(|automation| Card::of(automation, page.running.contains(&automation.id), look))
    .collect();
    let loaded = page.loaded;
    let none_at_all = page.automations.is_empty();
    let searches = page.automations.len() >= SEARCH_FROM || !typed.trim().is_empty();
    let scroll = page.list_scroll.clone();
    let rem = window.rem_size();
    let columns = state::card_columns(
        panel_width - 2.0 * f32::from(sp(LIST_SIDE).to_pixels(rem)),
        f32::from(sp(CARD_WIDTH).to_pixels(rem)),
        f32::from(sp(CARD_GAP).to_pixels(rem)),
    );

    let create_label = look.tr("automations-create");
    let create = parts::plain_button(
        "automations-create",
        create_label.clone(),
        Kind::Primary,
        true,
        look,
    )
    .flex_none()
    .h(sp(SEARCH_HEIGHT))
    .px(sp(12.))
    .gap(sp(6.))
    .text_size(sp(13.))
    .child(icon(assets::ADD, 14.).text_color(color(palette.on_accent)))
    .child(create_label)
    .on_click(cx.listener(|page, _, window, cx| page.create_an_automation(window, cx)));

    let stays = crate::ui::scroll::stays("automations-heading", window, cx)
        .at_the_panel_top(page.panel_top);
    let covered = stays.tall(sp(84.).to_pixels(rem));
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(16.))
        .px(sp(page::SIDE))
        .pt(sp(page::TOP))
        .pb(sp(16.))
        .child(
            div()
                .flex_1()
                .flex()
                .child(parts::title(title, look.tr("automations-title"), look)),
        )
        .when(searches, |header| {
            header.child(
                div()
                    .w(sp(300.))
                    .flex_shrink_1()
                    .min_w(sp(140.))
                    .h(sp(SEARCH_HEIGHT))
                    .child(
                        Input::new(&search)
                            .id("automations-search")
                            .aria_label(look.tr("automations-search"))
                            .prefix(icon(assets::SEARCH, 15.).text_color(color(palette.secondary))),
                    ),
            )
        })
        .child(create);

    let body = if !loaded {
        div().flex_1().into_any_element()
    } else if page.unreadable {
        div()
            .pt(covered)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(sp(12.))
            .px(sp(32.))
            .pb(sp(56.))
            .child(
                div()
                    .id("automations-unreadable")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(look.tr("automations-unreadable"))
                    .flex()
                    .items_center()
                    .gap(sp(8.))
                    .text_size(sp(14.))
                    .text_color(color(palette.error))
                    .child(icon(assets::ERROR, 16.).text_color(color(palette.error)))
                    .child(look.tr("automations-unreadable")),
            )
            .child(
                parts::small_button("automations-again", look.tr("try-again"), true, look)
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.load_the_automations(window, cx);
                    })),
            )
            .into_any_element()
    } else if found.is_empty() {
        let said = div().pt(covered).flex_1().min_h_0().flex().flex_col();
        let (id, heading, note) = if none_at_all && typed.trim().is_empty() {
            (
                "automations-empty",
                look.tr("automations-empty"),
                Some(look.tr("automations-intro")),
            )
        } else {
            let said = look.tr_with("automations-none", &[("typed", typed.trim())]);
            ("automations-none", said, None)
        };
        said.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(sp(10.))
                .px(sp(32.))
                .pb(sp(56.))
                .child(
                    div()
                        .size(sp(52.))
                        .mb(sp(6.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color_at(
                            palette.accent,
                            if look.scheme == Scheme::Dark {
                                0.24
                            } else {
                                0.12
                            },
                        ))
                        .when(look.settings.more_contrast, |circle| {
                            circle.border_1().border_color(color(palette.line))
                        })
                        .child(icon(assets::AUTOMATIONS, 22.).text_color(color(palette.text))),
                )
                .child(
                    div()
                        .id(id)
                        .test_support()
                        .role(if note.is_some() {
                            Role::Heading
                        } else {
                            Role::Status
                        })
                        .when(note.is_some(), |heading| heading.aria_level(2))
                        .aria_label(heading.clone())
                        .font_weight(FontWeight::BOLD)
                        .text_size(sp(16.))
                        .text_color(color(palette.text))
                        .text_center()
                        .child(heading),
                )
                .children(note.map(|note| {
                    parts::paragraph("automations-empty-note", note, look)
                        .w_full()
                        .max_w(sp(400.))
                        .text_size(sp(14.))
                })),
        )
        .into_any_element()
    } else {
        let cards = found
            .into_iter()
            .enumerate()
            .map(|(at, card)| card_view(at, card, page, look, cx));
        let list = div()
            .id("automations-list")
            .test_support()
            .role(Role::List)
            .aria_label(look.tr("automations-title"))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px(sp(LIST_SIDE))
            .child(
                div()
                    .grid()
                    .grid_cols(columns as u16)
                    .gap(sp(CARD_GAP))
                    .children(cards),
            );
        list.pt(covered).pb(sp(32.)).into_any_element()
    };

    div()
        .id("automations-page")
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
        .child(stays.over(header, look))
        .into_any_element()
}

fn card_view(
    at: usize,
    card: Card,
    page: &AutomationsPage,
    look: &Look,
    cx: &mut Context<AutomationsPage>,
) -> Button {
    let palette = look.palette;
    let drawn = page.cards_drawn.clone();
    let Card {
        id,
        name,
        steps,
        when,
        drawing,
        running,
    } = card;
    let going = look.tr("run-running");
    let steps_said = steps.trim_end_matches('.');
    let said = if running {
        format!("{name}. {steps_said}. {when}. {going}")
    } else {
        format!("{name}. {steps_said}. {when}")
    };
    let small = |text: String, size: f32, line: f32| {
        div()
            .w_full()
            .text_size(sp(size))
            .line_height(sp(line))
            .font_weight(FontWeight::NORMAL)
            .text_color(color(palette.secondary))
            .child(text)
    };
    parts::plain_button(("automation", at), said, Kind::Secondary, true, look)
        .aria_keyshortcuts("Shift+F10")
        .w_full()
        .h_auto()
        .min_w_0()
        .p(sp(16.))
        .items_start()
        .justify_start()
        .gap(sp(14.))
        .rounded(px(shape::CARD_RADIUS))
        .child(
            div()
                .flex_none()
                .size(sp(40.))
                .rounded(px(shape::CONTROL_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .bg(color_at(palette.accent, 0.12))
                .child(icon(drawing, 18.).text_color(color(palette.text))),
        )
        .child(
            div()
                .flex_1()
                .self_stretch()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(sp(4.))
                .text_left()
                .child(
                    div()
                        .w_full()
                        .text_size(sp(15.))
                        .line_height(sp(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(palette.text))
                        .truncate()
                        .child(name),
                )
                .child(small(steps, 13., 18.).line_clamp(2).text_ellipsis())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .mt_auto()
                        .pt(sp(4.))
                        .flex()
                        .items_center()
                        .gap(sp(6.))
                        .child(icon(assets::SCHEDULE, 14.).text_color(color(palette.secondary)))
                        .child(small(when, 12.5, 17.).flex_1().min_w_0().truncate())
                        .children(running.then(|| {
                            parts::badge(("automation-running", at), going, Tone::Friend, look)
                        })),
                ),
        )
        .on_click({
            let id = id.clone();
            cx.listener(move |page, _, window, cx| {
                page.open_an_automation(id.clone(), window, cx);
            })
        })
        .on_mouse_down(MouseButton::Right, {
            let id = id.clone();
            cx.listener(move |page, event: &MouseDownEvent, window, cx| {
                page.open_the_card_menu(id.clone(), Some(event.position), window, cx);
            })
        })
        .on_key_down({
            let id = id.clone();
            cx.listener(move |page, event: &KeyDownEvent, window, cx| {
                let keys = &event.keystroke;
                if keys.key == "f10" && keys.modifiers.shift {
                    page.open_the_card_menu(id.clone(), None, window, cx);
                    cx.stop_propagation();
                }
            })
        })
        .on_prepaint(move |bounds, _, _| {
            drawn.borrow_mut().insert(id, bounds);
        })
}

pub(super) fn tool_button(
    id: &'static str,
    label: String,
    drawing: &'static str,
    enabled: bool,
    look: &Look,
) -> Button {
    let palette = look.palette;
    let tip = label.clone();
    Button::new(id)
        .accessibility_label(label)
        .disabled(!enabled)
        .flex_none()
        .size(sp(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .child(Lively::tint(&palette, shape::TINT))
        })
        .tooltip(parts::tip(tip))
        .child(icon(drawing, 16.).text_color(color(if enabled {
            palette.text
        } else {
            palette.disabled_text
        })))
}

pub(super) fn floating(look: &Look) -> Div {
    div()
        .occlude()
        .rounded(px(shape::CARD_RADIUS))
        .border_1()
        .border_color(color(look.palette.line))
        .bg(color(look.palette.panel))
        .shadow_md()
}
