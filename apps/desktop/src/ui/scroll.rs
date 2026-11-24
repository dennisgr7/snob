//! A list's scrolling that knows when its thumb is held: the toolkit's
//! scrollbar (`gpui_base::Scrollbar`) is handed this handle, which says so
//! as the thumb is pressed and let go, and the settings show their outline
//! for as long as it is. **A press on the track that is no drag shows no
//! outline**: the toolkit calls neither end for it.
//!
//! Also the soft edges of every area that scrolls ([`edges`]): a fade into
//! the frame's color at an edge content is scrolled past. **Read from the
//! scroll as it is painted**, so the frame a scroll draws shows it and none
//! is asked for it.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ScrollbarHandle;
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, Canvas, Edges, Pixels, Point, ScrollHandle, Size, canvas, fill, linear_color_stop,
    linear_gradient, point, px, size,
};

use super::look::{Look, color_at};
use crate::state::frame::fades;
use crate::theme::tokens::frame;

/// The fades over what `handle` scrolls, where it is in sight: its own
/// bounds less `covered`, what lies over them (the band over the frame's
/// own scroll). **Drawn after what scrolls and before its scrollbar**, in
/// the same parent, so it is over the content and under the thumb; it
/// takes no room, no press and no place in the accessibility tree. None
/// where the frame may not soften the panel.
pub fn edges(handle: &ScrollHandle, covered: Edges<Pixels>, look: &Look) -> Option<Canvas<()>> {
    if !look.translucent() {
        return None;
    }
    let handle = handle.clone();
    let shade = look.palette.frame;
    Some(
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let whole = handle.bounds();
                let seen = Bounds::from_corners(
                    whole.origin + point(covered.left, covered.top),
                    whole.bottom_right() - point(covered.right, covered.bottom),
                );
                if seen.size.width <= px(0.) || seen.size.height <= px(0.) {
                    return;
                }
                let shown = fades(
                    -f32::from(handle.offset().y),
                    f32::from(handle.max_offset().y),
                    true,
                );
                let tall = px(frame::FADE).min(seen.size.height / 2.);
                let (from, to) = (
                    linear_color_stop(color_at(shade, frame::FADE_ALPHA), 0.),
                    linear_color_stop(color_at(shade, 0.), 1.),
                );
                if shown.top {
                    let band = Bounds::new(seen.origin, size(seen.size.width, tall));
                    // Toward the bottom: the frame's color at the top.
                    window.paint_quad(fill(band, linear_gradient(180., from, to)));
                }
                if shown.bottom {
                    let band = Bounds::new(
                        point(seen.origin.x, seen.bottom() - tall),
                        size(seen.size.width, tall),
                    );
                    window.paint_quad(fill(band, linear_gradient(0., from, to)));
                }
            },
        )
        .absolute(),
    )
}

/// A [`ScrollHandle`], and whether its thumb is held.
#[derive(Clone, Default)]
pub struct OutlinedScroll {
    pub handle: ScrollHandle,
    dragging: Rc<Cell<bool>>,
}

impl OutlinedScroll {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the thumb is held now.
    pub fn dragging(&self) -> bool {
        self.dragging.get()
    }
}

impl ScrollbarHandle for OutlinedScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.handle.bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.handle.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.handle.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        (self.handle.max_offset() + self.handle.bounds().size.into()).into()
    }

    fn start_drag(&self) {
        self.dragging.set(true);
    }

    fn end_drag(&self) {
        self.dragging.set(false);
    }
}

/// Where each of a list's parts reads on its scrollbar's track: the part's
/// top in the list as a share of the whole list, laid on a track
/// `track` tall, and which part is read now: the last whose top has
/// scrolled past, or the last part once the list is scrolled to its end,
/// where a short last part never reaches the top. `tops` are each part's
/// top inside the list, `offset` how far it is scrolled, and `whole` how
/// tall it is.
pub fn outline(tops: &[f32], offset: f32, whole: f32, track: f32) -> (Vec<f32>, Option<usize>) {
    if whole <= 0.0 {
        return (Vec::new(), None);
    }
    let on_track = tops
        .iter()
        .map(|top| (top / whole).clamp(0.0, 1.0) * track)
        .collect();
    // Half a line of slack, so the heading just reached already counts.
    let at_the_end = offset + track >= whole - 1.0;
    let read = if at_the_end && !tops.is_empty() {
        Some(tops.len() - 1)
    } else {
        tops.iter().rposition(|top| *top <= offset + 12.0)
    };
    (on_track, read.or((!tops.is_empty()).then_some(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_reads_on_the_track_where_its_share_of_the_list_is() {
        let (at, read) = outline(&[0.0, 600.0], 0.0, 1200.0, 400.0);
        assert_eq!(at, [0.0, 200.0]);
        assert_eq!(read, Some(0));
        let (_, read) = outline(&[0.0, 600.0], 600.0, 1200.0, 400.0);
        assert_eq!(read, Some(1), "scrolled to it, it is the one read");
        let (_, read) = outline(&[0.0, 600.0], 590.0, 1200.0, 400.0);
        assert_eq!(read, Some(1), "nearly there counts");
        let (_, read) = outline(&[0.0, 1000.0], 800.0, 1200.0, 400.0);
        assert_eq!(read, Some(1), "at the end, the last part is read");
    }

    #[test]
    fn an_empty_list_has_no_outline() {
        assert_eq!(outline(&[], 0.0, 0.0, 400.0), (Vec::new(), None));
        assert_eq!(outline(&[], 0.0, 100.0, 400.0), (Vec::new(), None));
    }
}
