//! The machine snob runs on, as `snob_core::telemetry::Machine` says it:
//! the system and its version, the Linux distribution, the architecture,
//! cores and memory, a container, where the person sits, and the letters of
//! the system's language and region. **Nothing that names the machine or
//! the person is read**: no host name, user name, address or serial.

use snob_core::telemetry::{Arch, Distro, Machine, Os, Ram, Seat, Tag};

/// This machine, read now. Whatever the system does not say is zero,
/// `unknown` or not known.
pub fn machine() -> Machine {
    let (os_major, os_minor, os_build) = os_version();
    let (lang, region) = snob_ig::client_hints::system_locale()
        .as_deref()
        .map_or((Tag::UNKNOWN, Tag::UNKNOWN), language_and_region);
    Machine {
        os: os(),
        os_major,
        os_minor,
        os_build,
        distro: distro(),
        arch: arch(),
        cores: std::thread::available_parallelism()
            .map_or(0, |cores| u16::try_from(cores.get()).unwrap_or(u16::MAX)),
        ram: ram_bytes().map_or(Ram::Unknown, Ram::of_bytes),
        container: container(),
        seat: match super::seat::Seat::here().window {
            super::seat::Window::Seen => Seat::Seen,
            super::seat::Window::Elsewhere => Seat::Elsewhere,
            super::seat::Window::Nowhere => Seat::Nowhere,
        },
        lang,
        region,
    }
}

fn os() -> Os {
    if cfg!(target_os = "linux") {
        Os::Linux
    } else if cfg!(target_os = "macos") {
        Os::Macos
    } else if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "freebsd") {
        Os::Freebsd
    } else {
        Os::Other
    }
}

fn arch() -> Arch {
    if cfg!(target_arch = "x86_64") {
        Arch::Amd64
    } else if cfg!(target_arch = "aarch64") {
        Arch::Arm64
    } else if cfg!(target_arch = "x86") {
        Arch::X86
    } else if cfg!(target_arch = "arm") {
        Arch::Arm
    } else if cfg!(target_arch = "riscv64") {
        Arch::Riscv64
    } else {
        Arch::Other
    }
}

/// The two letters of the language and of the region out of a locale as
/// the system names it (`es_ES.UTF-8`, `es-ES`); each not known when it is
/// not two letters.
fn language_and_region(locale: &str) -> (Tag, Tag) {
    let tag = locale.split(['.', '@']).next().unwrap_or("");
    let mut parts = tag.split(['_', '-']);
    let lang = parts.next().and_then(Tag::of).unwrap_or(Tag::UNKNOWN);
    let region = parts.next().and_then(Tag::of).unwrap_or(Tag::UNKNOWN);
    (lang, region)
}

/// The leading numbers of a version (`6.18.60+rpt`, `14.1-RELEASE`,
/// `14.5`), each zero when it is not there. Windows says its version in
/// numbers, so only its tests read one there.
#[cfg(any(not(windows), test))]
fn numbers_of(version: &str) -> (u16, u16, u32) {
    let mut parts = version.split(['.', '-', '+', '_', ' ']).map(|part| {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u32>().ok()
    });
    let major = parts.next().flatten().unwrap_or(0);
    let minor = parts.next().flatten().unwrap_or(0);
    let build = parts.next().flatten().unwrap_or(0);
    (
        u16::try_from(major).unwrap_or(u16::MAX),
        u16::try_from(minor).unwrap_or(u16::MAX),
        build,
    )
}

/// The `ID=` of an `os-release` file's text.
fn distro_of(os_release: &str) -> Distro {
    os_release
        .lines()
        .find_map(|line| line.strip_prefix("ID="))
        .map(|id| id.trim().trim_matches(['"', '\'']))
        .map_or(Distro::Unknown, |id| {
            Distro::parse(id).unwrap_or(Distro::Other)
        })
}

#[cfg(target_os = "linux")]
fn distro() -> Distro {
    ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|file| std::fs::read_to_string(file).ok())
        .map_or(Distro::Unknown, |text| distro_of(&text))
}

#[cfg(not(target_os = "linux"))]
fn distro() -> Distro {
    let _ = distro_of;
    Distro::NotLinux
}

#[cfg(target_os = "linux")]
fn container() -> bool {
    std::path::Path::new("/.dockerenv").exists()
        || std::path::Path::new("/run/.containerenv").exists()
}

#[cfg(not(target_os = "linux"))]
fn container() -> bool {
    false
}

/// The kernel's release, from `uname`.
#[cfg(all(unix, not(target_os = "macos")))]
fn os_version() -> (u16, u16, u32) {
    // SAFETY: `utsname` is plain C data, for which all zeroes is a valid
    // value.
    let mut name: libc::utsname = unsafe { std::mem::zeroed() };
    // SAFETY: `name` is a valid, writable `utsname` that `uname` fills.
    if unsafe { libc::uname(&mut name) } != 0 {
        return (0, 0, 0);
    }
    // SAFETY: `uname` wrote a NUL-terminated string into `release`, which
    // lives as long as `name`.
    let release = unsafe { std::ffi::CStr::from_ptr(name.release.as_ptr()) };
    numbers_of(&release.to_string_lossy())
}

