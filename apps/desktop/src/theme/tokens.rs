//! The colors, as data: the website's, with a pure white or black panel and
//! one pink in both themes. **Every pair that carries text or marks a control
//! is checked against WCAG 2.2 AA in this file's tests**, in both themes and
//! in their high-contrast variants, on the glass of what floats over the
//! screen ([`Glass`]) and on the frame's veil over the system's material
//! ([`Veiled`]), each over pure black and pure white; a color changed here
//! that no longer passes fails the build's tests, not a review.

/// An opaque color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn hex(value: u32) -> Self {
        Self((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }

    /// `0xRRGGBB`.
    pub const fn as_hex(self) -> u32 {
        ((self.0 as u32) << 16) | ((self.1 as u32) << 8) | self.2 as u32
    }

    /// Relative luminance (WCAG 2.2, "relative luminance").
    pub fn luminance(self) -> f64 {
        let channel = |value: u8| {
            let c = f64::from(value) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.0) + 0.7152 * channel(self.1) + 0.0722 * channel(self.2)
    }
}

/// The contrast ratio of two colors, from 1 to 21 (WCAG 2.2, "contrast
/// ratio").
pub fn contrast(one: Rgb, other: Rgb) -> f64 {
    let (one, other) = (one.luminance(), other.luminance());
    let (lighter, darker) = if one > other {
        (one, other)
    } else {
        (other, one)
    };
    (lighter + 0.05) / (darker + 0.05)
}

/// The least contrast between the panel and the frame where nothing but
/// their colors sets them apart. No guideline asks for one; 1.07:1 (light)
/// and 1.15:1 (dark) were reported as one gray on a poorly calibrated
/// monitor, 1.16:1 and 1.26:1 are what replaced them.
pub const PANEL_FROM_FRAME: f64 = 1.15;

/// The brand's pink, the same in both themes.
pub const PINK: Rgb = Rgb::hex(0xf472b6);

/// Instagram's blue, which marks a verified account in both themes.
pub const VERIFIED: Rgb = Rgb::hex(0x0095f6);

/// Which of the system's two themes is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Light,
    Dark,
}

/// Every color a view draws with, named by its role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// The content panel.
    pub panel: Rgb,
    /// The frame that holds the panel, the top band included. **Told apart
    /// from the panel by its color alone** in the usual looks
    /// ([`PANEL_FROM_FRAME`]), and by a line in the text's color where the
    /// system asks for more contrast.
    pub frame: Rgb,
    pub text: Rgb,
    pub secondary: Rgb,
    /// Lines that separate, and the outline of a button that has a label.
    pub line: Rgb,
    /// The outline of a control known by its outline alone: a field.
    pub control_line: Rgb,
    /// The brand, a primary button's fill, and the focus ring.
    pub accent: Rgb,
    /// Text on [`Self::accent`].
    pub on_accent: Rgb,
    /// Text that stands out, and a link. **Pink where pink reads as text**
    /// (dark); the text's own color where it does not (light), where what
    /// stands out is bold with a pink underline and a link is underlined.
    pub emphasis: Rgb,
    /// The line under emphasized text and links.
    pub underline: Rgb,
    /// The second contour of the focus ring, inside the pink one, so focus
    /// does not rest on a color alone.
    pub focus_inner: Rgb,
    pub disabled_fill: Rgb,
    pub disabled_text: Rgb,
    /// The mark and text of an error. Never the only sign of one.
    pub error: Rgb,
    /// The outline of a verified account's badge, Instagram's own blue.
    /// **Never the only sign**: the badge says it in words.
    pub verified: Rgb,
    /// The frame where the system's material shows through it
    /// (`Look::backdrop`): held to what text on the frame needs over a
    /// black desktop and over a white one. The frame itself where the
    /// system asks for more contrast, which the material never shows under.
    pub backdrop: Veiled,
}

/// A color laid over what is under it at `percent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Veiled {
    pub color: Rgb,
    pub percent: u8,
}

impl Veiled {
    pub fn alpha(self) -> f32 {
        f32::from(self.percent) / 100.0
    }

    /// What it looks like over `under`.
    pub fn over(self, under: Rgb) -> Rgb {
        over(self.color, self.alpha(), under)
    }
}

