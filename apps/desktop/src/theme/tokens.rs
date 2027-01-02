use gpui_kit::{FontWeight, Rems, rems};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn hex(value: u32) -> Self {
        Self((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }

    pub const fn as_hex(self) -> u32 {
        ((self.0 as u32) << 16) | ((self.1 as u32) << 8) | self.2 as u32
    }

    pub const fn at(self, percent: u8) -> Veiled {
        Veiled {
            color: self,
            percent,
        }
    }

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

pub fn contrast(one: Rgb, other: Rgb) -> f64 {
    let (one, other) = (one.luminance(), other.luminance());
    let (lighter, darker) = if one > other {
        (one, other)
    } else {
        (other, one)
    };
    (lighter + 0.05) / (darker + 0.05)
}

pub const PANEL_FROM_FRAME: f64 = 1.15;

pub const PINK: Rgb = Rgb::hex(0xf472b6);

pub const VERIFIED: Rgb = Rgb::hex(0x0095f6);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub panel: Rgb,
    pub frame: Rgb,
    pub hover: Rgb,
    pub text: Rgb,
    pub secondary: Rgb,
    pub line: Rgb,
    pub control_line: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub emphasis: Rgb,
    pub underline: Rgb,
    pub focus_inner: Rgb,
    pub disabled_fill: Rgb,
    pub disabled_text: Rgb,
    pub error: Rgb,
    pub liked: Rgb,
    pub verified: Rgb,
    pub backdrop: Veiled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Veiled {
    pub color: Rgb,
    pub percent: u8,
}

impl Veiled {
    pub fn alpha(self) -> f32 {
        f32::from(self.percent) / 100.0
    }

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
                hover: Rgb::hex(0xeeeeee),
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
                liked: Rgb::hex(0xff3040),
                verified: VERIFIED,
                backdrop: Veiled {
                    color: Rgb::hex(0xe6e6e6),
                    percent: 90,
                },
            },
            (Scheme::Dark, false) => Self {
                panel: Rgb::hex(0x000000),
                frame: Rgb::hex(0x1a1e24),
                hover: Rgb::hex(0x1a1e24),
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
                liked: Rgb::hex(0xff3040),
                verified: VERIFIED,
                backdrop: Veiled {
                    color: Rgb::hex(0x1a1e24),
                    percent: 92,
                },
            },
            (Scheme::Light, true) => Self {
                panel: Rgb::hex(0xffffff),
                frame: Rgb::hex(0xffffff),
                hover: Rgb::hex(0xe4e4e7),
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
                liked: Rgb::hex(0xc8102e),
                verified: Rgb::hex(0x00569c),
                backdrop: Veiled {
                    color: Rgb::hex(0xffffff),
                    percent: 100,
                },
            },
            (Scheme::Dark, true) => Self {
                panel: Rgb::hex(0x000000),
                frame: Rgb::hex(0x000000),
                hover: Rgb::hex(0x2e3138),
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
                liked: Rgb::hex(0xff6b7a),
                verified: Rgb::hex(0x7cc4ff),
                backdrop: Veiled {
                    color: Rgb::hex(0x000000),
                    percent: 100,
                },
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    pub fill: Rgb,
    pub alpha: f32,
    pub bare_alpha: f32,
    pub frost: f32,
    pub edge: Rgb,
    pub edge_alpha: f32,
    pub light: Rgb,
    pub light_alpha: f32,
    pub shade: Rgb,
    pub far_alpha: f32,
    pub near_alpha: f32,
    pub wash: f32,
}

const WHITE: Rgb = Rgb::hex(0xffffff);
const BLACK: Rgb = Rgb::hex(0x000000);

impl Glass {
    pub const fn of(scheme: Scheme) -> Self {
        match scheme {
            Scheme::Light => Self {
                fill: Rgb::hex(0xf4f5f7),
                alpha: 0.98,
                bare_alpha: 0.99,
                frost: 0.22,
                edge: BLACK,
                edge_alpha: 0.10,
                light: WHITE,
                light_alpha: 0.70,
                shade: BLACK,
                far_alpha: 0.14,
                near_alpha: 0.08,
                wash: 0.06,
            },
            Scheme::Dark => Self {
                fill: Rgb::hex(0x0b0d10),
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

    pub const fn opaque(palette: &Palette) -> Self {
        Self {
            fill: palette.panel,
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

pub fn over(fg: Rgb, alpha: f32, under: Rgb) -> Rgb {
    let mix = |top: u8, bottom: u8| {
        (f32::from(top) * alpha + f32::from(bottom) * (1.0 - alpha)).round() as u8
    };
    Rgb(mix(fg.0, under.0), mix(fg.1, under.1), mix(fg.2, under.2))
}

pub mod frame {
    use super::Rgb;

    pub const CLOSE_HOVER: Rgb = Rgb::hex(0xc42b1c);
    pub const CLOSE_INK: Rgb = Rgb::hex(0xffffff);
    pub const BAND: f32 = 42.0;
    pub const SIDE: f32 = 14.0;
    pub const PANEL_RADIUS: f32 = 22.0;
    pub const RAIL: f32 = 64.0;
    pub const RAIL_BUTTON: f32 = 40.0;
    pub const RAIL_GAP: f32 = 8.0;
    pub const RAIL_APART: f32 = 9.0;
    pub const RAIL_LINE: f32 = 24.0;
    pub const VEIL: f32 = 0.88;
    pub const DIALOG_VEIL: f32 = 0.72;
}

pub mod shape {
    pub const CONTROL_RADIUS: f32 = 6.0;
    pub const CARD_RADIUS: f32 = 10.0;
    pub const TILE_RADIUS: f32 = 4.0;
    pub const POPUP_RADIUS: f32 = 8.0;
    pub const MEDIA_RADIUS: f32 = 12.0;
    pub const TINT: f32 = 0.07;
    pub const HOVER_TINT: f32 = 0.06;
    pub const ICON_BUTTON: f32 = 32.0;
    pub const ICON_BUTTON_LARGE: f32 = 40.0;
    pub const RING_SMALL: f32 = 14.0;
    pub const RING: f32 = 26.0;
    pub const SELECTED_BAR: f32 = 3.0;
    pub const DIMMED: f32 = 0.45;
    pub const DISABLED_OPACITY: f32 = 0.45;
    pub const FOCUS_RING: f32 = 3.0;
    pub const FOCUS_INNER: f32 = 1.0;
    pub const FOCUS_ROOM: f32 = FOCUS_INNER + FOCUS_RING;
    pub const MIN_TARGET: f32 = 24.0;
    pub const BUTTON_HEIGHT: f32 = 40.0;
    pub const MENU_ROW: f32 = 40.0;
    pub const MENU_TEXT: f32 = 14.0;
    pub const MIN_TEXT: f32 = 12.0;
    pub const KEY: f32 = 20.0;
    pub const KEY_RADIUS: f32 = 4.0;
}

pub mod media {
    use super::Rgb;

    pub const STAGE: Rgb = Rgb::hex(0x0b0b0f);
    pub const SURFACE: Rgb = Rgb::hex(0x141418);
    pub const INK: Rgb = Rgb::hex(0xffffff);
    pub const SUBTLE: Rgb = Rgb::hex(0xd8d8e0);
    pub const SHADE: Rgb = Rgb::hex(0x000000);
    pub const LIKED: Rgb = Rgb::hex(0xff3040);
    pub const CONTROL_FILL: f32 = 0.12;
    pub const CONTROL_HOVER: f32 = 0.22;
    pub const SCRIM: f32 = 0.55;
    pub const SCRIM_STRONG: f32 = 0.78;
    pub const BACKDROP: f32 = 0.86;
}

pub mod space {
    use super::{Rems, rems};

    const fn at(size: f32) -> Rems {
        rems(size / 16.0)
    }

    pub const HAIR: Rems = at(2.0);
    pub const XS: Rems = at(4.0);
    pub const SNUG: Rems = at(6.0);
    pub const S: Rems = at(8.0);
    pub const M: Rems = at(12.0);
    pub const L: Rems = at(16.0);
    pub const XL: Rems = at(24.0);
    pub const XXL: Rems = at(32.0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Words {
    Title,
    Number,
    Dialog,
    Heading,
    Body,
    Label,
    Text,
    Small,
    Caption,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Type {
    pub size: f32,
    pub line: f32,
    pub weight: FontWeight,
}

impl Type {
    const fn of(size: f32, line: f32, weight: FontWeight) -> Self {
        Self { size, line, weight }
    }
}

impl Words {
    pub const fn set(self) -> Type {
        match self {
            Self::Title => Type::of(26.0, 34.0, FontWeight::BOLD),
            Self::Number => Type::of(20.0, 26.0, FontWeight::BOLD),
            Self::Dialog => Type::of(18.0, 26.0, FontWeight::BOLD),
            Self::Heading => Type::of(17.0, 24.0, FontWeight::SEMIBOLD),
            Self::Body => Type::of(15.0, 22.0, FontWeight::NORMAL),
            Self::Label => Type::of(14.0, 20.0, FontWeight::MEDIUM),
            Self::Text => Type::of(14.0, 20.0, FontWeight::NORMAL),
            Self::Small => Type::of(13.0, 18.0, FontWeight::NORMAL),
            Self::Caption => Type::of(12.0, 16.0, FontWeight::NORMAL),
        }
    }
}

pub mod page {
    pub const TOP: f32 = 32.0;
    pub const SIDE: f32 = 32.0;
    pub const LIST: f32 = 760.0;
    pub const ROW_PAD: f32 = 10.0;
}

pub mod glass {
    pub const RADIUS: f32 = 12.0;
    pub const FAR_Y: f32 = 18.0;
    pub const FAR_BLUR: f32 = 48.0;
    pub const FAR_SPREAD: f32 = -8.0;
    pub const NEAR_Y: f32 = 2.0;
    pub const NEAR_BLUR: f32 = 6.0;
    pub const OPAQUE_FAR_Y: f32 = 10.0;
    pub const OPAQUE_FAR_BLUR: f32 = 15.0;
    pub const OPAQUE_FAR_SPREAD: f32 = -3.0;
    pub const OPAQUE_NEAR_Y: f32 = 4.0;
    pub const OPAQUE_NEAR_BLUR: f32 = 6.0;
    pub const OPAQUE_NEAR_SPREAD: f32 = -4.0;
    pub const LIGHT_Y: f32 = 2.0;
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let ring = contrast(p.accent, p.focus_inner);
            assert!(ring >= MARK, "{name}: the ring's contours are {ring:.2}:1");
        }
    }

    #[test]
    fn the_panel_stands_apart_from_the_frame_in_every_look() {
        for (name, p) in every() {
            let apart = contrast(p.panel, p.frame);
            if p.panel == p.frame {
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
                let on = over(g.fill, g.alpha, under);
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

    #[test]
    fn what_marks_a_control_stands_out_on_the_glass() {
        for (name, p, g) in every_glass() {
            for (under_name, under) in under_the_glass(&p) {
                let on = over(g.fill, g.alpha, under);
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

    #[test]
    fn the_glass_has_no_color() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let g = Glass::of(scheme);
            let Rgb(r, gr, b) = g.fill;
            let spread = r.max(gr).max(b) - r.min(gr).min(b);
            assert!(spread <= 8, "{scheme:?}: the fill leans to a color");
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

    #[test]
    fn nothing_sharp_reads_through_the_glass() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let (p, g) = (Palette::of(scheme, false), Glass::of(scheme));
            let veiled = |under| over(p.frame, frame::DIALOG_VEIL, under);
            let end = g.fill;
            let (on_black, on_white) = (
                over(end, g.alpha, veiled(BLACK)),
                over(end, g.alpha, veiled(WHITE)),
            );
            assert!(on_white.0 - on_black.0 <= 2, "{scheme:?}: a dialog's");
            let bare = over(end, g.bare_alpha, WHITE).0 - over(end, g.bare_alpha, BLACK).0;
            assert!(bare <= 3, "{scheme:?}: a menu's lets {bare} through");
        }
    }

    #[test]
    fn the_opaque_glass_is_the_panel() {
        for (name, p) in every() {
            let g = Glass::opaque(&p);
            assert_eq!(g.fill, p.panel, "{name}");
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

    fn usual() -> [(&'static str, Palette); 2] {
        [
            ("light", Palette::of(Scheme::Light, false)),
            ("dark", Palette::of(Scheme::Dark, false)),
        ]
    }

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

    fn best_of(one: Rgb, other: Rgb, on: Rgb) -> Rgb {
        if contrast(one, on) >= contrast(other, on) {
            one
        } else {
            other
        }
    }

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
    fn a_heart_liked_stands_out_and_is_never_the_error() {
        for (name, p) in every() {
            assert_ne!(p.liked, p.error, "{name}");
            for (what, on) in [("panel", p.panel), ("frame", p.frame)] {
                let ratio = contrast(p.liked, on);
                assert!(
                    ratio >= MARK,
                    "{name}: a liked heart on the {what} is {ratio:.2}:1"
                );
            }
        }
        let ratio = contrast(media::LIKED, media::STAGE);
        assert!(
            ratio >= MARK,
            "a liked heart on a video's stage is {ratio:.2}:1"
        );
    }

    #[test]
    fn the_media_screens_words_read_on_their_dark_stage() {
        for (what, text, on) in [
            ("ink on the stage", media::INK, media::STAGE),
            ("ink on a surface", media::INK, media::SURFACE),
            ("subtle on the stage", media::SUBTLE, media::STAGE),
            ("subtle on a surface", media::SUBTLE, media::SURFACE),
            (
                "ink on a control",
                media::INK,
                over(media::INK, media::CONTROL_HOVER, media::SURFACE),
            ),
        ] {
            let ratio = contrast(text, on);
            assert!(ratio >= TEXT, "{what} is {ratio:.2}:1");
        }
    }

    #[test]
    fn a_hovered_control_stands_apart_from_the_panel_in_every_theme() {
        for (name, p) in every() {
            assert_ne!(p.hover, p.panel, "{name}: no hover shows on the panel");
            let ratio = contrast(p.text, p.hover);
            assert!(ratio >= TEXT, "{name}: text on a hover is {ratio:.2}:1");
        }
    }

    #[test]
    fn a_disabled_control_is_still_legible() {
        for (name, p) in every() {
            let ratio = contrast(p.disabled_text, p.disabled_fill);
            assert!(ratio >= MARK, "{name}: disabled text is {ratio:.2}:1");
        }
    }
}
