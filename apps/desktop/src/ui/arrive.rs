//! How what opens over the screen comes in ([`dialog`], [`menu`]): it fades
//! in while it lands on its place (`motion::spring`), the veil behind a
//! dialog darkening with it, and once the dialog is gone its veil lifts
//! over a moment ([`lifting`]) where it would be gone in one frame.
//!
//! **Drawn at rest exactly as it was without any of this**: once arrived,
//! nothing is moved or faded, and no frame is asked for. **Under "reduce
//! motion" it is there at once and a veil lifts at once**: a fade moves
//! no control, so a picture of the window taken once its controls hold
//! still (the harness's) would catch it half-way.

use std::cell::RefCell;
use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Hsla, ViewElement, Window, div, px};

use super::look::{Look, color_at};
use crate::theme::motion;
use crate::theme::tokens::Palette;

/// How much of the frame's color the veil behind a dialog is.
pub const VEIL: f32 = 0.72;

/// How far under its place a dialog starts, in logical pixels.
const DIALOG_RISES: f32 = 14.0;

/// How far above its place a menu starts.
const MENU_DROPS: f32 = 6.0;

/// The share of its time something takes to show whole: it is all there
/// while it still lands.
const SHOWN_BY: f32 = 0.6;

/// Where something that opened is on its way in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrival {
    shown: f32,
    off: f32,
}

/// The arrival `at` of its time, from 0 to 1, of something that travels
/// `travels` (under its place when positive): arrived at once when it
/// travels nowhere, as under "reduce motion".
fn along(at: f32, travels: f32) -> Arrival {
    if at >= 1.0 || travels == 0.0 {
        return Arrival {
            shown: 1.0,
            off: 0.0,
        };
    }
    Arrival {
        shown: motion::ease_out((at / SHOWN_BY).min(1.0)),
        off: travels * (1.0 - motion::spring(at)),
    }
}

/// A dialog's arrival, counted from the first frame `key` is asked about
/// after one it was not. **Asked only where the shell's own frame is
/// built** ([`lifting`] ends each of those): a view drawn apart, which a
/// frame may leave as it was, would be taken as gone.
pub fn dialog(key: &'static str, look: &Look, window: &Window) -> Arrival {
    let id = window.window_handle().window_id().as_u64();
    let came = came(id, key, Instant::now());
    let moved = look.moved(motion::MODAL_ENTER, DIALOG_RISES, 1.0);
    let at = motion::progress(came.elapsed(), moved.lasts);
    let arrival = along(at, moved.travels);
    if !arrival.arrived() {
        super::frames::ask(window);
    }
    arrival
}

/// A menu's or a list of choices', which drops from what opened it:
/// counted from the first frame `key` is asked about here, in the element
/// being drawn, after one it was not.
pub fn menu(key: impl Into<ElementId>, look: &Look, window: &mut Window, cx: &mut App) -> Arrival {
    dropping(key.into(), look.settings.reduce_motion, window, cx)
}

fn dropping(key: ElementId, reduce: bool, window: &mut Window, cx: &mut App) -> Arrival {
    let came = *window
        .use_keyed_state(key, cx, |_, _| Instant::now())
        .read(cx);
    let moved = motion::moved(reduce, motion::MENU_ENTER, -MENU_DROPS, 1.0);
    let at = motion::progress(came.elapsed(), moved.lasts);
    let arrival = along(at, moved.travels);
    if !arrival.arrived() {
        super::frames::ask(window);
    }
    arrival
}

/// A menu built where it is on its way, by whoever has no window to ask
/// [`menu`] with: `build` is handed its arrival as it is drawn.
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
    /// How much of it shows, from 0 to 1.
    pub fn shown(self) -> f32 {
        self.shown
    }

    /// How far from its place it is, in logical pixels, under it when
    /// positive.
    pub fn off(self) -> f32 {
        self.off
    }

    fn arrived(self) -> bool {
        self.shown >= 1.0 && self.off == 0.0
    }

    /// `card` where it is on its way: itself, untouched, once it arrived.
    pub fn lands<E: Styled>(self, card: E) -> E {
        if self.arrived() {
            return card;
        }
        card.relative().top(px(self.off)).opacity(self.shown)
    }

    /// The veil behind the dialog `key`, as dark as the dialog has come
    /// in, and noted so it lifts by itself once the dialog is gone.
    pub fn veil(self, key: &'static str, palette: &Palette, window: &Window) -> Hsla {
        let veil = color_at(palette.frame, VEIL * self.shown);
        note(window.window_handle().window_id().as_u64(), key, veil);
        veil
    }
}

