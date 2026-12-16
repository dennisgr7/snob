//! The band's glow as the window draws it (`state::glow` decides it): a
//! view says which of its pictures may go under the band ([`Glow::under`]),
//! and the band draws what is near it as blurred rectangles under its words
//! ([`Glow::band`]).
//!
//! **Nothing is read of a picture but once**, when it first comes near the
//! band, and what was read is kept for when it comes back; a reel that
//! plays is never read, it only goes on glowing as it did beside the one
//! shown ([`Picture::AsLit`]). **No timer and no frame of its own**: a frame
//! is asked for only while a glow comes in or goes, and a frame something
//! else drew repeats the rectangles of the one before when nothing of them
//! moved. Off, with nothing registered and nothing drawn, where the band is
//! opaque (`Look::translucent`).
//!
//! The glass of a dialog, the settings or the palette shows the same
//! pictures' light ([`frost`], `state::frost`): every picture registered
//! where it shows is noted, and the glass reads the colors of those near it
//! as the band does, once. Its frost is one small picture made again only
//! when what is under the glass or where the glass is changes, painted
//! stretched over the glass and cut to its corners: one sprite a frame.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::ElementExt;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, BoxShadow, Canvas, ContentMask, Corners, ImgResourceLoader, Pixels, RenderImage,
    Resource, Window, canvas, point, px, size,
};

use super::look::{Look, color_at};
use crate::state::frost::{self, Known, Under};
use crate::state::glow::{self, Cells, MOST_SPLATS, REACH, Source, Splat, Tone};
use crate::state::profile::Rect;
use crate::theme::motion;
use crate::theme::tokens::{self, Glass, frame};

pub use crate::state::glow::Fit;

/// How many pictures' colors are kept once they are out of the band's
/// reach: four pages of a profile's posts (12 a page), so a grid scrolled
/// back over them reads none twice. A picture's are under a kilobyte.
const MOST_KEPT: usize = 48;

/// Under this much of itself, what stops being drawn is not seen going: it
/// is dropped, not faded.
const UNSEEN: f32 = 0.1;

/// What a glow is kept by from one frame to the next, so it comes in once
/// and is told from another's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// A reel, by its id: the same one beside the reel shown and shown.
    Reel(u64),
    Post(u64),
    Highlight(u64),
}

impl Key {
    /// The post at `at` of a tab whose small picture is at `path`.
    pub fn post(path: &Path, at: usize) -> Self {
        Self::Post(hashed(path, at))
    }

    /// The highlight at `at` whose cover is at `path`.
    pub fn highlight(path: &Path, at: usize) -> Self {
        Self::Highlight(hashed(path, at))
    }
}

fn hashed(path: &Path, at: usize) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    at.hash(&mut hasher);
    hasher.finish()
}

/// Where the colors of what glows are read from.
#[derive(Clone)]
pub enum Picture {
    /// A picture the view holds, as it draws it.
    Drawn(Arc<RenderImage>),
    /// A file an `img` draws: read from what it decoded, once it has.
    File(PathBuf),
    /// Nothing new: it goes on glowing as it did, or does not glow.
    AsLit,
}

/// Something registered in this frame, near the band.
struct Near {
    key: Key,
    place: Rect,
    seen: Rect,
    cells: Rc<Cells>,
    dim: f32,
}

/// Something registered in this frame wherever it shows, which a glass over
/// it may take the light of.
struct Visible {
    key: Key,
    place: Rect,
    seen: Rect,
    picture: Picture,
    fit: Fit,
    dim: f32,
}

/// The frost of a glass as it was last made, and from what.
struct Frosted {
    glass: Rect,
    from: Vec<Drawn>,
    image: Option<Arc<RenderImage>>,
    /// The frame it was last painted in.
    frame: u64,
}

/// A glow since it came near the band: its colors hold for as long as it
/// stays.
struct Arrived {
    since: Instant,
    cells: Rc<Cells>,
    /// The frame it was last registered in.
    frame: u64,
    /// As the frame before drew it.
    last: Option<Drawn>,
    lit: f32,
}

/// What was lit and is drawn no longer, going where it was.
struct Leaving {
    drawn: Drawn,
    since: Instant,
}

