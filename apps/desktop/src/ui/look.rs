use std::sync::Arc;

use gpui_kit::{
    App, Fill, Global, Hsla, Rems, Rgba, Styled, WindowBackgroundAppearance, px, rems, rgb,
};

use crate::i18n::{self, Texts};
use crate::state::prefs::{Appearance, ThemeChoice};
use crate::system::Settings;
use crate::theme::fonts::{MONO, SANS};
use crate::theme::motion::{self, Move};
use crate::theme::semantic::Theme;
use crate::theme::tokens::{Palette, Rgb, Scheme, Veiled, Words, shape};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    Opaque,
    Mica,
}

impl Backdrop {
    pub fn appearance(self) -> WindowBackgroundAppearance {
        match self {
            Self::Opaque => WindowBackgroundAppearance::Opaque,
            Self::Mica => WindowBackgroundAppearance::MicaAltBackdrop,
        }
    }
}

#[derive(Clone)]
pub struct Look {
    pub palette: Palette,
    pub theme: Theme,
    pub scheme: Scheme,
    pub settings: Settings,
    pub texts: Arc<Texts>,
    pub chosen: Appearance,
    pub testing: bool,
}

impl Global for Look {}

impl Look {
    pub fn of(settings: Settings, testing: bool) -> Self {
        Self::chosen(settings, Appearance::default(), testing)
    }

    pub fn chosen(settings: Settings, chosen: Appearance, testing: bool) -> Self {
        let dark = match chosen.theme {
            ThemeChoice::System => settings.dark,
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
        };
        let scheme = if dark { Scheme::Dark } else { Scheme::Light };
        let texts = match chosen.language.as_deref() {
            Some(tag) if i18n::speaks(tag) => Texts::of(tag),
            _ => Texts::of(&settings.locale),
        };
        Self {
            palette: Palette::of(scheme, settings.more_contrast),
            theme: Theme::of(scheme, settings.more_contrast, is_translucent(&settings)),
            scheme,
            texts: Arc::new(texts),
            settings,
            chosen,
            testing,
        }
    }

    pub fn now(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn tr(&self, id: &str) -> String {
        self.texts.tr(id)
    }

    pub fn tr_with(&self, id: &str, values: &[(&str, &str)]) -> String {
        self.texts.tr_with(id, values)
    }

    pub fn tr_count(&self, id: &'static str, count: u64, values: &[(&str, &str)]) -> String {
        self.texts.tr_count(id, count, values)
    }

    pub fn moved(&self, lasts: std::time::Duration, travels: f32, scales: f32) -> Move {
        motion::moved(self.settings.reduce_motion, lasts, travels, scales)
    }

    pub fn stagger(&self, at: usize) -> std::time::Duration {
        if self.settings.reduce_motion {
            std::time::Duration::ZERO
        } else {
            motion::stagger(at)
        }
    }

    pub fn translucent(&self) -> bool {
        is_translucent(&self.settings)
    }

    pub fn backdrop(&self) -> Backdrop {
        let systems_theme = (self.scheme == Scheme::Dark) == self.settings.dark;
        if self.settings.material && self.translucent() && systems_theme {
            Backdrop::Mica
        } else {
            Backdrop::Opaque
        }
    }
}

fn is_translucent(settings: &Settings) -> bool {
    !settings.reduce_transparency && !settings.more_contrast
}

const TEXT_SIZE: f32 = 16.0;

pub fn wear(look: Look, cx: &mut App) {
    let worn = look.theme;
    let theme = gpui_kit::component::Theme::global_mut(cx);
    theme.font_size = px(TEXT_SIZE * look.settings.text_scale());
    theme.font_family = SANS.into();
    theme.mono_font_family = MONO.into();
    theme.radius = px(shape::CONTROL_RADIUS);
    theme.radius_lg = px(shape::CARD_RADIUS);
    theme.background = worn.surface.panel.into();
    theme.foreground = worn.ink.primary.into();
    theme.muted = worn.surface.frame.into();
    theme.muted_foreground = worn.ink.disabled.into();
    theme.border = worn.edge.quiet.into();
    theme.input = worn.edge.control.into();
    theme.ring = worn.focus.outer.into();
    theme.caret = worn.ink.primary.into();
    theme.selection = worn.accent.selection.into();
    theme.primary = worn.accent.solid.into();
    theme.primary_foreground = worn.ink.on_accent.into();
    theme.popover = worn.surface.panel.into();
    theme.popover_foreground = worn.ink.primary.into();
    theme.tokens.popover = theme.colors.popover.into();
    theme.danger = worn.status.error.into();
    cx.set_reduce_motion(look.settings.reduce_motion);
    super::set_menus(&look, cx);
    cx.set_global(look);
    cx.refresh_windows();
}

pub fn color(rgb_: Rgb) -> Hsla {
    rgb(rgb_.as_hex()).into()
}

pub fn color_at(rgb_: Rgb, alpha: f32) -> Hsla {
    let Rgba { r, g, b, .. } = rgb(rgb_.as_hex());
    Rgba { r, g, b, a: alpha }.into()
}

impl From<Rgb> for Hsla {
    fn from(solid: Rgb) -> Self {
        color(solid)
    }
}

impl From<Veiled> for Hsla {
    fn from(veiled: Veiled) -> Self {
        color_at(veiled.color, veiled.alpha())
    }
}

impl From<Rgb> for Fill {
    fn from(solid: Rgb) -> Self {
        Hsla::from(solid).into()
    }
}

impl From<Veiled> for Fill {
    fn from(veiled: Veiled) -> Self {
        Hsla::from(veiled).into()
    }
}

pub fn sp(value: f32) -> Rems {
    rems(value / 16.0)
}

pub trait Worded: Styled + Sized {
    fn worded(self, words: Words) -> Self {
        let set = words.set();
        self.text_size(sp(set.size))
            .line_height(sp(set.line))
            .font_weight(set.weight)
    }
}

impl<E: Styled> Worded for E {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::tokens::space;