/// A dialog the shell's frame drew.
struct Open {
    window: u64,
    key: &'static str,
    came: Instant,
    /// Its veil as last drawn.
    veil: Option<Hsla>,
    /// Whether the frame being built drew it.
    drawn: bool,
}

/// A veil whose dialog is gone.
struct Lifting {
    window: u64,
    color: Hsla,
    since: Instant,
}

thread_local! {
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static LIFTING: RefCell<Vec<Lifting>> = const { RefCell::new(Vec::new()) };
}

/// When the dialog `key` of `window` came: `now` when the frame before
/// did not draw it.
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
                    drawn: true,
                });
                now
            }
        }
    })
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

/// The veils of the dialogs of `window` that the frame being built did not
/// draw, forgotten once said; the others are to be drawn again next frame.
fn gone(window: u64) -> Vec<Hsla> {
    OPEN.with_borrow_mut(|open| {
        let mut gone = Vec::new();
        open.retain_mut(|dialog| {
            if dialog.window != window || std::mem::take(&mut dialog.drawn) {
                return true;
            }
            gone.extend(dialog.veil);
            false
        });
        gone
    })
}

/// How much of a veil is left `elapsed` after its dialog went; none once
/// [`motion::VEIL_LIFTS`] has gone.
fn left(elapsed: std::time::Duration) -> Option<f32> {
    let at = motion::progress(elapsed, motion::VEIL_LIFTS);
    (at < 1.0).then(|| 1.0 - motion::ease_out(at))
}

/// The veils of dialogs that are gone, lifting: **asked after everything
/// that may draw a veil this frame, and drawn under it**. They hold no
/// pointer and no focus, and a screen reader is told nothing of them.
pub fn lifting(look: &Look, window: &mut Window) -> Vec<Div> {
    let id = window.window_handle().window_id().as_u64();
    let gone = gone(id);
    let now = Instant::now();
    let drawn = LIFTING.with_borrow_mut(|lifting| {
        if !look.settings.reduce_motion {
            lifting.extend(gone.into_iter().map(|color| Lifting {
                window: id,
                color,
                since: now,
            }));
        }
        let mut drawn = Vec::new();
        lifting.retain(|veil| {
            if veil.window != id {
                return true;
            }
            match left(now - veil.since) {
                Some(left) => {
                    drawn.push(veil.color.opacity(left));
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
        .into_iter()
        .map(|color| div().absolute().inset_0().bg(color))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_dialog_starts_unseen_under_its_place_and_ends_untouched() {
        let start = along(0.0, DIALOG_RISES);
        assert_eq!((start.shown, start.off), (0.0, DIALOG_RISES));
        let end = along(1.0, DIALOG_RISES);
        assert!(end.arrived());
        assert_eq!((end.shown, end.off), (1.0, 0.0));
        // All there while it still lands, and past its place once.
        let landing = along(SHOWN_BY, DIALOG_RISES);
        assert_eq!(landing.shown, 1.0);
        assert!(!landing.arrived());
        let furthest = (0..100)
            .map(|step| along(step as f32 / 100.0, DIALOG_RISES).off)
            .fold(0.0, f32::min);
        assert!(
            furthest < 0.0 && furthest > -1.0,
            "{furthest} past its place"
        );
    }

    #[test]
    fn a_menu_drops_from_above_and_less_motion_goes_nowhere() {
        assert_eq!(along(0.0, -MENU_DROPS).off, -MENU_DROPS);
        for step in 0..=10 {
            let reduced = along(step as f32 / 10.0, 0.0);
            assert!(reduced.arrived(), "there at once");
        }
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
        assert_eq!(gone(71), vec![veil], "not drawn: gone");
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
