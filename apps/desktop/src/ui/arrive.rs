use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Div, ElementId, Hsla, Pixels, RenderImage, ViewElement, Window,
    canvas, div, px,
};

use super::look::{Look, color_at};
use crate::theme::motion;
use crate::theme::tokens::{self, Glass, Palette};

pub const VEIL: f32 = tokens::frame::DIALOG_VEIL;

const DIALOG_RISES: f32 = 10.0;

const DIALOG_GROWS: f32 = 8.0;

const GHOST_SINKS: f32 = 4.0;

const MENU_DROPS: f32 = 6.0;

const SHOWN_BY: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrival {
    shown: f32,
    off: f32,
    grown: f32,
}

fn along(at: f32, travels: f32, grows: f32) -> Arrival {
    if at >= 1.0 || travels == 0.0 {
        return Arrival {
            shown: 1.0,
            off: 0.0,
            grown: 0.0,
        };
    }
    let left = 1.0 - motion::spring(at);
    Arrival {
        shown: motion::ease_out((at / SHOWN_BY).min(1.0)),
        off: travels * left,
        grown: grows * left,
    }
}

pub fn dialog(key: &'static str, look: &Look, window: &Window) -> Arrival {
    let id = window.window_handle().window_id().as_u64();
    let came = came(id, key, Instant::now());
    let moved = look.moved(motion::MODAL_ENTER, DIALOG_RISES, 1.0);
    let at = motion::progress(came.elapsed(), moved.lasts);
    let grows = if moved.travels == 0.0 {
        0.0
    } else {
        DIALOG_GROWS
    };
    let arrival = along(at, moved.travels, grows);
    if !arrival.arrived() {
        super::frames::ask(window);
    }
    arrival
}

pub fn menu(key: &'static str, look: &Look, window: &mut Window, cx: &mut App) -> Arrival {
    let came = *window
        .use_keyed_state((key, 0usize), cx, |_, _| Instant::now())
        .read(cx);
    menu_since(key, Some(came), look, window)
}

pub fn menu_since(
    key: &'static str,
    since: Option<Instant>,
    look: &Look,
    window: &Window,
) -> Arrival {
    let id = window.window_handle().window_id().as_u64();
    stays(id, key, since.unwrap_or_else(Instant::now));
    let Some(since) = since else {
        return along(1.0, 0.0, 0.0);
    };
    dropped(since, look.settings.reduce_motion, window)
}

fn dropping(key: ElementId, reduce: bool, window: &mut Window, cx: &mut App) -> Arrival {
    let came = *window
        .use_keyed_state(key, cx, |_, _| Instant::now())
        .read(cx);
    dropped(came, reduce, window)
}

fn dropped(came: Instant, reduce: bool, window: &Window) -> Arrival {
    let moved = motion::moved(reduce, motion::MENU_ENTER, -MENU_DROPS, 1.0);
    let at = motion::progress(came.elapsed(), moved.lasts);
    let arrival = along(at, moved.travels, 0.0);
    if !arrival.arrived() {
        super::frames::ask(window);
    }
    arrival
}

pub struct Opening {
    key: ElementId,
    build: Box<dyn FnOnce(Arrival) -> AnyElement>,
}

impl Opening {
    pub fn new(
        key: impl Into<ElementId>,
        build: impl FnOnce(Arrival) -> AnyElement + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            build: Box::new(build),
        }
    }
}

impl IntoElement for Opening {
    type Element = ViewElement<Self>;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl RenderOnce for Opening {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduce = cx
            .try_global::<Look>()
            .is_some_and(|look| look.settings.reduce_motion);
        (self.build)(dropping(self.key, reduce, window, cx))
    }
}

impl Arrival {
    pub fn shown(self) -> f32 {
        self.shown
    }

    pub fn off(self) -> f32 {
        self.off
    }

    pub fn grown(self) -> f32 {
        self.grown
    }

    pub fn arrived(self) -> bool {
        self.shown >= 1.0 && self.off == 0.0 && self.grown == 0.0
    }

