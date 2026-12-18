//! One command of a flow: what it is, how it reads when printed, and running
//! a flow's commands in order until one fails.
//!
//! **One build may run beside a step** (`Step::beside`): the app's test build
//! beside the workspace's, each in a target directory of its own. The step's
//! output is shown as it comes and the build's held in a file until the step
//! ends, then shown whole and followed to its end, so no two outputs mix. A
//! step that fails stops the flow there, once the build beside it has ended;
//! a build beside that fails is shown and the flow goes on, as its own step
//! further on builds it again and fails where it would have alone.

use std::env;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, SystemTime};

/// Where a command runs: the repository's workspace or the app's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Root,
    Desktop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Cargo,
    /// Git's bash on Windows, never the one in System32, which is WSL's.
    Bash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub dir: Dir,
    /// Taken out of the command's environment.
    pub unset: Vec<&'static str>,
    pub env: Vec<(&'static str, &'static str)>,
    /// What the program runs under (`xvfb-run -a`), if anything.
    pub under: Vec<&'static str>,
    pub program: Program,
    pub args: Vec<String>,
    /// A build started with this step and run beside it, whose own step
    /// comes later in the flow.
    pub beside: Option<Box<Step>>,
}

impl Step {
    pub fn cargo<S: AsRef<str>>(dir: Dir, args: &[S]) -> Self {
        Step {
            dir,
            unset: Vec::new(),
            env: Vec::new(),
            under: Vec::new(),
            program: Program::Cargo,
            args: args.iter().map(|arg| arg.as_ref().to_string()).collect(),
            beside: None,
        }
    }

    pub fn bash<S: AsRef<str>>(args: &[S]) -> Self {
        Step {
            program: Program::Bash,
            ..Step::cargo(Dir::Root, args)
        }
    }

    #[must_use]
    pub fn with_env(mut self, name: &'static str, value: &'static str) -> Self {
        self.env.push((name, value));
        self
    }

    #[must_use]
    pub fn without_env(mut self, name: &'static str) -> Self {
        self.unset.push(name);
        self
    }

