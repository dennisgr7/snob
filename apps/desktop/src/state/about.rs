//! What the settings say of snob itself and of whose work it carries: where
//! its repository and its developer are, and the projects it ships or is
//! built on, each with its license and its address ([`Credit`]). **Nothing
//! here is fetched**: the developer's picture is a file of the app, and an
//! address is only ever handed to the person's browser
//! ([`opens`], which `system::opens` allows beside Instagram's).
//!
//! **The list is short on purpose**: what is kept in the repository or
//! shipped beside the program (`CREDITS.md`), what the window is drawn
//! with, and the database inside the program. The Rust crates snob is built
//! from are named by `Cargo.lock`; [`CREDITS`] is the way to the whole
//! page.

/// snob's repository.
pub const REPO: &str = "https://github.com/dennisgr7/snob";

/// Who develops snob, as GitHub names them and as the settings do.
pub const PROFILE: &str = "https://github.com/dennisgr7";
pub const DEVELOPER: &str = "Dennis";

/// The page that thanks every project snob carries or follows.
pub const CREDITS: &str = "https://github.com/dennisgr7/snob/blob/main/CREDITS.md";

/// The license snob is under, as `LICENSE` names it.
pub const LICENSE: &str = "MIT License";

/// A project snob ships or is built on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Credit {
    Gpui,
    GpuiKit,
    Ffmpeg,
    Dav1d,
    Sqlite,
    Inter,
    Plex,
    LobeIcons,
    Chromium,
}

impl Credit {
    /// Each of them, in the order the settings list them.
    pub const ALL: [Self; 9] = [
        Self::Gpui,
        Self::GpuiKit,
        Self::Ffmpeg,
        Self::Dav1d,
        Self::Sqlite,
        Self::Inter,
        Self::Plex,
        Self::LobeIcons,
        Self::Chromium,
    ];

    /// What it is called, in every language.
    pub fn name(self) -> &'static str {
        match self {
            Self::Gpui => "GPUI",
            Self::GpuiKit => "GPUI Kit",
            Self::Ffmpeg => "FFmpeg",
            Self::Dav1d => "dav1d",
            Self::Sqlite => "SQLite",
            Self::Inter => "Inter",
            Self::Plex => "IBM Plex",
            Self::LobeIcons => "lobe-icons",
            Self::Chromium => "Chromium",
        }
    }

    /// Whose it is, as the project names itself.
    pub fn by(self) -> &'static str {
        match self {
            Self::Gpui => "Zed Industries",
            Self::GpuiKit => "Longbridge",
            Self::Ffmpeg => "The FFmpeg developers",
            Self::Dav1d => "VideoLAN and dav1d authors",
            Self::Sqlite => "The SQLite authors",
            Self::Inter => "The Inter Project Authors",
            Self::Plex => "IBM",
            Self::LobeIcons => "LobeHub",
            Self::Chromium => "The Chromium Authors",
        }
    }

    /// The license snob has it under.
    pub fn license(self) -> &'static str {
        match self {
            Self::Gpui | Self::GpuiKit => "Apache License 2.0",
            Self::Ffmpeg => "GNU LGPL 2.1",
            Self::Dav1d => "BSD 2-Clause License",
            Self::Sqlite => "Public domain",
            Self::Inter | Self::Plex => "SIL Open Font License 1.1",
            Self::LobeIcons => "MIT License",
            Self::Chromium => "BSD 3-Clause License",
        }
    }

    /// Whether it is under no license at all, which is said in the
    /// person's language where a license is named as it names itself.
    pub fn in_the_public_domain(self) -> bool {
        self == Self::Sqlite
    }

    /// Where the project is.
    pub fn address(self) -> &'static str {
        match self {
            Self::Gpui => "https://www.gpui.rs/",
            Self::GpuiKit => "https://github.com/longbridge/gpui-kit",
            Self::Ffmpeg => "https://ffmpeg.org/",
            Self::Dav1d => "https://code.videolan.org/videolan/dav1d",
            Self::Sqlite => "https://www.sqlite.org/",
            Self::Inter => "https://github.com/rsms/inter",
            Self::Plex => "https://github.com/IBM/plex",
            Self::LobeIcons => "https://github.com/lobehub/lobe-icons",
            Self::Chromium => "https://www.chromium.org/",
        }
    }

    /// Its word in an id and in the message that says what snob uses it
    /// for (`credit-<word>`).
    pub fn word(self) -> &'static str {
        match self {
            Self::Gpui => "gpui",
            Self::GpuiKit => "gpui-kit",
            Self::Ffmpeg => "ffmpeg",
            Self::Dav1d => "dav1d",
            Self::Sqlite => "sqlite",
            Self::Inter => "inter",
            Self::Plex => "plex",
            Self::LobeIcons => "lobe-icons",
            Self::Chromium => "chromium",
        }
    }
}

/// Whether `url` is one of the addresses written here: the only ones off
/// Instagram the app hands to a browser.
pub fn opens(url: &str) -> bool {
    [REPO, PROFILE, CREDITS].contains(&url)
        || Credit::ALL.iter().any(|credit| credit.address() == url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_address_is_https_and_only_those_written_here_open() {
        let mut addresses = vec![REPO, PROFILE, CREDITS];
        addresses.extend(Credit::ALL.iter().map(|credit| credit.address()));
        for address in &addresses {
            assert!(address.starts_with("https://"), "{address}");
            assert!(opens(address), "{address}");
        }
        for other in [
            "https://github.com/",
            "https://github.com/dennisgr7/snob/issues",
            "https://github.com/dennisgr7/",
            "http://ffmpeg.org/",
            "https://ffmpeg.org/download.html",
            "",
        ] {
            assert!(!opens(other), "{other}");
        }
    }

    #[test]
    fn every_credit_has_its_own_name_word_and_address() {
        for (at, credit) in Credit::ALL.iter().enumerate() {
            assert!(!credit.by().is_empty() && !credit.license().is_empty());
            for other in &Credit::ALL[at + 1..] {
                assert_ne!(credit.name(), other.name());
                assert_ne!(credit.word(), other.word());
                assert_ne!(credit.address(), other.address());
            }
        }
    }
}
