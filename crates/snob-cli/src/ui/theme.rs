use std::sync::OnceLock;

use ratatui::style::{Color, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Accent,
    Ok,
    Warn,
    Error,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Palette {
    Ansi,
    Brand,
}

const BRAND_ACCENT: (u8, u8, u8) = (0xf4, 0x72, 0xb6);

fn says_truecolor(var: impl Fn(&str) -> Option<String>) -> bool {
    if var("COLORTERM").is_some_and(|said| {
        said.eq_ignore_ascii_case("truecolor") || said.eq_ignore_ascii_case("24bit")
    }) {
        return true;
    }
    let multiplexed = var("TMUX").is_some() || var("STY").is_some();
    !multiplexed && var("WT_SESSION").is_some()
}

pub fn truecolor() -> bool {
    static SAYS: OnceLock<bool> = OnceLock::new();
    *SAYS.get_or_init(|| says_truecolor(|name| std::env::var(name).ok()))
}

fn palette_of(theme: Option<&str>, truecolor: bool) -> Palette {
    let brand = theme.is_some_and(|theme| theme.eq_ignore_ascii_case("brand"));
    if brand && truecolor {
        Palette::Brand
    } else {
        Palette::Ansi
    }
}

fn palette() -> Palette {
    static PALETTE: OnceLock<Palette> = OnceLock::new();
    *PALETTE.get_or_init(|| palette_of(std::env::var("SNOB_THEME").ok().as_deref(), truecolor()))
}

impl Role {
    pub fn style(self) -> Style {
        Style::new().fg(self.color_in(palette()))
    }

    fn color_in(self, palette: Palette) -> Color {
        match (self, palette) {
            (Role::Accent, Palette::Brand) => {
                Color::Rgb(BRAND_ACCENT.0, BRAND_ACCENT.1, BRAND_ACCENT.2)
            }
            (Role::Accent, Palette::Ansi) => Color::Magenta,
            (Role::Ok, _) => Color::Green,
            (Role::Warn, _) => Color::Yellow,
            (Role::Error, _) => Color::Red,
            (Role::Info, _) => Color::Cyan,
        }
    }

    pub fn console(self) -> console::Color {
        self.console_in(palette())
    }

    fn console_in(self, palette: Palette) -> console::Color {
        match (self, palette) {
            (Role::Accent, Palette::Brand) => {
                console::Color::TrueColor(BRAND_ACCENT.0, BRAND_ACCENT.1, BRAND_ACCENT.2)
            }
            (Role::Accent, Palette::Ansi) => console::Color::Magenta,
            (Role::Ok, _) => console::Color::Green,
            (Role::Warn, _) => console::Color::Yellow,
            (Role::Error, _) => console::Color::Red,
            (Role::Info, _) => console::Color::Cyan,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROLES: [Role; 5] = [Role::Accent, Role::Ok, Role::Warn, Role::Error, Role::Info];

    #[test]
    fn every_role_is_an_ansi_color_unless_the_brand_theme_was_asked_for() {
        for role in ROLES {
            assert!(
                matches!(
                    role.color_in(Palette::Ansi),
                    Color::Magenta | Color::Green | Color::Yellow | Color::Red | Color::Cyan
                ),
                "{role:?}"
            );
            assert!(
                !matches!(
                    role.console_in(Palette::Ansi),
                    console::Color::TrueColor(..) | console::Color::Color256(_)
                ),
                "{role:?}"
            );
        }
        assert_eq!(Role::Accent.color_in(Palette::Ansi), Color::Magenta);
    }

    #[test]
    fn the_brand_theme_draws_the_accent_alone_in_the_sites_pink() {
        assert_eq!(
            Role::Accent.color_in(Palette::Brand),
            Color::Rgb(0xf4, 0x72, 0xb6)
        );
        assert_eq!(
            Role::Accent.console_in(Palette::Brand),
            console::Color::TrueColor(0xf4, 0x72, 0xb6)
        );
        for role in [Role::Ok, Role::Warn, Role::Error, Role::Info] {
            assert_eq!(
                role.color_in(Palette::Brand),
                role.color_in(Palette::Ansi),
                "{role:?}"
            );
        }
    }

    #[test]
    fn the_brand_accent_needs_a_terminal_that_says_truecolor() {
        assert_eq!(palette_of(Some("brand"), true), Palette::Brand);
        assert_eq!(palette_of(Some("BRAND"), true), Palette::Brand);
        assert_eq!(palette_of(Some("brand"), false), Palette::Ansi);
        assert_eq!(palette_of(None, true), Palette::Ansi);
        assert_eq!(palette_of(Some("dark"), true), Palette::Ansi);
    }

    #[test]
    fn a_terminal_says_truecolor_with_colorterm_or_by_being_windows_terminal() {
        let says = |set: &[(&str, &str)]| {
            says_truecolor(|name| {
                set.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_string())
            })
        };
        assert!(says(&[("COLORTERM", "truecolor")]));
        assert!(says(&[("COLORTERM", "24BIT")]));
        assert!(!says(&[]));
        assert!(!says(&[("COLORTERM", "")]));
        assert!(!says(&[("COLORTERM", "256color")]));
        assert!(says(&[("WT_SESSION", "0a1b")]));
        assert!(!says(&[
            ("WT_SESSION", "0a1b"),
            ("TMUX", "/tmp/tmux-1/default,1,0")
        ]));
        assert!(!says(&[("WT_SESSION", "0a1b"), ("STY", "1.pts-0.host")]));
        assert!(says(&[
            ("WT_SESSION", "0a1b"),
            ("TMUX", "/tmp/tmux-1/default,1,0"),
            ("COLORTERM", "truecolor")
        ]));
    }

    #[test]
    fn a_printed_line_in_the_brand_accent_is_that_pink() {
        let styled = console::Style::new()
            .fg(Role::Accent.console_in(Palette::Brand))
            .force_styling(true)
            .apply_to("?")
            .to_string();
        assert!(styled.contains("38;2;244;114;182"), "{styled:?}");
    }
}
