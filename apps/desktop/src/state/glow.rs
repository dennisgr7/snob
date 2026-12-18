//! What the band shows of the pictures that go under it: light, as a
//! frosted bar would. GPUI blurs nothing behind an element, so each picture
//! near the band is reduced once to a few colors ([`cells`]) and the band
//! draws blurred rectangles of them ([`splats`]), each a drop shadow
//! [`REACH`] wide clipped to the band.
//!
//! **The band's words read over whatever glows**: a color is pulled toward
//! black in the dark theme and toward white in the light one until they do
//! ([`tempered`]), checked over the whole color cube in this file's tests.
//! **Nothing appears at once**: what a picture shows is continuous in where
//! it is, and comes in from the band's own color.
//!
//! The glass of a dialog takes the same colors of the pictures under it
//! (`frost`), tempered so every word on it reads ([`Tone::glass`]).

use std::sync::OnceLock;

use super::profile::Rect;
use crate::theme::tokens::{Glass, Palette, Rgb, Scheme};

/// How far a glow spreads past what makes it, in logical pixels: the sigma
/// of the blur each of its colors is drawn with, a little under the band's
/// half height so a picture's edge is soft and its columns still tell apart.
pub const REACH: f32 = 16.0;

/// One color for every this much of a picture, across and down: two and a
/// half times [`REACH`], under which two neighbors blur into one.
pub const CELL: f32 = 40.0;

/// The most colors kept of a picture across and down: a reel's column at
/// the first window's size is 9 by 16 of them.
const MOST_ACROSS: usize = 12;
const MOST_DOWN: usize = 24;

/// How much of a color the band takes, in the dark theme and in the light:
/// as much as leaves the frame's own color in sight under it.
pub const GLOW_DARK: f32 = 0.62;
pub const GLOW_LIGHT: f32 = 0.55;

/// What the band's words keep over what glows under them (WCAG 2.2, 1.4.3).
pub const WORDS_FROM_GLOW: f64 = 4.5;

/// The least the brand keeps over what glows under it in the light theme,
/// where it has 2.28:1 on the bare frame.
pub const BRAND_FROM_GLOW: f64 = 1.9;

/// How far apart in color (Oklab) the brand stays from what glows under it
/// in the light theme, where it is 0.28 from the bare frame. At 1.9:1 alone
/// the pink read weakly over a pink or red picture, 0.21 from it; this
/// holds those hues near 2.1:1 and leaves the others as vivid.
pub const BRAND_APART: f32 = 0.25;

/// How much more vivid than the picture the band's glow is, before it is
/// tempered.
const SATURATED: f32 = 1.3;

/// The most blurred rectangles the band draws in a frame: two rows of the
/// widest stacked grid whole (2 x 4 tiles x 8) and half again. Each shades
/// about 168 by 42 pixels ([`CELL`] and the blur's tails across the band),
/// so 96 shade less than the shadow the frame already draws inside the
/// panel's sides at the first window's size. Past it the pictures least lit
/// glow with their mean color alone ([`details`]).
pub const MOST_SPLATS: usize = 96;

/// Further up than any window is tall.
const FAR: f32 = 100_000.0;

/// How a picture fills the box it is drawn in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    Cover,
    /// Whole, with `around` where it leaves its box empty.
    Contain {
        around: Rgb,
    },
}

/// The colors of a picture as it is drawn in its box, a few across and down.
#[derive(Debug, Clone, PartialEq)]
pub struct Cells {
    pub across: usize,
    pub down: usize,
    colors: Vec<Rgb>,
}

impl Cells {
    pub fn at(&self, row: usize, column: usize) -> Rgb {
        self.colors[row * self.across + column]
    }
}

/// The colors of the BGRA picture `wide` by `tall` drawn in a box `boxed`,
/// or none of a picture or a box that is nothing.
pub fn cells(bgra: &[u8], wide: u32, tall: u32, boxed: (f32, f32), fit: Fit) -> Option<Cells> {
    /// The pixels read of a cell, across and down: 36 of it, which a blur
    /// as wide as the cell tells from its true mean by nothing seen.
    const TAKEN: usize = 6;
    let (wide, tall) = (wide as usize, tall as usize);
    let sized = boxed.0.is_finite() && boxed.1.is_finite() && boxed.0 > 0.0 && boxed.1 > 0.0;
    if wide == 0 || tall == 0 || bgra.len() < wide * tall * 4 || !sized {
        return None;
    }
    let across = ((boxed.0 / CELL).ceil() as usize).clamp(1, MOST_ACROSS);
    let down = ((boxed.1 / CELL).ceil() as usize).clamp(1, MOST_DOWN);
    let (sx, sy) = (boxed.0 / wide as f32, boxed.1 / tall as f32);
    let scale = match fit {
        Fit::Cover => sx.max(sy),
        Fit::Contain { .. } => sx.min(sy),
    };
    let left = (boxed.0 - wide as f32 * scale) / 2.0;
    let top = (boxed.1 - tall as f32 * scale) / 2.0;
    let mut colors = Vec::with_capacity(across * down);
    for row in 0..down {
        for column in 0..across {
            let mut sum = [0u32; 3];
            let mut read = 0u32;
            for j in 0..TAKEN {
                for i in 0..TAKEN {
                    let x =
                        (column as f32 + (i as f32 + 0.5) / TAKEN as f32) * boxed.0 / across as f32;
                    let y = (row as f32 + (j as f32 + 0.5) / TAKEN as f32) * boxed.1 / down as f32;
                    let (px, py) = ((x - left) / scale, (y - top) / scale);
                    let inside = px >= 0.0 && py >= 0.0 && px < wide as f32 && py < tall as f32;
                    let Rgb(r, g, b) = match (inside, fit) {
                        (true, _) => {
                            let at = (py as usize * wide + px as usize) * 4;
                            Rgb(bgra[at + 2], bgra[at + 1], bgra[at])
                        }
                        (false, Fit::Contain { around }) => around,
                        (false, Fit::Cover) => continue,
                    };
                    sum[0] += u32::from(r);
                    sum[1] += u32::from(g);
                    sum[2] += u32::from(b);
                    read += 1;
                }
            }
            let read = read.max(1);
            colors.push(Rgb(
                (sum[0] / read) as u8,
                (sum[1] / read) as u8,
                (sum[2] / read) as u8,
            ));
        }
    }
    Some(Cells {
        across,
        down,
        colors,
    })
}