    pub fn lands<E: Styled>(self, card: E) -> E {
        if self.arrived() {
            return card;
        }
        card.relative().top(px(self.off)).opacity(self.shown)
    }

    pub fn veil(self, key: &'static str, palette: &Palette, window: &Window) -> Hsla {
        let veil = color_at(palette.frame, VEIL * self.shown);
        note(window.window_handle().window_id().as_u64(), key, veil);
        veil
    }
}

struct Open {
    window: u64,
    key: &'static str,
    came: Instant,
    veil: Option<Hsla>,
    glass: Option<(Bounds<Pixels>, Glass)>,
    frost: Option<Arc<RenderImage>>,
    drawn: bool,
}

struct Lifting {
    window: u64,
    gone: Gone,
    since: Instant,
}

thread_local! {
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static LIFTING: RefCell<Vec<Lifting>> = const { RefCell::new(Vec::new()) };
}

fn came(window: u64, key: &'static str, now: Instant) -> Instant {
    OPEN.with_borrow_mut(|open| {
        match open
            .iter_mut()
            .find(|dialog| dialog.window == window && dialog.key == key)
        {
            Some(dialog) => {
                dialog.drawn = true;
                dialog.came
            }
            None => {
                open.push(Open {
                    window,
                    key,
                    came: now,
                    veil: None,
                    glass: None,
                    frost: None,
                    drawn: true,
                });
                now
            }
        }
    })
}

fn stays(window: u64, key: &'static str, since: Instant) {
    OPEN.with_borrow_mut(|open| {
        match open
            .iter_mut()
            .find(|menu| menu.window == window && menu.key == key)
        {
            Some(menu) => {
                menu.drawn = true;
                menu.came = since;
            }
            None => open.push(Open {
                window,
                key,
                came: since,
                veil: None,
                glass: None,
                frost: None,
                drawn: true,
            }),
        }
    });
}

fn note(window: u64, key: &'static str, color: Hsla) {
    OPEN.with_borrow_mut(|open| {
        if let Some(dialog) = open
            .iter_mut()
            .find(|dialog| dialog.window == window && dialog.key == key)
        {
            dialog.veil = Some(color);
        }
    });
}

pub fn noted(key: &'static str, bounds: Bounds<Pixels>, glass: Glass, window: &Window) {
    let id = window.window_handle().window_id().as_u64();
    OPEN.with_borrow_mut(|open| {
        if let Some(dialog) = open
            .iter_mut()
            .find(|dialog| dialog.window == id && dialog.key == key)
        {
            dialog.glass = Some((bounds, glass));
        }
    });
}

pub fn frosted(key: &'static str, frost: Option<Arc<RenderImage>>, window: &Window) {
    let id = window.window_handle().window_id().as_u64();
    OPEN.with_borrow_mut(|open| {
        if let Some(dialog) = open
            .iter_mut()
            .find(|dialog| dialog.window == id && dialog.key == key)
        {
            dialog.frost = frost;
        }
    });
}

struct Gone {
    veil: Option<Hsla>,
    glass: Option<(Bounds<Pixels>, Glass)>,
    frost: Option<Arc<RenderImage>>,
}

fn gone(window: u64) -> Vec<Gone> {
    OPEN.with_borrow_mut(|open| {
        let mut gone = Vec::new();
        open.retain_mut(|dialog| {
            if dialog.window != window || std::mem::take(&mut dialog.drawn) {
                return true;
            }
            if dialog.veil.is_some() || dialog.glass.is_some() {
                gone.push(Gone {
                    veil: dialog.veil,
                    glass: dialog.glass,
                    frost: dialog.frost.take(),
                });
            }
            false
        });
        gone
    })
}

fn left(elapsed: std::time::Duration) -> Option<f32> {
    let at = motion::progress(elapsed, motion::VEIL_LIFTS);
    (at < 1.0).then(|| 1.0 - motion::ease_out(at))
}

fn ghost_left(elapsed: std::time::Duration) -> Option<f32> {
    let at = motion::progress(elapsed, motion::MODAL_EXIT);
    (at < 1.0).then(|| 1.0 - motion::ease_out(at))
}