impl Palette {
    pub const fn of(scheme: Scheme, high_contrast: bool) -> Self {
        match (scheme, high_contrast) {
            (Scheme::Light, false) => Self {
                panel: Rgb::hex(0xffffff),
                frame: Rgb::hex(0xeeeeee),
                text: Rgb::hex(0x111111),
                secondary: Rgb::hex(0x52525b),
                line: Rgb::hex(0xe4e4e7),
                control_line: Rgb::hex(0x85858f),
                accent: PINK,
                on_accent: Rgb::hex(0x0b0d10),
                emphasis: Rgb::hex(0x111111),
                underline: PINK,
                focus_inner: Rgb::hex(0x111111),
                disabled_fill: Rgb::hex(0xe4e4e7),
                disabled_text: Rgb::hex(0x52525b),
                error: Rgb::hex(0xb42318),
                verified: VERIFIED,
                // Not the frame's #eeeeee: over a white desktop no alpha of
                // it sets the panel apart.
                backdrop: Veiled {
                    color: Rgb::hex(0xe6e6e6),
                    percent: 90,
                },
            },
            (Scheme::Dark, false) => Self {
                panel: Rgb::hex(0x000000),
                frame: Rgb::hex(0x1a1e24),
                text: Rgb::hex(0xe6e8ec),
                secondary: Rgb::hex(0x9aa1ab),
                line: Rgb::hex(0x23272f),
                control_line: Rgb::hex(0x6b7280),
                accent: PINK,
                on_accent: Rgb::hex(0x0b0d10),
                emphasis: PINK,
                underline: PINK,
                focus_inner: Rgb::hex(0x000000),
                disabled_fill: Rgb::hex(0x23272f),
                disabled_text: Rgb::hex(0x9aa1ab),
                error: Rgb::hex(0xff8a80),
                verified: VERIFIED,
                // At 88 the secondary text and the pink fall under 4.5:1
                // over a white desktop.
                backdrop: Veiled {
                    color: Rgb::hex(0x1a1e24),
                    percent: 92,
                },
            },
            // The system asked for more contrast: the frame and the lines
            // stay, drawn in the text's color, and the pink moves to a shade
            // that reads as text on the panel.
            (Scheme::Light, true) => Self {
                panel: Rgb::hex(0xffffff),
                frame: Rgb::hex(0xffffff),
                text: Rgb::hex(0x000000),
                secondary: Rgb::hex(0x1f1f23),
                line: Rgb::hex(0x000000),
                control_line: Rgb::hex(0x000000),
                accent: Rgb::hex(0x9d174d),
                on_accent: Rgb::hex(0xffffff),
                emphasis: Rgb::hex(0x9d174d),
                underline: Rgb::hex(0x9d174d),
                focus_inner: Rgb::hex(0xffffff),
                disabled_fill: Rgb::hex(0xffffff),
                disabled_text: Rgb::hex(0x52525b),
                error: Rgb::hex(0x8f1409),
                verified: Rgb::hex(0x00569c),
                backdrop: Veiled {
                    color: Rgb::hex(0xffffff),
                    percent: 100,
                },
            },
            (Scheme::Dark, true) => Self {
                panel: Rgb::hex(0x000000),
                frame: Rgb::hex(0x000000),
                text: Rgb::hex(0xffffff),
                secondary: Rgb::hex(0xe6e8ec),
                line: Rgb::hex(0xffffff),
                control_line: Rgb::hex(0xffffff),
                accent: Rgb::hex(0xf9a8d4),
                on_accent: Rgb::hex(0x000000),
                emphasis: Rgb::hex(0xf9a8d4),
                underline: Rgb::hex(0xf9a8d4),
                focus_inner: Rgb::hex(0x000000),
                disabled_fill: Rgb::hex(0x000000),
                disabled_text: Rgb::hex(0x9aa1ab),
                error: Rgb::hex(0xffb4ab),
                verified: Rgb::hex(0x7cc4ff),
                backdrop: Veiled {
                    color: Rgb::hex(0x000000),
                    percent: 100,
                },
            },
        }
    }
}

