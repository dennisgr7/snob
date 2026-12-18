//! The text of each scheduler's unit: what `snob watch unit` prints, and the
//! files `snob watch unit --install` writes, which are the same units with
//! [`MARK`] in them and without the notes meant for a person pasting them.

use super::{ASK_EVERY_MINUTES, Kind, LABEL, MARK, RUN, TASK};

/// The unit for `kind`, running `exe`, as `snob watch unit` prints it.
pub fn printed(kind: Kind, exe: &str) -> String {
    match kind {
        Kind::Systemd => systemd(exe),
        Kind::Cron => cron(exe),
        Kind::Launchd => launchd(exe),
        Kind::Schtasks => schtasks(exe),
    }
}

/// systemd reads `%` as a specifier, `$` as a variable, quoted or not, and
/// splits on spaces outside quotes.
fn systemd_quoted(exe: &str) -> String {
    format!(
        "\"{}\"",
        exe.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
            .replace('$', "$$")
    )
}

/// The service a timer starts.
pub(super) fn systemd_service(exe: &str) -> String {
    format!(
        "[Unit]\n\
         Description=snob monitor, when watch.toml says a run is due\n\
         Wants=network-online.target\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         ExecStart={quoted} {run}\n\
         SuccessExitStatus=5 130\n\
         Nice=10\n",
        quoted = systemd_quoted(exe),
        run = RUN.join(" "),
    )
}

/// The timer that asks every [`ASK_EVERY_MINUTES`].
pub(super) fn systemd_timer() -> String {
    format!(
        "[Unit]\n\
         Description=Ask snob every {ASK_EVERY_MINUTES} minutes whether a run is due\n\
         \n\
         [Timer]\n\
         OnCalendar=*:0/{ASK_EVERY_MINUTES}\n\
         Persistent=true\n\
         \n\
         [Install]\n\
         WantedBy=timers.target\n"
    )
}

/// A file systemd reads, as installed: the unit after a comment saying who
/// wrote it.
pub(super) fn systemd_installed(unit: &str) -> String {
    format!("# {MARK}\n{unit}")
}

/// A user service and its timer.
fn systemd(exe: &str) -> String {
    format!(
        "# ~/.config/systemd/user/snob-watch.service\n\
         {service}\
         \n\
         # ~/.config/systemd/user/snob-watch.timer\n\
         {timer}\
         \n\
         # Then: systemctl --user daemon-reload\n\
         #       systemctl --user enable --now snob-watch.timer\n\
         # and, to run while you are logged out: loginctl enable-linger\n\
         # Logged out, the keyring is usually locked: a session saved with\n\
         # \"snob login --no-keyring\" works there; the webhook's token and\n\
         # signing key live only in the keyring.\n\
         # \"snob watch unit --install\" does all of this for you.\n",
        service = systemd_service(exe),
        timer = systemd_timer(),
    )
}

/// One crontab line. cron reads `%` as a line break, and runs the line in
/// `sh`, so the path is single-quoted.
///
/// **A `%` goes outside the quotes, as `\%`**: cronie takes the backslash off
/// before `sh` sees the line and Vixie cron, Debian's, leaves it, where inside
/// single quotes it would stay in the path. Outside them `sh` reads `%` and
/// `\%` alike.
fn cron(exe: &str) -> String {
    let quoted = format!("'{}'", exe.replace('\'', r"'\''").replace('%', r"'\%'"));
    format!(
        "# crontab -e, and add:\n\
         */{ASK_EVERY_MINUTES} * * * * {quoted} {run}\n\
         # cron starts it with no session bus, where the system keyring may be out of\n\
         # reach: a session saved with \"snob login --no-keyring\" works there; the\n\
         # webhook's token and signing key live only in the keyring.\n",
        run = RUN.join(" "),
    )
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A launch agent: started in the user's session, so the Keychain is open.
/// `comment` is put inside an XML comment after the declaration.
fn launchd_plist(exe: &str, comment: &str) -> String {
    let arguments: String = std::iter::once(exe)
        .chain(RUN)
        .map(|argument| format!("        <string>{}</string>\n", xml(argument)))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!-- {comment} -->\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n    \
         <key>Label</key>\n    \
         <string>{LABEL}</string>\n    \
         <key>ProgramArguments</key>\n    \
         <array>\n\
         {arguments}    \
         </array>\n    \
         <key>StartInterval</key>\n    \
         <integer>{seconds}</integer>\n    \
         <key>ProcessType</key>\n    \
         <string>Background</string>\n    \
         <key>LowPriorityIO</key>\n    \
         <true/>\n\
         </dict>\n\
         </plist>\n",
        seconds = ASK_EVERY_MINUTES * 60,
    )
}

fn launchd(exe: &str) -> String {
    launchd_plist(
        exe,
        &format!(
            "~/Library/LaunchAgents/{LABEL}.plist\n     \
             Then: launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/{LABEL}.plist\n     \
             or let \"snob watch unit --install\" do it"
        ),
    )
}

/// The launch agent as installed.
pub(super) fn launchd_installed(exe: &str) -> String {
    launchd_plist(exe, MARK)
}