/// One source as a frame drew it.
#[derive(Clone)]
struct Drawn {
    place: Rect,
    seen: Rect,
    cells: Rc<Cells>,
    dim: f32,
    presence: f32,
}

impl PartialEq for Drawn {
    fn eq(&self, other: &Self) -> bool {
        self.place == other.place
            && self.seen == other.seen
            && Rc::ptr_eq(&self.cells, &other.cells)
            && self.dim == other.dim
            && self.presence == other.presence
    }
}

impl Drawn {
    fn source(&self) -> Source<'_> {
        Source {
            place: self.place,
            seen: self.seen,
            cells: &self.cells,
            dim: self.dim,
            presence: self.presence,
        }
    }
}

/// Which colors were read: of which picture, in a box how large, how fitted.
#[derive(PartialEq, Eq, Hash)]
struct Read {
    image: usize,
    wide: u32,
    tall: u32,
    cover: bool,
}

#[derive(Default)]
struct Lit {
    /// What the glow is tempered against, or none where the band is opaque.
    tone: Option<Tone>,
    arrives: Duration,
    leaves: Duration,
    /// How much of the screen shown is there.
    presence: f32,
    frame: u64,
    near: Vec<Near>,
    arrived: HashMap<Key, Arrived>,
    leaving: Vec<Leaving>,
    kept: HashMap<Read, (Rc<Cells>, u64)>,
    /// What the frame before drew, and from what.
    drawn: Vec<Drawn>,
    band: Rect,
    splats: Vec<Splat>,
    shown: Vec<Rect>,
    /// What the glass is tempered against, or none where it is opaque.
    glass: Option<Tone>,
    visible: Vec<Visible>,
    frosts: HashMap<&'static str, Frosted>,
    known: Known,
    /// Frost no glass paints any more, let go of once nothing else holds it.
    retired: Vec<Arc<RenderImage>>,
}

/// The glow of one window's band.
#[derive(Clone, Default)]
pub struct Glow(Rc<RefCell<Lit>>);

thread_local! {
    /// The glow of each window, for the glass drawn in it.
    static WINDOWS: RefCell<Vec<(u64, Weak<RefCell<Lit>>)>> = const { RefCell::new(Vec::new()) };
}

fn window_id(window: &Window) -> u64 {
    window.window_handle().window_id().as_u64()
}

impl Glow {
    /// Before a frame's screen is rendered: forgets what the frame before
    /// registered and follows `look`. `presence` is how much of the screen
    /// shown is there, which its glow follows.
    pub fn begin(&self, look: &Look, presence: f32, window: &mut Window) {
        let id = window_id(window);
        WINDOWS.with_borrow_mut(|windows| {
            windows.retain(|(_, lit)| lit.strong_count() > 0);
            if !windows.iter().any(|(each, _)| *each == id) {
                windows.push((id, Rc::downgrade(&self.0)));
            }
        });
        let mut lit = self.0.borrow_mut();
        let tone = look
            .translucent()
            .then(|| Tone::of(&look.palette, look.scheme));
        if tone != lit.tone {
            // Another theme, or none: nothing of the one before goes on.
            lit.arrived.clear();
            lit.leaving.clear();
            lit.drawn.clear();
            lit.splats.clear();
            lit.shown.clear();
            lit.tone = tone;
        }
        let glass = look
            .translucent()
            .then(|| Tone::glass(&look.palette, &Glass::of(look.scheme), look.scheme));
        let lit = &mut *lit;
        let painted = lit.frame;
        let retired = &mut lit.retired;
        lit.frosts.retain(|_, frosted| {
            let kept = frosted.frame == painted && glass == lit.glass;
            if !kept {
                retired.extend(frosted.image.take());
            }
            kept
        });
        if glass != lit.glass {
            lit.known = Known::default();
        }
        lit.glass = glass;
        lit.retired.retain(|image| {
            if Arc::strong_count(image) > 1 {
                return true;
            }
            let _ = window.drop_image(Arc::clone(image));
            false
        });
        lit.arrives = look.moved(motion::PICTURE_ARRIVES, 0.0, 1.0).lasts;
        lit.leaves = look.moved(motion::EXIT, 0.0, 1.0).lasts;
        lit.presence = presence;
        lit.frame += 1;
        lit.near.clear();
        lit.visible.clear();
    }

