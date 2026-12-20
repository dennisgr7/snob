use std::borrow::Cow;

pub const MONO: &str = "IBM Plex Mono";

pub const SANS: &str = "Inter";

pub fn all() -> Vec<Cow<'static, [u8]>> {
    macro_rules! font {
        ($name:literal) => {
            Cow::Borrowed(include_bytes!(concat!("../../assets/fonts/", $name)).as_slice())
        };
    }
    vec![
        font!("IBMPlexMono-Regular.ttf"),
        font!("IBMPlexMono-BoldItalic.ttf"),
        font!("Inter-Regular.ttf"),
        font!("Inter-Medium.ttf"),
        font!("Inter-SemiBold.ttf"),
        font!("Inter-Bold.ttf"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_built_in_is_a_font_file() {
        let fonts = all();
        assert_eq!(fonts.len(), 6);
        for font in fonts {
            assert_eq!(font[..4], [0, 1, 0, 0]);
            assert!(font.len() > 100_000);
        }
    }
}
