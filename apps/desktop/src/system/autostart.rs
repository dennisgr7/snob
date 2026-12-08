//! Starting with the system: the app is started at the person's sign-in,
//! hidden in the notification area (`--background`), so the automations
//! run on their schedules without anybody opening it.
//!
//! **Where each system already looks, and nothing else**: the `Run` key of
//! the person's own registry hive on Windows, a launch agent in
//! `~/Library/LaunchAgents` on macOS, an XDG autostart entry in
//! `~/.config/autostart` on Linux and the BSDs. None needs an administrator
//! or a package, and each is undone by removing what was written. Whether
//! it is on is read from the system every time, never remembered, so a
//! person who turned it off in Task Manager or in Login Items is told so.
//!
//! The entries are written as text by pure functions ([`desktop_entry`],
//! [`launch_agent`], [`run_command`]) that the tests read on every system;
//! a test build never writes one (`Autostart::simulated`).

use std::path::{Path, PathBuf};

/// What the app is started with to begin hidden.
pub const BACKGROUND: &str = "--background";

/// The name the entry goes by: the registry value, the launch agent's
/// label, the autostart file.
pub const NAME: &str = "dev.dennisgr7.snob";

/// Where the entry is written, and with which program in it.
#[derive(Debug, Clone)]
pub struct Autostart {
    /// The program the entry starts.
    exe: PathBuf,
    /// The directory the entry's file goes in (macOS, Linux): none on
    /// Windows, whose entry is a registry value.
    #[cfg_attr(
        windows,
        expect(dead_code, reason = "Windows keeps its entry in the registry")
    )]
    dir: Option<PathBuf>,
    /// A test build's: kept here and never written.
    simulated: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Autostart {
    /// The person's own, for this program as it was started.
    pub fn of_this_program() -> Option<Self> {
        let exe = this_program()?;
        let dir = entry_dir();
        if cfg!(not(windows)) && dir.is_none() {
            return None;
        }
        Some(Self {
            exe,
            dir,
            simulated: None,
        })
    }

    /// One that writes nothing, starting off.
    pub fn simulated() -> Self {
        Self {
            exe: PathBuf::from("snob-desktop"),
            dir: None,
            simulated: Some(std::sync::Arc::default()),
        }
    }

    /// Whether the app starts with the system now.
    pub fn is_on(&self) -> bool {
        if let Some(on) = &self.simulated {
            return on.load(std::sync::atomic::Ordering::Relaxed);
        }
        match self.read() {
            Ok(on) => on,
            Err(e) => {
                tracing::warn!(error = %e, "whether the app starts with the system could not be read");
                false
            }
        }
    }

    /// Turns starting with the system on or off.
    pub fn set(&self, on: bool) -> std::io::Result<()> {
        if let Some(simulated) = &self.simulated {
            simulated.store(on, std::sync::atomic::Ordering::Relaxed);
            return Ok(());
        }
        if on { self.write() } else { self.remove() }
    }

    /// Writes the entry again when it is on and names another program: the
    /// app was moved or updated to another path since it was turned on.
    pub fn keep_current(&self) {
        if self.simulated.is_some() || !self.is_on() {
            return;
        }
        if let Err(e) = self.write() {
            tracing::warn!(error = %e, "the entry that starts the app with the system was not updated");
        }
    }

    #[cfg(windows)]
    fn read(&self) -> std::io::Result<bool> {
        super::windows_autostart::is_on(NAME)
    }

    #[cfg(windows)]
    fn write(&self) -> std::io::Result<()> {
        let command = run_command(&self.exe)?;
        super::windows_autostart::write(NAME, &command)
    }

    #[cfg(windows)]
    fn remove(&self) -> std::io::Result<()> {
        super::windows_autostart::remove(NAME)
    }

    #[cfg(not(windows))]
    fn file(&self) -> std::io::Result<PathBuf> {
        let dir = self
            .dir
            .as_ref()
            .ok_or_else(|| std::io::Error::other("no directory for the entry"))?;
        Ok(dir.join(file_name()))
    }

    #[cfg(not(windows))]
    fn read(&self) -> std::io::Result<bool> {
        let file = self.file()?;
        match std::fs::read_to_string(&file) {
            Ok(text) => Ok(is_enabled(&text, &file)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    #[cfg(not(windows))]
    fn write(&self) -> std::io::Result<()> {
        let file = self.file()?;
        let text = entry(&self.exe)?;
        if std::fs::read_to_string(&file).is_ok_and(|was| was == text) {
            #[cfg(target_os = "macos")]
            macos_enable_if_disabled(&file);
            return Ok(());
        }
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Written beside it and moved over it, so a sign-in never reads
        // half an entry.
        let partial = file.with_extension("partial");
        std::fs::write(&partial, text)?;
        std::fs::rename(&partial, &file)?;
        #[cfg(target_os = "macos")]
        macos_enable_if_disabled(&file);
        Ok(())
    }

    #[cfg(not(windows))]
    fn remove(&self) -> std::io::Result<()> {
        match std::fs::remove_file(self.file()?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// The program a sign-in should start: on Linux, the AppImage it was
/// mounted from rather than the copy inside the mount, which is gone once
/// it ends.
fn this_program() -> Option<PathBuf> {
    if cfg!(target_os = "linux")
        && let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from)
        && image.is_absolute()
    {
        return Some(image);
    }
    std::env::current_exe().ok()
}

/// The directory each system reads its entries from.
fn entry_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let dirs = directories::BaseDirs::new()?;
    if cfg!(target_os = "macos") {
        return Some(dirs.home_dir().join("Library").join("LaunchAgents"));
    }
    Some(dirs.config_dir().join("autostart"))
}

#[cfg(not(windows))]
fn file_name() -> String {
    if cfg!(target_os = "macos") {
        format!("{NAME}.plist")
    } else {
        format!("{NAME}.desktop")
    }
}

#[cfg(not(windows))]
fn entry(exe: &Path) -> std::io::Result<String> {
    if cfg!(target_os = "macos") {
        launch_agent(exe)
    } else {
        desktop_entry(exe)
    }
}

/// Whether macOS `launchd` currently marks this launch agent as disabled
/// (for example after the user toggled it off in System Settings -> Login Items).
/// Only queries `launchctl` for the real `LaunchAgents` directory so unit tests
/// writing into a temporary folder are unaffected by the developer's Login Items.
#[cfg(target_os = "macos")]
fn macos_disabled_in_launchd(file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    if entry_dir().as_deref() != file.parent() {
        return false;
    }
    let Ok(uid) = std::fs::metadata(file).map(|m| m.uid()) else {
        return false;
    };
    let Ok(output) = std::process::Command::new("/bin/launchctl")
        .args(["print-disabled", &format!("gui/{uid}")])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    super::parse::launchd_disabled(&String::from_utf8_lossy(&output.stdout), NAME)
}

/// Re-enables the launch agent in `launchd` if the user had disabled it in
/// Login Items and is now explicitly turning autostart back on inside snob.
#[cfg(target_os = "macos")]
fn macos_enable_if_disabled(file: &Path) {
    use std::os::unix::fs::MetadataExt as _;

    if !macos_disabled_in_launchd(file) {
        return;
    }
    let Ok(uid) = std::fs::metadata(file).map(|m| m.uid()) else {
        return;
    };
    let _ = std::process::Command::new("/bin/launchctl")
        .args(["enable", &format!("gui/{uid}/{NAME}")])
        .status();
}

/// Whether an entry this app wrote is in force. A desktop entry a person
/// turned off in their desktop's settings says so with `Hidden=true` or
/// `X-GNOME-Autostart-enabled=false`; on macOS, `launchctl print-disabled`
/// reflects whether Login Items disabled the launch agent.
#[cfg(not(windows))]
fn is_enabled(text: &str, file: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = text;
        return !macos_disabled_in_launchd(file);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = file;
        !text.lines().map(str::trim).any(|line| {
            line.eq_ignore_ascii_case("Hidden=true")
                || line.eq_ignore_ascii_case("X-GNOME-Autostart-enabled=false")
        })
    }
}

/// A path no entry can hold: a line break ends a desktop entry's value and
/// a registry command's is read up to its first quote.
fn refused(exe: &Path) -> std::io::Result<&str> {
    let text = exe
        .to_str()
        .ok_or_else(|| std::io::Error::other("the path to snob is not valid Unicode"))?;
    if text.chars().any(char::is_control) || text.contains('"') {
        return Err(std::io::Error::other(
            "the path to snob holds a character no entry can carry",
        ));
    }
    Ok(text)
}

/// The XDG autostart entry (Desktop Entry Specification 1.5, "The Exec
/// key"): the program quoted, with `"`, `` ` ``, `$` and `\` escaped by a
/// backslash inside the quotes, every backslash then doubled again as a
/// string value's escape, and `%` written `%%` so it is no field code.
pub fn desktop_entry(exe: &Path) -> std::io::Result<String> {
    let text = refused(exe)?;
    let mut quoted = String::new();
    for c in text.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    let quoted = quoted.replace('\\', "\\\\");
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.5\n\
         Name=snob\n\
         Comment=Runs your automations on their schedules\n\
         Exec=\"{quoted}\" {BACKGROUND}\n\
         Terminal=false\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n"
    ))
}

/// The launch agent: started at the person's sign-in, once, and left alone
/// when it ends (the person may quit it from the menu bar).
pub fn launch_agent(exe: &Path) -> std::io::Result<String> {
    let text = refused(exe)?;
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&apos;");
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{NAME}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{escaped}</string>\n\
         \t\t<string>{BACKGROUND}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>KeepAlive</key>\n\
         \t<false/>\n\
         \t<key>ProcessType</key>\n\
         \t<string>Interactive</string>\n\
         </dict>\n\
         </plist>\n"
    ))
}