    #[must_use]
    pub fn under(mut self, wrapper: &[&'static str]) -> Self {
        self.under.extend(wrapper);
        self
    }

    #[must_use]
    pub fn beside(mut self, build: Step) -> Self {
        self.beside = Some(Box::new(build));
        self
    }

    #[must_use]
    pub fn with_args<S: AsRef<str>>(mut self, args: &[S]) -> Self {
        self.args
            .extend(args.iter().map(|arg| arg.as_ref().to_string()));
        self
    }

    /// The command as a person would type it at the repository's root in a
    /// POSIX shell.
    pub fn shown(&self) -> String {
        let mut words: Vec<String> = Vec::new();
        if !self.unset.is_empty() {
            words.push("env".to_string());
            for name in &self.unset {
                words.push(format!("-u {name}"));
            }
        }
        words.extend(
            self.env
                .iter()
                .map(|(name, value)| format!("{name}={value}")),
        );
        words.extend(self.under.iter().map(|word| word.to_string()));
        words.push(
            match self.program {
                Program::Cargo => "cargo",
                Program::Bash => "bash",
            }
            .to_string(),
        );
        words.extend(self.args.iter().map(|arg| quoted(arg)));
        let line = words.join(" ");
        match self.dir {
            Dir::Root => line,
            Dir::Desktop => format!("(cd apps/desktop && {line})"),
        }
    }
}

/// An argument quoted for a POSIX shell when it needs to be.
pub(crate) fn quoted(arg: &str) -> String {
    let plain = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=./:,@+%".contains(c));
    if plain {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

/// Prints every step, then runs them in order unless only printing, and
/// stops at the first that fails with its exit code.
pub fn run_all(root: &Path, steps: &[Step], print: bool) -> ExitCode {
    if steps.is_empty() {
        println!("nothing to run");
        return ExitCode::SUCCESS;
    }
    for step in steps {
        println!("  {}", step.shown());
        if let Some(build) = &step.beside {
            println!("    {BESIDE} {}", build.shown());
        }
    }
    if print {
        return ExitCode::SUCCESS;
    }
    let scratch = scratch_of(root);
    let total = steps.len();
    for (at, step) in steps.iter().enumerate() {
        println!("\n[{}/{total}] {}", at + 1, step.shown());
        let beside = step
            .beside
            .as_deref()
            .map(|build| Beside::start(root, build, scratch.as_deref(), at));
        let made = command_of(root, step, scratch.as_deref());
        let ran = made.and_then(|mut command| {
            command
                .status()
                .map_err(|e| format!("cannot start `{}`: {e}", step.shown()))
        });
        if let Some(beside) = beside {
            let goes_on = ran.as_ref().is_ok_and(ExitStatus::success);
            beside.finish(at, total, goes_on);
        }
        let code = match ran {
            Ok(status) => status.code(),
            Err(why) => {
                eprintln!("xtask: {why}");
                return ExitCode::FAILURE;
            }
        };
        if code != Some(0) {
            let said = code.map_or("no exit code".to_string(), |code| format!("exit {code}"));
            eprintln!(
                "\nxtask: step {} of {total} failed ({said}): {}",
                at + 1,
                step.shown()
            );
            return exit_code_from(code);
        }
    }
    if total == 1 {
        println!("\nxtask: the step passed");
    } else {
        println!("\nxtask: all {total} steps passed");
    }
    ExitCode::SUCCESS
}

/// How a build run beside a step is announced.
const BESIDE: &str = "and beside it:";

/// A build running beside a step, its output held in a file.
struct Beside<'a> {
    build: &'a Step,
    running: Result<(Child, PathBuf), String>,
}

impl<'a> Beside<'a> {
    fn start(root: &Path, build: &'a Step, scratch: Option<&Path>, at: usize) -> Self {
        println!("    {BESIDE} {}", build.shown());
        println!("    (its output is held until this step ends)");
        let held = scratch
            .map_or_else(env::temp_dir, Path::to_path_buf)
            .join(format!("beside-{}-{}.log", std::process::id(), at + 1));
        let running = (|| {
            let out = File::create(&held).map_err(|e| format!("{}: {e}", held.display()))?;
            let err = out
                .try_clone()
                .map_err(|e| format!("{}: {e}", held.display()))?;
            let child = command_of(root, build, scratch)?
                .stdin(Stdio::null())
                .stdout(out)
                .stderr(err)
                .spawn()
                .map_err(|e| format!("cannot start `{}`: {e}", build.shown()))?;
            Ok((child, held.clone()))
        })();
        Beside { build, running }
    }

    /// Shows what the build held, follows it to its end, and says how it
    /// ended: nothing stops for it. Whether the flow `goes_on` after the
    /// step is the step's to say.
    fn finish(self, at: usize, total: usize, goes_on: bool) {
        let later = if goes_on {
            "\nxtask: its own step further on builds it again"
        } else {
            ""
        };
        println!("\n[{}/{total}] {BESIDE} {}", at + 1, self.build.shown());
        let ended = self.running.and_then(|(mut child, held)| {
            let followed = follow(&mut child, &held);
            if followed.is_err() {
                let _ = child.wait();
            }
            let _ = std::fs::remove_file(&held);
            followed
        });
        match ended {
            Ok(status) if status.success() => {}
            Ok(status) => {
                let said = status
                    .code()
                    .map_or("no exit code".to_string(), |code| format!("exit {code}"));
                eprintln!(
                    "\nxtask: the build beside step {} of {total} failed ({said}): {}{later}",
                    at + 1,
                    self.build.shown()
                );
            }
            Err(why) => eprintln!("\nxtask: {why}{later}"),
        }
    }
}

/// Prints what `child` wrote to `held` and goes on printing it until it
/// exits.
fn follow(child: &mut Child, held: &Path) -> Result<ExitStatus, String> {
    let mut file = File::open(held).map_err(|e| format!("{}: {e}", held.display()))?;
    let mut out = std::io::stdout();
    let mut chunk = Vec::new();
    loop {
        let ended = child
            .try_wait()
            .map_err(|e| format!("waiting for a build: {e}"))?;
        chunk.clear();
        file.read_to_end(&mut chunk)
            .map_err(|e| format!("{}: {e}", held.display()))?;
        let _ = out.write_all(&chunk);
        let _ = out.flush();
        if let Some(status) = ended {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Runs one step and answers what it printed, its errors left on the
/// terminal: for a flow whose next command is made of what this one says.
pub fn said(root: &Path, step: &Step) -> Result<String, String> {
    println!("\n{}", step.shown());
    let scratch = scratch_of(root);
    let out = command_of(root, step, scratch.as_deref())?
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot start `{}`: {e}", step.shown()))?;
    if !out.status.success() {
        return Err(format!("failed: {}", step.shown()));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("`{}` printed no text: {e}", step.shown()))
}

/// How long what a flow left in its scratch directory is kept.
const SCRATCH_KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// Where what a flow runs keeps its temporary files. **On Windows**: under
/// the workspace's `target`, made here and emptied of what is older than
/// [`SCRATCH_KEPT`]. A test killed half-way leaves its sandbox behind, a
/// browser's profile included; there `cargo clean` removes it, and it never
/// lands on the system's drive. Elsewhere the system's, unless too long for
/// a test's sockets ([`short_enough`]): a sandbox under a deep `target`
/// would pass a socket's limit, and the system empties `/tmp` itself.
fn scratch_of(root: &Path) -> Option<PathBuf> {
    if !cfg!(windows) {
        return short_enough(&env::temp_dir());
    }
    let dir = root.join("target").join("tmp").join("xtask");
    std::fs::create_dir_all(&dir).ok()?;
    let now = SystemTime::now();
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
        if modified.is_some_and(|modified| left_long_ago(modified, now)) {
            let path = entry.path();
            // Best effort: what another run still holds stays.
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
    }
    Some(dir)
}

/// The longest temporary directory handed on as it is off Windows. A
/// test's sandbox puts its sockets about 36 bytes below it, and snob takes
/// a socket's path of at most 100 (`MOST_SOCKET_PATH` in snob-engine's
/// relay): measured, every socket test passes under a 50-byte one, which
/// also holds macOS's 49, and a 98-byte one, as an agent's harness may set,
/// fails 12 tests.
const LONGEST_TEMP: usize = 50;

/// `/tmp` in place of a temporary directory longer than [`LONGEST_TEMP`],
/// else `None`: the one inherited stays.
fn short_enough(inherited: &Path) -> Option<PathBuf> {
    (inherited.as_os_str().len() > LONGEST_TEMP).then(|| PathBuf::from("/tmp"))
}

/// Whether something last written at `modified` is no run's any more.
fn left_long_ago(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified)
        .is_ok_and(|age| age > SCRATCH_KEPT)
}

fn command_of(root: &Path, step: &Step, scratch: Option<&Path>) -> Result<Command, String> {
    let program = match step.program {
        Program::Cargo => {
            env::var_os("CARGO").map_or_else(|| PathBuf::from("cargo"), PathBuf::from)
        }
        Program::Bash => bash()?,
    };
    let mut command = match step.under.split_first() {
        Some((wrapper, its_args)) => {
            let mut command = Command::new(wrapper);
            command.args(its_args).arg(program);
            command
        }
        None => Command::new(program),
    };
    command.current_dir(match step.dir {
        Dir::Root => root.to_path_buf(),
        Dir::Desktop => root.join("apps").join("desktop"),
    });
    command.args(&step.args);
    if let Some(scratch) = scratch {
        if cfg!(windows) {
            // Both names Windows reads for its temporary directory.
            command.env("TMP", scratch).env("TEMP", scratch);
        } else {
            command.env("TMPDIR", scratch);
        }
    }
    for name in &step.unset {
        command.env_remove(name);
    }
    for (name, value) in &step.env {
        command.env(name, value);
    }
    Ok(command)
}

#[cfg(not(windows))]
fn bash() -> Result<PathBuf, String> {
    Ok(PathBuf::from("bash"))
}

/// Git for Windows' bash, found from `git --exec-path`: a bare `bash` would
/// start WSL's from System32 first.
#[cfg(windows)]
fn bash() -> Result<PathBuf, String> {
    let out = Command::new("git")
        .arg("--exec-path")
        .output()
        .map_err(|e| format!("cannot run git to find its bash: {e}"))?;
    let exec_path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    exec_path
        .ancestors()
        .flat_map(|dir| {
            [
                dir.join("bin").join("bash.exe"),
                dir.join("usr").join("bin").join("bash.exe"),
            ]
        })
        .find(|bash| bash.is_file())
        .ok_or_else(|| format!("no bash.exe near git's {}", exec_path.display()))
}

pub fn exit_code_from(code: Option<i32>) -> ExitCode {
    match code {
        Some(0) => ExitCode::SUCCESS,
        Some(n) if (1..=255).contains(&n) => ExitCode::from(n as u8),
        _ => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_reads_as_the_line_a_person_would_type_at_the_root() {
        let step = Step::cargo(
            Dir::Root,
            &["nextest", "run", "-E", "package(snob-core) & kind(test)"],
        )
        .with_env("SNOB_TEST_REQUIRE_BROWSER", "1");
        assert_eq!(
            step.shown(),
            "SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run -E 'package(snob-core) & kind(test)'"
        );
    }

    #[test]
    fn a_step_run_under_a_wrapper_without_a_variable_reads_as_typed() {
        let step = Step::cargo(Dir::Desktop, &["harness", "quick"])
            .without_env("WAYLAND_DISPLAY")
            .under(&["xvfb-run", "-a"]);
        assert_eq!(
            step.shown(),
            "(cd apps/desktop && env -u WAYLAND_DISPLAY xvfb-run -a cargo harness quick)"
        );
    }

    #[test]
    fn a_step_of_the_app_says_it_runs_in_the_apps_directory() {
        let step = Step::cargo(Dir::Desktop, &["fmt", "--check"]);
        assert_eq!(step.shown(), "(cd apps/desktop && cargo fmt --check)");
    }

    #[test]
    fn a_quote_inside_an_argument_survives_the_shell() {
        assert_eq!(quoted("it's"), r"'it'\''s'");
        assert_eq!(quoted(""), "''");
        assert_eq!(quoted("--profile=ci"), "--profile=ci");
    }

    #[cfg(windows)]
    #[test]
    fn the_bash_found_on_windows_is_gits_and_not_wsls() {
        let bash = bash().unwrap();
        assert!(bash.is_file(), "{}", bash.display());
        let system = env::var("SystemRoot").unwrap().to_lowercase();
        assert!(
            !bash.to_string_lossy().to_lowercase().starts_with(&system),
            "{}",
            bash.display()
        );
    }

    #[test]
    fn a_command_keeps_its_temporary_files_where_the_flow_says() {
        let step = Step::cargo(Dir::Root, &["nextest", "run"]);
        let scratch = Path::new("somewhere").join("target").join("tmp");
        let command = command_of(Path::new("."), &step, Some(&scratch)).unwrap();
        let names: &[&str] = if cfg!(windows) {
            &["TMP", "TEMP"]
        } else {
            &["TMPDIR"]
        };
        let set: Vec<_> = command
            .get_envs()
            .filter(|(name, _)| names.iter().any(|wanted| name == wanted))
            .map(|(_, value)| value.map(Path::new))
            .collect();
        assert_eq!(set, vec![Some(scratch.as_path()); names.len()]);

        let command = command_of(Path::new("."), &step, None).unwrap();
        assert!(
            command
                .get_envs()
                .all(|(name, _)| !["TMP", "TEMP", "TMPDIR"].iter().any(|set| name == *set))
        );
    }

    #[test]
    fn a_temporary_directory_too_long_for_a_tests_sockets_is_replaced_by_tmp() {
        assert_eq!(short_enough(Path::new("/tmp")), None);
        assert_eq!(
            short_enough(Path::new(
                "/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T/"
            )),
            None
        );
        let harness =
            "/tmp/claude-1000/-home-someone-dev-snob/9533f0fc-1236-4696-b742-565126ac038f/x";
        assert_eq!(
            short_enough(Path::new(harness)),
            Some(PathBuf::from("/tmp"))
        );
    }

    #[test]
    fn only_what_a_day_old_run_left_is_swept() {
        let now = SystemTime::now();
        assert!(!left_long_ago(now, now));
        assert!(!left_long_ago(now - Duration::from_secs(60 * 60), now));
        assert!(left_long_ago(now - Duration::from_secs(25 * 60 * 60), now));
        // A clock set back: not old.
        assert!(!left_long_ago(now + Duration::from_secs(60), now));
    }

    #[test]
    fn a_build_beside_that_fails_stops_nothing_and_a_step_that_fails_stops_the_flow() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let passes = Step::bash(&["-c", "exit 0"]);
        let beside_fails = passes
            .clone()
            .beside(Step::bash(&["-c", "echo held; exit 3"]));
        assert_eq!(
            run_all(root, &[beside_fails, passes.clone()], false),
            ExitCode::SUCCESS
        );
        let fails = Step::bash(&["-c", "exit 4"]).beside(Step::bash(&["-c", "exit 0"]));
        let after = Step::bash(&["-c", "exit 5"]);
        assert_eq!(run_all(root, &[fails, after], false), ExitCode::from(4));
    }

    #[test]
    fn an_exit_code_outside_a_byte_is_a_plain_failure() {
        assert_eq!(exit_code_from(Some(0)), ExitCode::SUCCESS);
        assert_eq!(exit_code_from(Some(101)), ExitCode::from(101));
        assert_eq!(exit_code_from(Some(-1073741819)), ExitCode::FAILURE);
        assert_eq!(exit_code_from(None), ExitCode::FAILURE);
    }
}
