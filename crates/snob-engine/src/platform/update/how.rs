use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use super::REPO;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    Homebrew { brew: PathBuf },
    Scoop { scoop: PathBuf },
    Winget,
    Cargo { cargo: PathBuf },
    Deb,
    Script,
    Installer,
    Bundle,
    Dev,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
    Itself,
    Manager,
    ByHand,
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(&'static str, &'static str)>,
}

impl Step {
    fn of(program: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(OsString::from).collect(),
            env: Vec::new(),
        }
    }

    fn with_env(mut self, name: &'static str, value: &'static str) -> Self {
        self.env.push((name, value));
        self
    }
}

const FORMULA: &str = "dennisgr7/snob/snob";
const WINGET_ID: &str = "dennisgr7.snob";
const BUNDLE_ID: &str = "dev.dennisgr7.snob";
pub(crate) const UNINSTALLER: &str = "unins000.exe";

impl Method {
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Method::Homebrew { .. } => "homebrew",
            Method::Scoop { .. } => "scoop",
            Method::Winget => "winget",
            Method::Cargo { .. } => "cargo",
            Method::Deb => "deb",
            Method::Script => "script",
            Method::Installer => "installer",
            Method::Bundle => "bundle",
            Method::Dev => "dev",
            Method::Unknown => "unknown",
        }
    }

    pub fn applies(&self) -> Applies {
        match self {
            Method::Script | Method::Installer => Applies::Itself,
            Method::Homebrew { .. }
            | Method::Scoop { .. }
            | Method::Winget
            | Method::Cargo { .. } => Applies::Manager,
            Method::Deb | Method::Bundle => Applies::ByHand,
            Method::Dev | Method::Unknown => Applies::Never,
        }
    }

    pub fn prefetch(&self) -> Vec<Step> {
        match self {
            Method::Homebrew { brew } => vec![
                Step::of(brew, &["update", "--quiet"]),
                Step::of(brew, &["fetch", "--quiet", "--formula", FORMULA]),
            ],
            Method::Scoop { scoop } => vec![
                Step::of(scoop, &["update"]),
                Step::of(scoop, &["download", "snob"]),
            ],
            _ => Vec::new(),
        }
    }

    pub fn apply(&self, version: &str) -> Vec<Step> {
        match self {
            Method::Homebrew { brew } => vec![
                Step::of(brew, &["upgrade", "--quiet", "--formula", FORMULA])
                    .with_env("HOMEBREW_NO_AUTO_UPDATE", "1"),
            ],
            Method::Scoop { scoop } => vec![Step::of(scoop, &["update", "snob"])],
            Method::Winget => vec![Step::of(
                "winget",
                &[
                    "upgrade",
                    "--id",
                    WINGET_ID,
                    "--exact",
                    "--silent",
                    "--disable-interactivity",
                    "--accept-source-agreements",
                    "--accept-package-agreements",
                ],
            )],
            Method::Cargo { cargo } => {
                let git = format!("https://github.com/{REPO}");
                let tag = format!("v{version}");
                vec![Step::of(
                    cargo,
                    &[
                        "install", "--locked", "--git", &git, "--tag", &tag, "snob-cli",
                    ],
                )]
            }
            Method::Deb
            | Method::Script
            | Method::Installer
            | Method::Bundle
            | Method::Dev
            | Method::Unknown => Vec::new(),
        }
    }

    pub fn missing(&self, real: &Path, version: &str) -> Option<String> {
        let (versions, manager, offers) = match self {
            Method::Homebrew { .. } => (ancestor(real, 3)?, "Homebrew", "formula"),
            Method::Scoop { .. } => (ancestor(real, 2)?, "Scoop", "bucket"),
            _ => return None,
        };
        let entries = std::fs::read_dir(versions).ok()?;
        let landed = entries.flatten().any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name == version
                || name
                    .strip_prefix(version)
                    .is_some_and(|rest| rest.starts_with('_'))
        });
        (!landed).then(|| {
            format!(
                "{manager} does not offer snob {version} yet; its {offers} is updated \
                 shortly after each release"
            )
        })
    }

    pub fn by_hand(&self, deb: Option<&Path>) -> Option<String> {
        Some(match self {
            Method::Homebrew { .. } => "brew upgrade snob".to_string(),
            Method::Scoop { .. } => "scoop update snob".to_string(),
            Method::Winget => format!("winget upgrade --id {WINGET_ID}"),
            Method::Cargo { .. } => {
                format!("cargo install --locked --git https://github.com/{REPO} snob-cli")
            }
            Method::Deb => match deb {
                Some(deb) => format!("sudo apt install {}", deb.display()),
                None => "snob update".to_string(),
            },
            Method::Script | Method::Installer => "snob update".to_string(),
            Method::Bundle => format!("open https://github.com/{REPO}/releases/latest"),
            Method::Dev | Method::Unknown => return None,
        })
    }
}