/// A scheduled task, registered by the user who pastes it, while signed in: the
/// keyring snob uses there is this user's Credential Manager.
///
/// **Written for PowerShell**, the console Windows opens by default, with the
/// Task Scheduler's own cmdlets, which are the same in Windows PowerShell 5.1
/// and in PowerShell 7.
fn schtasks(exe: &str) -> String {
    // PowerShell ends a single-quoted string at any of five quotes, the four
    // typographic ones included (its `IsSingleQuote`), and takes each doubled
    // as itself: a path through `O’Brien` would otherwise end the string.
    let quoted = |text: &str| {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('\'');
        for c in text.chars() {
            out.push(c);
            if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                out.push(c);
            }
        }
        out.push('\'');
        out
    };
    format!(
        "# Run once, in PowerShell, signed in as the user snob signs in as\n\
         # (or let \"snob watch unit --install\" register it):\n\
         $action = New-ScheduledTaskAction -Execute {exe} -Argument {run}\n\
         $trigger = New-ScheduledTaskTrigger -Once -At (Get-Date) \
         -RepetitionInterval (New-TimeSpan -Minutes {ASK_EVERY_MINUTES})\n\
         $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries \
         -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew\n\
         Register-ScheduledTask -TaskName '{TASK}' -Action $action -Trigger $trigger \
         -Settings $settings -Force\n",
        exe = quoted(exe),
        run = quoted(&RUN.join(" ")),
    )
}

/// The task as installed, in the Task Scheduler's own schema (1.2, Windows 7
/// and later), the settings the printed one sets made explicit:
/// `IgnoreNew` for a run still going, on battery allowed and not stopped,
/// and a run missed while the computer was off made up when it is back.
///
/// `signed_out` is the logon type: `InteractiveToken` runs only while the
/// user is signed in, `Password` whenever, with the password Task Scheduler
/// was given for it.
pub(super) fn task_xml(exe: &str, signed_out: bool) -> String {
    let logon = if signed_out {
        "Password"
    } else {
        "InteractiveToken"
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
         <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
         <RegistrationInfo>\n\
         <Description>{mark}</Description>\n\
         </RegistrationInfo>\n\
         <Triggers>\n\
         <TimeTrigger>\n\
         <Repetition>\n\
         <Interval>PT{ASK_EVERY_MINUTES}M</Interval>\n\
         </Repetition>\n\
         <StartBoundary>2000-01-01T00:00:00</StartBoundary>\n\
         <Enabled>true</Enabled>\n\
         </TimeTrigger>\n\
         </Triggers>\n\
         <Principals>\n\
         <Principal id=\"Author\">\n\
         <LogonType>{logon}</LogonType>\n\
         <RunLevel>LeastPrivilege</RunLevel>\n\
         </Principal>\n\
         </Principals>\n\
         <Settings>\n\
         <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n\
         <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n\
         <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n\
         <StartWhenAvailable>true</StartWhenAvailable>\n\
         <Enabled>true</Enabled>\n\
         </Settings>\n\
         <Actions Context=\"Author\">\n\
         <Exec>\n\
         <Command>{exe}</Command>\n\
         <Arguments>{run}</Arguments>\n\
         </Exec>\n\
         </Actions>\n\
         </Task>\n",
        mark = xml(MARK),
        exe = xml(exe),
        run = RUN.join(" "),
    )
}