/// What floats over the screen (a dialog, a menu, the palette, a list of
/// choices, a tip) is drawn on: frosted glass. A neutral fill so dense that
/// nothing sharp under it reads, a dialog's and the palette's lit a little
/// more at its top ([`Glass::sheen`]) and by the light of the pictures under
/// it (`state::frost`), a hairline of light along its top, a soft edge and
/// a large soft shadow. **No color of its own**: never the pink. Opaque, and
/// the panel's own colors, where the frame is opaque ([`Glass::opaque`]).
/// Every text color is held to AA on it over pure black and pure white, at
/// either end of its fill, and over any light it shows (`state::glow`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    pub fill: Rgb,
    /// The light laid over a dialog's fill: whole at its top, gone by its
    /// foot. The fill itself where the glass is opaque.
    pub sheen: Rgb,
    /// The fill of a dialog or the palette, over the veil that dims the
    /// screen. What shows through at 0.86 was the words under it, sharp
    /// and dimmed: plain transparency. At 0.98 a black word on a white page
    /// is a level or two of 255 from the fill, as a blur this wide would
    /// leave it, and what shows of the screen is its pictures' light.
    pub alpha: f32,
    /// The fill of a menu, a list of choices or a tip, with no veil under
    /// it: at 0.96 the words under a menu still read through it as a
    /// ghost; at 0.99 they are under three levels from its fill.
    pub bare_alpha: f32,
    /// How much of the light of a picture under it a dialog's glass takes,
    /// where it is all under it: about what the veil leaves of it around
    /// the glass (`frame::DIALOG_VEIL`) and a little under, a hint of the
    /// pictures' light. At 0.35 and 0.45 the pictures read as showing
    /// through it; at the band's share (0.55, 0.62) the glass was more
    /// vivid than the screen around it. None where it is opaque.
    pub frost: f32,
    /// The outline.
    pub edge: Rgb,
    pub edge_alpha: f32,
    /// The hairline inside its top edge; alpha 0 draws none.
    pub light: Rgb,
    pub light_alpha: f32,
    /// The shadow's color, and how much of it the far and the near shadow
    /// lay.
    pub shade: Rgb,
    pub far_alpha: f32,
    pub near_alpha: f32,
    /// What a row chosen or under the pointer lays over the fill: the
    /// text's color at this much; none where the glass is opaque, whose row
    /// takes the frame's color as it always did.
    pub wash: f32,
}

const WHITE: Rgb = Rgb::hex(0xffffff);
const BLACK: Rgb = Rgb::hex(0x000000);

impl Glass {
    /// The glass of a frame that may show what is under it.
    pub const fn of(scheme: Scheme) -> Self {
        match scheme {
            Scheme::Light => Self {
                fill: Rgb::hex(0xf4f5f7),
                sheen: WHITE,
                alpha: 0.98,
                bare_alpha: 0.99,
                frost: 0.22,
                edge: BLACK,
                edge_alpha: 0.10,
                light: WHITE,
                light_alpha: 0.70,
                shade: BLACK,
                // Low: a shadow shows through the fill above it.
                far_alpha: 0.14,
                near_alpha: 0.08,
                wash: 0.06,
            },
            Scheme::Dark => Self {
                fill: Rgb::hex(0x0b0d10),
                sheen: Rgb::hex(0x1a1c20),
                alpha: 0.98,
                bare_alpha: 0.99,
                frost: 0.30,
                edge: WHITE,
                edge_alpha: 0.12,
                light: WHITE,
                light_alpha: 0.08,
                shade: BLACK,
                far_alpha: 0.45,
                near_alpha: 0.25,
                wash: 0.06,
            },
        }
    }

    /// The glass where the frame is opaque: the panel, the control line
    /// round it, the shadow a card always had, no hairline.
    pub const fn opaque(palette: &Palette) -> Self {
        Self {
            fill: palette.panel,
            sheen: palette.panel,
            alpha: 1.0,
            bare_alpha: 1.0,
            frost: 0.0,
            edge: palette.control_line,
            edge_alpha: 1.0,
            light: WHITE,
            light_alpha: 0.0,
            shade: BLACK,
            far_alpha: 0.1,
            near_alpha: 0.1,
            wash: 0.0,
        }
    }
}

/// `fg` at `alpha` over `under`, as the screen composes them.
pub fn over(fg: Rgb, alpha: f32, under: Rgb) -> Rgb {
    let mix = |top: u8, bottom: u8| {
        (f32::from(top) * alpha + f32::from(bottom) * (1.0 - alpha)).round() as u8
    };
    Rgb(mix(fg.0, under.0), mix(fg.1, under.1), mix(fg.2, under.2))
}

