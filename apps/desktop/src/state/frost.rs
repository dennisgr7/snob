//! What the glass of a dialog, the settings and the palette shows of the
//! pictures under it: their light, frosted, as the band shows the pictures
//! that go under it (`glow`) but over a surface rather than along a line.
//! GPUI blurs nothing behind an element, so **nothing of the screen is
//! read**: each picture under the glass is the few colors the band already
//! reads of it once (`glow::cells`), laid on a coarse grid over the glass
//! and a margin round it, blurred here ([`SIGMA`]) and tempered so every
//! word on the glass reads (`glow::Tone::glass`). The window draws the grid
//! as one small picture stretched over the glass and cut to its corners,
//! its sampler smoothing between texels (`ui::glow`).
//!
//! **What is sharp does not show through**: the glass is all but opaque
//! (`tokens::Glass`), and the light of the pictures is all it shows of
//! what is under it. A blur this wide leaves text as its ground's color,
//! which is what the glass's own fill is.

use std::collections::HashMap;

use super::glow::{Cells, Tone, inside, tempered};
use super::profile::Rect;
use crate::theme::tokens::Rgb;

/// How wide the blur is, in logical pixels: the sigma of a gaussian. At
/// [`glow::REACH`](super::glow::REACH), the band's, a picture's colors
/// still read as its parts; half again leaves its light and its edge soft.
pub const SIGMA: f32 = 24.0;

/// One texel for about this much of the glass, across and down: a third of
/// [`SIGMA`] and less, so the straight lines the sampler draws between two
/// texels are lost in the blur.
pub const TEXEL: f32 = 8.0;

/// The most texels across or down: past it a texel is wider than
/// [`TEXEL`]. The settings at the first window's size are 110 by 80.
const MOST_TEXELS: usize = 128;

/// A picture under the glass, where it is drawn.
#[derive(Debug, Clone, Copy)]
pub struct Under<'a> {
    pub place: Rect,
    /// What cuts it: no more of it shows than is inside.
    pub seen: Rect,
    pub cells: &'a Cells,
    /// How much of itself it is drawn with.
    pub dim: f32,
}

/// The frost of a glass: `wide` by `tall` texels in BGRA, alpha straight,
/// stretched over the glass and one texel past each of its sides. The ring
/// past it is not drawn: it is what the sampler draws the glass's edge
/// from, which would otherwise be whatever lies beside the frost in the
/// window's atlas.
#[derive(Debug, Clone, PartialEq)]
pub struct Frost {
    pub wide: u32,
    pub tall: u32,
    pub bgra: Vec<u8>,
}

/// Whether what `seen` leaves of `place` is near enough to `glass` to show
/// in it: within three times [`SIGMA`], past which a blur is nothing.
pub fn near(place: Rect, seen: Rect, glass: Rect) -> bool {
    let reach = 3.0 * SIGMA;
    inside(place, seen).is_some_and(|part| {
        part.x < glass.x + glass.w + reach
            && part.x + part.w > glass.x - reach
            && part.y < glass.y + glass.h + reach
            && part.y + part.h > glass.y - reach
    })
}

impl Under<'_> {
    /// The picture's color at `(x, y)`, between its cells, where it shows.
    fn at(&self, x: f32, y: f32) -> Option<[f32; 3]> {
        let part = inside(self.place, self.seen)?;
        if x < part.x || y < part.y || x >= part.x + part.w || y >= part.y + part.h {
            return None;
        }
        let cells = self.cells;
        let between = |at: f32, from: f32, size: f32, count: usize| {
            let u = ((at - from) / (size / count as f32) - 0.5).clamp(0.0, (count - 1) as f32);
            let low = u.floor() as usize;
            (low, (low + 1).min(count - 1), u - low as f32)
        };
        let (c0, c1, fx) = between(x, self.place.x, self.place.w, cells.across);
        let (r0, r1, fy) = between(y, self.place.y, self.place.h, cells.down);
        let channels = |Rgb(r, g, b): Rgb| [f32::from(r), f32::from(g), f32::from(b)];
        let (a, b) = (channels(cells.at(r0, c0)), channels(cells.at(r0, c1)));
        let (c, d) = (channels(cells.at(r1, c0)), channels(cells.at(r1, c1)));
        Some(std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * fx;
            let bottom = c[k] + (d[k] - c[k]) * fx;
            top + (bottom - top) * fy
        }))
    }
}