/// What a glow is tempered against: the band's own color, how much of a
/// color it takes, and the words that have to read over it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub dark: bool,
    pub frame: Rgb,
    /// The words nearest the frame in light: the faintest that has to read.
    pub words: Rgb,
    /// The band's brand, held apart from what glows in the light theme.
    pub brand: Option<Rgb>,
    pub glow: f32,
    /// How much more vivid than the picture a glow is, before it is
    /// tempered.
    pub vivid: f32,
    /// A row chosen over the glow: the words on it and what it lays.
    pub chosen: Option<Chosen>,
    /// How far over the floor the words are kept.
    pub margin: f32,
}

/// A row chosen on the glass, over what glows: `words` on `wash` at `much`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chosen {
    pub words: Rgb,
    pub wash: Rgb,
    pub much: f32,
}

impl Tone {
    /// The tone of the band in `palette`: its status is the words, in the
    /// second text color, and nothing in it is fainter.
    pub fn of(palette: &Palette, scheme: Scheme) -> Self {
        let dark = scheme == Scheme::Dark;
        Self {
            dark,
            frame: palette.frame,
            words: palette.secondary,
            brand: Some(palette.accent),
            glow: if dark { GLOW_DARK } else { GLOW_LIGHT },
            vivid: SATURATED,
            chosen: None,
            // A hair: the table is in f32, the guideline in f64.
            margin: 0.01,
        }
    }

    /// The tone of `glass` in `palette`, what floats over the screen
    /// (`frost`): every text color on it reads, a chosen row's too, over
    /// whichever end of its fill they read least on.
    pub fn glass(palette: &Palette, glass: &Glass, scheme: Scheme) -> Self {
        let dark = scheme == Scheme::Dark;
        // The lightest of them where the glass is light, the darkest where
        // it is dark.
        let nearest = |colors: &[Rgb]| {
            let key = |color: &Rgb| luminance(light(*color));
            let mut colors = colors.iter().copied();
            let first = colors.next().expect("a color");
            colors.fold(first, |one, other| {
                if (key(&other) > key(&one)) != dark {
                    other
                } else {
                    one
                }
            })
        };
        let words = [
            palette.text,
            palette.secondary,
            palette.emphasis,
            palette.error,
        ];
        // The end of the fill nearest the words: the darker of a light
        // glass, the lighter of a dark one.
        let (fill, sheen) = (luminance(light(glass.fill)), luminance(light(glass.sheen)));
        Self {
            dark,
            frame: if (sheen > fill) == dark {
                glass.sheen
            } else {
                glass.fill
            },
            words: nearest(&words),
            brand: None,
            glow: glass.frost,
            // As the screen around it shows the pictures: the glass lies
            // over the same veil.
            vivid: 1.0,
            chosen: Some(Chosen {
                words: nearest(&[palette.text, palette.secondary]),
                wash: palette.text,
                much: glass.wash,
            }),
            // The sampler draws two texels side by side into each other,
            // and light is no straight line between them: a mix of two
            // that each read dipped 0.01 under the floor where 0.01 was
            // all they kept (the test below).
            margin: 0.1,
        }
    }
}

fn mix(from: Rgb, to: Rgb, much: f32) -> Rgb {
    let each = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * much).round() as u8;
    Rgb(each(from.0, to.0), each(from.1, to.1), each(from.2, to.2))
}