/// The command the `Run` value holds: the program quoted, so a path with
/// spaces is one argument.
pub fn run_command(exe: &Path) -> std::io::Result<String> {
    let text = refused(exe)?;
    Ok(format!("\"{text}\" {BACKGROUND}"))
}

/// Whether this start was asked to begin hidden.
pub fn starts_hidden(args: &[String]) -> bool {
    args.iter().any(|arg| arg == BACKGROUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_entry_quotes_the_program_as_the_specification_asks() {
        let entry = desktop_entry(Path::new("/opt/my apps/snob $1 100%/snob-desktop")).unwrap();
        assert!(
            entry.contains("Exec=\"/opt/my apps/snob \\\\$1 100%%/snob-desktop\" --background\n"),
            "{entry}"
        );
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\n"));
        let entry = desktop_entry(Path::new("/a\\b/snob")).unwrap();
        assert!(entry.contains("Exec=\"/a\\\\\\\\b/snob\""), "{entry}");
    }

    #[test]
    fn no_entry_is_written_for_a_path_that_would_break_it() {
        for wrong in ["/opt/a\nExec=evil", "/opt/a\"b", "C:\\a\rb"] {
            assert!(desktop_entry(Path::new(wrong)).is_err(), "{wrong:?}");
            assert!(launch_agent(Path::new(wrong)).is_err(), "{wrong:?}");
            assert!(run_command(Path::new(wrong)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_launch_agent_starts_the_program_hidden_once_at_sign_in() {
        let agent =
            launch_agent(Path::new("/Applications/snob & co.app/Contents/MacOS/snob")).unwrap();
        assert!(agent.contains(
            "<string>/Applications/snob &amp; co.app/Contents/MacOS/snob</string>\n\t\t<string>--background</string>"
        ));
        assert!(agent.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(agent.contains("<key>KeepAlive</key>\n\t<false/>"));
        assert!(agent.contains(&format!("<string>{NAME}</string>")));
    }

    #[test]
    fn the_run_value_is_the_program_quoted_and_the_flag() {
        assert_eq!(
            run_command(Path::new("C:\\Program Files\\snob\\snob-desktop.exe")).unwrap(),
            "\"C:\\Program Files\\snob\\snob-desktop.exe\" --background"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn an_entry_is_written_read_turned_off_by_the_desktop_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let autostart = Autostart {
            exe: PathBuf::from("/opt/snob/snob-desktop"),
            dir: Some(root.path().join("autostart")),
            simulated: None,
        };
        assert!(!autostart.is_on());
        autostart.set(true).unwrap();
        assert!(autostart.is_on());
        let file = root.path().join("autostart").join(file_name());
        let written = std::fs::read_to_string(&file).unwrap();
        assert!(written.contains("/opt/snob/snob-desktop"));

        if cfg!(not(target_os = "macos")) {
            std::fs::write(&file, written.replace("enabled=true", "enabled=false")).unwrap();
            assert!(!autostart.is_on(), "turned off in the desktop's settings");
            autostart.set(true).unwrap();
            assert!(autostart.is_on(), "on again is written again");
        }

        let moved = Autostart {
            exe: PathBuf::from("/opt/snob-2/snob-desktop"),
            ..autostart.clone()
        };
        moved.keep_current();
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("/opt/snob-2/")
        );

        autostart.set(false).unwrap();
        assert!(!autostart.is_on());
        assert!(!file.exists());
        autostart.set(false).unwrap();
        moved.keep_current();
        assert!(!file.exists(), "an entry that is off is not made again");
    }

    #[test]
    fn a_simulated_one_writes_nothing() {
        let autostart = Autostart::simulated();
        assert!(!autostart.is_on());
        autostart.set(true).unwrap();
        assert!(autostart.is_on());
    }

    #[test]
    fn only_the_flag_starts_the_app_hidden() {
        assert!(starts_hidden(&["--background".to_string()]));
        assert!(!starts_hidden(&[
            "--test-root".to_string(),
            "x".to_string()
        ]));
    }
}
