use super::tokens::{Glass, Palette, Rgb, Scheme, Veiled};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub surface: Surfaces,
    pub edge: Edges,
    pub ink: Inks,
    pub fill: Fills,
    pub accent: Accents,
    pub status: Statuses,
    pub focus: Focus,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surfaces {
    pub panel: Rgb,
    pub frame: Rgb,
    pub floating: Glass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edges {
    pub quiet: Rgb,
    pub control: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inks {
    pub primary: Rgb,
    pub secondary: Rgb,
    pub disabled: Rgb,
    pub on_accent: Rgb,
    pub emphasis: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fills {
    pub hover: Veiled,
    pub press: Veiled,
    pub selected: Veiled,
    pub waiting: Veiled,
    pub disabled: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accents {
    pub solid: Rgb,
    pub mark: Rgb,
    pub soft: Veiled,
    pub chosen: Veiled,
    pub chosen_hover: Veiled,
    pub selection: Veiled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statuses {
    pub error: Rgb,
    pub liked: Rgb,
    pub verified: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focus {
    pub outer: Rgb,
    pub inner: Rgb,
}

impl Theme {
    pub const fn of(scheme: Scheme, more_contrast: bool, translucent: bool) -> Self {
        let p = Palette::of(scheme, more_contrast);
        let floating = if translucent {
            Glass::of(scheme)
        } else {
            Glass::opaque(&p)
        };
        let fill = if translucent {
            Fills {
                hover: p.text.at(6),
                press: p.text.at(12),
                selected: p.text.at(6),
                waiting: p.text.at(7),
                disabled: p.disabled_fill,
            }
        } else {
            Fills {
                hover: p.hover.at(100),
                press: p.text.at(10),
                selected: p.hover.at(100),
                waiting: p.hover.at(100),
                disabled: p.disabled_fill,
            }
        };
        let (soft, chosen, chosen_hover) = match scheme {
            Scheme::Light => (12, 10, 16),
            Scheme::Dark => (24, 20, 26),
        };
        Self {
            surface: Surfaces {
                panel: p.panel,
                frame: p.frame,
                floating,
            },
            edge: Edges {
                quiet: p.line,
                control: p.control_line,
            },
            ink: Inks {
                primary: p.text,
                secondary: p.secondary,
                disabled: p.disabled_text,
                on_accent: p.on_accent,
                emphasis: p.emphasis,
            },
            fill,
            accent: Accents {
                solid: p.accent,
                mark: p.underline,
                soft: p.accent.at(soft),
                chosen: p.accent.at(chosen),
                chosen_hover: p.accent.at(chosen_hover),
                selection: p.accent.at(35),
            },
            status: Statuses {
                error: p.error,
                liked: p.liked,
                verified: p.verified,
            },
            focus: Focus {
                outer: p.accent,
                inner: p.focus_inner,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::tokens::contrast;

    const TEXT: f64 = 4.5;

    fn every() -> Vec<(String, Theme)> {
        let mut themes = Vec::new();
        for scheme in [Scheme::Light, Scheme::Dark] {
            for (what, more_contrast, translucent) in [
                ("usual", false, true),
                ("reduced transparency", false, false),
                ("more contrast", true, false),
            ] {
                themes.push((
                    format!("{scheme:?}, {what}"),
                    Theme::of(scheme, more_contrast, translucent),
                ));
            }
        }
        themes
    }

    #[test]
    fn every_text_reads_on_every_fill() {
        for (name, t) in every() {
            for (what, fill) in [
                ("hover", t.fill.hover),
                ("press", t.fill.press),
                ("selected", t.fill.selected),
                ("waiting", t.fill.waiting),
                ("accent, soft", t.accent.soft),
                ("accent, chosen", t.accent.chosen),
                ("accent, chosen and hovered", t.accent.chosen_hover),
            ] {
                let on = fill.over(t.surface.panel);
                for (text, ink) in [("text", t.ink.primary), ("secondary", t.ink.secondary)] {
                    let ratio = contrast(ink, on);
                    assert!(ratio >= TEXT, "{name}: {text} on {what} is {ratio:.2}:1");
                }
            }
        }
    }

    #[test]
    fn every_fill_shows_on_the_panel() {
        for (name, t) in every() {
            for (what, fill) in [
                ("hover", t.fill.hover),
                ("press", t.fill.press),
                ("selected", t.fill.selected),
                ("waiting", t.fill.waiting),
                ("accent, chosen", t.accent.chosen),
            ] {
                assert_ne!(
                    fill.over(t.surface.panel),
                    t.surface.panel,
                    "{name}: {what}"
                );
            }
            assert_ne!(t.accent.chosen, t.accent.chosen_hover, "{name}");
        }
    }

    #[test]
    fn a_wash_is_opaque_where_the_system_asks_for_no_transparency() {
        for (name, t) in every() {
            let opaque = t.surface.floating.alpha >= 1.0;
            for fill in [t.fill.hover, t.fill.selected, t.fill.waiting] {
                assert_eq!(fill.percent == 100, opaque, "{name}");
            }
        }
    }
}