/// A color's three channels as light (WCAG 2.2, "relative luminance"), read
/// from a table: a glow is tempered a few hundred times a scrolled frame.
fn light(color: Rgb) -> [f32; 3] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|value| {
            let c = value as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    [
        table[usize::from(color.0)],
        table[usize::from(color.1)],
        table[usize::from(color.2)],
    ]
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn ratio(one: f32, other: f32) -> f32 {
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// A color in Oklab (Björn Ottosson, 2020, "A perceptual color space for
/// image processing"), where a distance is how far apart two colors look.
fn oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// How far apart two colors look.
fn apart(one: Rgb, other: Rgb) -> f32 {
    let (one, other) = (oklab(light(one)), oklab(light(other)));
    ((one[0] - other[0]).powi(2) + (one[1] - other[1]).powi(2) + (one[2] - other[2]).powi(2)).sqrt()
}

/// Whether the words read on `over`, and the brand in the light theme, and
/// a chosen row's words on it washed.
fn reads(over: Rgb, tone: &Tone) -> bool {
    let under = luminance(light(over));
    let words = ratio(luminance(light(tone.words)), under);
    let floor = WORDS_FROM_GLOW as f32 + tone.margin;
    words >= floor
        && tone.brand.is_none_or(|brand| {
            tone.dark
                || (ratio(luminance(light(brand)), under) >= BRAND_FROM_GLOW as f32 + 0.01
                    && apart(brand, over) >= BRAND_APART)
        })
        && tone.chosen.is_none_or(|chosen| {
            let washed = mix(over, chosen.wash, chosen.much);
            ratio(luminance(light(chosen.words)), luminance(light(washed))) >= floor
        })
}

/// `color` more vivid, then as near itself as the band's words allow: toward
/// black in the dark theme, toward white in the light one.
pub fn tempered(color: Rgb, tone: &Tone) -> Rgb {
    let mean = (f32::from(color.0) + f32::from(color.1) + f32::from(color.2)) / 3.0;
    let vivid = |c: u8| (mean + (f32::from(c) - mean) * tone.vivid).clamp(0.0, 255.0) as u8;
    let color = Rgb(vivid(color.0), vivid(color.1), vivid(color.2));
    // In the light theme at every share of the glow a picture is shown
    // with: light is not a straight line between two colors, and what the
    // ends keep over a floor the middle may not. Under a ceiling, as in the
    // dark theme, the ends are all.
    let shares: &[f32] = if tone.dark {
        &[1.0]
    } else {
        &[1.0, 0.75, 0.5, 0.25]
    };
    let whole = |color: Rgb| {
        shares
            .iter()
            .all(|much| reads(mix(tone.frame, color, tone.glow * much), tone))
    };
    if whole(color) {
        return color;
    }
    let toward = if tone.dark {
        Rgb(0, 0, 0)
    } else {
        Rgb(255, 255, 255)
    };
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..8 {
        let middle = (low + high) / 2.0;
        if whole(mix(toward, color, middle)) {
            low = middle;
        } else {
            high = middle;
        }
    }
    mix(toward, color, low)
}

/// What the band shows where `color` is under it at `much` of the glow.
pub fn shown(color: Rgb, much: f32, tone: &Tone) -> Rgb {
    mix(
        tone.frame,
        tempered(color, tone),
        tone.glow * much.clamp(0.0, 1.0),
    )
}

/// Something with a picture, where it is drawn.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub place: Rect,
    /// What cuts it: no more of it is drawn than is inside ([`seen`]).
    pub seen: Rect,
    pub cells: &'a Cells,
    /// How much of itself it is drawn with: a dimmed reel glows less.
    pub dim: f32,
    /// From 0, just come under the band, to 1.
    pub presence: f32,
}

/// One blurred rectangle of the glow: drawn as a drop shadow [`REACH`] wide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Splat {
    pub rect: Rect,
    pub color: Rgb,
    pub alpha: f32,
}

/// How much of a picture the band draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// One rectangle, its mean color.
    Mean,
    /// Its mean, and a rectangle a column over it.
    Columns,
}

/// The standard normal's cumulative distribution (Abramowitz and Stegun,
/// 7.1.26).
fn phi(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.327_591_1 * (x.abs() / std::f32::consts::SQRT_2));
    let erf = 1.0
        - (((((1.061_405_4 * t - 1.453_152) * t) + 1.421_413_7) * t - 0.284_496_74) * t
            + 0.254_829_6)
            * t
            * (-(x * x) / 2.0).exp();
    if x >= 0.0 {
        0.5 + erf / 2.0
    } else {
        0.5 - erf / 2.0
    }
}

/// What may show of what the mask `cut` cuts, under a band at `band`: the
/// mask itself, but **what is cut at the band's lower edge goes on under
/// the band**, as the panel does where a screen scrolls on its own and as a
/// reel beside the one shown does.
pub fn seen(cut: Rect, band: Rect) -> Rect {
    let under = band.y + band.h;
    if cut.y > under + 0.5 {
        return cut;
    }
    let top = band.y - FAR;
    Rect {
        x: cut.x,
        y: top,
        w: cut.w,
        h: (cut.y + cut.h).max(under) - top,
    }
}

/// The part of `place` inside `seen`, when there is any.
pub fn inside(place: Rect, seen: Rect) -> Option<Rect> {
    let (left, top) = (place.x.max(seen.x), place.y.max(seen.y));
    let right = (place.x + place.w).min(seen.x + seen.w);
    let bottom = (place.y + place.h).min(seen.y + seen.h);
    (right > left && bottom > top).then_some(Rect {
        x: left,
        y: top,
        w: right - left,
        h: bottom - top,
    })
}

/// Whether what `seen` leaves of `place` is near enough to `band` to show
/// in it: within three times [`REACH`], past which a blur is nothing.
pub fn near(place: Rect, seen: Rect, band: Rect) -> bool {
    inside(place, seen).is_some_and(|part| {
        part.y < band.y + band.h + 3.0 * REACH
            && part.y + part.h > band.y - 3.0 * REACH
            && part.x < band.x + band.w + 3.0 * REACH
            && part.x + part.w > band.x - 3.0 * REACH
    })
}

/// Where a source's rectangles go and how solid they are.
struct Reached {
    /// What shows of the source.
    part: Rect,
    /// The rectangles' top and bottom.
    from: f32,
    to: f32,
    alpha: f32,
}