fn ghost(bounds: Bounds<Pixels>, g: &Glass, frost: Option<Arc<RenderImage>>, left: f32) -> Div {
    let gone = GHOST_SINKS * (1.0 - left);
    let mut shadows = super::parts::glass::shadows(g);
    for shadow in &mut shadows {
        shadow.color = shadow.color.opacity(shadow.color.a * left);
    }
    div()
        .absolute()
        .left(bounds.origin.x + px(gone))
        .top(bounds.origin.y + px(gone * 2.0))
        .w((bounds.size.width - px(2.0 * gone)).max(px(0.)))
        .h((bounds.size.height - px(2.0 * gone)).max(px(0.)))
        .rounded(px(tokens::glass::RADIUS))
        .border_1()
        .border_color(color_at(g.edge, g.edge_alpha * left))
        .bg(color_at(g.fill, g.alpha * left))
        .shadow(shadows)
        .children(frost.map(|frost| {
            div().absolute().inset_0().opacity(left).child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        super::glow::paint_frost(bounds, frost, window);
                    },
                )
                .size_full(),
            )
        }))
}

pub fn lifting(look: &Look, window: &mut Window) -> Vec<Div> {
    let id = window.window_handle().window_id().as_u64();
    let gone = gone(id);
    let now = Instant::now();
    let drawn = LIFTING.with_borrow_mut(|lifting| {
        if !look.settings.reduce_motion {
            lifting.extend(gone.into_iter().map(|gone| Lifting {
                window: id,
                gone,
                since: now,
            }));
        }
        let mut drawn = Vec::new();
        lifting.retain(|veil| {
            if veil.window != id {
                return true;
            }
            let since = now - veil.since;
            match left(since) {
                Some(left) => {
                    let glass = veil.gone.glass.and_then(|(bounds, g)| {
                        ghost_left(since)
                            .map(|left| ghost(bounds, &g, veil.gone.frost.clone(), left))
                    });
                    drawn.push(
                        div()
                            .absolute()
                            .inset_0()
                            .when_some(veil.gone.veil, |lifted, veil| lifted.bg(veil.opacity(left)))
                            .children(glass),
                    );
                    true
                }
                None => false,
            }
        });
        drawn
    });
    if !drawn.is_empty() {
        super::frames::ask(window);
    }
    drawn
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_dialog_starts_unseen_under_its_place_and_ends_untouched() {
        let start = along(0.0, DIALOG_RISES, DIALOG_GROWS);
        assert_eq!(
            (start.shown, start.off, start.grown),
            (0.0, DIALOG_RISES, DIALOG_GROWS)
        );
        let end = along(1.0, DIALOG_RISES, DIALOG_GROWS);
        assert!(end.arrived());
        assert_eq!((end.shown, end.off, end.grown), (1.0, 0.0, 0.0));
        let landing = along(SHOWN_BY, DIALOG_RISES, DIALOG_GROWS);
        assert_eq!(landing.shown, 1.0);
        assert!(!landing.arrived());
        let steps = || (0..100).map(|step| along(step as f32 / 100.0, DIALOG_RISES, DIALOG_GROWS));
        let furthest = steps().map(|arrival| arrival.off).fold(0.0, f32::min);
        assert!(
            furthest < 0.0 && furthest > -1.0,
            "{furthest} past its place"
        );
        let widest = steps().map(|arrival| arrival.grown).fold(0.0, f32::min);
        assert!(
            widest < 0.0 && widest > -1.0,
            "its glass {widest} past its place"
        );
    }

    #[test]
    fn a_menu_drops_from_above_and_less_motion_goes_nowhere() {
        assert_eq!(along(0.0, -MENU_DROPS, 0.0).off, -MENU_DROPS);
        for step in 0..=10 {
            let at = step as f32 / 10.0;
            assert_eq!(along(at, -MENU_DROPS, 0.0).grown, 0.0, "a menu never grows");
            let reduced = along(at, 0.0, DIALOG_GROWS);
            assert!(reduced.arrived(), "there at once");
            assert_eq!(reduced.grown, 0.0);
        }
    }

    #[test]
    fn a_dialog_gone_leaves_its_glass_for_a_moment_and_then_nothing() {
        let veil = Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 0.5,
        };
        let bounds = Bounds::new(
            gpui_kit::point(px(10.), px(20.)),
            gpui_kit::size(px(300.), px(200.)),
        );
        let glass = Glass::of(tokens::Scheme::Dark);
        let first = Instant::now();
        came(73, "glassy", first);
        note(73, "glassy", veil);
        OPEN.with_borrow_mut(|open| {
            let dialog = open
                .iter_mut()
                .find(|dialog| dialog.window == 73 && dialog.key == "glassy")
                .unwrap();
            dialog.glass = Some((bounds, glass));
        });
        assert!(gone(73).is_empty(), "drawn this frame");
        let left = gone(73);
        assert_eq!(left.len(), 1);
        assert_eq!(
            (left[0].veil, left[0].glass),
            (Some(veil), Some((bounds, glass)))
        );
        assert!(left[0].frost.is_none(), "none was painted");
        assert_eq!(ghost_left(Duration::ZERO), Some(1.0));
        let half = ghost_left(motion::MODAL_EXIT / 2).unwrap();
        assert!(half > 0.0 && half < 0.5, "{half}");
        assert_eq!(ghost_left(motion::MODAL_EXIT), None);
        assert!(
            motion::MODAL_EXIT < motion::VEIL_LIFTS,
            "gone before its veil"
        );
    }

    #[test]
    fn a_menu_closed_leaves_its_glass_without_a_veil() {
        let bounds = Bounds::new(
            gpui_kit::point(px(4.), px(8.)),
            gpui_kit::size(px(240.), px(160.)),
        );
        let glass = Glass::of(tokens::Scheme::Light);
        let first = Instant::now();
        stays(74, "menu", first);
        stays(74, "unpainted", first);
        OPEN.with_borrow_mut(|open| {
            let menu = open
                .iter_mut()
                .find(|menu| menu.window == 74 && menu.key == "menu")
                .unwrap();
            menu.glass = Some((bounds, glass));
        });
        assert!(gone(74).is_empty(), "drawn this frame");
        let later = first + Duration::from_secs(1);
        stays(74, "menu", later);
        assert!(gone(74).is_empty(), "drawn again");
        let left = gone(74);
        assert_eq!(
            left.iter()
                .map(|gone| (gone.veil, gone.glass))
                .collect::<Vec<_>>(),
            vec![(None, Some((bounds, glass)))],
            "its glass only, the one never painted leaves nothing"
        );
    }

    #[test]
    fn a_dialog_not_drawn_again_is_gone_once_and_comes_anew_the_next_time() {
        let veil = Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 0.5,
        };
        let first = Instant::now();
        let later = first + Duration::from_secs(1);
        assert_eq!(came(71, "one", first), first);
        note(71, "one", veil);
        came(72, "other", first);
        assert!(gone(71).is_empty(), "drawn this frame");
        assert_eq!(came(71, "one", later), first, "still the same arrival");
        assert!(gone(71).is_empty(), "and drawn again the next");
        let left = gone(71);
        assert_eq!(
            left.iter()
                .map(|gone| (gone.veil, gone.glass))
                .collect::<Vec<_>>(),
            vec![(Some(veil), None)],
            "not drawn: gone"
        );
        assert!(gone(71).is_empty(), "said once");
        assert_eq!(
            came(71, "one", later),
            later,
            "opened again, it comes again"
        );
        assert!(gone(72).is_empty(), "the other window's was drawn");
        assert!(gone(72).is_empty(), "and had no veil to lift");
    }

    #[test]
    fn a_veil_lifts_from_whole_to_nothing_and_ends() {
        assert_eq!(left(Duration::ZERO), Some(1.0));
        let half = left(motion::VEIL_LIFTS / 2).unwrap();
        assert!(half > 0.0 && half < 0.5, "{half}");
        assert_eq!(left(motion::VEIL_LIFTS), None);
    }
}
