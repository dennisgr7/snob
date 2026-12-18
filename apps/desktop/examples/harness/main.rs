//! `cargo harness`: every test of the desktop app from one place, the same
//! on a developer's machine, in Docker and on a CI runner.
//!
//! With no argument it asks which suites to run; with arguments it runs
//! them without asking, and a word that is no suite's name is a filter: with
//! no suite named it runs `behavior`. A filter word selects what the name of
//! a check holds, in any case: a scenario of `behavior`; in `visual` a
//! picture, named `screen.look`, so that a screen's name selects its pictures
//! and `post-comments.small-window` one; in `accessibility` a check, named
//! `screen, look` or `screen, with Tab alone`, so that a screen's name
//! selects its checks. The screens are all reached up to the last one
//! selected, and a word that selects nothing in the suites that run fails the
//! run. The other suites take no filter. `cargo harness demo` opens the test
//! build by hand on the fake Instagram of readable names.
//!
//! **On Windows the app runs with its windows hidden** (`--window`): it is
//! drawn and pictured the same, and a watch on the desktop fails the run
//! when anything it started is shown or takes the foreground (`watch.rs`).
//!
//! **Nothing here reaches Instagram or the real keyring**: the app under
//! test is the `testing` build, in a directory of the run's own, pointed at
//! the fake Instagram this process serves.
//!
//! **The suites that measure nothing run side by side** where the windows
//! are hidden on a machine of enough threads (`beside.rs`), and in order
//! elsewhere or when `--in-order` says so.

mod beside;
mod drive;
mod report;
mod scenarios;
mod suites;
mod watch;

use std::io::{BufRead as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

/// The suites, in the order they run: its name, what it is, and whether a
/// pull request runs it.
pub const SUITES: [(&str, &str, bool); 7] = [
    ("logic", "the unit and in-process tests of the app", true),
    (
        "behavior",
        "the real app, driven end to end against the fake Instagram",
        true,
    ),
    (
        "visual",
        "screenshots of every screen against the approved ones",
        true,
    ),
    (
        "accessibility",
        "names, roles, focus and target sizes on every screen",
        true,
    ),
    (
        "privacy",
        "no secret written, nothing recorded names anybody, no test mode in a release build",
        true,
    ),
    (
        "performance",
        "start, screen changes and idle cost against the baseline, and what recording costs the reels",
        false,
    ),
    (
        "endurance",
        "many sleeps and many account changes, watching memory",
        false,
    ),
];

/// What a run was asked for.
pub struct Asked {
    pub suites: Vec<&'static str>,
    /// Only the scenarios, pictures and checks whose name holds one of these.
    pub filters: Vec<String>,
    /// Takes the screenshots of this run as the approved ones.
    pub approve: bool,
    pub demo: bool,
    /// Where the run writes: its report, its screenshots, its logs.
    pub out: PathBuf,
    /// Whether the app's windows stay off the screen: on Windows, unless
    /// `--window shown` or `SNOB_HARNESS_WINDOW=shown` says otherwise.
    pub hidden: bool,
    /// Whether the suites that can run beside each other do
    /// ([`beside::by_default`], `--side-by-side`, `--in-order`).
    pub side_by_side: bool,
    /// In a harness a run started for some of its suites (`--worker`):
    /// where it writes what it found, for that run to say and report.
    pub worker: Option<PathBuf>,
    /// The test build a worker drives (`--app`): the run's own copy.
    pub app: Option<PathBuf>,
}

/// What `--window`, else `SNOB_HARNESS_WINDOW`, asked for: hidden unless
/// shown is. Only Windows can hide the window; elsewhere it is shown,
/// said so, and Xvfb is already a display nobody sees.
fn hidden(flag: Option<&str>) -> Result<bool, String> {
    let from_the_environment = std::env::var("SNOB_HARNESS_WINDOW").ok();
    let hidden = match flag.or(from_the_environment.as_deref()) {
        None | Some("hidden") => true,
        Some("shown") => false,
        Some(other) => {
            return Err(format!(
                "--window is hidden or shown, not {other:?}\n\n{}",
                usage()
            ));
        }
    };
    if cfg!(not(windows)) {
        if flag.is_some() || from_the_environment.is_some() {
            println!("--window changes nothing on this system: Windows alone hides a window");
        }
        return Ok(false);
    }
    Ok(hidden)
}

/// What `--in-order` or `--side-by-side`, else `SNOB_HARNESS_ORDER`, asked
/// for, and [`beside::by_default`] when neither says.
fn side_by_side(flag: Option<&str>, hidden: bool) -> Result<bool, String> {
    let from_the_environment = std::env::var("SNOB_HARNESS_ORDER").ok();
    match flag.or(from_the_environment.as_deref()) {
        None => Ok(beside::by_default(hidden)),
        Some("in-order") => Ok(false),
        Some("side-by-side") => Ok(true),
        Some(other) => Err(format!(
            "SNOB_HARNESS_ORDER is in-order or side-by-side, not {other:?}\n\n{}",
            usage()
        )),
    }
}

/// Where the app's own files are: the directory of its manifest.
pub fn app_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Where Cargo builds the app: `CARGO_TARGET_DIR` when it is set, as in the
/// container, and the app's own `target` otherwise.
pub fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| app_dir().join("target"), PathBuf::from)
}