    #[test]
    fn the_look_follows_the_theme_the_contrast_and_the_language() {
        let look = Look::of(Settings::default(), false);
        assert_eq!(look.palette, Palette::of(Scheme::Light, false));
        assert_eq!(look.texts.language(), "en");
        assert!(look.translucent());

        let look = Look::of(
            Settings {
                dark: true,
                more_contrast: true,
                locale: "es-ES".into(),
                ..Settings::default()
            },
            true,
        );
        assert_eq!(look.palette, Palette::of(Scheme::Dark, true));
        assert_eq!(look.tr("start-title"), "Inicia sesi\u{f3}n para usar snob"); // i18n-allow
        assert!(!look.translucent(), "more contrast is no transparency");
        assert_eq!(look.theme, Theme::of(Scheme::Dark, true, false));
    }

    #[test]
    fn a_theme_chosen_holds_whatever_the_system_says_and_the_system_s_follows_it() {
        let system = |dark: bool, more_contrast: bool| Settings {
            dark,
            more_contrast,
            locale: "es-ES".into(),
            ..Settings::default()
        };
        let chose = |theme: ThemeChoice, language: Option<&str>| Appearance {
            theme,
            language: language.map(str::to_string),
        };
        let light = Look::chosen(system(true, false), chose(ThemeChoice::Light, None), false);
        assert_eq!(light.scheme, Scheme::Light);
        assert_eq!(light.palette, Palette::of(Scheme::Light, false));
        assert!(light.settings.dark, "what the system says is kept");
        let dark = Look::chosen(system(false, true), chose(ThemeChoice::Dark, None), false);
        assert_eq!(
            dark.palette,
            Palette::of(Scheme::Dark, true),
            "the contrast is the system's"
        );
        for dark in [false, true] {
            let followed =
                Look::chosen(system(dark, false), chose(ThemeChoice::System, None), false);
            assert_eq!(followed.settings.dark, followed.scheme == Scheme::Dark);
        }

        let english = Look::chosen(
            system(false, false),
            chose(ThemeChoice::System, Some("en")),
            false,
        );
        assert_eq!(english.texts.language(), "en");
        let unspoken = Look::chosen(
            system(false, false),
            chose(ThemeChoice::System, Some("fr")),
            false,
        );
        assert_eq!(
            unspoken.texts.language(),
            "es",
            "a language the app lacks is the system's"
        );
    }

    #[test]
    fn the_window_is_laid_on_the_material_only_where_it_reads() {
        let on = |material: bool,
                  more_contrast: bool,
                  reduce_transparency: bool,
                  dark: bool,
                  theme: ThemeChoice| {
            let settings = Settings {
                material,
                more_contrast,
                reduce_transparency,
                dark,
                ..Settings::default()
            };
            let chosen = Appearance {
                theme,
                language: None,
            };
            Look::chosen(settings, chosen, false).backdrop()
        };
        use ThemeChoice::{Dark, Light, System};
        for (material, contrast, clear, dark, theme, laid) in [
            (true, false, false, false, System, Backdrop::Mica),
            (true, false, false, true, System, Backdrop::Mica),
            (true, false, false, true, Dark, Backdrop::Mica),
            (true, false, false, false, Light, Backdrop::Mica),
            (false, false, false, false, System, Backdrop::Opaque),
            (true, true, false, false, System, Backdrop::Opaque),
            (true, false, true, true, System, Backdrop::Opaque),
            (true, false, false, false, Dark, Backdrop::Opaque),
            (true, false, false, true, Light, Backdrop::Opaque),
        ] {
            assert_eq!(
                on(material, contrast, clear, dark, theme),
                laid,
                "material {material}, contrast {contrast}, clear {clear}, dark {dark}, {theme:?}"
            );
        }
        assert_eq!(
            Backdrop::Mica.appearance(),
            WindowBackgroundAppearance::MicaAltBackdrop
        );
        assert_eq!(
            Backdrop::Opaque.appearance(),
            WindowBackgroundAppearance::Opaque
        );
    }

    #[test]
    fn a_measure_of_text_is_in_units_that_grow_with_it() {
        assert_eq!(sp(16.0), rems(1.0));
        assert_eq!(sp(12.0), rems(0.75));
        for (token, size) in [
            (space::HAIR, 2.0),
            (space::XS, 4.0),
            (space::SNUG, 6.0),
            (space::S, 8.0),
            (space::M, 12.0),
            (space::L, 16.0),
            (space::XL, 24.0),
            (space::XXL, 32.0),
        ] {
            assert_eq!(token, sp(size));
        }
    }

    #[test]
    fn a_theme_s_color_is_painted_as_the_palette_s_is() {
        let look = Look::of(Settings::default(), false);
        let (palette, theme) = (look.palette, look.theme);
        assert_eq!(Hsla::from(theme.ink.primary), color(palette.text));
        assert_eq!(Hsla::from(theme.fill.hover), color_at(palette.text, 0.06));
        assert_eq!(
            Hsla::from(theme.accent.chosen),
            color_at(palette.accent, 0.1)
        );
        assert_eq!(
            Hsla::from(theme.accent.chosen_hover),
            color_at(palette.accent, 0.16)
        );
    }
}