/// The product's version (`14.5`), not Darwin's.
#[cfg(target_os = "macos")]
fn os_version() -> (u16, u16, u32) {
    let mut buffer = [0u8; 32];
    let mut length = buffer.len();
    // SAFETY: the name is NUL-terminated, `buffer` is writable for `length`
    // bytes, and `length` says so; no new value is set.
    let read = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return (0, 0, 0);
    }
    let text = &buffer[..length.min(buffer.len())];
    let text = text.split(|byte| *byte == 0).next().unwrap_or(&[]);
    numbers_of(&String::from_utf8_lossy(text))
}

/// The version Windows says of itself, not the one it tells a program with
/// no manifest (`GetVersionExW` says 6.2 to those).
#[cfg(windows)]
fn os_version() -> (u16, u16, u32) {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..OSVERSIONINFOW::default()
    };
    // SAFETY: `info` is a valid `OSVERSIONINFOW` whose size field says so,
    // which `RtlGetVersion` fills and never keeps.
    if unsafe { RtlGetVersion(&mut info) } != 0 {
        return (0, 0, 0);
    }
    (
        u16::try_from(info.dwMajorVersion).unwrap_or(u16::MAX),
        u16::try_from(info.dwMinorVersion).unwrap_or(u16::MAX),
        info.dwBuildNumber,
    )
}

#[cfg(not(any(unix, windows)))]
fn os_version() -> (u16, u16, u32) {
    let _ = numbers_of;
    (0, 0, 0)
}

/// `MemTotal` of `/proc/meminfo`, in kB.
#[cfg(target_os = "linux")]
fn ram_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kb.checked_mul(1024)
}

#[cfg(any(target_os = "macos", target_os = "freebsd"))]
fn ram_bytes() -> Option<u64> {
    let name = if cfg!(target_os = "macos") {
        c"hw.memsize"
    } else {
        c"hw.physmem"
    };
    let mut bytes: u64 = 0;
    let mut length = std::mem::size_of::<u64>();
    // SAFETY: the name is NUL-terminated, `bytes` is writable for `length`
    // bytes, and `length` says so; no new value is set.
    let read = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut bytes).cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    (read == 0 && length == std::mem::size_of::<u64>()).then_some(bytes)
}

#[cfg(windows)]
fn ram_bytes() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` is a valid `MEMORYSTATUSEX` whose length field says
    // so, which `GlobalMemoryStatusEx` fills and never keeps.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.ullTotalPhys)
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "freebsd",
    windows
)))]
fn ram_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something is read on the machine the tests run on, and each part
    /// that cannot hold text is a closed set or a number by its type.
    #[test]
    fn this_machine_is_read() {
        let machine = machine();
        assert!(machine.cores > 0);
        assert_eq!(machine.os, os());
        assert_eq!(machine.arch, arch());
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert_ne!(machine.ram, Ram::Unknown);
            assert!(machine.os_major > 0, "{machine:?}");
        }
        if cfg!(target_os = "linux") {
            assert_ne!(machine.distro, Distro::NotLinux);
        }
    }

    #[test]
    fn a_locale_gives_its_two_letters_and_nothing_more() {
        let tag = |text| Tag::of(text).unwrap();
        assert_eq!(language_and_region("es_ES.UTF-8"), (tag("es"), tag("ES")));
        assert_eq!(language_and_region("en-US"), (tag("en"), tag("US")));
        assert_eq!(language_and_region("de"), (tag("de"), Tag::UNKNOWN));
        assert_eq!(language_and_region("C"), (Tag::UNKNOWN, Tag::UNKNOWN));
        assert_eq!(
            language_and_region("zh-Hant-TW"),
            (tag("zh"), Tag::UNKNOWN),
            "a script is not a region"
        );
        assert_eq!(language_and_region("sr_RS@latin"), (tag("sr"), tag("RS")));
    }

    #[test]
    fn a_version_gives_its_leading_numbers() {
        assert_eq!(numbers_of("6.18.60+rpt-rpi-2712"), (6, 18, 60));
        assert_eq!(numbers_of("14.1-RELEASE"), (14, 1, 0));
        assert_eq!(numbers_of("14.5"), (14, 5, 0));
        assert_eq!(numbers_of("weird"), (0, 0, 0));
    }

    #[test]
    fn a_distribution_is_its_id() {
        assert_eq!(
            distro_of("NAME=\"Debian GNU/Linux\"\nID=debian\n"),
            Distro::Debian
        );
        assert_eq!(
            distro_of("ID=\"opensuse-tumbleweed\"\n"),
            Distro::OpensuseTumbleweed
        );
        assert_eq!(distro_of("ID=someday\n"), Distro::Other);
        assert_eq!(distro_of("NAME=x\n"), Distro::Unknown);
    }
}