/// The frame's measures, in logical pixels.
pub mod frame {
    /// The top band: the height of the system's own window buttons.
    pub const BAND: f32 = 42.0;
    /// The frame at the sides and under the panel.
    pub const SIDE: f32 = 14.0;
    /// The panel's corners. **A default to confirm** (20 to 24).
    pub const PANEL_RADIUS: f32 = 22.0;
    /// The rail of sections at the left of an open frame. **Not grown with
    /// the text**: its icons stay legible at any size, and a rail that grew
    /// would take the panel's room at twice the text.
    pub const RAIL: f32 = 64.0;
    /// A section's button on the rail.
    pub const RAIL_BUTTON: f32 = 40.0;
    /// Above the rail's first button, and between two.
    pub const RAIL_GAP: f32 = 8.0;
    /// What the line that sets a group of the rail's sections apart adds to
    /// the gap it is drawn in, the line included.
    pub const RAIL_APART: f32 = 9.0;
    /// That line's width, centered in the rail.
    pub const RAIL_LINE: f32 = 24.0;
    /// How much of its own color the band, and a heading that stays over
    /// what scrolls, lay over what goes under them. **No blur**: GPUI draws
    /// nothing through a filter, so what is under shows through this much
    /// of a plain color, kept high enough for the words over it to hold
    /// their contrast and for rows passing under a heading not to be read
    /// through it (at 0.8 they were). A picture under the band lights it
    /// besides, in colors held to the same contrast (`state::glow`).
    pub const VEIL: f32 = 0.88;
    /// How much of the frame's color the veil behind a dialog lays over the
    /// screen.
    pub const DIALOG_VEIL: f32 = 0.72;
    /// How tall the fade is at an edge content is scrolled past: under the
    /// band or a heading it goes on from their veil, at the bottom it is
    /// the frame's color.
    pub const FADE: f32 = 28.0;
    /// How much of the frame's color a fade starts from.
    pub const FADE_ALPHA: f32 = 0.9;
    /// The shadow inside the panel's sides, in the frame's color.
    pub const SIDE_SHADOW_BLUR: f32 = 14.0;
    pub const SIDE_SHADOW_ALPHA: f32 = 0.7;
}

/// The shapes of controls, in logical pixels.
pub mod shape {
    pub const CONTROL_RADIUS: f32 = 6.0;
    pub const CARD_RADIUS: f32 = 10.0;
    /// The focus ring: the pink contour, and the contour inside it.
    pub const FOCUS_RING: f32 = 3.0;
    pub const FOCUS_INNER: f32 = 1.0;
    /// At least as far as a focus ring reaches outside its control (ours by
    /// 4 px, the toolkit's field's band by 3), which whatever clips a
    /// control leaves it.
    pub const FOCUS_ROOM: f32 = FOCUS_INNER + FOCUS_RING;
    /// The least a target measures on either side (WCAG 2.5.8).
    pub const MIN_TARGET: f32 = 24.0;
    /// What a main button measures at least.
    pub const BUTTON_HEIGHT: f32 = 36.0;
    /// No text is drawn smaller: a reduced screenshot still reads it.
    pub const MIN_TEXT: f32 = 12.0;
    /// A key's cap: a 12 px label with 4 px above and below, which sits
    /// beside 14 px text in a row without growing it.
    pub const KEY: f32 = 20.0;
    pub const KEY_RADIUS: f32 = 4.0;
}

/// The glass's measures, in logical pixels.
pub mod glass {
    /// A menu's rows are rounded 6 in a padding of 6, so 12 keeps their
    /// corners concentric with the card's.
    pub const RADIUS: f32 = 12.0;
    /// The far shadow, then the near one.
    pub const FAR_Y: f32 = 18.0;
    pub const FAR_BLUR: f32 = 48.0;
    pub const FAR_SPREAD: f32 = -8.0;
    pub const NEAR_Y: f32 = 2.0;
    pub const NEAR_BLUR: f32 = 6.0;
    /// The opaque glass's shadow: the toolkit's `shadow_lg`, which every
    /// card floating had.
    pub const OPAQUE_FAR_Y: f32 = 10.0;
    pub const OPAQUE_FAR_BLUR: f32 = 15.0;
    pub const OPAQUE_FAR_SPREAD: f32 = -3.0;
    pub const OPAQUE_NEAR_Y: f32 = 4.0;
    pub const OPAQUE_NEAR_BLUR: f32 = 6.0;
    pub const OPAQUE_NEAR_SPREAD: f32 = -4.0;
    /// The hairline's offset: under a border of 1 px, so 1 px of it shows.
    pub const LIGHT_Y: f32 = 2.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What WCAG 2.2 AA asks of text (1.4.3) and of what marks a control or
    /// its state (1.4.11).
    const TEXT: f64 = 4.5;
    const MARK: f64 = 3.0;