fn usage() -> String {
    let mut text = String::from(
        "cargo harness [SUITE ...] [FILTER ...] [--approve] [--out DIR] [--window hidden|shown]\n\
         \x20             [--in-order|--side-by-side]\n\
         cargo harness demo\n\n\
         A word that is no suite is a filter, and with no suite runs behavior. It\n\
         selects what a name holds, in any case: in behavior a scenario; in visual\n\
         a picture (post-comments: its pictures, post-comments.small-window: one); in\n\
         accessibility a check (post-comments: all its checks). The screens are\n\
         all reached up to the last one selected. A word that selects nothing in\n\
         the suites that run fails the run. The other suites take no filter.\n\n\
         On Windows the app's windows are hidden unless --window shown (or\n\
         SNOB_HARNESS_WINDOW=shown) asks for them: the same tests and pictures,\n\
         nothing on the screen. The demo is always shown.\n\n",
    );
    text.push_str(&format!(
        "Logic then behavior then privacy, visual, and accessibility run side by\n\
         side, each in a harness of its own, every line led by its suite's name,\n\
         where the windows are hidden on a machine of {} threads or more;\n\
         elsewhere, and with --in-order (or SNOB_HARNESS_ORDER=in-order), one\n\
         after another.\n\
         --side-by-side (or SNOB_HARNESS_ORDER=side-by-side) asks for it anywhere.\n\
         Privacy's look into a release build, performance and endurance always\n\
         run alone, after them.\n\n\
         With no suite, asks which to run. Suites:\n",
        beside::FEWEST_THREADS
    ));
    for (name, what, quick) in SUITES {
        let when = if quick { "" } else { " (nightly)" };
        text.push_str(&format!("  {name:<14} {what}{when}\n"));
    }
    for (name, what) in [
        ("all", "every suite"),
        ("quick", "the suites a pull request runs"),
    ] {
        text.push_str(&format!("  {name:<14} {what}\n"));
    }
    text
}

/// Asks which suites to run, at a terminal.
fn choose() -> Vec<&'static str> {
    println!("Which tests of the desktop app?\n");
    println!("  0  all of them");
    for (at, (name, what, _)) in SUITES.iter().enumerate() {
        println!("  {}  {name}: {what}", at + 1);
    }
    print!("\nNumbers or names, separated by spaces [0]: ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    let mut chosen = Vec::new();
    for word in line.split_whitespace() {
        match word.parse::<usize>() {
            Ok(0) => return SUITES.iter().map(|suite| suite.0).collect(),
            Ok(n) if n <= SUITES.len() => chosen.push(SUITES[n - 1].0),
            _ => {
                if let Some(suite) = SUITES.iter().find(|suite| suite.0 == word) {
                    chosen.push(suite.0);
                }
            }
        }
    }
    if chosen.is_empty() {
        SUITES.iter().map(|suite| suite.0).collect()
    } else {
        chosen
    }
}

fn asked(args: &[String]) -> Result<Asked, String> {
    let mut asked = Asked {
        suites: Vec::new(),
        filters: Vec::new(),
        approve: false,
        demo: false,
        out: target_dir().join("harness"),
        hidden: false,
        side_by_side: false,
        worker: None,
        app: None,
    };
    let mut window = None;
    let mut order = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Err(usage()),
            "--approve" => asked.approve = true,
            "--out" => {
                asked.out = args.next().map(PathBuf::from).ok_or_else(usage)?;
            }
            "--window" => window = Some(args.next().ok_or_else(usage)?.as_str()),
            "--in-order" => order = Some("in-order"),
            "--side-by-side" => order = Some("side-by-side"),
            "--worker" => {
                asked.worker = Some(args.next().map(PathBuf::from).ok_or_else(usage)?);
            }
            "--app" => asked.app = Some(args.next().map(PathBuf::from).ok_or_else(usage)?),
            "demo" => asked.demo = true,
            "all" => asked.suites = SUITES.iter().map(|suite| suite.0).collect(),
            "quick" => {
                asked.suites = SUITES
                    .iter()
                    .filter(|suite| suite.2)
                    .map(|suite| suite.0)
                    .collect();
            }
            word => match SUITES.iter().find(|suite| suite.0 == word) {
                Some(suite) => asked.suites.push(suite.0),
                None if word.starts_with('-') => return Err(usage()),
                None => asked.filters.push(word.to_lowercase()),
            },
        }
    }
    asked.hidden = hidden(window)?;
    asked.side_by_side = side_by_side(order, asked.hidden)?;
    if asked.suites.is_empty() && !asked.demo {
        asked.suites = if asked.filters.is_empty() {
            choose()
        } else {
            // A name with no suite: the scenarios it names, driven.
            vec!["behavior"]
        };
    }
    Ok(asked)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let asked = match asked(&args) {
        Ok(asked) => asked,
        Err(usage) => {
            eprint!("{usage}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("no runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    // On a thread of its own: a debug build polls the suites in frames that
    // hold every screen's step at once, past the megabyte Windows gives the
    // main thread.
    let ran = std::thread::Builder::new()
        .name("suites".into())
        .stack_size(SUITES_STACK)
        .spawn(move || runtime.block_on(suites::run(asked)))
        .map(std::thread::JoinHandle::join);
    match ran {
        Ok(Ok(Ok(true))) => ExitCode::SUCCESS,
        Ok(Ok(Ok(false))) => ExitCode::FAILURE,
        Ok(Ok(Err(e))) => {
            eprintln!("the harness could not run: {e:#}");
            ExitCode::FAILURE
        }
        Ok(Err(_)) => {
            eprintln!("the harness could not run: its suites panicked");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("no thread for the suites: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The stack the suites run on: what Linux gives a main thread.
const SUITES_STACK: usize = 8 * 1024 * 1024;