/// `text` as UTF-16LE with its byte order mark, which is what `schtasks
/// /XML` reads a file declared `UTF-16` as.
pub(super) fn utf16_file(text: &str) -> Vec<u8> {
    [0xFF, 0xFE]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/opt/snob 100%/bin/snob";
    const DOLLAR: &str = "/opt/$HOME/snob";

    #[test]
    fn every_unit_runs_the_same_command_on_the_same_cadence() {
        for kind in [Kind::Systemd, Kind::Cron, Kind::Launchd, Kind::Schtasks] {
            let unit = printed(kind, "/usr/bin/snob");
            assert!(unit.contains("/usr/bin/snob"), "{unit}");
            assert!(
                unit.contains("watch once --when-due")
                    || unit.contains("<string>--when-due</string>"),
                "{unit}"
            );
            assert!(unit.contains("15") || unit.contains("900"), "{unit}");
        }
        let task = task_xml(r"C:\snob\snob.exe", false);
        assert!(task.contains("<Arguments>watch once --when-due</Arguments>"));
        assert!(task.contains("<Interval>PT15M</Interval>"));
    }

    /// What is installed is what is printed, with the mark and without the
    /// notes.
    #[test]
    fn the_installed_units_are_the_printed_ones() {
        let printed = systemd(EXE);
        assert!(printed.contains(&systemd_service(EXE)));
        assert!(printed.contains(&systemd_timer()));
        assert!(systemd_installed(&systemd_timer()).starts_with(&format!("# {MARK}\n")));
        let plist = launchd_installed("/usr/bin/snob");
        assert!(plist.contains(MARK));
        let shown = launchd("/usr/bin/snob");
        let tail = |text: &str| text[text.find("<!DOCTYPE").unwrap()..].to_string();
        assert_eq!(tail(&plist), tail(&shown));
    }

    /// A `%` in the path is a specifier to systemd and a line break to cron.
    #[test]
    fn the_path_is_quoted_as_each_scheduler_reads_it() {
        assert!(systemd(EXE).contains("ExecStart=\"/opt/snob 100%%/bin/snob\" watch once"));
        assert!(systemd(DOLLAR).contains("ExecStart=\"/opt/$$HOME/snob\" watch once"));
        assert!(cron(EXE).contains("'/opt/snob 100'\\%'/bin/snob' watch once"));
        assert!(cron("/opt/o'brien/snob").contains(r"'/opt/o'\''brien/snob' watch once"));
        assert!(launchd("/a&b/snob").contains("<string>/a&amp;b/snob</string>"));
        assert!(
            schtasks(r"C:\Users\o'brien\snob.exe")
                .contains(r"-Execute 'C:\Users\o''brien\snob.exe'")
        );
        assert!(
            task_xml(r"C:\a&b<c>\snob.exe", false)
                .contains(r"<Command>C:\a&amp;b&lt;c&gt;\snob.exe</Command>")
        );
    }

    /// PowerShell closes a single-quoted string at a typographic quote too,
    /// so each of the five is doubled, or the rest of the path is read as
    /// commands.
    #[test]
    fn a_typographic_quote_in_the_path_does_not_end_the_powershell_string() {
        for quote in ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'] {
            let task = schtasks(&format!(r"C:\Users\o{quote}; calc; {quote}\snob.exe"));
            assert!(
                task.contains(&format!(
                    r"-Execute 'C:\Users\o{quote}{quote}; calc; {quote}{quote}\snob.exe' -Argument"
                )),
                "{task}"
            );
        }
    }

    /// The task is one PowerShell reads as written: the path whole, spaces
    /// and all, in single quotes, where a backslash is a backslash, and the
    /// arguments as one string beside it.
    #[test]
    fn the_windows_task_is_one_powershell_takes_with_a_path_that_has_spaces() {
        let task = schtasks(r"C:\Program Files\snob\snob.exe");
        assert!(
            task.contains(
                r"New-ScheduledTaskAction -Execute 'C:\Program Files\snob\snob.exe' -Argument 'watch once --when-due'"
            ),
            "{task}"
        );
        assert!(task.contains("New-TimeSpan -Minutes 15"), "{task}");
        assert!(
            task.contains("Register-ScheduledTask -TaskName 'snob watch'"),
            "{task}"
        );
        // Nothing only cmd.exe reads: no `rem`, no backslash before a quote,
        // and every line that is not a command is a PowerShell comment.
        assert!(!task.contains("rem "), "{task}");
        assert!(!task.contains("\\\""), "{task}");
        assert!(!task.contains("schtasks"), "{task}");
        for line in task.lines() {
            assert!(
                line.starts_with('#')
                    || line.starts_with('$')
                    || line.starts_with("Register-ScheduledTask"),
                "{line}"
            );
        }
    }

    /// Where the keyring cannot be reached, the notes say what still works
    /// and what is left out.
    #[test]
    fn the_notes_say_where_the_keyring_is_out_of_reach() {
        assert!(systemd("/usr/bin/snob").contains("--no-keyring"));
        assert!(systemd("/usr/bin/snob").contains("signing key"));
        assert!(cron("/usr/bin/snob").contains("signing key"));
    }

    /// A laptop's task: the scheduler's defaults would keep it from starting
    /// on battery and stop it when the charger is pulled.
    #[test]
    fn the_windows_task_may_start_and_go_on_running_on_battery() {
        let task = schtasks(r"C:\snob\snob.exe");
        assert!(task.contains("-AllowStartIfOnBatteries"), "{task}");
        assert!(task.contains("-DontStopIfGoingOnBatteries"), "{task}");
        assert!(task.contains("-MultipleInstances IgnoreNew"), "{task}");
        assert!(task.contains("-Settings $settings"), "{task}");
        let installed = task_xml(r"C:\snob\snob.exe", false);
        assert!(installed.contains("<DisallowStartIfOnBatteries>false<"));
        assert!(installed.contains("<StopIfGoingOnBatteries>false<"));
        assert!(installed.contains("<MultipleInstancesPolicy>IgnoreNew<"));
    }

    /// Signed in, the task runs with the person's own token; signed out, with
    /// the password Task Scheduler keeps, never one snob saw.
    #[test]
    fn the_task_runs_signed_in_unless_told_to_run_signed_out() {
        assert!(task_xml("C:\\s.exe", false).contains("<LogonType>InteractiveToken<"));
        assert!(task_xml("C:\\s.exe", true).contains("<LogonType>Password<"));
    }

    #[test]
    fn the_task_file_is_utf16_with_its_byte_order_mark() {
        let bytes = utf16_file("<a>λ</a>");
        assert_eq!(&bytes[..4], &[0xFF, 0xFE, b'<', 0]);
        assert_eq!(bytes.len(), 2 + 2 * 8);
    }
}