    /// `element`, glowing through the band where it goes under it, with
    /// `dim` of the colors of `picture` as it is `fit` in the element.
    pub fn under<E: ElementExt>(
        &self,
        element: E,
        key: Key,
        picture: Picture,
        fit: Fit,
        dim: f32,
    ) -> E {
        if self.0.borrow().tone.is_none() {
            return element;
        }
        let lit = Rc::clone(&self.0);
        element.on_prepaint(move |bounds, window, cx| {
            lit.borrow_mut()
                .register(key, picture, fit, dim, bounds, window, cx);
        })
    }

    /// What the band shows of what was registered: its first child, under
    /// everything else in it. None where the band is opaque. No room, no
    /// press, no accessibility node.
    pub fn band(&self) -> Option<Canvas<()>> {
        self.0.borrow().tone?;
        let lit = Rc::clone(&self.0);
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| lit.borrow_mut().paint(bounds, window),
            )
            .absolute()
            .inset_0(),
        )
    }

    /// Where each picture that glowed in the frame last drawn is.
    pub fn lit(&self) -> Vec<Rect> {
        self.0.borrow().shown.clone()
    }
}

fn rect_of(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    }
}

impl Lit {
    #[expect(
        clippy::too_many_arguments,
        reason = "what glows, from what, and the frame it is prepainted in"
    )]
    fn register(
        &mut self,
        key: Key,
        picture: Picture,
        fit: Fit,
        dim: f32,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let band = Rect {
            x: 0.0,
            y: 0.0,
            w: f32::from(window.viewport_size().width),
            h: frame::BAND,
        };
        let place = rect_of(bounds);
        let cut = rect_of(window.content_mask().bounds);
        if self.glass.is_some() && glow::inside(place, cut).is_some() {
            self.visible.push(Visible {
                key,
                place,
                seen: cut,
                picture: picture.clone(),
                fit,
                dim,
            });
        }
        let seen = glow::seen(cut, band);
        if !glow::near(place, seen, band) {
            return;
        }
        let frame = self.frame;
        let cells = match self.arrived.get_mut(&key) {
            Some(arrived) => {
                arrived.frame = frame;
                Rc::clone(&arrived.cells)
            }
            None => {
                let Some(cells) = self.read(picture, (place.w, place.h), fit, window, cx) else {
                    return;
                };
                self.arrived.insert(
                    key,
                    Arrived {
                        since: Instant::now(),
                        cells: Rc::clone(&cells),
                        frame,
                        last: None,
                        lit: 0.0,
                    },
                );
                cells
            }
        };
        self.near.push(Near {
            key,
            place,
            seen,
            cells,
            dim,
        });
    }

    /// The colors of `picture` in a box `boxed`: kept from before, or read
    /// now. None of a picture not decoded yet.
    fn read(
        &mut self,
        picture: Picture,
        boxed: (f32, f32),
        fit: Fit,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Rc<Cells>> {
        let image = match picture {
            Picture::Drawn(image) => image,
            Picture::File(path) => window
                .get_asset::<ImgResourceLoader>(&Resource::from(path), cx)?
                .ok()?,
            Picture::AsLit => return None,
        };
        let read = Read {
            image: image.id.0,
            wide: boxed.0.round() as u32,
            tall: boxed.1.round() as u32,
            cover: fit == Fit::Cover,
        };
        if let Some((cells, used)) = self.kept.get_mut(&read) {
            *used = self.frame;
            return Some(Rc::clone(cells));
        }
        let size = image.size(0);
        let cells = Rc::new(glow::cells(
            image.as_bytes(0)?,
            u32::try_from(size.width.0).ok()?,
            u32::try_from(size.height.0).ok()?,
            boxed,
            fit,
        )?);
        if self.kept.len() >= MOST_KEPT
            && let Some(oldest) = self
                .kept
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(read, _)| read.image)
        {
            self.kept.retain(|read, _| read.image != oldest);
        }
        self.kept.insert(read, (Rc::clone(&cells), self.frame));
        Some(cells)
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        let Some(tone) = self.tone else {
            return;
        };
        let band = rect_of(bounds);
        let now = Instant::now();
        let frame = self.frame;
        let mut moving = false;

        // What was lit and is drawn no longer goes where it was.
        let leaving = &mut self.leaving;
        self.arrived.retain(|_, arrived| {
            if arrived.frame == frame {
                return true;
            }
            if let Some(drawn) = arrived.last.take()
                && arrived.lit >= UNSEEN
                && leaving.len() < MOST_SPLATS
            {
                leaving.push(Leaving { drawn, since: now });
            }
            false
        });

        let mut drawn = Vec::with_capacity(self.leaving.len() + self.near.len());
        let leaves = self.leaves;
        self.leaving.retain(|leaving| {
            let gone = motion::STANDARD.at(motion::progress(
                now.saturating_duration_since(leaving.since),
                leaves,
            ));
            if gone >= 1.0 {
                return false;
            }
            moving = true;
            drawn.push(Drawn {
                presence: leaving.drawn.presence * (1.0 - gone),
                ..leaving.drawn.clone()
            });
            true
        });
        let going = drawn.len();
        for near in &self.near {
            let since = self
                .arrived
                .get(&near.key)
                .map_or(now, |arrived| arrived.since);
            let came = motion::STANDARD.at(motion::progress(
                now.saturating_duration_since(since),
                self.arrives,
            ));
            moving |= came < 1.0;
            drawn.push(Drawn {
                place: near.place,
                seen: near.seen,
                cells: Rc::clone(&near.cells),
                dim: near.dim,
                presence: came * self.presence,
            });
        }

        if drawn != self.drawn || band != self.band {
            let lit: Vec<(f32, usize)> = drawn
                .iter()
                .map(|each| (glow::lit(&each.source(), band), each.cells.across))
                .collect();
            self.splats.clear();
            self.shown.clear();
            for (at, detail) in glow::details(&lit).into_iter().enumerate() {
                if let Some(detail) = detail {
                    glow::splats(&drawn[at].source(), band, &tone, detail, &mut self.splats);
                }
                if at >= going && lit[at].0 > 0.0 {
                    self.shown.push(drawn[at].place);
                }
            }
            for (near, (each, lit)) in self
                .near
                .iter()
                .zip(drawn[going..].iter().zip(&lit[going..]))
            {
                if let Some(arrived) = self.arrived.get_mut(&near.key) {
                    arrived.last = Some(each.clone());
                    arrived.lit = lit.0;
                }
            }
            self.drawn = drawn;
            self.band = band;
        }
        self.paint_splats(bounds, window);
        if moving {
            super::frames::ask(window);
        }
    }

    /// The rectangles, each a drop shadow, in one layer of the band's size:
    /// in the order they are given, under whatever the band draws after,
    /// however far a blur's tail reaches past its rectangle.
    fn paint_splats(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        if self.splats.is_empty() {
            return;
        }
        window.paint_layer(bounds, |window| {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for splat in &self.splats {
                    window.paint_drop_shadows(
                        Bounds::new(
                            point(px(splat.rect.x), px(splat.rect.y)),
                            size(px(splat.rect.w), px(splat.rect.h)),
                        ),
                        Corners::default(),
                        &[
                            BoxShadow::new(px(0.), px(0.), color_at(splat.color, splat.alpha))
                                .blur_radius(px(REACH)),
                        ],
                    );
                }
            });
        });
    }

    /// Paints the frost of the glass `key` at `bounds`, made again when
    /// what is under it changed or where it is did; while it `settles`
    /// into its place, a frost made for a place a texel away is stretched
    /// over the new one instead. What it painted, if anything.
    fn frost(
        &mut self,
        key: &'static str,
        bounds: Bounds<Pixels>,
        settles: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let tone = self.glass?;
        let glass = rect_of(bounds);
        let visible = std::mem::take(&mut self.visible);
        let mut from = Vec::new();
        for each in &visible {
            if !frost::near(each.place, each.seen, glass) {
                continue;
            }
            let cells = match &each.picture {
                Picture::AsLit => self
                    .arrived
                    .get(&each.key)
                    .map(|arrived| Rc::clone(&arrived.cells)),
                picture => self.read(
                    picture.clone(),
                    (each.place.w, each.place.h),
                    each.fit,
                    window,
                    cx,
                ),
            };
            from.extend(cells.map(|cells| Drawn {
                place: each.place,
                seen: each.seen,
                cells,
                dim: each.dim,
                presence: self.presence,
            }));
        }
        self.visible = visible;
        let near = |one: Rect, other: Rect| {
            let off = if settles { frost::TEXEL } else { 0.25 };
            (one.x - other.x).abs() <= off
                && (one.y - other.y).abs() <= off
                && (one.w - other.w).abs() <= off
                && (one.h - other.h).abs() <= off
        };
        let frame = self.frame;
        let made = self
            .frosts
            .get(key)
            .is_some_and(|kept| kept.from == from && near(kept.glass, glass));
        if !made {
            let under: Vec<Under<'_>> = from
                .iter()
                .map(|drawn| Under {
                    place: drawn.place,
                    seen: drawn.seen,
                    cells: &drawn.cells,
                    dim: drawn.dim * drawn.presence,
                })
                .collect();
            let image = frost::frost(glass, &under, &tone, &mut self.known)
                .and_then(|made| crate::player::render_image(made.wide, made.tall, made.bgra));
            let kept = Frosted {
                glass,
                from,
                image,
                frame,
            };
            if let Some(old) = self.frosts.insert(key, kept) {
                self.retired.extend(old.image);
            }
        }
        let kept = self.frosts.get_mut(key)?;
        kept.frame = frame;
        let image = kept.image.clone()?;
        paint_frost(bounds, Arc::clone(&image), window);
        Some(image)
    }
}