    fn every() -> [(&'static str, Palette); 4] {
        [
            ("light", Palette::of(Scheme::Light, false)),
            ("dark", Palette::of(Scheme::Dark, false)),
            ("light, more contrast", Palette::of(Scheme::Light, true)),
            ("dark, more contrast", Palette::of(Scheme::Dark, true)),
        ]
    }

    #[test]
    fn the_ratio_is_the_one_the_guideline_computes() {
        let (black, white) = (Rgb::hex(0x000000), Rgb::hex(0xffffff));
        assert!((contrast(black, white) - 21.0).abs() < 0.001);
        assert!((contrast(white, white) - 1.0).abs() < 0.001);
        // The guideline's own example: #777 on white is just under 4.5.
        let grey = contrast(Rgb::hex(0x777777), white);
        assert!((4.47..4.49).contains(&grey), "{grey}");
        assert_eq!(Rgb::hex(0xf472b6).as_hex(), 0xf472b6);
    }

    #[test]
    fn every_text_reads_on_what_it_is_drawn_on() {
        for (name, p) in every() {
            for (what, text, on) in [
                ("text on the panel", p.text, p.panel),
                ("text on the frame", p.text, p.frame),
                ("secondary text on the panel", p.secondary, p.panel),
                ("secondary text on the frame", p.secondary, p.frame),
                ("text on the accent", p.on_accent, p.accent),
                ("emphasis on the panel", p.emphasis, p.panel),
                ("emphasis on the frame", p.emphasis, p.frame),
                ("an error on the panel", p.error, p.panel),
            ] {
                let ratio = contrast(text, on);
                assert!(ratio >= TEXT, "{name}: {what} is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn what_marks_a_control_stands_out_from_what_is_around_it() {
        for (name, p) in every() {
            for (what, mark, on) in [
                ("a field's outline on the panel", p.control_line, p.panel),
                // The ring is two contours: where the pink one does not reach
                // 3:1, the one inside it does.
                (
                    "the focus ring on the panel",
                    best_of(p.accent, p.focus_inner, p.panel),
                    p.panel,
                ),
                (
                    "the focus ring on the frame",
                    best_of(p.accent, p.focus_inner, p.frame),
                    p.frame,
                ),
                (
                    "a primary button on the panel",
                    best_of(p.accent, p.on_accent, p.panel),
                    p.panel,
                ),
                (
                    "a verified badge's outline on the panel",
                    p.verified,
                    p.panel,
                ),
            ] {
                let ratio = contrast(mark, on);
                assert!(ratio >= MARK, "{name}: {what} is {ratio:.2}:1");
            }
            // And the two contours of the ring are told apart from each other.
            let ring = contrast(p.accent, p.focus_inner);
            assert!(ring >= MARK, "{name}: the ring's contours are {ring:.2}:1");
        }
    }

    #[test]
    fn the_panel_stands_apart_from_the_frame_in_every_look() {
        for (name, p) in every() {
            let apart = contrast(p.panel, p.frame);
            if p.panel == p.frame {
                // More contrast: the panel's outline is a line, held to what
                // a mark needs.
                let line = contrast(p.line, p.panel);
                assert!(line >= MARK, "{name}: the panel's outline is {line:.2}:1");
            } else {
                assert!(
                    apart >= PANEL_FROM_FRAME,
                    "{name}: the panel is {apart:.3}:1 from the frame"
                );
            }
        }
    }

    /// What the glass is drawn over at worst: pure black and pure white,
    /// and what a dialog's veil makes of them, and the panel and the frame.
    fn under_the_glass(p: &Palette) -> [(&'static str, Rgb); 6] {
        [
            ("black", BLACK),
            ("white", WHITE),
            ("the panel", p.panel),
            ("the frame", p.frame),
            (
                "the veil over black",
                over(p.frame, frame::DIALOG_VEIL, BLACK),
            ),
            (
                "the veil over white",
                over(p.frame, frame::DIALOG_VEIL, WHITE),
            ),
        ]
    }

    /// Every look's glass: the translucent one where the frame may be, and
    /// the opaque one in every look.
    fn every_glass() -> Vec<(String, Palette, Glass)> {
        let mut glasses = Vec::new();
        for (name, scheme) in [("light", Scheme::Light), ("dark", Scheme::Dark)] {
            glasses.push((
                format!("{name}, glass"),
                Palette::of(scheme, false),
                Glass::of(scheme),
            ));
        }
        for (name, p) in every() {
            glasses.push((format!("{name}, opaque"), p, Glass::opaque(&p)));
        }
        glasses
    }

    #[test]
    fn every_text_reads_on_the_glass_over_anything() {
        for (name, p, g) in every_glass() {
            for (under_name, under) in under_the_glass(&p) {
                for on in [g.fill, g.sheen].map(|end| over(end, g.alpha, under)) {
                    let washed = over(p.text, g.wash, on);
                    for (what, text, on) in [
                        ("text", p.text, on),
                        ("secondary text", p.secondary, on),
                        ("emphasis", p.emphasis, on),
                        ("an error", p.error, on),
                        ("text on a chosen row", p.text, washed),
                        ("secondary text on a chosen row", p.secondary, washed),
                    ] {
                        let ratio = contrast(text, on);
                        assert!(
                            ratio >= TEXT,
                            "{name} over {under_name}: {what} is {ratio:.2}:1"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn what_marks_a_control_stands_out_on_the_glass() {
        for (name, p, g) in every_glass() {
            for (under_name, under) in under_the_glass(&p) {
                for on in [g.fill, g.sheen].map(|end| over(end, g.alpha, under)) {
                    for (what, mark) in [
                        ("the focus ring", best_of(p.accent, p.focus_inner, on)),
                        ("a primary button", best_of(p.accent, p.on_accent, on)),
                    ] {
                        let ratio = contrast(mark, on);
                        assert!(
                            ratio >= MARK,
                            "{name} over {under_name}: {what} is {ratio:.2}:1"
                        );
                    }
                }
            }
        }
        // A field and an outlined button draw the panel's fill inside their
        // outline (the toolkit's `Input`, `parts::button`), so their outline
        // is told from that, which the palette's own test holds.
    }

    #[test]
    fn the_glass_has_no_color() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let g = Glass::of(scheme);
            for Rgb(r, gr, b) in [g.fill, g.sheen] {
                let spread = r.max(gr).max(b) - r.min(gr).min(b);
                assert!(spread <= 8, "{scheme:?}: the fill leans to a color");
            }
            assert!(
                g.sheen.luminance() > g.fill.luminance(),
                "{scheme:?}: lit at its top"
            );
            assert_ne!(g.fill, PINK);
            assert!(g.bare_alpha >= g.alpha, "{scheme:?}: a menu is no clearer");
            for neutral in [g.edge, g.light, g.shade] {
                assert!(
                    neutral == WHITE || neutral == BLACK,
                    "{scheme:?}: {neutral:?}"
                );
            }
        }
    }

    /// What a dialog's glass lets through of black words on a white page,
    /// under its veil, and a menu's with none: a level or two of 255, which
    /// no edge of a letter is seen by.
    #[test]
    fn nothing_sharp_reads_through_the_glass() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let (p, g) = (Palette::of(scheme, false), Glass::of(scheme));
            let veiled = |under| over(p.frame, frame::DIALOG_VEIL, under);
            for end in [g.fill, g.sheen] {
                let (on_black, on_white) = (
                    over(end, g.alpha, veiled(BLACK)),
                    over(end, g.alpha, veiled(WHITE)),
                );
                assert!(on_white.0 - on_black.0 <= 2, "{scheme:?}: a dialog's");
                let bare = over(end, g.bare_alpha, WHITE).0 - over(end, g.bare_alpha, BLACK).0;
                assert!(bare <= 3, "{scheme:?}: a menu's lets {bare} through");
            }
        }
    }

    #[test]
    fn the_opaque_glass_is_the_panel() {
        for (name, p) in every() {
            let g = Glass::opaque(&p);
            assert_eq!(g.fill, p.panel, "{name}");
            assert_eq!(g.sheen, p.panel, "{name}");
            assert_eq!(g.frost, 0.0, "{name}: no light shows through it");
            assert_eq!(g.alpha, 1.0, "{name}");
            assert_eq!(g.bare_alpha, 1.0, "{name}");
            assert_eq!(g.edge, p.control_line, "{name}");
            assert_eq!(g.light_alpha, 0.0, "{name}");
        }
    }

    #[test]
    fn a_color_over_another_is_composed_as_the_screen_does() {
        let half = over(WHITE, 0.5, BLACK);
        assert!((127..=128).contains(&half.0) && half.0 == half.1 && half.1 == half.2);
        assert_eq!(over(PINK, 1.0, BLACK), PINK);
        assert_eq!(over(PINK, 0.0, WHITE), WHITE);
        let half = Veiled {
            color: WHITE,
            percent: 50,
        };
        assert_eq!(half.over(BLACK), Rgb::hex(0x808080));
    }

    /// The usual looks, the only ones the material shows under.
    fn usual() -> [(&'static str, Palette); 2] {
        [
            ("light", Palette::of(Scheme::Light, false)),
            ("dark", Palette::of(Scheme::Dark, false)),
        ]
    }

    /// The worst a desktop can be under the material: pure black or pure
    /// white. The veil keeps what shows through within a few levels of its
    /// own color, never near a text's, so no desktop between is worse.
    #[test]
    fn the_frame_over_the_material_reads_on_any_desktop() {
        for (name, p) in usual() {
            for (desktop, under) in [("black", BLACK), ("white", WHITE)] {
                let ground = p.backdrop.over(under);
                for (what, text) in [
                    ("text", p.text),
                    ("secondary text", p.secondary),
                    ("emphasis", p.emphasis),
                    ("disabled text", p.disabled_text),
                ] {
                    let ratio = contrast(text, ground);
                    assert!(
                        ratio >= TEXT,
                        "{name} over a {desktop} desktop: {what} is {ratio:.2}:1"
                    );
                }
                let ring = contrast(best_of(p.accent, p.focus_inner, ground), ground);
                assert!(
                    ring >= MARK,
                    "{name} over a {desktop} desktop: the focus ring is {ring:.2}:1"
                );
                let apart = contrast(p.panel, ground);
                assert!(
                    apart >= PANEL_FROM_FRAME,
                    "{name} over a {desktop} desktop: the panel is {apart:.3}:1 from the frame"
                );
            }
        }
    }

    #[test]
    fn a_backdrop_that_asks_for_contrast_is_the_frame_itself() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let p = Palette::of(scheme, true);
            assert_eq!(
                p.backdrop,
                Veiled {
                    color: p.frame,
                    percent: 100
                },
                "{scheme:?}"
            );
        }
        for (name, p) in usual() {
            assert!(p.backdrop.percent < 100, "{name}: the material shows");
        }
    }

    /// Whichever of two colors stands out more from `on`.
    fn best_of(one: Rgb, other: Rgb, on: Rgb) -> Rgb {
        if contrast(one, on) >= contrast(other, on) {
            one
        } else {
            other
        }
    }

    /// Why the light theme does not write in pink: the brand's pink on white
    /// is under what even large text needs.
    #[test]
    fn the_pink_is_text_only_where_it_reads() {
        let light = Palette::of(Scheme::Light, false);
        assert!(contrast(PINK, light.panel) < MARK);
        assert_ne!(light.emphasis, PINK);
        assert_eq!(light.underline, PINK);

        let dark = Palette::of(Scheme::Dark, false);
        assert!(contrast(PINK, dark.panel) >= TEXT);
        assert_eq!(dark.emphasis, PINK);
    }

    #[test]
    fn the_usual_themes_are_the_documented_colors() {
        let light = Palette::of(Scheme::Light, false);
        assert_eq!(
            [
                light.panel,
                light.frame,
                light.text,
                light.secondary,
                light.line
            ],
            [0xffffff, 0xeeeeee, 0x111111, 0x52525b, 0xe4e4e7].map(Rgb::hex)
        );
        let dark = Palette::of(Scheme::Dark, false);
        assert_eq!(
            [dark.panel, dark.frame, dark.text, dark.secondary, dark.line],
            [0x000000, 0x1a1e24, 0xe6e8ec, 0x9aa1ab, 0x23272f].map(Rgb::hex)
        );
        for palette in [light, dark] {
            assert_eq!(palette.accent, PINK);
            assert_eq!(palette.on_accent, Rgb::hex(0x0b0d10));
        }
    }

    #[test]
    fn a_disabled_control_is_still_legible() {
        // Exempt from 1.4.3, and still held to what a mark needs here: it is
        // read by its words, not by its grey alone.
        for (name, p) in every() {
            let ratio = contrast(p.disabled_text, p.disabled_fill);
            assert!(ratio >= MARK, "{name}: disabled text is {ratio:.2}:1");
        }
    }
}