fn reached(source: &Source<'_>, band: Rect) -> Option<Reached> {
    if !near(source.place, source.seen, band) || source.presence <= 0.0 || source.dim <= 0.0 {
        return None;
    }
    let part = inside(source.place, source.seen)?;
    let (top, bottom) = (part.y, part.y + part.h);
    let (band_top, band_bottom) = (band.y, band.y + band.h);
    // GPUI drops a shadow whose rectangle is outside the mask, blur and all:
    // one not under the band yet is drawn a pixel inside it, as much less as
    // its blur's tail is there.
    let (from, to, edge) = if top >= band_bottom {
        (
            band_bottom - 1.0,
            bottom,
            2.0 * phi(-(top - band_bottom) / REACH),
        )
    } else if bottom <= band_top {
        (top, band_top + 1.0, 2.0 * phi(-(band_top - bottom) / REACH))
    } else {
        (top, bottom, 1.0)
    };
    let alpha = edge * (2.0 * source.presence).min(1.0);
    (alpha >= 1.0 / 255.0).then_some(Reached {
        part,
        // No further than a blur reaches the band from: the shader shades
        // every pixel of a rectangle and its tails, in the band or not.
        from: from.max(band_top - 3.0 * REACH),
        to: to.min(band_bottom + 3.0 * REACH),
        alpha,
    })
}

/// How solid what `band` shows of `source` is, from 0, nothing, to 1.
pub fn lit(source: &Source<'_>, band: Rect) -> f32 {
    reached(source, band).map_or(0.0, |reached| reached.alpha)
}

/// How much of each picture the band draws, given how lit each is and how
/// many columns it has: all of every one where that is within
/// [`MOST_SPLATS`]; past it every picture keeps its mean, the most lit
/// first, and the most lit keep their columns for as long as they fit. A
/// picture that loses its columns loses them while it is the least lit,
/// which is where nobody sees them go.
pub fn details(asked: &[(f32, usize)]) -> Vec<Option<Detail>> {
    let cost = |across: usize| if across > 1 { across } else { 0 };
    let shown = |lit: f32| lit > 0.0;
    let all: usize = asked
        .iter()
        .filter(|(lit, _)| shown(*lit))
        .map(|(_, across)| 1 + cost(*across))
        .sum();
    if all <= MOST_SPLATS {
        return asked
            .iter()
            .map(|(lit, _)| shown(*lit).then_some(Detail::Columns))
            .collect();
    }
    let mut order: Vec<usize> = (0..asked.len()).filter(|at| shown(asked[*at].0)).collect();
    order.sort_by(|one, other| asked[*other].0.total_cmp(&asked[*one].0));
    order.truncate(MOST_SPLATS);
    let mut left = MOST_SPLATS - order.len();
    let mut details = vec![None; asked.len()];
    for at in order {
        let columns = cost(asked[at].1);
        details[at] = Some(if columns <= left {
            left -= columns;
            Detail::Columns
        } else {
            Detail::Mean
        });
    }
    details
}