/// Paints `frost` over the glass at `bounds`, cut to its corners, its ring
/// past the glass (`frost::Frost`) outside them.
pub fn paint_frost(bounds: Bounds<Pixels>, frost: Arc<RenderImage>, window: &mut Window) {
    let made = frost.size(0);
    let (wide, tall) = (made.width.0.max(3) - 2, made.height.0.max(3) - 2);
    let ring = size(
        bounds.size.width / wide as f32,
        bounds.size.height / tall as f32,
    );
    let past = Bounds::new(
        bounds.origin - point(ring.width, ring.height),
        bounds.size + ring + ring,
    );
    let corners = Corners::all(px(tokens::glass::RADIUS - 1.0));
    let _ = window.paint_image(bounds, past, corners, frost, 0, false);
}

/// The frost of the glass `key` once more, cut to where this is: over a
/// part of what the glass holds that hides what scrolls under it (a heading
/// that stays), so the glass's light goes on through it and it reads as the
/// glass itself. The image the glass painted in this frame, nothing made.
pub fn frost_again(key: &'static str, look: &Look) -> Option<Canvas<()>> {
    look.translucent().then(|| {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let id = window_id(window);
                let kept = WINDOWS.with_borrow(|windows| {
                    let lit = windows
                        .iter()
                        .find(|(each, _)| *each == id)
                        .and_then(|(_, lit)| lit.upgrade())?;
                    let lit = lit.borrow();
                    let kept = lit.frosts.get(key)?;
                    Some((kept.glass, kept.image.clone()?))
                });
                if let Some((glass, image)) = kept {
                    let glass = Bounds::new(
                        point(px(glass.x), px(glass.y)),
                        size(px(glass.w), px(glass.h)),
                    );
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        paint_frost(glass, image, window);
                    });
                }
            },
        )
        .absolute()
        .inset_0()
    })
}

/// The frost of the glass `key`, as a canvas over its fill and under its
/// hairline: the light of the pictures under it, which tells the glass
/// from a plain veil. None where the glass is opaque. `settles` while the
/// glass still grows into its place. No room, no press, no accessibility
/// node.
pub fn frost(key: &'static str, look: &Look, settles: bool) -> Option<Canvas<()>> {
    look.translucent().then(|| {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let id = window_id(window);
                let lit = WINDOWS.with_borrow(|windows| {
                    windows
                        .iter()
                        .find(|(each, _)| *each == id)
                        .and_then(|(_, lit)| lit.upgrade())
                });
                let image =
                    lit.and_then(|lit| lit.borrow_mut().frost(key, bounds, settles, window, cx));
                super::arrive::frosted(key, image, window);
            },
        )
        .absolute()
        .inset_0()
    })
}
