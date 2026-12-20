#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};

pub const BACKGROUND: &str = "--background";

pub const NAME: &str = "dev.dennisgr7.snob";

pub const MARK: &str = "Written by snob for its desktop app to start with the system, and removed by snob when that is turned off.";

const EARLIER_COMMENT: &str = "Comment=Runs your automations on their schedules";

#[derive(Debug, Clone)]
pub struct Autostart {
    program: PathBuf,
    place: Place,
}

#[derive(Debug, Clone)]
enum Place {
    System {
        #[cfg_attr(
            windows,
            expect(dead_code, reason = "Windows keeps its entry in the registry")
        )]
        dir: Option<PathBuf>,
    },
    Kept(PathBuf),
}

#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error(
        "an entry snob did not write starts with the system under its name; it was left as it is"
    )]
    NotOurs,
    #[error("the path to the app holds a character no entry can carry")]
    Path,
    #[error("this system has no place for it")]
    NoPlace,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl Autostart {
    pub fn for_program(program: PathBuf) -> Option<Self> {
        let dir = entry_dir();
        if cfg!(not(windows)) && dir.is_none() {
            return None;
        }
        Some(Self {
            program,
            place: Place::System { dir },
        })
    }

    pub fn kept_in(file: PathBuf, program: PathBuf) -> Self {
        Self {
            program,
            place: Place::Kept(file),
        }
    }

    pub fn is_on(&self) -> bool {
        match self.read() {
            Ok(entry) => entry.is_some_and(|entry| entry.ours && entry.on),
            Err(e) => {
                tracing::warn!(error = %e, "whether the app starts with the system could not be read");
                false
            }
        }
    }

    pub fn set(&self, on: bool) -> Result<(), Refused> {
        let entry = self.read()?;
        if entry.as_ref().is_some_and(|entry| !entry.ours) {
            return Err(Refused::NotOurs);
        }
        match (on, entry) {
            (true, _) => self.write(),
            (false, Some(_)) => self.remove(),
            (false, None) => Ok(()),
        }
    }

    pub fn keep_current(&self) {
        let Ok(Some(entry)) = self.read() else {
            return;
        };
        if !entry.ours || !entry.on || entry.names(&self.program) {
            return;
        }
        if let Err(e) = self.write() {
            tracing::warn!(error = %e, "the entry that starts the app with the system was not updated");
        }
    }

    fn read(&self) -> Result<Option<Entry>, Refused> {
        match &self.place {
            Place::Kept(file) => match std::fs::read_to_string(file) {
                Ok(text) => Ok(Some(Entry {
                    ours: true,
                    on: true,
                    text,
                })),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            },
            Place::System { .. } => self.read_system(),
        }
    }

    fn write(&self) -> Result<(), Refused> {
        match &self.place {
            Place::Kept(file) => {
                let text = refused(&self.program)?;
                std::fs::write(file, text)?;
                Ok(())
            }
            Place::System { .. } => self.write_system(),
        }
    }

    fn remove(&self) -> Result<(), Refused> {
        match &self.place {
            Place::Kept(file) => match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
            Place::System { .. } => self.remove_system(),
        }
    }

    #[cfg(windows)]
    fn read_system(&self) -> Result<Option<Entry>, Refused> {
        let Some(command) = windows::read(NAME)? else {
            return Ok(None);
        };
        Ok(Some(Entry {
            ours: is_our_command(&command),
            on: !windows::turned_off(NAME)?,
            text: command,
        }))
    }

    #[cfg(windows)]
    fn write_system(&self) -> Result<(), Refused> {
        windows::write(NAME, &run_command(&self.program)?)?;
        Ok(())
    }

    #[cfg(windows)]
    fn remove_system(&self) -> Result<(), Refused> {
        windows::remove(NAME)?;
        Ok(())
    }

    #[cfg(not(windows))]
    fn file(&self) -> Result<PathBuf, Refused> {
        match &self.place {
            Place::System { dir: Some(dir) } => Ok(dir.join(file_name())),
            _ => Err(Refused::NoPlace),
        }
    }

    #[cfg(not(windows))]
    fn read_system(&self) -> Result<Option<Entry>, Refused> {
        let file = self.file()?;
        match std::fs::read_to_string(&file) {
            Ok(text) => Ok(Some(Entry {
                ours: is_ours(&text),
                on: is_enabled(&text, &file),
                text,
            })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(not(windows))]
    fn write_system(&self) -> Result<(), Refused> {
        let file = self.file()?;
        let text = entry(&self.program)?;
        if std::fs::read_to_string(&file).is_ok_and(|was| was == text) {
            #[cfg(target_os = "macos")]
            macos_enable_if_disabled(&file);
            return Ok(());
        }
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let partial = file.with_extension("partial");
        std::fs::write(&partial, text)?;
        std::fs::rename(&partial, &file)?;
        #[cfg(target_os = "macos")]
        macos_enable_if_disabled(&file);
        Ok(())
    }

    #[cfg(not(windows))]
    fn remove_system(&self) -> Result<(), Refused> {
        match std::fs::remove_file(self.file()?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

struct Entry {
    ours: bool,
    on: bool,
    text: String,
}

impl Entry {
    fn names(&self, program: &Path) -> bool {
        program
            .to_str()
            .is_some_and(|program| self.text.contains(program))
    }
}

pub fn is_ours(text: &str) -> bool {
    text.contains(MARK)
        || (text.contains(BACKGROUND)
            && (text.contains(EARLIER_COMMENT)
                || text.contains(&format!("<string>{NAME}</string>"))))
}

pub fn is_our_command(command: &str) -> bool {
    command
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix(&format!("\" {BACKGROUND}")))
        .is_some_and(|program| !program.is_empty() && !program.contains('"'))
}

pub fn this_program() -> Option<PathBuf> {
    if cfg!(target_os = "linux")
        && let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from)
        && image.is_absolute()
    {
        return Some(image);
    }
    std::env::current_exe().ok()
}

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
fn entry(program: &Path) -> Result<String, Refused> {
    if cfg!(target_os = "macos") {
        launch_agent(program)
    } else {
        desktop_entry(program)
    }
}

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
    launchd_disabled(&String::from_utf8_lossy(&output.stdout), NAME)
}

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

pub fn launchd_disabled(output: &str, label: &str) -> bool {
    let quoted = format!("\"{label}\"");
    for line in output.lines() {
        let Some((lhs, rhs)) = line.split_once("=>") else {
            continue;
        };
        if lhs.trim() != quoted {
            continue;
        }
        let state = rhs.trim().trim_end_matches(',').trim();
        return state.eq_ignore_ascii_case("disabled") || state.eq_ignore_ascii_case("true");
    }
    false
}

#[cfg(not(windows))]
fn is_enabled(text: &str, file: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = text;
        !macos_disabled_in_launchd(file)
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

fn refused(program: &Path) -> Result<&str, Refused> {
    let text = program.to_str().ok_or(Refused::Path)?;
    if text.chars().any(char::is_control) || text.contains('"') {
        return Err(Refused::Path);
    }
    Ok(text)
}

pub fn desktop_entry(program: &Path) -> Result<String, Refused> {
    let text = refused(program)?;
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
        "# {MARK}\n\
         [Desktop Entry]\n\
         Type=Application\n\
         Version=1.5\n\
         Name=snob\n\
         {EARLIER_COMMENT}\n\
         Exec=\"{quoted}\" {BACKGROUND}\n\
         Terminal=false\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n"
    ))
}

pub fn launch_agent(program: &Path) -> Result<String, Refused> {
    let text = refused(program)?;
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&apos;");
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <!-- {MARK} -->\n\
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

pub fn run_command(program: &Path) -> Result<String, Refused> {
    let text = refused(program)?;
    Ok(format!("\"{text}\" {BACKGROUND}"))
}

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
        assert!(entry.starts_with(&format!("# {MARK}\n[Desktop Entry]\nType=Application\n")));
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
        assert!(agent.contains(&format!("<!-- {MARK} -->")));
        assert!(!MARK.contains("--") && !MARK.contains(['"', '&', '<', '>']));
    }

    #[test]
    fn the_run_value_is_the_program_quoted_and_the_flag() {
        let command = run_command(Path::new("C:\\Program Files\\snob\\snob-desktop.exe")).unwrap();
        assert_eq!(
            command,
            "\"C:\\Program Files\\snob\\snob-desktop.exe\" --background"
        );
        assert!(is_our_command(&command));
    }

    #[test]
    fn only_what_snob_wrote_is_told_as_its_own() {
        let program = Path::new("/opt/snob/snob-desktop");
        assert!(is_ours(&desktop_entry(program).unwrap()));
        assert!(is_ours(&launch_agent(program).unwrap()));
        let earlier_entry = "[Desktop Entry]\nType=Application\nName=snob\n\
                             Comment=Runs your automations on their schedules\n\
                             Exec=\"/opt/snob/snob-desktop\" --background\n";
        assert!(is_ours(earlier_entry));
        let earlier_agent = launch_agent(program)
            .unwrap()
            .replace(&format!("<!-- {MARK} -->\n"), "");
        assert!(is_ours(&earlier_agent));
        assert!(!is_ours(
            "[Desktop Entry]\nType=Application\nExec=/usr/bin/something-else\n"
        ));
        assert!(!is_our_command("\"C:\\Tools\\other.exe\" --minimized"));
        assert!(!is_our_command("C:\\Tools\\snob-desktop.exe --background"));
    }

    #[cfg(not(windows))]
    #[test]
    fn an_entry_is_written_read_turned_off_by_the_desktop_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let autostart = Autostart {
            program: PathBuf::from("/opt/snob/snob-desktop"),
            place: Place::System {
                dir: Some(root.path().join("autostart")),
            },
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
            program: PathBuf::from("/opt/snob-2/snob-desktop"),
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

        std::fs::write(&file, "[Desktop Entry]\nExec=/usr/bin/mine\n").unwrap();
        assert!(!autostart.is_on(), "the person's own is not snob's");
        assert!(matches!(autostart.set(true), Err(Refused::NotOurs)));
        assert!(matches!(autostart.set(false), Err(Refused::NotOurs)));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[Desktop Entry]\nExec=/usr/bin/mine\n",
            "left as it is"
        );
    }

    #[test]
    fn a_test_build_s_entry_is_a_file_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("start-with-system");
        let autostart = Autostart::kept_in(file.clone(), PathBuf::from("/opt/snob/snob-desktop"));
        assert!(!autostart.is_on());
        autostart.set(true).unwrap();
        assert!(autostart.is_on() && file.is_file());
        Autostart::kept_in(file.clone(), PathBuf::from("/opt/other/snob-desktop")).keep_current();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "/opt/other/snob-desktop"
        );
        autostart.set(false).unwrap();
        assert!(!autostart.is_on() && !file.exists());
    }

    #[test]
    fn only_the_flag_starts_the_app_hidden() {
        assert!(starts_hidden(&["--background".to_string()]));
        assert!(!starts_hidden(&[
            "--test-root".to_string(),
            "x".to_string()
        ]));
    }

    #[test]
    fn launchd_disabled_recognizes_newer_and_older_forms() {
        let newer = "disabled services = {\n\
                     \"com.apple.Siri.agent\" => disabled\n\
                     \"dev.dennisgr7.snob\" => disabled\n}";
        assert!(launchd_disabled(newer, NAME));
        assert!(!launchd_disabled(
            "disabled services = {\n\"dev.dennisgr7.snob\" => enabled\n}",
            NAME
        ));
        assert!(launchd_disabled(
            "disabled services = {\n\"dev.dennisgr7.snob\" => true\n}",
            NAME
        ));
        assert!(!launchd_disabled("", NAME));
    }
}