/// What `band` shows of `source`: its mean color under everything, then one
/// color a column, each the rows of the picture that are under the band.
/// **Continuous in where the source is**: one that has not reached the band
/// yet shows as the tail of its blur, and nothing appears at once.
pub fn splats(source: &Source<'_>, band: Rect, tone: &Tone, detail: Detail, out: &mut Vec<Splat>) {
    let Some(Reached {
        part,
        from,
        to,
        alpha,
    }) = reached(source, band)
    else {
        return;
    };
    let Source {
        place, cells, dim, ..
    } = *source;
    let (band_top, band_bottom) = (band.y, band.y + band.h);
    let (top, bottom) = (part.y, part.y + part.h);
    let tall = place.h / cells.down as f32;
    // How much of each row the band shows: what is under it, and what the
    // blur brings there from beside it.
    let weights: Vec<f32> = (0..cells.down)
        .map(|row| {
            let y0 = (place.y + row as f32 * tall).max(top);
            let y1 = (place.y + (row + 1) as f32 * tall).min(bottom);
            if y1 <= y0 {
                return 0.0;
            }
            ((y1 + REACH).min(band_bottom) - (y0 - REACH).max(band_top)).max(0.0)
        })
        .collect();
    let total: f32 = weights.iter().sum();
    let nearest = if top >= band_bottom {
        (((top - place.y) / tall) as usize).min(cells.down - 1)
    } else {
        ((((bottom - place.y) / tall).ceil() as usize).max(1) - 1).min(cells.down - 1)
    };
    let column = |column: usize| {
        if total <= 0.0 {
            return cells.at(nearest, column);
        }
        let mut sum = [0.0f32; 3];
        for (row, weight) in weights.iter().enumerate() {
            let Rgb(r, g, b) = cells.at(row, column);
            sum[0] += f32::from(r) * weight;
            sum[1] += f32::from(g) * weight;
            sum[2] += f32::from(b) * weight;
        }
        Rgb(
            (sum[0] / total) as u8,
            (sum[1] / total) as u8,
            (sum[2] / total) as u8,
        )
    };
    // Opaque where lit, in a color that is already the band's with the
    // glow in it: translucent rectangles over each other would compound.
    let much = dim * source.presence;
    let wide = place.w / cells.across as f32;
    // No wider than the band shows it, for the same reason as `from`.
    let left_most = part.x.max(band.x - 3.0 * REACH);
    let right_most = (part.x + part.w).min(band.x + band.w + 3.0 * REACH);
    let columns: Vec<(f32, f32, Rgb)> = (0..cells.across)
        .filter_map(|at| {
            // Into its neighbors by the blur's width, so no seam shows the
            // mean.
            let grown_left = if at == 0 { 0.0 } else { REACH };
            let grown_right = if at + 1 == cells.across { 0.0 } else { REACH };
            let x0 = (place.x + at as f32 * wide - grown_left).max(left_most);
            let x1 = (place.x + (at + 1) as f32 * wide + grown_right).min(right_most);
            (x1 > x0).then(|| (x0, x1, shown(column(at), much, tone)))
        })
        .collect();
    if columns.is_empty() || right_most <= left_most {
        return;
    }
    let count = columns.len() as u32;
    let sum = columns.iter().fold([0u32; 3], |sum, (_, _, color)| {
        [
            sum[0] + u32::from(color.0),
            sum[1] + u32::from(color.1),
            sum[2] + u32::from(color.2),
        ]
    });
    out.push(Splat {
        rect: Rect {
            x: left_most,
            y: from,
            w: right_most - left_most,
            h: to - from,
        },
        color: Rgb(
            (sum[0] / count) as u8,
            (sum[1] / count) as u8,
            (sum[2] / count) as u8,
        ),
        alpha,
    });
    if detail == Detail::Mean || cells.across == 1 {
        return;
    }
    out.extend(columns.into_iter().map(|(x0, x1, color)| Splat {
        rect: Rect {
            x: x0,
            y: from,
            w: x1 - x0,
            h: to - from,
        },
        color,
        alpha,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::reels;
    use crate::theme::tokens::contrast;

    const BAND: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1100.0,
        h: 42.0,
    };
    /// A window, for what nothing cuts.
    const WINDOW: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1100.0,
        h: 760.0,
    };

    fn tones() -> [Tone; 2] {
        [Scheme::Dark, Scheme::Light].map(|scheme| Tone::of(&Palette::of(scheme, false), scheme))
    }

    fn picture(wide: u32, tall: u32, of: impl Fn(u32, u32) -> Rgb) -> Vec<u8> {
        let mut bgra = Vec::new();
        for y in 0..tall {
            for x in 0..wide {
                let Rgb(r, g, b) = of(x, y);
                bgra.extend([b, g, r, 255]);
            }
        }
        bgra
    }

    fn halves() -> Cells {
        let halves = picture(80, 80, |x, _| {
            if x < 40 {
                Rgb(200, 0, 0)
            } else {
                Rgb(0, 0, 200)
            }
        });
        cells(&halves, 80, 80, (160.0, 160.0), Fit::Cover).unwrap()
    }

    fn flat(color: Rgb, side: f32) -> Cells {
        cells(&picture(8, 8, |_, _| color), 8, 8, (side, side), Fit::Cover).unwrap()
    }

    fn source(place: Rect, cells: &Cells, presence: f32) -> Source<'_> {
        Source {
            place,
            seen: seen(WINDOW, BAND),
            cells,
            dim: 1.0,
            presence,
        }
    }

    fn drawn(place: Rect, cells: &Cells, presence: f32) -> Vec<Splat> {
        let mut out = Vec::new();
        splats(
            &source(place, cells, presence),
            BAND,
            &tones()[0],
            Detail::Columns,
            &mut out,
        );
        out
    }

    #[test]
    fn a_picture_s_colors_are_where_it_is_drawn() {
        let cells = halves();
        assert_eq!((cells.across, cells.down), (4, 4));
        assert_eq!(cells.at(0, 0), Rgb(200, 0, 0));
        assert_eq!(cells.at(3, 3), Rgb(0, 0, 200));
        // A wide picture in a tall box: its bars are the surface's color.
        let wide = picture(160, 90, |_, _| Rgb(10, 200, 10));
        let around = Rgb(0x14, 0x14, 0x18);
        let cells = super::cells(&wide, 160, 90, (360.0, 640.0), Fit::Contain { around }).unwrap();
        assert_eq!((cells.across, cells.down), (9, 16));
        assert_eq!(cells.at(0, 4), around);
        assert_eq!(cells.at(8, 4), Rgb(10, 200, 10));
        assert_eq!(cells.at(15, 4), around);
        // A tall picture covering a square is cut above and below, not
        // squeezed: its middle is what the square shows.
        let tall = picture(10, 30, |_, y| {
            if (10..20).contains(&y) {
                Rgb(0, 0, 250)
            } else {
                Rgb(250, 0, 0)
            }
        });
        let cells = super::cells(&tall, 10, 30, (40.0, 40.0), Fit::Cover).unwrap();
        assert_eq!((cells.across, cells.down), (1, 1));
        assert_eq!(cells.at(0, 0), Rgb(0, 0, 250));
        for nothing in [(10.0, 0.0), (f32::NAN, 10.0)] {
            assert!(super::cells(&tall, 10, 30, nothing, Fit::Cover).is_none());
        }
        assert!(super::cells(&[], 0, 0, (10.0, 10.0), Fit::Cover).is_none());
        assert!(super::cells(&tall[..40], 10, 30, (10.0, 10.0), Fit::Cover).is_none());
    }

    #[test]
    fn the_band_s_words_read_over_any_color_that_glows_under_them() {
        for tone in tones() {
            // On the bare band first: what the glow is tempered toward.
            assert!(contrast(tone.words, tone.frame) >= WORDS_FROM_GLOW);
            for r in (0..=255).step_by(15) {
                for g in (0..=255).step_by(15) {
                    for b in (0..=255).step_by(15) {
                        for much in [1.0, 0.7, 0.45, 0.2] {
                            let over = shown(Rgb(r as u8, g as u8, b as u8), much, &tone);
                            let said = format!("{tone:?} {r} {g} {b} at {much}: {over:?}");
                            assert!(contrast(tone.words, over) >= WORDS_FROM_GLOW, "{said}");
                            if !tone.dark {
                                let brand = tone.brand.unwrap();
                                assert!(contrast(brand, over) >= BRAND_FROM_GLOW, "{said}");
                                assert!(apart(brand, over) >= BRAND_APART - 0.005, "{said}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// What the glass shows of a picture under it at `much` of itself, at
    /// the end of its fill `end`.
    fn frosted(color: Rgb, much: f32, end: Rgb, tone: &Tone) -> Rgb {
        mix(end, color, tone.glow * much)
    }

    #[test]
    fn every_word_on_the_glass_reads_over_any_light_it_shows() {
        use crate::theme::tokens::over;
        for scheme in [Scheme::Light, Scheme::Dark] {
            let (p, g) = (Palette::of(scheme, false), Glass::of(scheme));
            let tone = Tone::glass(&p, &g, scheme);
            let best_of =
                |one: Rgb, other: Rgb, on: Rgb| contrast(one, on).max(contrast(other, on));
            let holds = |on: Rgb, said: &str| {
                let washed = over(p.text, g.wash, on);
                for (what, words, on) in [
                    ("text", p.text, on),
                    ("secondary", p.secondary, on),
                    ("emphasis", p.emphasis, on),
                    ("an error", p.error, on),
                    ("text on a chosen row", p.text, washed),
                    ("secondary on a chosen row", p.secondary, washed),
                ] {
                    let ratio = contrast(words, on);
                    assert!(ratio >= WORDS_FROM_GLOW, "{said}: {what} {ratio:.2}");
                }
                for (what, ratio) in [
                    ("the focus ring", best_of(p.accent, p.focus_inner, on)),
                    ("a primary button", best_of(p.accent, p.on_accent, on)),
                ] {
                    assert!(ratio >= 3.0, "{said}: {what} {ratio:.2}");
                }
            };
            let step = |by: usize| (0..=255).step_by(by).map(|value| value as u8);
            let mut some = Vec::new();
            for r in step(15) {
                for gr in step(15) {
                    for b in step(15) {
                        let color = tempered(Rgb(r, gr, b), &tone);
                        if r % 51 == 0 && gr % 51 == 0 && b % 51 == 0 {
                            some.push(color);
                        }
                        for end in [g.fill, g.sheen] {
                            for much in [1.0, 0.7, 0.45, 0.2] {
                                let on = frosted(color, much, end, &tone);
                                holds(on, &format!("{scheme:?} {r} {gr} {b} at {much}: {on:?}"));
                            }
                        }
                    }
                }
            }
            // Two lights side by side, which the blur and the sampler draw
            // into each other.
            for one in &some {
                for other in &some {
                    let between = mix(*one, *other, 0.5);
                    for end in [g.fill, g.sheen] {
                        let on = frosted(between, 1.0, end, &tone);
                        holds(on, &format!("{scheme:?} {one:?} and {other:?}: {on:?}"));
                    }
                }
            }
        }
    }

    #[test]
    fn the_glass_keeps_a_picture_s_hue() {
        let scheme = Scheme::Light;
        let tone = Tone::glass(&Palette::of(scheme, false), &Glass::of(scheme), scheme);
        let blue = tempered(Rgb(30, 90, 230), &tone);
        assert!(blue.2 > blue.0 && blue.2 > blue.1, "{blue:?}");
        let [dark, _] = [Scheme::Dark, Scheme::Light]
            .map(|scheme| Tone::glass(&Palette::of(scheme, false), &Glass::of(scheme), scheme));
        let red = tempered(Rgb(220, 40, 40), &dark);
        assert!(red.0 > 2 * red.1.max(red.2), "{red:?}");
    }

    #[test]
    fn the_brand_is_told_from_a_pink_picture_in_the_light_theme() {
        let [_, light] = tones();
        let brand = light.brand.unwrap();
        assert!(apart(brand, light.frame) > BRAND_APART);
        for pink in [brand, Rgb(255, 0, 128), Rgb(255, 0, 255), Rgb(230, 30, 40)] {
            let over = shown(pink, 1.0, &light);
            assert!(contrast(brand, over) >= 2.05, "{pink:?}: {over:?}");
            assert_ne!(over, light.frame, "and it still glows");
        }
        // Another hue keeps more of itself: it is the pinks that are held.
        let cyan = shown(Rgb(0, 180, 230), 1.0, &light);
        assert!(cyan.0 < 200, "{cyan:?}");
    }

    #[test]
    fn a_color_the_words_read_over_is_kept_vivid() {
        let [dark, light] = tones();
        let deep = tempered(Rgb(90, 20, 30), &dark);
        assert!(deep.0 > 80 && deep.1 < 20, "{deep:?}");
        let pale = tempered(Rgb(250, 240, 200), &light);
        assert!(pale.0 >= 250 && pale.2 < 200, "{pale:?}");
    }

    #[test]
    fn what_is_under_the_band_glows_a_color_a_column_over_its_mean() {
        let cells = halves();
        let place = Rect {
            x: 300.0,
            y: -60.0,
            w: 160.0,
            h: 160.0,
        };
        let drawn = drawn(place, &cells, 1.0);
        assert_eq!(drawn.len(), 5);
        assert_eq!((drawn[0].rect.x, drawn[0].rect.w), (300.0, 160.0));
        assert!(drawn.iter().all(|splat| splat.alpha == 1.0));
        assert!(drawn[1].color.0 > drawn[1].color.2, "red at the left");
        assert!(drawn[4].color.2 > drawn[4].color.0, "blue at the right");
        // Into each other by the blur's width, and never past the picture.
        assert_eq!(drawn[1].rect.x, 300.0);
        assert_eq!(drawn[1].rect.w, 40.0 + REACH);
        assert_eq!(drawn[2].rect.x, 340.0 - REACH);
        assert_eq!(drawn[4].rect.x + drawn[4].rect.w, 460.0);
        // And no taller than a blur reaches the band from.
        for splat in &drawn {
            assert_eq!(splat.rect.y, -3.0 * REACH);
            assert_eq!(
                splat.rect.y + splat.rect.h,
                100.0_f32.min(42.0 + 3.0 * REACH)
            );
        }
    }

    /// What the band's lowest line shows of `splat`, from 0 to 1.
    fn lowest(splat: &Splat) -> f32 {
        let (top, bottom) = (splat.rect.y, splat.rect.y + splat.rect.h);
        splat.alpha * (phi((42.0 - top) / REACH) - phi((42.0 - bottom) / REACH))
    }

    #[test]
    fn nothing_glows_far_from_the_band_and_nothing_appears_at_once() {
        let cells = flat(Rgb(200, 100, 0), 160.0);
        let at = |y: f32| Rect {
            x: 300.0,
            y,
            w: 160.0,
            h: 160.0,
        };
        assert!(drawn(at(42.0 + 3.0 * REACH), &cells, 1.0).is_empty());
        assert!(drawn(at(-160.0 - 3.0 * REACH), &cells, 1.0).is_empty());
        assert!(drawn(at(0.0), &cells, 0.0).is_empty(), "not there yet");
        // What the band's lowest line shows of it, as it comes up from
        // under, crosses the band and leaves at the top.
        let shows = |y: f32| drawn(at(y), &cells, 1.0).first().map_or(0.0, lowest);
        let mut y = 42.0 + 3.0 * REACH;
        let mut before = shows(y);
        assert!(before < 0.01);
        while y > -20.0 {
            y -= 0.5;
            let now = shows(y);
            assert!(
                (now - before).abs() < 0.03,
                "a jump at {y}: {before} to {now}"
            );
            assert!(now + 0.02 >= before, "it only grows as it comes: {y}");
            before = now;
        }
        assert!(before > 0.95);
        while y > -160.0 - 3.0 * REACH {
            y -= 0.5;
            let now = shows(y);
            assert!(
                (now - before).abs() < 0.03,
                "a jump at {y}: {before} to {now}"
            );
            before = now;
        }
        assert!(before < 0.01, "gone by the time it is out of reach");
    }

    #[test]
    fn a_reel_beside_the_one_shown_glows_with_the_rows_under_the_band() {
        // The reel before: its last 40 pixels show under the band, and the
        // panel cuts it at the band's edge.
        let rows = picture(90, 160, |_, y| {
            if y < 150 {
                Rgb(0, 0, 220)
            } else {
                Rgb(220, 120, 0)
            }
        });
        let around = Rgb(0, 0, 0);
        let cells = cells(&rows, 90, 160, (360.0, 640.0), Fit::Contain { around }).unwrap();
        let place = Rect {
            x: 400.0,
            y: 82.0 - 640.0,
            w: 360.0,
            h: 640.0,
        };
        let panel = Rect {
            x: 64.0,
            y: 42.0,
            w: 1036.0,
            h: 718.0,
        };
        let mut drawn = Vec::new();
        splats(
            &Source {
                place,
                seen: seen(panel, BAND),
                cells: &cells,
                dim: 0.7,
                presence: 1.0,
            },
            BAND,
            &tones()[0],
            Detail::Columns,
            &mut drawn,
        );
        assert_eq!(drawn.len(), 1 + 9);
        // Rows 13 and 14 are under the band, 15 (the orange) only through
        // its blur.
        let Rgb(r, _, b) = drawn[1].color;
        assert!(b > r, "the blue under the band: {:?}", drawn[1].color);
    }

    #[test]
    fn the_reel_shown_is_out_of_the_band_s_reach_at_rest() {
        const { assert!(3.0 * REACH < reels::PEEK + reels::BETWEEN) };
        let cells = flat(Rgb(200, 100, 0), 360.0);
        let shown = Rect {
            x: 400.0,
            y: 42.0 + reels::PEEK + reels::BETWEEN,
            w: 360.0,
            h: 640.0,
        };
        assert!(!near(shown, seen(WINDOW, BAND), BAND));
        assert!(drawn(shown, &cells, 1.0).is_empty());
    }

    #[test]
    fn a_glow_comes_in_from_the_band_s_own_color() {
        let cells = flat(Rgb(220, 30, 30), 40.0);
        let place = Rect {
            x: 300.0,
            y: 0.0,
            w: 40.0,
            h: 40.0,
        };
        let early = drawn(place, &cells, 0.1);
        let there = drawn(place, &cells, 1.0);
        assert_eq!(early.len(), 1, "one cell across is its mean alone");
        assert!((early[0].alpha - 0.2).abs() < 1e-6);
        let frame = tones()[0].frame;
        assert!(contrast(early[0].color, frame) < contrast(there[0].color, frame));
        assert_eq!(drawn(place, &cells, 0.0), [], "and from nothing");
    }

    #[test]
    fn what_cuts_a_picture_cuts_its_glow_but_at_the_band_s_own_edge() {
        let cells = halves();
        let place = Rect {
            x: 300.0,
            y: -60.0,
            w: 160.0,
            h: 160.0,
        };
        let cut = |seen: Rect| {
            let mut out = Vec::new();
            let source = Source {
                seen,
                ..source(place, &cells, 1.0)
            };
            splats(&source, BAND, &tones()[0], Detail::Columns, &mut out);
            out
        };
        // A row that scrolls sideways shows its left half alone.
        let half = cut(seen(
            Rect {
                x: 0.0,
                y: 0.0,
                w: 380.0,
                h: 760.0,
            },
            BAND,
        ));
        assert_eq!((half[0].rect.x, half[0].rect.w), (300.0, 80.0));
        assert_eq!(half.len(), 1 + 3, "the columns in sight, cut where it is");
        assert!(
            half.iter()
                .all(|splat| splat.rect.x + splat.rect.w <= 380.0)
        );
        assert!(half[0].color.0 > half[0].color.2, "the mean of what shows");
        // An area that starts under the band's edge cuts it there: it goes
        // on under the band, whole, whatever is left of it in the area.
        let panel = |tall: f32| Rect {
            x: 0.0,
            y: 42.0,
            w: 1100.0,
            h: tall,
        };
        assert_eq!(cut(seen(panel(718.0), BAND)), drawn(place, &cells, 1.0));
        let above = Rect { y: -200.0, ..place };
        assert!(near(above, seen(panel(-82.0), BAND), BAND));
        // One that starts lower cuts it at its own top: nothing of the
        // picture is in sight, so nothing glows.
        let lower = Rect {
            x: 0.0,
            y: 120.0,
            w: 1100.0,
            h: 600.0,
        };
        assert_eq!(seen(lower, BAND), lower);
        assert!(!near(place, lower, BAND));
        assert_eq!(cut(lower), []);
        // And one out of sight sideways shows nothing.
        let beside = Rect {
            x: 500.0,
            y: 0.0,
            w: 0.0,
            h: 760.0,
        };
        assert_eq!(cut(seen(beside, BAND)), []);
    }

    #[test]
    fn a_frame_never_draws_more_than_its_most() {
        let few = [(1.0, 7), (0.0, 7), (0.4, 1)];
        assert_eq!(
            details(&few),
            [Some(Detail::Columns), None, Some(Detail::Columns)],
            "all of each while they fit, and none of what is not lit"
        );
        // Two rows of a wide grid, the second just arriving.
        let mut dense = vec![(1.0, 12); 6];
        dense.extend(vec![(0.2, 12); 6]);
        let chosen = details(&dense);
        let count = |details: &[Option<Detail>], asked: &[(f32, usize)]| -> usize {
            details
                .iter()
                .zip(asked)
                .map(|(detail, (_, across))| match detail {
                    None => 0,
                    Some(Detail::Mean) => 1,
                    Some(Detail::Columns) => 1 + across,
                })
                .sum()
        };
        assert!(count(&chosen, &dense) <= MOST_SPLATS);
        assert!(chosen.iter().all(Option::is_some), "none goes dark");
        assert!(
            chosen[..6]
                .iter()
                .all(|each| *each == Some(Detail::Columns)),
            "the row under the band keeps its columns"
        );
        assert!(chosen[6..].contains(&Some(Detail::Mean)));
        // More pictures than rectangles: the most lit, a mean each.
        let crowd: Vec<(f32, usize)> = (0..MOST_SPLATS + 20)
            .map(|at| (if at < 20 { 0.1 } else { 0.9 }, 3))
            .collect();
        let chosen = details(&crowd);
        assert_eq!(count(&chosen, &crowd), MOST_SPLATS);
        assert!(chosen[..20].iter().all(Option::is_none));
        // And what is drawn is what was chosen.
        let cells = halves();
        let place = Rect {
            x: 300.0,
            y: 0.0,
            w: 160.0,
            h: 160.0,
        };
        let mut mean = Vec::new();
        splats(
            &source(place, &cells, 1.0),
            BAND,
            &tones()[0],
            Detail::Mean,
            &mut mean,
        );
        assert_eq!(mean.len(), 1);
        assert_eq!(mean[0], drawn(place, &cells, 1.0)[0]);
    }

    #[test]
    fn how_lit_a_picture_is_follows_where_it_is_and_how_far_it_has_come() {
        let cells = flat(Rgb(200, 100, 0), 160.0);
        let at = |y: f32| Rect {
            x: 300.0,
            y,
            w: 160.0,
            h: 160.0,
        };
        assert_eq!(lit(&source(at(0.0), &cells, 1.0), BAND), 1.0);
        assert_eq!(lit(&source(at(0.0), &cells, 0.25), BAND), 0.5);
        let coming = lit(&source(at(42.0 + REACH), &cells, 1.0), BAND);
        assert!((0.2..0.5).contains(&coming), "{coming}");
        assert_eq!(lit(&source(at(400.0), &cells, 1.0), BAND), 0.0);
    }

    #[test]
    fn the_table_of_light_is_the_guideline_s() {
        for value in [0u8, 1, 10, 11, 127, 200, 255] {
            let color = Rgb(value, value / 2, 255 - value);
            let exact = color.luminance();
            assert!((f64::from(luminance(light(color))) - exact).abs() < 1e-5);
        }
        // Oklab's own reference pairs: white, and a pure red.
        let white = oklab(light(Rgb(255, 255, 255)));
        assert!((white[0] - 1.0).abs() < 1e-3 && white[1].abs() < 1e-3 && white[2].abs() < 1e-3);
        let red = oklab(light(Rgb(255, 0, 0)));
        assert!((red[0] - 0.628).abs() < 2e-3 && (red[1] - 0.225).abs() < 2e-3);
    }
}
