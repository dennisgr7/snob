use super::*;

/// The programs a test expects, in order, each answered as written; what
/// was started is kept to be asserted on.
#[derive(Default)]
struct Script {
    answers: Vec<(&'static str, Ran)>,
    started: Vec<String>,
    on_the_terminal: Vec<String>,
}

impl Script {
    fn answering(answers: Vec<(&'static str, Ran)>) -> Self {
        Self {
            answers,
            ..Self::default()
        }
    }

    fn line(program: &str, args: &[OsString]) -> String {
        std::iter::once(program.to_string())
            .chain(args.iter().map(|a| a.to_string_lossy().into_owned()))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn answer(&mut self, line: &str) -> Ran {
        match self
            .answers
            .iter()
            .position(|(start, _)| line.starts_with(start))
        {
            Some(at) => self.answers.remove(at).1,
            None => ok(""),
        }
    }
}

impl Commands for Script {
    fn output(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Ran> {
        let line = Self::line(program, args);
        self.started.push(line.clone());
        Ok(self.answer(&line))
    }

    fn on_the_terminal(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Ran> {
        let line = Self::line(program, args);
        self.on_the_terminal.push(line.clone());
        Ok(self.answer(&line))
    }
}

fn ok(stdout: &str) -> Ran {
    Ran {
        success: true,
        stdout: stdout.to_string(),
        stderr: String::new(),
    }
}

fn failed(stderr: &str) -> Ran {
    Ran {
        success: false,
        stdout: String::new(),
        stderr: stderr.to_string(),
    }
}

fn place(root: &Path) -> Place {
    Place {
        home: root.join("home"),
        config_home: root.join("home").join(".config"),
        scratch: root.join("data"),
        uid: Some(501),
        user: Some("pat".to_string()),
        root: false,
        systemd: true,
    }
}

const EXE: &str = "/usr/local/bin/snob";

#[test]
fn the_run_is_the_one_a_timer_is_started_for() {
    let words: Vec<OsString> = super::super::exe::Work::WhenDue.argv([]);
    assert_eq!(words, args(&RUN));
}

#[test]
fn systemd_install_writes_both_units_enables_the_timer_and_says_about_lingering() {
    let tmp = tempfile::tempdir().unwrap();
    let place = place(tmp.path());
    let mut script = Script::answering(vec![("loginctl", ok("no\n"))]);
    let installed = install(Kind::Systemd, &place, EXE, Logon::SignedIn, &mut script).unwrap();
    assert!(!installed.unchanged && installed.started);
    let dir = place.config_home.join("systemd/user");
    let service = std::fs::read_to_string(dir.join(SERVICE)).unwrap();
    let timer = std::fs::read_to_string(dir.join(TIMER)).unwrap();
    assert!(service.contains(MARK) && service.contains("watch once --when-due"));
    assert!(timer.contains("OnCalendar=*:0/15") && timer.contains("Persistent=true"));
    assert_eq!(
        script.started,
        [
            "systemctl --user daemon-reload",
            "systemctl --user enable --now snob-watch.timer",
            "loginctl show-user pat --property=Linger --value",
        ]
    );
    assert!(
        installed
            .notes
            .iter()
            .any(|note| note.contains("loginctl enable-linger pat"))
    );
    assert!(
        installed
            .notes
            .iter()
            .any(|note| note.contains("--no-keyring"))
    );

    // Again, with lingering on: the same files, nothing rewritten.
    let mut again = Script::answering(vec![("loginctl", ok("yes\n"))]);
    let installed = install(Kind::Systemd, &place, EXE, Logon::SignedIn, &mut again).unwrap();
    assert!(installed.unchanged);
    assert!(!installed.notes.iter().any(|note| note.contains("linger")));
}

#[test]
fn a_unit_snob_did_not_write_is_neither_replaced_nor_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let place = place(tmp.path());
    let dir = place.config_home.join("systemd/user");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(TIMER), "[Timer]\nOnCalendar=daily\n").unwrap();
    let mut script = Script::default();
    let refused = install(Kind::Systemd, &place, EXE, Logon::SignedIn, &mut script);
    assert!(refused.unwrap_err().to_string().contains("did not write"));
    assert!(script.started.is_empty(), "nothing started");
    assert!(!dir.join(SERVICE).exists(), "nothing written");

    let removed = remove(Kind::Systemd, &place, &mut script).unwrap();
    assert!(removed.removed.is_empty());
    assert_eq!(removed.left.len(), 1);
    assert!(dir.join(TIMER).exists());
    assert!(script.started.is_empty(), "the timer is not stopped");
    let state = status(Kind::Systemd, &place, &mut script).unwrap();
    assert!(!state.installed && state.foreign);
}

#[test]
fn removing_undoes_what_installing_wrote_and_then_finds_nothing_to_do() {
    let tmp = tempfile::tempdir().unwrap();
    let place = place(tmp.path());
    install(
        Kind::Systemd,
        &place,
        EXE,
        Logon::SignedIn,
        &mut Script::default(),
    )
    .unwrap();
    let dir = place.config_home.join("systemd/user");
    std::fs::write(dir.join("other.service"), "[Unit]\n").unwrap();
    let mut script = Script::answering(vec![("systemctl --user is-enabled", ok("enabled\n"))]);
    let state = status(Kind::Systemd, &place, &mut script).unwrap();
    assert!(state.installed && !state.foreign);
    assert!(state.said.contains(&"enabled: enabled".to_string()));

    let mut script = Script::default();
    let removed = remove(Kind::Systemd, &place, &mut script).unwrap();
    assert_eq!(removed.removed.len(), 2);
    assert_eq!(
        script.started,
        [
            "systemctl --user disable --now snob-watch.timer",
            "systemctl --user daemon-reload",
        ]
    );
    assert!(dir.join("other.service").exists(), "only its own");
    assert!(!dir.join(SERVICE).exists() && !dir.join(TIMER).exists());

    let mut script = Script::default();
    let removed = remove(Kind::Systemd, &place, &mut script).unwrap();
    assert_eq!(removed, Removed::default());
    assert!(script.started.is_empty());
}

#[test]
fn systemd_is_refused_as_root_and_where_it_does_not_run() {
    let tmp = tempfile::tempdir().unwrap();
    for place in [
        Place {
            root: true,
            ..place(tmp.path())
        },
        Place {
            systemd: false,
            ..place(tmp.path())
        },
    ] {
        let mut script = Script::default();
        assert!(install(Kind::Systemd, &place, EXE, Logon::SignedIn, &mut script).is_err());
        assert!(script.started.is_empty());
        assert!(!place.config_home.exists());
    }
}

#[test]
fn a_failing_systemctl_is_said_with_what_it_said() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = Script::answering(vec![(
        "systemctl --user daemon-reload",
        failed("Failed to connect to bus"),
    )]);
    let refused = install(
        Kind::Systemd,
        &place(tmp.path()),
        EXE,
        Logon::SignedIn,
        &mut script,
    )
    .unwrap_err();
    assert!(refused.to_string().contains("Failed to connect to bus"));
}

#[test]
fn a_path_with_a_line_break_is_refused_before_anything_is_written() {
    assert!(fits_a_unit("/opt/snob\nExecStartPre=/tmp/other").is_err());
    assert!(fits_a_unit("/opt/snob\r* * * * * other").is_err());
    assert!(fits_a_unit("/opt/snob 100%/bin/snob").is_ok());
    assert!(fits_a_unit(r"C:\Program Files\snob\snob.exe").is_ok());
    let tmp = tempfile::tempdir().unwrap();
    let place = place(tmp.path());
    let mut script = Script::default();
    assert!(install(Kind::Systemd, &place, "/a\nb", Logon::SignedIn, &mut script).is_err());
    assert!(!place.config_home.exists());
}

#[test]
fn launchd_install_bootstraps_the_agent_in_the_user_s_gui_domain() {
    let tmp = tempfile::tempdir().unwrap();
    let place = place(tmp.path());
    let mut script = Script::default();
    let installed = install(Kind::Launchd, &place, EXE, Logon::SignedIn, &mut script).unwrap();
    assert!(installed.started && installed.notes.is_empty());
    let plist = place
        .home
        .join("Library")
        .join("LaunchAgents")
        .join("dev.dennisgr7.snob.watch.plist");
    assert!(std::fs::read_to_string(&plist).unwrap().contains(MARK));
    assert_eq!(
        script.started,
        [
            "launchctl bootout gui/501/dev.dennisgr7.snob.watch".to_string(),
            "launchctl enable gui/501/dev.dennisgr7.snob.watch".to_string(),
            format!("launchctl bootstrap gui/501 {}", plist.display()),
        ]
    );

    let mut script = Script::default();
    let removed = remove(Kind::Launchd, &place, &mut script).unwrap();
    assert_eq!(removed.removed.len(), 1);
    assert_eq!(
        script.started,
        ["launchctl bootout gui/501/dev.dennisgr7.snob.watch"]
    );
    assert!(!plist.exists());
}

/// A Mac nobody is logged in to has no GUI domain to start it in: the file
/// is written and the person is told what starts it.
#[test]
fn a_launch_agent_with_no_session_to_start_in_waits_for_the_next_login() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = Script::answering(vec![(
        "launchctl bootstrap",
        failed("Bootstrap failed: 125: Domain does not support specified action"),
    )]);
    let installed = install(
        Kind::Launchd,
        &place(tmp.path()),
        EXE,
        Logon::SignedIn,
        &mut script,
    )
    .unwrap();
    assert!(!installed.started);
    assert!(installed.notes[0].contains("automatic login"));
    assert!(installed.notes[0].contains("125"));
}

#[test]
fn the_windows_task_is_registered_from_its_xml_and_removed_only_when_it_is_snob_s() {
    let tmp = tempfile::tempdir().unwrap();
    let place = place(tmp.path());
    let exe = r"C:\Users\pat\scoop\apps\snob\current\snob.exe";
    let mut script = Script::answering(vec![("schtasks /Query", failed("ERROR: not found"))]);
    let installed = install(Kind::Schtasks, &place, exe, Logon::SignedIn, &mut script).unwrap();
    assert!(!installed.unchanged);
    let file = place.scratch.join("snob-watch-task.xml");
    assert_eq!(
        script.started[1],
        format!("schtasks /Create /TN snob watch /XML {} /F", file.display())
    );
    assert!(!file.exists(), "the task's file goes once it is read");
    assert!(installed.notes[0].contains("--signed-out"));

    // Registered: the same task again is left as it is.
    let there = render::task_xml(exe, false);
    let mut script = Script::answering(vec![("schtasks /Query", ok(&there))]);
    let installed = install(Kind::Schtasks, &place, exe, Logon::SignedIn, &mut script).unwrap();
    assert!(installed.unchanged);
    assert_eq!(script.started.len(), 1, "queried only");

    // One somebody pasted is theirs.
    let pasted = "<Task><Actions><Exec><Command>snob.exe</Command></Exec></Actions></Task>";
    let mut script = Script::answering(vec![("schtasks /Query", ok(pasted))]);
    assert!(install(Kind::Schtasks, &place, exe, Logon::SignedIn, &mut script).is_err());
    let mut script = Script::answering(vec![("schtasks /Query", ok(pasted))]);
    let removed = remove(Kind::Schtasks, &place, &mut script).unwrap();
    assert!(removed.removed.is_empty() && removed.left.len() == 1);
    assert_eq!(script.started.len(), 1, "nothing deleted");

    let mut script = Script::answering(vec![("schtasks /Query", ok(&there))]);
    let removed = remove(Kind::Schtasks, &place, &mut script).unwrap();
    assert_eq!(removed.removed.len(), 1);
    assert_eq!(script.started[1], "schtasks /Delete /TN snob watch /F");
}

/// Signed out, the password is asked for by `schtasks` itself, on the
/// terminal: snob passes `*` and never sees it.
#[test]
fn a_task_that_runs_signed_out_has_schtasks_ask_for_the_password() {
    let tmp = tempfile::tempdir().unwrap();
    let place = Place {
        user: Some(r"HOST\pat".to_string()),
        ..place(tmp.path())
    };
    let mut script = Script::answering(vec![("schtasks /Query", failed("not found"))]);
    let installed = install(
        Kind::Schtasks,
        &place,
        r"C:\snob.exe",
        Logon::SignedOut,
        &mut script,
    )
    .unwrap();
    assert!(installed.started);
    assert_eq!(script.on_the_terminal.len(), 1);
    assert!(
        script.on_the_terminal[0].ends_with(r"/F /RU HOST\pat /RP *"),
        "{}",
        script.on_the_terminal[0]
    );
    let state = status(
        Kind::Schtasks,
        &place,
        &mut Script::answering(vec![(
            "schtasks /Query",
            ok(&render::task_xml(r"C:\snob.exe", true)),
        )]),
    )
    .unwrap();
    assert!(state.installed);
    assert_eq!(state.said, ["runs whether or not you are signed in"]);
    // Elsewhere there is no such thing to ask for.
    assert!(
        install(
            Kind::Systemd,
            &place,
            EXE,
            Logon::SignedOut,
            &mut Script::default()
        )
        .is_err()
    );
}

#[test]
fn a_task_xml_written_back_as_utf16_is_read() {
    let bytes = render::utf16_file(MARK);
    assert_eq!(decoded(&bytes), MARK);
    assert_eq!(decoded(b"plain"), "plain");
}

#[test]
fn the_mark_reads_the_same_escaped_as_xml_or_not() {
    assert_eq!(render::task_xml("x", false).matches(MARK).count(), 1);
    assert!(!MARK.contains(['"', '&', '<', '>', '\'']));
}
