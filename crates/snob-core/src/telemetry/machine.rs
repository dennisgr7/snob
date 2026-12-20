use super::anon::anonymous;
use super::closed::closed;

anonymous! {
    pub struct Machine {
        pub os: Os,
        pub os_major: u16,
        pub os_minor: u16,
        pub os_build: u32,
        pub distro: Distro,
        pub arch: Arch,
        pub cores: u16,
        pub ram: Ram,
        pub container: bool,
        pub seat: Seat,
        pub lang: Tag,
        pub region: Tag,
    }
}

closed! {
    pub enum Os {
        Linux = "linux",
        Macos = "macos",
        Windows = "windows",
        Freebsd = "freebsd",
        Other = "other",
    }
}

closed! {
    pub enum Distro {
        NotLinux = "not_linux",
        Debian = "debian",
        Ubuntu = "ubuntu",
        Raspbian = "raspbian",
        Linuxmint = "linuxmint",
        Pop = "pop",
        Elementary = "elementary",
        Fedora = "fedora",
        Rhel = "rhel",
        Centos = "centos",
        Rocky = "rocky",
        Almalinux = "almalinux",
        Arch = "arch",
        Manjaro = "manjaro",
        Endeavouros = "endeavouros",
        OpensuseLeap = "opensuse-leap",
        OpensuseTumbleweed = "opensuse-tumbleweed",
        Alpine = "alpine",
        Nixos = "nixos",
        Gentoo = "gentoo",
        Void = "void",
        Other = "other",
        Unknown = "unknown",
    }
}

closed! {
    pub enum Arch {
        Amd64 = "x86_64",
        Arm64 = "aarch64",
        X86 = "x86",
        Arm = "arm",
        Riscv64 = "riscv64",
        Other = "other",
    }
}

closed! {
    pub enum Seat {
        Seen = "seen",
        Elsewhere = "elsewhere",
        Nowhere = "nowhere",
    }
}

closed! {
    pub enum Ram {
        Under4 = "under_4",
        To8 = "to_8",
        To16 = "to_16",
        To32 = "to_32",
        Over32 = "over_32",
        Unknown = "unknown",
    }
}

impl Ram {
    pub fn of_bytes(bytes: u64) -> Ram {
        const GIB: u64 = 1 << 30;
        match bytes {
            b if b < 4 * GIB => Ram::Under4,
            b if b <= 8 * GIB => Ram::To8,
            b if b <= 16 * GIB => Ram::To16,
            b if b <= 32 * GIB => Ram::To32,
            _ => Ram::Over32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Tag(u16);

impl Tag {
    pub const UNKNOWN: Tag = Tag(0);

    pub fn of(text: &str) -> Option<Tag> {
        match text.as_bytes() {
            [a, b] if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() => {
                Some(Tag(u16::from_be_bytes([*a, *b])))
            }
            _ => None,
        }
    }

    pub fn is_known(self) -> bool {
        self != Tag::UNKNOWN
    }
}

impl serde::Serialize for Tag {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.is_known() {
            return serializer.serialize_none();
        }
        let letters = self.0.to_be_bytes();
        match std::str::from_utf8(&letters) {
            Ok(text) => serializer.serialize_str(text),
            Err(_) => serializer.serialize_none(),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Tag {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_option(Letters)
    }
}

struct Letters;

impl<'de> serde::de::Visitor<'de> for Letters {
    type Value = Tag;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("two ASCII letters or null")
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Tag, E> {
        Ok(Tag::UNKNOWN)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Tag, E> {
        Ok(Tag::UNKNOWN)
    }

    fn visit_some<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Tag, D::Error> {
        deserializer.deserialize_str(self)
    }

    fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Tag, E> {
        Ok(Tag::of(text).unwrap_or(Tag::UNKNOWN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_two_ascii_letters_and_nothing_else() {
        assert!(Tag::of("es").is_some());
        assert!(Tag::of("ES").is_some());
        assert_ne!(Tag::of("es"), Tag::of("ES"));
        for refused in [
            "",
            "e",
            "esp",
            "e1",
            "12",
            "\u{e9}s",
            "\u{3b1}\u{3b2}",
            "e-",
            " es",
            "es_ES",
            "dennis",
        ] {
            assert_eq!(Tag::of(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn a_tag_is_written_as_its_letters_and_read_back() {
        let es = Tag::of("es").unwrap();
        assert_eq!(serde_json::to_string(&es).unwrap(), "\"es\"");
        assert_eq!(serde_json::from_str::<Tag>("\"es\"").unwrap(), es);
        assert_eq!(serde_json::to_string(&Tag::UNKNOWN).unwrap(), "null");
        assert_eq!(serde_json::from_str::<Tag>("null").unwrap(), Tag::UNKNOWN);
        assert_eq!(
            serde_json::from_str::<Tag>("\"spain\"").unwrap(),
            Tag::UNKNOWN
        );
    }

    #[test]
    fn memory_falls_in_its_bucket() {
        const GIB: u64 = 1 << 30;
        assert_eq!(Ram::of_bytes(2 * GIB), Ram::Under4);
        assert_eq!(Ram::of_bytes(4 * GIB), Ram::To8);
        assert_eq!(Ram::of_bytes(8 * GIB), Ram::To8);
        assert_eq!(Ram::of_bytes(16 * GIB), Ram::To16);
        assert_eq!(Ram::of_bytes(31 * GIB), Ram::To32);
        assert_eq!(Ram::of_bytes(64 * GIB), Ram::Over32);
    }
}