/// A gaussian of `sigma` texels, its weights summing to one.
fn kernel(sigma: f32) -> Vec<f32> {
    let reach = (3.0 * sigma).ceil().max(1.0) as isize;
    let weights: Vec<f32> = (-reach..=reach)
        .map(|at| (-(at as f32).powi(2) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = weights.iter().sum();
    weights.into_iter().map(|weight| weight / sum).collect()
}

/// `grid`, `wide` by `tall` premultiplied texels, blurred across by
/// `across` texels and down by `down`; nothing past its edges.
fn blur(grid: &mut [[f32; 4]], wide: usize, tall: usize, across: f32, down: f32) {
    let mut line = vec![[0.0f32; 4]; wide.max(tall)];
    for (sigma, count, lines, at) in [
        (
            across,
            wide,
            tall,
            &(|line: usize, i: usize| line * wide + i) as &dyn Fn(usize, usize) -> usize,
        ),
        (down, tall, wide, &|line: usize, i: usize| i * wide + line),
    ] {
        let weights = kernel(sigma);
        let reach = (weights.len() / 2) as isize;
        for each in 0..lines {
            for (i, kept) in line.iter_mut().enumerate().take(count) {
                *kept = grid[at(each, i)];
            }
            for i in 0..count {
                let mut sum = [0.0f32; 4];
                for (k, weight) in weights.iter().enumerate() {
                    let from = i as isize + k as isize - reach;
                    if from < 0 || from >= count as isize {
                        continue;
                    }
                    let texel = line[from as usize];
                    for (one, value) in sum.iter_mut().zip(texel) {
                        *one += value * weight;
                    }
                }
                grid[at(each, i)] = sum;
            }
        }
    }
}

/// Colors as [`tempered`] in one tone, kept between frosts: most of a
/// frost's time is tempering, and a glass that moves in is made again
/// over the same pictures. A few dialogs' worth.
#[derive(Debug, Default)]
pub struct Known(HashMap<(u8, u8, u8), Rgb>);

const MOST_KNOWN: usize = 1 << 14;

impl Known {
    fn tempered(&mut self, color: Rgb, tone: &Tone) -> Rgb {
        if self.0.len() >= MOST_KNOWN {
            self.0.clear();
        }
        *self
            .0
            .entry((color.0, color.1, color.2))
            .or_insert_with(|| tempered(color, tone))
    }
}

/// The frost of the glass at `glass` over the pictures `under`, the later
/// over the earlier, tempered in `tone` (`known` in it): none where no
/// picture's light reaches it. Made only when either changes: a dialog 438
/// by 473 over twelve posts took 1.5 ms, 0.7 ms with its colors known, the
/// settings 880 by 640 2.6 ms and 1.5 ms (a release build; 25 times that
/// in a debug one).
pub fn frost(glass: Rect, under: &[Under<'_>], tone: &Tone, known: &mut Known) -> Option<Frost> {
    if !(glass.w >= 1.0 && glass.h >= 1.0) {
        return None;
    }
    let wide = ((glass.w / TEXEL).round() as usize).clamp(1, MOST_TEXELS);
    let tall = ((glass.h / TEXEL).round() as usize).clamp(1, MOST_TEXELS);
    let (texel_w, texel_h) = (glass.w / wide as f32, glass.h / tall as f32);
    // What is past the glass by a blur's width lights its edge.
    let (margin_x, margin_y) = (
        (3.0 * SIGMA / texel_w).ceil() as usize,
        (3.0 * SIGMA / texel_h).ceil() as usize,
    );
    let (grid_w, grid_h) = (wide + 2 * margin_x, tall + 2 * margin_y);
    let mut grid = vec![[0.0f32; 4]; grid_w * grid_h];
    let mut any = false;
    for row in 0..grid_h {
        let y = glass.y + (row as f32 - margin_y as f32 + 0.5) * texel_h;
        for column in 0..grid_w {
            let x = glass.x + (column as f32 - margin_x as f32 + 0.5) * texel_w;
            for source in under.iter().filter(|source| source.dim > 0.0) {
                if let Some([r, g, b]) = source.at(x, y) {
                    let dim = source.dim.min(1.0);
                    grid[row * grid_w + column] = [r * dim, g * dim, b * dim, dim];
                    any = true;
                }
            }
        }
    }
    if !any {
        return None;
    }
    blur(&mut grid, grid_w, grid_h, SIGMA / texel_w, SIGMA / texel_h);
    let mut bgra = Vec::with_capacity((wide + 2) * (tall + 2) * 4);
    let mut lit = false;
    for row in margin_y - 1..margin_y + tall + 1 {
        for column in margin_x - 1..margin_x + wide + 1 {
            let [r, g, b, much] = grid[row * grid_w + column];
            let alpha = (tone.glow * much.min(1.0) * 255.0).round();
            if alpha < 1.0 {
                // The glass's own color where nothing shows, which the
                // sampler draws toward from a texel beside that does.
                let Rgb(r, g, b) = tone.frame;
                bgra.extend([b, g, r, 0]);
                continue;
            }
            let channel = |value: f32| (value / much).round().clamp(0.0, 255.0) as u8;
            let color = Rgb(channel(r), channel(g), channel(b));
            let Rgb(r, g, b) = known.tempered(color, tone);
            bgra.extend([b, g, r, alpha as u8]);
            lit = true;
        }
    }
    lit.then(|| Frost {
        wide: wide as u32 + 2,
        tall: tall as u32 + 2,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::glow::{Fit, cells};
    use crate::theme::tokens::{Glass, Palette, Scheme, contrast};

    const GLASS: Rect = Rect {
        x: 300.0,
        y: 200.0,
        w: 460.0,
        h: 300.0,
    };
    const WINDOW: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1100.0,
        h: 760.0,
    };

    fn tone(scheme: Scheme) -> Tone {
        Tone::glass(&Palette::of(scheme, false), &Glass::of(scheme), scheme)
    }

    fn flat(color: Rgb, side: f32) -> Cells {
        let Rgb(r, g, b) = color;
        let bgra: Vec<u8> = (0..64).flat_map(|_| [b, g, r, 255]).collect();
        cells(&bgra, 8, 8, (side, side), Fit::Cover).unwrap()
    }

    fn texel(frost: &Frost, column: u32, row: u32) -> (Rgb, u8) {
        let at = ((row * frost.wide + column) * 4) as usize;
        let [b, g, r, a] = frost.bgra[at..at + 4] else {
            unreachable!()
        };
        (Rgb(r, g, b), a)
    }

    #[test]
    fn nothing_under_the_glass_is_no_frost() {
        let tone = tone(Scheme::Light);
        assert_eq!(frost(GLASS, &[], &tone, &mut Known::default()), None);
        let cells = flat(Rgb(200, 40, 40), 160.0);
        let far = Under {
            place: Rect {
                x: 0.0,
                y: 0.0,
                w: 160.0,
                h: 160.0,
            },
            seen: WINDOW,
            cells: &cells,
            dim: 1.0,
        };
        assert!(!near(far.place, far.seen, GLASS));
        assert_eq!(frost(GLASS, &[far], &tone, &mut Known::default()), None);
        let nothing = Rect { w: 0.0, ..GLASS };
        assert_eq!(frost(nothing, &[far], &tone, &mut Known::default()), None);
    }

    #[test]
    fn a_picture_under_all_of_it_lights_all_of_it_tempered() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let tone = tone(scheme);
            let red = Rgb(220, 30, 30);
            let cells = flat(red, 800.0);
            let under = Under {
                place: Rect {
                    x: 100.0,
                    y: 0.0,
                    w: 800.0,
                    h: 800.0,
                },
                seen: WINDOW,
                cells: &cells,
                dim: 1.0,
            };
            let frost = frost(GLASS, &[under], &tone, &mut Known::default()).unwrap();
            assert_eq!((frost.wide, frost.tall), (60, 40), "a texel past each side");
            let middle = texel(&frost, 30, 20);
            assert_eq!(middle.0, tempered(red, &tone));
            // Within a level: the blur's weights sum to one but for their
            // rounding, which a share that lands on a half shows.
            assert!((f32::from(middle.1) - tone.glow * 255.0).abs() <= 1.0);
            assert!(middle.0.0 > middle.0.1, "{scheme:?}: still red, {middle:?}");
        }
    }

    #[test]
    fn a_picture_s_edge_is_soft_and_reaches_past_it() {
        let tone = tone(Scheme::Dark);
        let cells = flat(Rgb(40, 200, 90), 200.0);
        // Its right edge at the glass's middle, across.
        let under = Under {
            place: Rect {
                x: -100.0,
                y: 0.0,
                w: 630.0,
                h: 760.0,
            },
            seen: WINDOW,
            cells: &cells,
            dim: 1.0,
        };
        let frost = frost(GLASS, &[under], &tone, &mut Known::default()).unwrap();
        let row = frost.tall / 2;
        let alphas: Vec<u8> = (0..frost.wide).map(|at| texel(&frost, at, row).1).collect();
        let edge = 1 + ((530.0 - GLASS.x) / (GLASS.w / (frost.wide - 2) as f32)) as usize;
        assert!(alphas[edge - 8] > alphas[edge], "{alphas:?}");
        assert!(alphas[edge + 4] > 0, "past the picture: {alphas:?}");
        assert_eq!(*alphas.last().unwrap(), 0, "and not past the blur");
        assert!(
            alphas.windows(2).all(|pair| pair[1] <= pair[0]),
            "it only fades: {alphas:?}"
        );
        // Nothing shows where a picture is cut.
        let cut = Under {
            seen: Rect { w: 100.0, ..WINDOW },
            ..under
        };
        assert_eq!(
            super::frost(GLASS, &[cut], &tone, &mut Known::default()),
            None
        );
    }

    #[test]
    fn a_dimmed_picture_lights_less_and_words_read_over_any_frost() {
        let tone = tone(Scheme::Light);
        let cells = flat(Rgb(10, 10, 10), 900.0);
        let place = Rect {
            x: 100.0,
            y: 0.0,
            w: 900.0,
            h: 900.0,
        };
        let whole = Under {
            place,
            seen: WINDOW,
            cells: &cells,
            dim: 1.0,
        };
        let half = Under { dim: 0.5, ..whole };
        let (bright, dim) = (
            frost(GLASS, &[whole], &tone, &mut Known::default()).unwrap(),
            frost(GLASS, &[half], &tone, &mut Known::default()).unwrap(),
        );
        assert!(texel(&dim, 20, 20).1 < texel(&bright, 20, 20).1);
        let palette = Palette::of(Scheme::Light, false);
        let (color, alpha) = texel(&bright, 20, 20);
        let shown = crate::theme::tokens::over(color, f32::from(alpha) / 255.0, tone.frame);
        assert!(contrast(palette.secondary, shown) >= 4.5, "{shown:?}");
    }
}