pub(crate) trait Look {
    fn read(&self, path: &Path) -> Option<String>;
    fn exists(&self, path: &Path) -> bool;
    fn writable(&self, dir: &Path) -> bool;
}

pub(crate) struct System;

impl Look for System {
    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    #[cfg(unix)]
    fn writable(&self, dir: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(dir) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: a NUL-terminated path that outlives the call.
        unsafe { libc::access(dir.as_ptr(), libc::W_OK) == 0 }
    }

    #[cfg(windows)]
    fn writable(&self, dir: &Path) -> bool {
        ["LOCALAPPDATA", "USERPROFILE"]
            .into_iter()
            .filter_map(std::env::var_os)
            .any(|home| inside(dir, Path::new(&home)))
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn inside(path: &Path, dir: &Path) -> bool {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
    let (path, dir) = (lower(path), lower(dir));
    let dir = dir.trim_end_matches('\\');
    path == dir || path.starts_with(&format!("{dir}\\"))
}

pub(crate) fn detect(real: &Path, look: &dyn Look) -> Method {
    let names: Vec<String> = real
        .components()
        .filter_map(|c| match c {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let name = |i: usize| names.get(i).map(String::as_str);
    let n = names.len();
    let dir = real.parent().unwrap_or(real);

    if a_build(real) {
        return Method::Dev;
    }

    if n >= 4
        && name(n - 4).is_some_and(|app| app.ends_with(".app"))
        && name(n - 3) == Some("Contents")
        && name(n - 2) == Some("MacOS")
        && let Some(contents) = ancestor(real, 2)
        && look
            .read(&contents.join("Info.plist"))
            .is_some_and(|plist| plist.contains(&format!("<string>{BUNDLE_ID}</string>")))
    {
        return Method::Bundle;
    }

    if n >= 5
        && name(n - 5) == Some("Cellar")
        && name(n - 4) == Some("snob")
        && name(n - 2) == Some("bin")
        && let Some(prefix) = ancestor(real, 5)
    {
        let brew = prefix.join("bin").join("brew");
        let brew = if look.exists(&brew) {
            brew
        } else {
            PathBuf::from("brew")
        };
        return Method::Homebrew { brew };
    }

    if n >= 4
        && name(n - 4) == Some("apps")
        && name(n - 3) == Some("snob")
        && let Some(root) = ancestor(real, 4)
    {
        return Method::Scoop {
            scoop: root.join("shims").join("scoop.cmd"),
        };
    }

    let winget_package = |i: usize| {
        name(i).is_some_and(|package| package.starts_with(&format!("{WINGET_ID}_")))
            && i > 0
            && name(i - 1) == Some("Packages")
    };
    if (1..n).any(winget_package) {
        return Method::Winget;
    }

    if dir.file_name().is_some_and(|bin| bin == "bin")
        && let Some(root) = dir.parent()
        && look
            .read(&root.join(".crates2.json"))
            .is_some_and(|installed| installed.contains("\"snob-cli "))
    {
        let cargo = dir.join(if cfg!(windows) { "cargo.exe" } else { "cargo" });
        let cargo = if look.exists(&cargo) {
            cargo
        } else {
            PathBuf::from("cargo")
        };
        return Method::Cargo { cargo };
    }

    if look
        .read(Path::new("/var/lib/dpkg/info/snob.list"))
        .is_some_and(|files| files.lines().any(|line| Path::new(line) == real))
    {
        return Method::Deb;
    }

    if !look.writable(dir) {
        Method::Unknown
    } else if look.exists(&dir.join(UNINSTALLER)) {
        Method::Installer
    } else {
        Method::Script
    }
}

fn ancestor(path: &Path, levels: usize) -> Option<&Path> {
    (0..levels).try_fold(path, |path, _| path.parent())
}

pub fn real_exe() -> std::io::Result<PathBuf> {
    let exe = crate::platform::system::exe::program()?;
    #[cfg(target_os = "linux")]
    let exe = {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let bytes = exe.as_os_str().as_bytes();
        match bytes.strip_suffix(b" (deleted)") {
            Some(kept) if !exe.exists() => PathBuf::from(OsString::from_vec(kept.to_vec())),
            _ => exe,
        }
    };
    std::fs::canonicalize(exe)
}

pub fn this_binary() -> Method {
    match real_exe() {
        Ok(real) => detect(&real, &System),
        Err(_) => Method::Unknown,
    }
}

pub(crate) fn a_build(real: &Path) -> bool {
    let names: Vec<_> = real.components().collect();
    let builds = |i: usize| {
        names
            .get(i)
            .is_some_and(|c| matches!(c.as_os_str().to_str(), Some("debug" | "release" | "try")))
    };
    (0..names.len()).any(|i| names[i].as_os_str() == "target" && (builds(i + 1) || builds(i + 2)))
}

pub(crate) fn this_is_a_build() -> bool {
    real_exe().map_or(true, |real| a_build(&real))
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;

    #[derive(Default)]
    struct Machine {
        files: HashMap<PathBuf, String>,
        writable: HashSet<PathBuf>,
    }

    impl Look for Machine {
        fn read(&self, path: &Path) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn exists(&self, path: &Path) -> bool {
            self.files.contains_key(path)
        }
        fn writable(&self, dir: &Path) -> bool {
            self.writable.contains(dir)
        }
    }

    #[test]
    fn a_build_in_a_target_directory_is_a_developers() {
        let mut machine = Machine::default();
        for build in [
            "/home/me/snob-cli/target/debug/snob",
            "/home/me/snob-cli/target/release/snob",
            "/home/me/snob-cli/target/x86_64-unknown-linux-musl/release/snob",
            "/home/me/snob/apps/desktop/target/try/snob-desktop",
        ] {
            machine
                .writable
                .insert(Path::new(build).parent().unwrap().into());
            assert_eq!(detect(Path::new(build), &machine), Method::Dev, "{build}");
        }
    }

    #[test]
    fn homebrew_runs_its_prefixs_brew() {
        let mut machine = Machine::default();
        machine
            .files
            .insert("/opt/homebrew/bin/brew".into(), String::new());
        let found = detect(
            Path::new("/opt/homebrew/Cellar/snob/0.9.0/bin/snob"),
            &machine,
        );
        assert_eq!(
            found,
            Method::Homebrew {
                brew: "/opt/homebrew/bin/brew".into()
            }
        );
        assert_eq!(found.applies(), Applies::Manager);
        assert_eq!(found.by_hand(None).as_deref(), Some("brew upgrade snob"));
        let upgrade = &found.apply("0.10.0")[0];
        assert_eq!(upgrade.env, [("HOMEBREW_NO_AUTO_UPDATE", "1")]);
        assert!(upgrade.args.iter().any(|a| a == FORMULA));
    }

    #[test]
    fn a_managers_upgrade_counts_only_once_the_versions_directory_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let kegs = tmp.path().join("Cellar/snob");
        let real = kegs.join("0.9.0/bin/snob");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        let brew = Method::Homebrew {
            brew: "brew".into(),
        };
        let missing = brew.missing(&real, "0.10.0").unwrap();
        assert!(
            missing.contains("Homebrew does not offer snob 0.10.0"),
            "{missing}"
        );

        std::fs::create_dir_all(kegs.join("0.10.0_1/bin")).unwrap();
        assert_eq!(brew.missing(&real, "0.10.0"), None);
        assert!(brew.missing(&real, "0.10").is_some());

        let apps = tmp.path().join("scoop/apps/snob");
        let real = apps.join("current/snob.exe");
        std::fs::create_dir_all(apps.join("0.9.0")).unwrap();
        let scoop = Method::Scoop {
            scoop: "scoop.cmd".into(),
        };
        assert!(scoop.missing(&real, "0.10.0").is_some());
        std::fs::create_dir_all(apps.join("0.10.0")).unwrap();
        assert_eq!(scoop.missing(&real, "0.10.0"), None);

        let cargo = Method::Cargo {
            cargo: "cargo".into(),
        };
        assert_eq!(cargo.missing(&real, "0.10.0"), None);
    }

    #[test]
    fn linuxbrew_is_homebrew_too() {
        let found = detect(
            Path::new("/home/linuxbrew/.linuxbrew/Cellar/snob/0.5.0/bin/snob"),
            &Machine::default(),
        );
        assert_eq!(
            found,
            Method::Homebrew {
                brew: "brew".into()
            }
        );
    }

    #[test]
    fn scoop_runs_its_roots_scoop() {
        let found = detect(
            Path::new(r"C:\Users\me\scoop\apps\snob\0.9.0\snob.exe"),
            &Machine::default(),
        );
        if cfg!(windows) {
            assert_eq!(
                found,
                Method::Scoop {
                    scoop: r"C:\Users\me\scoop\shims\scoop.cmd".into()
                }
            );
        }
        let found = detect(
            Path::new("/c/Users/me/scoop/apps/snob/0.9.0/snob.exe"),
            &Machine::default(),
        );
        assert_eq!(
            found,
            Method::Scoop {
                scoop: "/c/Users/me/scoop/shims/scoop.cmd".into()
            }
        );
        assert_eq!(found.apply("0.10.0")[0].args, ["update", "snob"]);
    }

    #[test]
    fn winget_is_known_by_its_package_directory() {
        let found = detect(
            Path::new(
                "/c/Users/me/AppData/Local/Microsoft/WinGet/Packages/\
                 dennisgr7.snob_Microsoft.Winget.Source_8wekyb3d8bbwe/\
                 snob-v0.9.0-x86_64-pc-windows-msvc/snob.exe",
            ),
            &Machine::default(),
        );
        assert_eq!(found, Method::Winget);
        assert!(found.apply("0.10.0")[0].args.iter().any(|a| a == WINGET_ID));
    }

    #[test]
    fn cargo_is_known_by_its_record_of_what_it_installed() {
        let mut machine = Machine::default();
        machine.files.insert(
            "/home/me/.cargo/.crates2.json".into(),
            r#"{"installs":{"snob-cli 0.9.0 (git+https://github.com/dennisgr7/snob-cli#abc)":{}}}"#
                .into(),
        );
        let cargo = if cfg!(windows) {
            "/home/me/.cargo/bin/cargo.exe"
        } else {
            "/home/me/.cargo/bin/cargo"
        };
        machine.files.insert(cargo.into(), String::new());
        machine.writable.insert("/home/me/.cargo/bin".into());
        let found = detect(Path::new("/home/me/.cargo/bin/snob"), &machine);
        assert_eq!(
            found,
            Method::Cargo {
                cargo: cargo.into()
            }
        );
        let install = &found.apply("0.10.0")[0];
        assert!(install.args.iter().any(|a| a == "v0.10.0"), "{install:?}");
    }

    #[test]
    fn the_deb_is_known_by_its_list_of_files() {
        let mut machine = Machine::default();
        machine.files.insert(
            "/var/lib/dpkg/info/snob.list".into(),
            "/.\n/usr\n/usr/bin\n/usr/bin/snob\n".into(),
        );
        let found = detect(Path::new("/usr/bin/snob"), &machine);
        assert_eq!(found, Method::Deb);
        assert_eq!(found.applies(), Applies::ByHand);
        assert_eq!(
            found.by_hand(Some(Path::new("/tmp/snob.deb"))).as_deref(),
            Some("sudo apt install /tmp/snob.deb")
        );
    }

    #[test]
    fn a_copy_snob_may_write_over_replaces_itself_and_any_other_is_left_alone() {
        let mut machine = Machine::default();
        machine.writable.insert("/home/me/.local/bin".into());
        let found = detect(Path::new("/home/me/.local/bin/snob"), &machine);
        assert_eq!(found, Method::Script);
        assert_eq!(found.applies(), Applies::Itself);

        let found = detect(Path::new("/usr/local/bin/snob"), &machine);
        assert_eq!(found, Method::Unknown);
        assert_eq!(found.applies(), Applies::Never);
        assert_eq!(found.by_hand(None), None);
    }

    #[test]
    fn the_installers_copy_replaces_itself() {
        let mut machine = Machine::default();
        let dir = Path::new("/c/Users/me/AppData/Local/Programs/snob");
        machine.writable.insert(dir.into());
        let found = detect(&dir.join("snob.exe"), &machine);
        assert_eq!(found, Method::Script);
        assert_eq!(found.as_str(), "script");

        machine.files.insert(dir.join(UNINSTALLER), String::new());
        let found = detect(&dir.join("snob.exe"), &machine);
        assert_eq!(found, Method::Installer);
        assert_eq!(found.as_str(), "installer");
        assert_eq!(found.applies(), Applies::Itself);
        assert_eq!(found.by_hand(None).as_deref(), Some("snob update"));
    }

    #[test]
    fn snob_inside_its_bundle_is_never_written_over() {
        let mut machine = Machine::default();
        let contents = Path::new("/Applications/Snob.app/Contents");
        machine.writable.insert(contents.join("MacOS"));
        machine.files.insert(
            contents.join("Info.plist"),
            include_str!("../../../../../packaging/macos/Info.plist").into(),
        );
        let found = detect(&contents.join("MacOS").join("snob"), &machine);
        assert_eq!(found, Method::Bundle);
        assert_eq!(found.as_str(), "bundle");
        assert_eq!(found.applies(), Applies::ByHand);
        assert!(found.apply("0.10.0").is_empty());
        assert_eq!(
            found.by_hand(None).as_deref(),
            Some("open https://github.com/dennisgr7/snob/releases/latest")
        );

        let other = Path::new("/Applications/Other.app/Contents");
        machine.writable.insert(other.join("MacOS"));
        machine.files.insert(
            other.join("Info.plist"),
            "<string>com.example.other</string>".into(),
        );
        let found = detect(&other.join("MacOS").join("snob"), &machine);
        assert_eq!(found, Method::Script);
    }

    #[test]
    fn a_path_inside_a_directory_is_compared_without_case() {
        assert!(inside(
            Path::new(r"C:\Users\Me\AppData\Local\Programs\snob"),
            Path::new(r"c:\users\me\appdata\local\")
        ));
        assert!(!inside(
            Path::new(r"C:\Users\Melanie\x"),
            Path::new(r"C:\Users\Me")
        ));
    }
}
