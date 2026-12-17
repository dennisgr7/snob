//! The suites: what each runs, and what it found, one [`Outcome`] per
//! thing checked.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use snob_core::model::ListKind;
use snob_desktop::control::{Answer, Said};
use snob_fake_ig::world::{self, World};

use crate::drive::{Driven, Start, expect, label, node};
use crate::scenarios::{self, Lab, Scenario, Stage};
use crate::{Asked, app_dir, report};

/// What one check found.
pub struct Outcome {
    pub suite: &'static str,
    pub name: String,
    pub passed: bool,
    pub took: Duration,
    /// Why it failed, or what is worth knowing about a pass.
    pub detail: String,
    /// Pictures to show beside it: what it is, and where it is.
    pub pictures: Vec<(String, PathBuf)>,
    /// The app's log of a failed run.
    pub log: Option<PathBuf>,
    since: Instant,
}

impl Outcome {
    pub fn of(suite: &'static str, name: impl Into<String>, since: Instant) -> Self {
        Self {
            suite,
            name: name.into(),
            passed: true,
            took: since.elapsed(),
            detail: String::new(),
            pictures: Vec::new(),
            log: None,
            since,
        }
    }

    /// It ended now: how long it took is counted up to here.
    pub fn ended(mut self) -> Self {
        self.took = self.since.elapsed();
        self
    }

    pub fn failed(mut self, why: impl Into<String>) -> Self {
        self.passed = false;
        self.detail = why.into();
        self.ended()
    }

    fn noted(mut self, what: impl Into<String>) -> Self {
        self.detail = what.into();
        self.ended()
    }
}

/// A name as part of a file's.
fn slug(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// The app's test build, built now: beside this program.
fn test_build() -> anyhow::Result<PathBuf> {
    println!("building the test build of the app...");
    let built = Command::new(env!("CARGO"))
        .args(["build", "--features", "testing", "--bin", "snob-desktop"])
        .current_dir(app_dir())
        .status()
        .context("running cargo")?;
    if !built.success() {
        bail!("the test build of the app does not build");
    }
    let exe = test_build_built()?;
    snob_beside(&exe)?;
    Ok(exe)
}

/// The app's test build where [`test_build`] puts it, built already.
fn test_build_built() -> anyhow::Result<PathBuf> {
    let here = std::env::current_exe()?;
    let profile = here
        .parent()
        .and_then(Path::parent)
        .context("this program is not in a target directory")?;
    let exe = profile.join(format!("snob-desktop{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        bail!("no app at {}", exe.display());
    }
    Ok(exe)
}

/// The command line's test build, built now in the repository's workspace
/// and put beside the app `exe`: **a scan is its job**, which the engine
/// starts as the `snob` beside the app (`front::snob_beside_the_app`), in
/// the app's sandbox (`exe::start_with`).
fn snob_beside(exe: &Path) -> anyhow::Result<()> {
    println!("building the test build of the command line...");
    let repository = app_dir()
        .parent()
        .and_then(Path::parent)
        .context("the app is not in the repository")?
        .to_path_buf();
    let built = Command::new(env!("CARGO"))
        .args(["build", "-p", "snob-cli", "--all-features", "--locked"])
        .current_dir(&repository)
        .status()
        .context("running cargo")?;
    if !built.success() {
        bail!("the test build of the command line does not build");
    }
    let name = format!("snob{}", std::env::consts::EXE_SUFFIX);
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| repository.join("target"), PathBuf::from);
    let from = target.join("debug").join(&name);
    let to = exe.with_file_name(&name);
    if from == to {
        return Ok(());
    }
    let same = |a: &Path, b: &Path| {
        let (Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
            return false;
        };
        a.len() == b.len() && a.modified().ok() <= b.modified().ok()
    };
    if !same(&from, &to) {
        std::fs::copy(&from, &to)
            .with_context(|| format!("putting {} beside the app", from.display()))?;
    }
    Ok(())
}

/// The longest path under a scenario's root may be: a Unix socket's is at
/// most 107 bytes on Linux and 103 on macOS, and Windows makes no directory
/// private whose path is 260 characters or more.
const MOST_PATH: usize = if cfg!(windows) { 259 } else { 100 };

/// The longest path under the root that [`MOST_PATH`] holds for: what a
/// scan's job keeps on Windows, and the app's control socket elsewhere (a
/// pipe's name on Windows is not a path).
const LONGEST_IN_A_ROOT: &str = if cfg!(windows) {
    "data/accounts/9001/jobs/j01M9Y2VPT1P2RFWA5HDKWJ2D1V/supervisor.log"
} else {
    "data/desktop-control.sock"
};

/// A scenario's root: `<out>/roots/<its name>`, absolute, **its name cut
/// short and told apart by a hash where [`LONGEST_IN_A_ROOT`] under it
/// would pass [`MOST_PATH`]** ([`root_name`]): a checkout in a deep
/// directory would otherwise fail the scenarios with the longest names.
fn root_of(out: &Path, name: &str) -> PathBuf {
    let roots = out.join("roots");
    let roots = std::path::absolute(&roots).unwrap_or(roots);
    let name = root_name(roots.as_os_str().len(), name);
    roots.join(name)
}

/// The name of a scenario's root in a directory `roots_len` bytes long:
/// its slug, or, where that is too long for [`root_of`], the slug cut to
/// what fits beside a hash of the whole name, or the hash alone.
fn root_name(roots_len: usize, name: &str) -> String {
    let full = slug(name);
    let room = MOST_PATH.saturating_sub(roots_len + 2 + LONGEST_IN_A_ROOT.len());
    if full.len() <= room {
        return full;
    }
    // FNV-1a: the same name gets the same root on every run.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let cut = full[..room.saturating_sub(9)].trim_end_matches('-');
    if cut.is_empty() {
        format!("{hash:08x}")
    } else {
        format!("{cut}-{hash:08x}")
    }
}

/// A scenario's own corner of `out`.
fn stage<'a>(lab: &'a Lab, out: &Path, name: &str, start: Start) -> anyhow::Result<Stage<'a>> {
    let root = root_of(out, name);
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    std::fs::create_dir_all(&root)?;
    read_the_notice(&root)?;
    Ok(Stage {
        lab,
        root,
        app: None,
        start,
        film: None,
    })
}

/// The app has said what snob records, here: its card is not on every
/// picture of Home. The scenario that reads it removes the file.
pub fn read_the_notice(root: &Path) -> anyhow::Result<()> {
    let config = root.join("config");
    std::fs::create_dir_all(&config)?;
    std::fs::write(
        config.join("telemetry.json"),
        "{\"schema\":1,\"enabled\":true,\"noticed\":[\"app\"]}\n",
    )?;
    Ok(())
}

/// Runs `scenario`, and keeps a picture and the log when it fails.
async fn run_scenario(suite: &'static str, lab: &Lab, out: &Path, scenario: &Scenario) -> Outcome {
    let since = Instant::now();
    let start = Start {
        reduce_motion: true,
        ..lab.start()
    };
    let mut stage = match stage(lab, out, scenario.name, start) {
        Ok(stage) => stage,
        Err(e) => return Outcome::of(suite, scenario.name, since).failed(format!("{e:#}")),
    };
    let film = out.join("film").join(slug(scenario.name));
    let _ = std::fs::remove_dir_all(&film);
    stage.film = Some(film.clone());
    let ran = (scenario.run)(&mut stage).await;
    let mut outcome = Outcome::of(suite, scenario.name, since)
        .noted(format!("sections {} of the design", scenario.covers));
    if ran.is_ok() {
        let _ = std::fs::remove_dir_all(&film);
    }
    if let Err(e) = ran {
        outcome = outcome.failed(format!("{e:#}"));
        // What led to it, step by step: the last frames of its film.
        let mut frames: Vec<PathBuf> = std::fs::read_dir(&film)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        frames.sort();
        let from = frames.len().saturating_sub(8);
        for (at, frame) in frames.into_iter().enumerate().skip(from) {
            outcome.pictures.push((format!("step {}", at + 1), frame));
        }
        let failures = out.join("failures");
        if let Some(app) = stage.app.as_mut() {
            let picture = failures.join(format!("{}.png", slug(scenario.name)));
            if app.capture(&picture).await.is_ok() {
                outcome
                    .pictures
                    .push(("when it failed".to_string(), picture));
            }
            outcome.log = app.keep_logs(&failures, &slug(scenario.name));
        }
    }
    // Of a pass too: how long a browser took to start says little alone.
    if let Some(app) = stage.app.as_ref() {
        app.keep_owners_log(&out.join("owner-logs"), &slug(scenario.name));
    }
    let _ = stage.close().await;
    outcome
}

/// The app's unit tests and its tests of the window in process.
///
/// **A run that fails no test is run once more**, and the report keeps what
/// cargo said the first time: on Windows a test binary just linked can be
/// held open a moment (by an antivirus scan, or a process a test left), which
/// fails the build, and a real failure fails twice.
fn logic() -> Vec<Outcome> {
    let since = Instant::now();
    let outcome = Outcome::of("logic", "cargo test --features testing", since);
    let first = match cargo_test() {
        Ok(ran) => ran,
        Err(e) => return vec![outcome.failed(format!("cargo did not run: {e}"))],
    };
    let (ran, retried) = match &first {
        Tested::Failed { failed, .. } if failed.is_empty() => match cargo_test() {
            Ok(again) => (again, Some(first)),
            Err(e) => return vec![outcome.failed(format!("cargo did not run: {e}"))],
        },
        _ => (first, None),
    };
    let before = retried.map(|first| match first {
        Tested::Failed { stderr, .. } => format!(
            "\nThe first run failed no test, and cargo said:\n{}",
            last_lines(&stderr)
        ),
        Tested::Passed(_) => String::new(),
    });
    match ran {
        Tested::Passed(passed) => vec![outcome.noted(format!(
            "{passed} tests passed{}",
            before.unwrap_or_default()
        ))],
        Tested::Failed { failed, stderr } if failed.is_empty() => vec![outcome.failed(format!(
            "{}{}",
            last_lines(&stderr),
            before.unwrap_or_default()
        ))],
        Tested::Failed { failed, .. } => vec![outcome.failed(failed.join("\n"))],
    }
}

/// What one `cargo test` of the app came to.
enum Tested {
    Passed(usize),
    /// The tests that failed, none when the build or a test binary did, and
    /// what cargo said.
    Failed {
        failed: Vec<String>,
        stderr: String,
    },
}

fn cargo_test() -> std::io::Result<Tested> {
    let ran = Command::new(env!("CARGO"))
        .args([
            "test",
            "--features",
            "testing",
            "--lib",
            "--tests",
            "--no-fail-fast",
        ])
        .current_dir(app_dir())
        .output()?;
    let said = String::from_utf8_lossy(&ran.stdout);
    if ran.status.success() {
        let passed = said
            .lines()
            .filter(|line| line.starts_with("test result:"))
            .filter_map(|line| line.split_whitespace().nth(3)?.parse::<usize>().ok())
            .sum();
        return Ok(Tested::Passed(passed));
    }
    Ok(Tested::Failed {
        failed: failures_of(&said),
        stderr: String::from_utf8_lossy(&ran.stderr).into_owned(),
    })
}

/// Each test that failed, and what it said as it failed: its panic and the
/// values it compared, at most [`SAID_LINES`] lines a test.
fn failures_of(said: &str) -> Vec<String> {
    let mut kept = Vec::new();
    let mut telling = 0;
    for line in said.lines() {
        if line.ends_with("FAILED") || line.starts_with("---- ") {
            kept.push(line.to_string());
            telling = usize::from(line.starts_with("---- ")) * SAID_LINES;
        } else if line == "failures:" || line.starts_with("test result:") {
            telling = 0;
        } else if telling > 0 && !line.trim().is_empty() {
            kept.push(format!("    {line}"));
            telling -= 1;
        }
    }
    kept
}

/// How many lines of what a failed test said are kept.
const SAID_LINES: usize = 12;

/// The last [`STDERR_LINES`] of what cargo said.
fn last_lines(said: &str) -> String {
    let lines: Vec<&str> = said.lines().collect();
    lines[lines.len().saturating_sub(STDERR_LINES)..].join("\n")
}

/// How many of cargo's last lines a failure without a failed test shows.
const STDERR_LINES: usize = 40;

/// The screens a picture is taken of and an audit made of, and how each is
/// reached from the screen before it.
const SCREENS: [&str; 97] = [
    "start",
    "paste",
    "failed",
    "notice",
    "home",
    "menu",
    "menu-accounts",
    "sign-out",
    "settings",
    "settings-languages",
    "palette",
    "settings-search",
    "settings-mcp",
    "settings-mcp-connect",
    "settings-mcp-connect-claude",
    "settings-mcp-permissions",
    "settings-mcp-exposed",
    "settings-mcp-advanced",
    "settings-mcp-clients",
    "settings-mcp-allow",
    "settings-diagnostics",
    "settings-storage",
    "settings-accounts",
    "settings-forget",
    "settings-about",
    "settings-thanks",
    "settings-es",
    "automations",
    "automations-list",
    "automations-editor",
    "automations-listed",
    "automation-card-menu",
    "automation-page",
    "automation-flow",
    "automation-search",
    "automation-menu",
    "automation-schedule",
    "automation-schedule-month",
    "automation-schedule-advanced",
    "automation-leave",
    "profile",
    "profile-scrolled",
    "profile-split",
    "profile-options",
    "profile-about",
    "viewer",
    "people",
    "people-scrolled",
    "people-options",
    "people-selecting",
    "list-question",
    "people-theirs",
    "profile-requested",
    "unfollow-question",
    "people-filters",
    "people-filters-narrowed",
    "scan-question",
    "profile-scanning",
    "scan-details-going",
    "profile-scan-resting",
    "profile-scan-day",
    "profile-scanned",
    "scan-details",
    "scan-question-theirs",
    "people-incomplete",
    "home-scans",
    "automation-suggestions",
    "failure-offer",
    "paste-browsers",
    "stories",
    "stories-menu",
    "stories-highlights",
    "profile-hover",
    "post",
    "post-carousel",
    "post-comments",
    "post-people",
    "post-tags",
    "profile-reels",
    "scan-details-reels",
    "settings-reels",
    "post-reel",
    "reels-paused",
    "reels",
    "reels-comments",
    "reels-share",
    "reels-end",
    "reels-failed",
    "reels-paused-until",
    "reels-no-ffmpeg",
    "reels-no-ffmpeg-es",
    "reels-loading",
    "home-feed",
    "home-feed-pressed",
    "repost-question",
    "stories-liked",
    "stories-seen-on",
];

/// The screens that are audited and never pictured: what they say is a path of
/// this machine (where the `snob` beside the app is, where downloads go), so a
/// picture approved on one machine would never match another.
const NOT_PICTURED: [&str; 2] = ["settings-mcp-connect-claude", "settings-mcp-advanced"];

/// The settings' keys.
const SETTINGS_KEYS: &str = if cfg!(target_os = "macos") {
    "cmd-,"
} else {
    "ctrl-,"
};

/// Which outcomes of a run were asked for: those whose name, lowercased,
/// holds one of the filter words, and every one when it gave none.
struct Wanted<'a>(&'a [String]);

impl Wanted<'_> {
    fn everything(&self) -> bool {
        self.0.is_empty()
    }

    fn has(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.everything() || self.0.iter().any(|word| name.contains(word.as_str()))
    }
}

/// The name of the picture of `screen` in `look`.
fn picture_name(screen: &str, look: Looks) -> String {
    format!("{screen}.{}", look.name)
}

/// The looks a screen is audited in, besides the keyboard's walk.
const AUDITED: [Looks; 3] = [USUAL, LOOKS[4], LOOKS[5]];

/// The name of the audit of `screen` in `look`.
fn audit_name(screen: &str, look: Looks) -> String {
    format!("{screen}, {}", look.name)
}

/// The name of the keyboard's walk over `screen`.
fn walk_name(screen: &str) -> String {
    format!("{screen}, with Tab alone")
}

/// The names of the pictures taken of `screen`.
fn pictures_of(screen: &str) -> Vec<String> {
    if NOT_PICTURED.contains(&screen) {
        return Vec::new();
    }
    LOOKS
        .iter()
        .map(|look| picture_name(screen, *look))
        .collect()
}

/// The names of the checks of `screen` in the accessibility suite.
fn audits_of(screen: &str) -> Vec<String> {
    let audits = AUDITED.iter().map(|look| audit_name(screen, *look));
    audits.chain([walk_name(screen)]).collect()
}

/// Every name a filter word can select in `suite`.
fn named_in(suite: &str) -> Vec<String> {
    match suite {
        "behavior" => scenarios::all()
            .iter()
            .map(|scenario| scenario.name.to_string())
            .collect(),
        "visual" => SCREENS.iter().flat_map(|s| pictures_of(s)).collect(),
        "accessibility" => SCREENS.iter().flat_map(|s| audits_of(s)).collect(),
        _ => Vec::new(),
    }
}

/// Why a run's filter words are of no use, when one of them names no
/// scenario, picture or audit of any suite that runs: a typo must not pass,
/// beside words that name something either.
fn names_nothing(suites: &[&str], filters: &[String]) -> Option<String> {
    let named: Vec<String> = suites.iter().flat_map(|suite| named_in(suite)).collect();
    let stray: Vec<&String> = filters
        .iter()
        .filter(|word| {
            !named
                .iter()
                .any(|name| Wanted(std::slice::from_ref(*word)).has(name))
        })
        .collect();
    (!stray.is_empty()).then(|| {
        format!(
            "{stray:?} names no scenario, picture or audit of {}",
            suites.join(", ")
        )
    })
}

/// How many of [`SCREENS`] a walk reaches: up to the last one with an
/// outcome wanted, which `names` lists for a screen.
fn walk_to(wanted: &Wanted, names: fn(&str) -> Vec<String>) -> usize {
    if wanted.everything() {
        return SCREENS.len();
    }
    SCREENS
        .iter()
        .rposition(|screen| names(screen).iter().any(|name| wanted.has(name)))
        .map_or(0, |last| last + 1)
}

/// Takes the app from one of [`SCREENS`] to the next.
async fn reach(stage: &mut Stage<'_>, screen: &str) -> anyhow::Result<()> {
    match screen {
        "start" => {
            // A first start: the notice is due, so the way in is three steps
            // and its last is pictured (`notice`).
            std::fs::remove_file(stage.root.join("config").join("telemetry.json"))?;
            stage.open().await?.until_screen("start").await?;
        }
        "paste" => {
            let app = stage.app()?;
            app.click("start-paste").await?;
            app.until_screen("paste").await?;
        }
        "failed" => {
            let dead = scenarios::session_id(world::GHOST, "screens");
            stage.lab.world.refuse(&dead);
            let app = stage.app()?;
            app.copy(&dead).await?;
            app.click("paste-paste").await?;
            app.click("paste-submit").await?;
            app.until_screen("failed").await?;
        }
        "notice" => {
            // Back from the failure and signed in: Home, with the notice and
            // the way in's last step over it.
            stage.app()?.click("back").await?;
            stage.sign_in(world::ME, "screens").await?;
            stage
                .app()?
                .until("the notice on Home", |seen| {
                    node(seen, "notice-title").is_ok()
                })
                .await?;
            pictures_settled(stage).await;
        }
        "home" => {
            let app = stage.app()?;
            app.click("notice-ok").await?;
            app.until("the notice put away", |seen| {
                node(seen, "notice-title").is_err()
            })
            .await?;
            app.click("account").await?;
            app.click("menu-add").await?;
            stage.sign_in(world::SOMEONE, "screens").await?;
        }
        "menu" => {
            stage.app()?.click("account").await?;
        }
        "menu-accounts" => {
            stage.app()?.click("menu-switch").await?;
        }
        "sign-out" => {
            stage.app()?.click("menu-sign-out").await?;
        }
        "settings" => {
            let app = stage.app()?;
            app.press("escape").await?;
            app.press(SETTINGS_KEYS).await?;
            app.until_settings().await?;
        }
        "settings-languages" => {
            stage.app()?.click("settings-language").await?;
        }
        "settings-search" => {
            // The palette closes, and the settings open again over Home.
            let app = stage.app()?;
            app.press("escape").await?;
            app.press(SETTINGS_KEYS).await?;
            app.until_settings().await?;
            app.click("settings-search").await?;
            app.type_in("cach").await?;
        }
        "settings-mcp" => {
            // A section's name shows it whole, nothing typed any more.
            let app = stage.app()?;
            app.until("the storage found", |seen| {
                shown(seen, "settings-category-storage")
            })
            .await?;
            app.click("settings-category-storage").await?;
            to_the_section(app, "settings-mcp").await?;
        }
        "settings-mcp-connect" => {
            let app = stage.app()?;
            app.click("settings-mcp-tile-grok-bot").await?;
            app.until("the dialog", |seen| shown(seen, "settings-mcp-connect"))
                .await?;
        }
        "settings-mcp-connect-claude" => {
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the dialog closed", |seen| {
                !shown(seen, "settings-mcp-connect")
            })
            .await?;
            app.click("settings-mcp-tile-claude").await?;
            app.until("the code", |seen| shown(seen, "settings-mcp-connect-code"))
                .await?;
        }
        "settings-mcp-permissions" => {
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the dialog closed", |seen| {
                !shown(seen, "settings-mcp-connect")
            })
            .await?;
            // Brought up first: the allowed clients above leave it under the fold.
            settings_turned_to(app, "settings-mcp-permissions", 1.0).await?;
            app.click("settings-mcp-permissions").await?;
            app.until("the permissions", |seen| shown(seen, "settings-mcp-expose"))
                .await?;
        }
        "settings-mcp-exposed" => {
            let app = stage.app()?;
            // Brought back first: a walk with Tab leaves the rows turned.
            settings_turned_to(app, "settings-mcp-permissions", 1.0).await?;
            app.click("settings-mcp-expose").await?;
            app.until("the accounts", |seen| shown(seen, "settings-mcp-account-0"))
                .await?;
            settings_turned_to(app, "settings-mcp-permissions", 1.0).await?;
        }
        "settings-mcp-advanced" => {
            let app = stage.app()?;
            settings_turned_to(app, "settings-mcp-advanced", 1.0).await?;
            app.click("settings-mcp-advanced").await?;
            app.until("the advanced", |seen| shown(seen, "settings-mcp-copy-key"))
                .await?;
            settings_turned_to(app, "settings-mcp-advanced", 1.0).await?;
        }
        // Steps of their own, boxed: every arm's locals are on one frame in a
        // debug build, which the main thread's stack no longer holds.
        "settings-mcp-clients" => Box::pin(a_client_asking(stage)).await?,
        "settings-mcp-allow" => Box::pin(allowing_a_client(stage)).await?,
        "settings-diagnostics" => {
            Box::pin(no_client_allowed(stage)).await?;
            to_the_section(stage.app()?, "settings-diagnostics").await?;
        }
        "settings-storage" => {
            to_the_section(stage.app()?, "settings-storage").await?;
        }
        "settings-accounts" => {
            // Turned down to the end: the accounts and what they hold.
            let app = stage.app()?;
            let seen = app.look().await?;
            let (left, top, width, height) = crate::scenarios::bounds(&seen, "settings-list")?;
            app.point(
                left + width / 2.0,
                top + height / 2.0,
                snob_desktop::control::Pointing::Wheel(2000.0),
            )
            .await?;
            settled(app).await?;
        }
        "settings-forget" => {
            stage.app()?.click("settings-forget-all").await?;
        }
        "settings-about" => {
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the question closed", |seen| !shown(seen, "forget"))
                .await?;
            to_the_section(app, "settings-about").await?;
        }
        "settings-thanks" => {
            // A page of About's, reached from its row.
            let app = stage.app()?;
            to_the_section(app, "settings-about").await?;
            app.click("settings-thanks-open").await?;
            app.until("the acknowledgments", |seen| shown(seen, "settings-thanks"))
                .await?;
        }
        "settings-es" => {
            // The system's language, which the app follows: the words in
            // Spanish are the longer ones.
            let app = stage.app()?;
            app.say(Said::Locale("es".into())).await?;
            app.until("the words in Spanish", |seen| seen.language == "es")
                .await?;
            to_the_section(app, "settings-app").await?;
        }
        "automations" => {
            let app = stage.app()?;
            app.say(Said::Locale("en".into())).await?;
            app.until("the words in English", |seen| seen.language == "en")
                .await?;
            app.press("escape").await?;
            app.click("rail-automations").await?;
            app.until_screen("automations").await?;
        }
        "automations-list" => {
            let app = stage.app()?;
            app.click("automations-begin").await?;
            app.until("the list of automations", |seen| {
                scenarios::bounds(seen, "automations-create").is_ok()
            })
            .await?;
        }
        "automations-editor" => {
            let app = stage.app()?;
            app.click("automations-create").await?;
            app.until("the editor", |seen| {
                scenarios::bounds(seen, "editor-canvas").is_ok()
            })
            .await?;
        }
        "automations-listed" => {
            // Back from the empty editor, two automations kept, and the
            // section entered again so that it reads them.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the list", |seen| {
                scenarios::bounds(seen, "automations-create").is_ok()
            })
            .await?;
            scenarios::seed_automations(&stage.root)?;
            let app = stage.app()?;
            app.click("rail-home").await?;
            app.until_screen("home").await?;
            app.click("rail-automations").await?;
            app.until_screen("automations").await?;
            app.until("the automations", |seen| {
                scenarios::bounds(seen, "automation#0").is_ok()
            })
            .await?;
        }
        "automation-card-menu" => {
            // A card's menu, opened with the keyboard: its runs are told.
            let app = stage.app()?;
            for _ in 0..60 {
                let seen = app.press("tab").await?;
                if node(&seen, "automation#0").is_ok_and(|card| card.focused == Some(true)) {
                    break;
                }
            }
            app.press("shift-f10").await?;
            app.until("the card's menu", |seen| {
                scenarios::bounds(seen, "automation-menu-notify").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "automation-page" => {
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the menu closed", |seen| {
                node(seen, "automation-menu-notify").is_err()
            })
            .await?;
            app.click("automation#0").await?;
            app.until("the history", |seen| {
                scenarios::bounds(seen, "automation-run-row#0").is_ok()
            })
            .await?;
        }
        "automation-flow" => {
            let app = stage.app()?;
            app.click("automation-edit").await?;
            app.until("the flow", |seen| scenarios::bounds(seen, "node#4").is_ok())
                .await?;
        }
        "automation-search" => {
            // The actions, and the search open over their name, a word
            // typed in it.
            let app = stage.app()?;
            app.click("editor-actions").await?;
            app.click("editor-shelf-search").await?;
            app.until("the search open", |seen| {
                node(seen, "editor-shelf-field").is_ok()
            })
            .await?;
            app.type_in("fol").await?;
        }
        "automation-menu" => {
            // A step is chosen and its menu opened with the keyboard.
            let app = stage.app()?;
            app.click("node#2").await?;
            app.press("enter").await?;
            app.until("the menu", |seen| {
                scenarios::bounds(seen, "node-menu").is_ok()
            })
            .await?;
        }
        "automation-schedule" => {
            let app = stage.app()?;
            app.press("escape").await?;
            app.click("node#1").await?;
            app.press("enter").await?;
            app.click("node-menu-configure").await?;
            app.until("the dialog", |seen| {
                scenarios::bounds(seen, "step-dialog").is_ok()
            })
            .await?;
        }
        "automation-schedule-month" => {
            // Every month, on one weekday of it.
            let app = stage.app()?;
            app.click("schedule-frequency-month").await?;
            app.click("schedule-by-weekday").await?;
            app.until("a weekday of the month", |seen| {
                node(seen, "schedule-nth#0").is_ok()
            })
            .await?;
        }
        "automation-schedule-advanced" => {
            // The same schedule, as `watch.toml` writes it.
            let app = stage.app()?;
            app.click("schedule-frequency-advanced").await?;
            app.until("the fields of watch.toml", |seen| {
                node(seen, "schedule-frequency-advanced").is_ok_and(|one| one.checked == Some(true))
            })
            .await?;
        }
        "automation-leave" => {
            // A step taken off leaves the action without a trigger.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the dialog closed", |seen| {
                node(seen, "step-dialog").is_err()
            })
            .await?;
            app.click("node#1").await?;
            app.press("enter").await?;
            app.click("node-menu-remove").await?;
            app.click("editor-back").await?;
            app.until("the question", |seen| {
                scenarios::bounds(seen, "leave-question").is_ok()
            })
            .await?;
        }
        "failure-offer" => {
            // A failure worth an export kept from the run before, as one
            // leaves it, so the question offering one comes at this start,
            // over everything (`ui/offer.rs`). Taken where the next screen
            // starts the app again anyway, so that no screen after it
            // starts from another state. It is shown once: the next start
            // does not ask again.
            stage.close().await?;
            seed_an_offer(&stage.root)?;
            let app = stage.open().await?;
            app.until("the export offered", |seen| {
                scenarios::bounds(seen, "offer").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "profile" => {
            // The account in use is `someone`. What the editor asked is
            // answered first. **One page of posts**: a test build has no
            // browser, and the engine reads a profile's posts past their
            // first page from the browser alone, so what is said while it
            // reads on, rests or has read them all is not pictured here
            // (`tests/app/profile.rs` has each, on the script).
            let app = stage.app()?;
            let seen = app.look().await?;
            if scenarios::bounds(&seen, "leave-discard").is_ok() {
                app.click("leave-discard").await?;
            }
            app.click("account").await?;
            app.click("menu-profile").await?;
            app.until_screen("profile").await?;
            app.until("the profile read", scenarios::profile_read)
                .await?;
            pictures_settled(stage).await;
        }
        "profile-scrolled" => {
            // The page turned under the band where it is taller than the
            // window (twice the text): its top fades into the band, but
            // with more contrast.
            let app = stage.app()?;
            turned(app, "panel", PROFILE_TURN).await?;
        }
        "profile-split" => {
            let app = stage.app()?;
            turned(app, "panel", 0.0).await?;
            app.click("profile-layout").await?;
        }
        "profile-options" => {
            // Under its button, in the split layout.
            stage.app()?.click("profile-options").await?;
        }
        "profile-about" => {
            // From the options open on the screen before.
            let app = stage.app()?;
            app.click("profile-about-open").await?;
            app.until("about this account", |seen| {
                node(seen, "profile-about").is_ok()
            })
            .await?;
        }
        "viewer" => {
            // What the screen before opened closed first; with a story up,
            // the picture is chosen in the small menu.
            let app = stage.app()?;
            app.press("escape").await?;
            let seen = app.click("profile-picture").await?;
            if seen
                .nodes
                .iter()
                .any(|node| node.id == "profile-open-picture")
            {
                app.click("profile-open-picture").await?;
            }
        }
        "people" => {
            // Read over REST, then stored as a read from the browser stores
            // it, and opened again: the accounts it follows are friends.
            let app = stage.app()?;
            app.press("escape").await?;
            app.click("profile-followers").await?;
            app.until_screen("people").await?;
            app.until("the list read", scenarios::list_read).await?;
            scenarios::stood_as_the_browser_reads(
                &stage.root,
                &stage.lab.world,
                world::SOMEONE,
                world::SOMEONE,
                ListKind::Followers,
            )?;
            let app = stage.app()?;
            app.click("band-back").await?;
            app.until("the profile read", scenarios::profile_read)
                .await?;
            app.click("profile-followers").await?;
            app.until("the list read", |seen| {
                scenarios::list_read(seen) && node(seen, "person-standing#0").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "people-scrolled" => {
            // Turned to the middle of the list: both its edges fade, but
            // with more contrast.
            let app = stage.app()?;
            turned(app, "people-list", PEOPLE_TURN).await?;
        }
        "people-options" => {
            let app = stage.app()?;
            turned(app, "people-list", 0.0).await?;
            app.click("people-options").await?;
            app.until("the list's options", |seen| {
                node(seen, "people-menu").is_ok()
            })
            .await?;
        }
        "people-selecting" => {
            // Three rows chosen, and the bar over the list.
            let app = stage.app()?;
            app.click("people-select").await?;
            app.until("rows to choose", |seen| {
                node(seen, "people-selection").is_ok()
            })
            .await?;
            for row in ["person#1", "person#2", "person#4"] {
                app.click(row).await?;
            }
            app.until("three rows chosen", |seen| {
                label(seen, "people-selected").is_ok_and(|said| said.starts_with('3'))
            })
            .await?;
        }
        "list-question" => {
            // No row chosen any more; another account's profile, and its
            // list asked about.
            let app = stage.app()?;
            app.click("people-cancel").await?;
            app.until("no row chosen", |seen| {
                node(seen, "people-selection").is_err()
            })
            .await?;
            app.click("person#0").await?;
            app.until_screen("profile").await?;
            app.until("the profile read", scenarios::profile_read)
                .await?;
            app.click("profile-followers").await?;
        }
        "people-theirs" => {
            // A yes; their followers read, then stored as a read from the
            // browser stores them, and asked about and opened again: an
            // account the viewer follows, one it asked to follow (the
            // private `ghost`), and the viewer itself, marked nothing.
            stage.lab.world.person(world::SOMEONE, |someone| {
                if !someone.requested.contains(&world::GHOST) {
                    someone.requested.push(world::GHOST);
                }
            });
            let app = stage.app()?;
            app.click("list-question-confirm").await?;
            app.until("their followers read", scenarios::list_read)
                .await?;
            scenarios::stood_as_the_browser_reads(
                &stage.root,
                &stage.lab.world,
                world::SOMEONE,
                world::FIRST_USER,
                ListKind::Followers,
            )?;
            let app = stage.app()?;
            app.click("band-back").await?;
            app.until("their profile read", scenarios::profile_read)
                .await?;
            app.click("profile-followers").await?;
            app.click("list-question-confirm").await?;
            app.until("their followers read again", |seen| {
                scenarios::list_read(seen) && node(seen, "person-standing#0").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "profile-requested" => {
            // The private `ghost`'s profile, opened from their followers:
            // the viewer asked to follow it, and the button says so.
            let app = stage.app()?;
            let seen = app.look().await?;
            let row = seen
                .nodes
                .iter()
                .find(|node| {
                    node.id.starts_with("person#")
                        && node
                            .label
                            .as_deref()
                            .is_some_and(|said| said.contains("ghost"))
                })
                .map(|node| node.id.clone())
                .context("ghost's row")?;
            app.click(&row).await?;
            app.until_screen("profile").await?;
            app.until("the profile read, and its button", |seen| {
                scenarios::profile_read(seen)
                    && label(seen, "profile-follow").is_ok_and(|said| said == "Requested")
            })
            .await?;
            pictures_settled(stage).await;
        }
        "unfollow-question" => {
            // "Requested" pressed: the question a withdrawal asks before
            // anything is sent, as an unfollow's, focus on "Cancel".
            let app = stage.app()?;
            app.click("profile-follow").await?;
            pointer_away(app).await?;
            app.until("the question a withdrawal asks", |seen| {
                shown(seen, "profile-follow-question")
            })
            .await?;
        }
        "people-filters" => {
            // The own profile, its following read: with its followers
            // read a few minutes before, a pair of one moment, so its
            // scan's details open the scan's sets, read from what is
            // stored. The filters open beside the rows, on the fans.
            // From their followers, where `ghost`'s profile was opened.
            let app = stage.app()?;
            if shown(&app.look().await?, "profile-follow-question") {
                app.click("profile-follow-cancel").await?;
                app.until("the question closed", |seen| {
                    !shown(seen, "profile-follow-question")
                })
                .await?;
                app.click("band-back").await?;
                app.until("their followers again", scenarios::list_read)
                    .await?;
            }
            app.click("account").await?;
            app.click("menu-profile").await?;
            app.until("the own profile read", scenarios::profile_read)
                .await?;
            app.click("profile-following").await?;
            app.until("the own following read", scenarios::list_read)
                .await?;
            app.click("band-back").await?;
            app.until("the own profile read", scenarios::profile_read)
                .await?;
            // The scan stored is read after the page is: its details open
            // its sets once its crossings show.
            scenarios::open_scan_details(app).await?;
            app.until("the pair's crossings", scenarios::crossings_offered)
                .await?;
            app.click("scan-details-followers").await?;
            app.until("the scan's followers", scenarios::results_shown)
                .await?;
            app.click("people-filters").await?;
            app.click("people-set#3").await?;
            app.until("the fans", |seen| {
                scenarios::results_shown(seen)
                    && label(seen, "title").is_ok_and(|title| title == "Your fans")
            })
            .await?;
            pictures_settled(stage).await;
        }
        "people-filters-narrowed" => {
            // Narrowed to the public accounts among them.
            let app = stage.app()?;
            app.click("people-narrow#3").await?;
            app.until("the fans narrowed", |seen| {
                label(seen, "people-progress").is_ok_and(|said| said.contains("shown: Public"))
            })
            .await?;
            pictures_settled(stage).await;
        }
        "scan-question" => {
            // Back on the own profile, its lists a pair of one moment: the
            // scan's question, its cost read and nothing sent.
            let app = stage.app()?;
            app.click("band-back").await?;
            app.until("the own profile read", scenarios::profile_read)
                .await?;
            app.click("profile-scan").await?;
            app.until("the scan's question", |seen| {
                node(seen, "scan-question-confirm").is_ok()
            })
            .await?;
        }
        "profile-scanning" => {
            // No to the question; a scan of the own lists going, as its
            // job's files say, found when the profile is shown again.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the question gone", |seen| {
                node(seen, "scan-question").is_err()
            })
            .await?;
            seed_a_scan(&stage.root)?;
            let app = stage.app()?;
            app.click("rail-home").await?;
            app.until_screen("home").await?;
            app.click("account").await?;
            app.click("menu-profile").await?;
            app.until("the scan going", |seen| {
                scenarios::profile_read(seen)
                    && node(seen, "profile-scan-stop").is_ok()
                    && scenarios::scan_says(seen, |said| said.starts_with("Reading the followers"))
            })
            .await?;
        }
        "scan-details-going" => {
            // Its details while it goes: where it is, its bar, the counts
            // of a scan not ended opening nothing, and its Stop.
            let app = stage.app()?;
            scenarios::open_scan_details(app).await?;
            app.until("the scan's bar", |seen| {
                node(seen, "profile-scan-bar").is_ok()
            })
            .await?;
        }
        "profile-scan-resting" => {
            // Its details closed; the seeded scan rests between two
            // sittings, ten minutes.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the details gone", |seen| {
                node(seen, "scan-details").is_err()
            })
            .await?;
            let now = scan_clock(stage);
            say_in_the_seeded_scan(serde_json::json!({
                "at": now * 1_000, "event": "page", "page": 1,
                "accounts": 12, "of": 25, "list": "followers",
                "rest_until": (now + 600) * 1_000,
            }))?;
            let app = stage.app()?;
            app.until("the scan resting", |seen| {
                scenarios::scan_says(seen, |said| said.starts_with("Resting"))
            })
            .await?;
        }
        "profile-scan-day" => {
            // Then waits for the day's accounts, until the next morning.
            say_in_the_seeded_scan(serde_json::json!({
                "at": scan_clock(stage) * 1_000, "event": "waiting", "kind": "day",
                "seconds": 20 * 3_600, "list": "followers", "accounts": 12, "of": 25,
                "page": 1,
            }))?;
            let app = stage.app()?;
            app.until("the scan waiting for the day", |seen| {
                scenarios::scan_says(seen, |said| said.starts_with("Waiting for the day"))
            })
            .await?;
        }
        "profile-scanned" => {
            // Its job ended whole: the page's line is as it was before the
            // scan, and nothing under it has moved.
            end_the_seeded_scan()?;
            let app = stage.app()?;
            app.until("the scan ended", |seen| {
                node(seen, "profile-scan-stop").is_err()
                    && scenarios::scan_says(seen, |said| said.starts_with("Last scan"))
            })
            .await?;
        }
        "scan-details" => {
            // Its details: when the lists were read, and every count a row
            // that opens the scan's sets.
            let app = stage.app()?;
            scenarios::open_scan_details(app).await?;
            app.until("the scan's crossings", scenarios::crossings_offered)
                .await?;
        }
        "scan-question-theirs" => {
            // Another account's profile, opened from the own scan's
            // following in its details: its scan's question, which asks its
            // consent first, its cost read and nothing sent.
            let app = stage.app()?;
            app.click("scan-details-following").await?;
            // Its own title, not only a scan's rows: those of the set opened
            // before may still be shown for a moment.
            // The one account by its name, not the first row: the rows come
            // in another order from one run to the next.
            let theirs = |seen: &Answer| {
                (0..40).map(|at| format!("person#{at}")).find(|row| {
                    label(seen, row).is_ok_and(|said| {
                        said.strip_prefix("Open the profile of @me")
                            .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
                    })
                })
            };
            let seen = app
                .until("the scan's following", |seen| {
                    scenarios::results_shown(seen)
                        && label(seen, "title").is_ok_and(|title| title.starts_with("Accounts "))
                        && theirs(seen).is_some()
                })
                .await?;
            let row = theirs(&seen).context("their row")?;
            app.click(&row).await?;
            app.until_screen("profile").await?;
            app.until("their profile read", scenarios::profile_read)
                .await?;
            app.click("profile-scan").await?;
            app.until("their scan's question", |seen| {
                node(seen, "scan-question-confirm").is_ok()
                    && label(seen, "scan-question").is_ok_and(|title| title.starts_with("Scan @"))
            })
            .await?;
            pictures_settled(stage).await;
        }
        "people-incomplete" => {
            // No to the question; the own scan made again, its following
            // shown only in part by Instagram: the fans of the whole scan
            // before, dated, beside why the later read did not finish.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the question gone", |seen| {
                node(seen, "scan-question").is_err()
            })
            .await?;
            // One more followed moves the counter, so the scan walks the
            // following, which Instagram then shows only in part.
            stage.lab.world.person(world::SOMEONE, |someone| {
                someone.following.push(INCOMPLETE_ONE);
            });
            stage.lab.world.cap_list(world::SOMEONE, "following");
            let app = stage.app()?;
            app.click("account").await?;
            app.click("menu-profile").await?;
            // Left the profile it was on, another account's, for the own.
            app.until("the own profile read", |seen| {
                scenarios::profile_read(seen)
                    && label(seen, "title").is_ok_and(|title| title.contains("@someone"))
            })
            .await?;
            app.click("profile-scan").await?;
            app.until("the scan's question", |seen| {
                node(seen, "scan-question-confirm").is_ok()
            })
            .await?;
            app.click("scan-question-confirm").await?;
            app.until("the scan cut short", |seen| {
                node(seen, "profile-scan-stop").is_err()
                    && scenarios::scan_says(seen, |said| {
                        said.contains("only part of the following")
                    })
            })
            .await?;
            scenarios::open_scan_details(app).await?;
            app.click("profile-fans").await?;
            app.until("the fans, a later read short", |seen| {
                seen.screen == "scan"
                    && label(seen, "people-progress")
                        .is_ok_and(|said| said.contains("did not finish"))
            })
            .await?;
            pictures_settled(stage).await;
        }
        "home-scans" => {
            // Home: the own scan first, with its counts, then the other
            // accounts whose lists were read here, from what is stored.
            stage.lab.world.uncap_list(world::SOMEONE, "following");
            stage.lab.world.person(world::SOMEONE, |someone| {
                someone.following.retain(|pk| *pk != INCOMPLETE_ONE);
            });
            let app = stage.app()?;
            app.click("rail-home").await?;
            app.until("the scans on Home", |seen| {
                label(seen, "home-scan#0").is_ok_and(|said| said.contains("Last scan"))
                    && node(seen, "home-others").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "automation-suggestions" => {
            // No to the question; back in the editor of the first
            // automation, its action read of another account, and a name
            // begun that the accounts the list read go on.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the question gone", |seen| {
                node(seen, "list-question").is_err()
            })
            .await?;
            app.click("rail-automations").await?;
            app.until_screen("automations").await?;
            let seen = app
                .until("the automations or the first one", |seen| {
                    node(seen, "automation#0").is_ok() || node(seen, "automation-edit").is_ok()
                })
                .await?;
            if node(&seen, "automation#0").is_ok() {
                app.click("automation#0").await?;
            }
            app.until("its page", |seen| node(seen, "automation-edit").is_ok())
                .await?;
            app.click("automation-edit").await?;
            app.until("the flow", |seen| node(seen, "node#2").is_ok())
                .await?;
            app.click("node#2").await?;
            app.press("enter").await?;
            app.click("node-menu-configure").await?;
            app.until("the dialog", |seen| node(seen, "step-dialog").is_ok())
                .await?;
            app.click("action-other").await?;
            app.click("action-username").await?;
            app.type_in("user").await?;
            // The accounts known, and last the name as typed: no account
            // is called that.
            app.until("the accounts known suggested", |seen| {
                node(seen, "action-suggestion#1").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "palette" => {
            let app = stage.app()?;
            // The languages' list, open on the screen before, closes first,
            // then the settings: nothing opens over them.
            app.press("escape").await?;
            app.press("escape").await?;
            app.until("the settings closed", |seen| !seen.settings)
                .await?;
            app.press(if cfg!(target_os = "macos") {
                "cmd-k"
            } else {
                "ctrl-k"
            })
            .await?;
        }
        "paste-browsers" => {
            // The same computer with three browsers listed, and the list of
            // them open under the field.
            let start = Start {
                browsers: 3,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.click("account").await?;
            app.click("menu-switch").await?;
            app.click("menu-add").await?;
            app.until_screen("start").await?;
            app.click("start-paste").await?;
            app.until_screen("paste").await?;
            // The list comes once each browser has said its version, which
            // takes Chromium seconds on a loaded Linux.
            app.until("the browsers listed", |seen| {
                node(seen, "paste-browser").is_ok()
            })
            .await?;
            app.click("paste-browser").await?;
        }
        "stories" => {
            // The stories of the account in use over its profile, held at
            // the first as reduced motion opens them, with everything a
            // viewer shows of a story. The ring that offers them comes with
            // the profile query, which only the browser sends.
            stage.close().await?;
            stage.lab.world.story_shows(
                "3000000000000000001",
                world::Shows {
                    song: Some(("Night Drive".into(), "The Invented".into())),
                    reshared_from: Some("user3".into()),
                    mentions: vec!["user3".into(), "user4".into()],
                    made_with: Some("Ray-Ban Meta glasses".into()),
                    ..world::Shows::default()
                },
            );
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.click("account").await?;
            app.click("menu-profile").await?;
            app.until_screen("profile").await?;
            app.until("the profile read, its story up", |seen| {
                scenarios::profile_read(seen)
                    && label(seen, "profile-picture")
                        .is_ok_and(|picture| picture.ends_with("with a story"))
            })
            .await?;
            app.click("profile-picture").await?;
            app.click("profile-open-story").await?;
            app.until("the first story held", |seen| {
                label(seen, "stories-card").is_ok_and(|card| card == "Story 1 of 2")
                    && node(seen, "stories-waits").is_ok()
                    && node(seen, "stories-made-with").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "stories-menu" => {
            let app = stage.app()?;
            app.click("stories-options").await?;
            app.until("the story's options", |seen| {
                node(seen, "stories-open-browser").is_ok()
            })
            .await?;
        }
        "stories-highlights" => {
            // The options and the stories closed first, then the first
            // highlight from its cover: the other one beside it.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the options closed", |seen| {
                node(seen, "stories-menu").is_err()
            })
            .await?;
            app.press("escape").await?;
            app.until("the stories closed", |seen| {
                node(seen, "stories-viewer").is_err() && node(seen, "stories-leaving").is_err()
            })
            .await?;
            app.click("profile-highlight#0").await?;
            app.until("the first highlight held", |seen| {
                label(seen, "stories-card").is_ok_and(|card| card == "Trips, story 1 of 2")
                    && node(seen, "stories-waits").is_ok()
                    && node(seen, "stories-beside#1").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "profile-hover" => {
            // The highlight closed; the first post of the grid under the
            // pointer, its counts over its blurred picture. What the posts
            // opened next say of themselves is declared first.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the highlight closed", |seen| {
                node(seen, "stories-viewer").is_err() && node(seen, "stories-leaving").is_err()
            })
            .await?;
            scenarios::posts_shown(&stage.lab.world);
            let app = stage.app()?;
            hovered(app, "profile-tile#0").await?;
            app.until("its counts over its blur", |seen| {
                node(seen, "profile-tile-blur#0").is_ok()
                    && node(seen, "profile-tile-likes#0").is_ok()
            })
            .await?;
        }
        "post" => {
            // The carousel opened from its tile, at its first item, a photo,
            // its first page of comments read.
            let app = stage.app()?;
            app.click("profile-tile#0").await?;
            app.until("the post open", |seen| {
                post_shown(seen)
                    && label(seen, "post-media").is_ok_and(|said| said.starts_with("Photo, 1 of 2"))
            })
            .await?;
            pictures_settled(stage).await;
            pointer_away(stage.app()?).await?;
        }
        "post-carousel" => {
            // Its second item, a video, held at its first frame as reduced
            // motion holds it.
            let app = stage.app()?;
            app.click("post-next").await?;
            app.until("the video held", |seen| {
                label(seen, "post-media").is_ok_and(|said| said.starts_with("Video, 2 of 2"))
                    && label(seen, "post-play-pause").is_ok_and(|said| said == "Play")
            })
            .await?;
            pointer_away(app).await?;
        }
        "post-comments" => {
            // Every comment read on to the last, then the panel turned to
            // them, the first one's replies open and every author's picture
            // in.
            let app = stage.app()?;
            let seen = app.look().await?;
            let (left, top, width, height) = scenarios::bounds(&seen, "post-panel-scroll")?;
            let (x, y) = (left + width / 2.0, top + height / 2.0);
            let last = format!("post-comment#{}", world::COMMENTS - 1);
            let since = Instant::now();
            loop {
                let seen = app
                    .point(x, y, snob_desktop::control::Pointing::Wheel(100_000.0))
                    .await?;
                if node(&seen, &last).is_ok() {
                    break;
                }
                if since.elapsed() > crate::drive::SOON {
                    bail!("never got to: every comment read");
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            panel_turned_to(app, "post-replies#0", -8.0).await?;
            app.click("post-replies#0").await?;
            app.until("the replies open", |seen| {
                node(seen, "post-reply#2").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
            let app = stage.app()?;
            panel_turned_to(app, "post-comments", 1.0).await?;
            pointer_away(app).await?;
        }
        "post-people" => {
            // Back on its photo, the panel at its top, and the list of the
            // post's people open under the header, every picture in.
            let app = stage.app()?;
            app.click("post-previous").await?;
            app.until("the photo back", |seen| {
                label(seen, "post-media").is_ok_and(|said| said.starts_with("Photo, 1 of 2"))
            })
            .await?;
            turned(app, "post-panel-scroll", 0.0).await?;
            app.click("post-people-toggle").await?;
            app.until("the people listed", |seen| {
                node(seen, "post-people").is_ok() && node(seen, "post-person#5").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
            pointer_away(stage.app()?).await?;
        }
        "post-tags" => {
            // The list folded, and the people placed on the photo shown.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the people folded", |seen| {
                node(seen, "post-people").is_err()
            })
            .await?;
            app.click("post-tags").await?;
            app.until("the people placed", |seen| {
                node(seen, "post-tag#0").is_ok() && node(seen, "post-tag#1").is_ok()
            })
            .await?;
            tokio::time::sleep(Duration::from_millis(600)).await;
            pointer_away(app).await?;
        }
        "profile-reels" => {
            // The post closed, focus back on its tile; the Reels tab chosen,
            // its tiles in.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the post closed", |seen| node(seen, "post-viewer").is_err())
                .await?;
            app.click("profile-tab#1").await?;
            app.until("the reels", |seen| {
                node(seen, "profile-tile#0").is_ok()
                    && label(seen, "profile-tile#0").is_ok_and(|said| said.starts_with("Reel"))
            })
            .await?;
            pictures_settled(stage).await;
            pointer_away(stage.app()?).await?;
        }
        "scan-details-reels" => {
            // The scan's details over the tab's tiles: what floats over the
            // pictures shows them through its glass as light.
            scenarios::open_scan_details(stage.app()?).await?;
            pointer_away(stage.app()?).await?;
        }
        "settings-reels" => {
            // The details closed; the settings over the tab's tiles, a
            // section turned until its name is in the strip: the card and
            // the strip are one glass, lit by the pictures under them.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the details closed", |seen| {
                node(seen, "scan-details").is_err()
            })
            .await?;
            app.press(SETTINGS_KEYS).await?;
            app.until_settings().await?;
            to_the_section(app, "settings-mcp").await?;
            pointer_away(app).await?;
        }
        "post-reel" => {
            // The settings closed; a reel of the tab opened, held at its
            // first frame.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("the settings closed", |seen| !seen.settings)
                .await?;
            app.click("profile-tile#1").await?;
            app.until("the reel held", |seen| {
                post_shown(seen) && label(seen, "post-play-pause").is_ok_and(|said| said == "Play")
            })
            .await?;
            pictures_settled(stage).await;
            pointer_away(stage.app()?).await?;
        }
        "reels-loading" => {
            // Hold the reels feed's first page so the loading spinner and label
            // stay visible across every look. Kept last in SCREENS so no later
            // screen waits on the held browser-owner request.
            stage.close().await?;
            stage.lab.world.hold_clips(Some(Duration::from_secs(20)));
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            // The window's opening starts the browser, and the band says the
            // engine is being prepared only when Reels is pressed before it
            // is up: pressed after, every run takes the same pictures.
            app.until("the engine's browser up", |seen| seen.engine_up)
                .await?;
            app.click("rail-reels").await?;
            app.until_screen("reels").await?;
            app.until("reels loading", |seen| {
                node(seen, "reels-loading-label").is_ok()
            })
            .await?;
        }
        "reels-paused" => {
            // Reels entered under reduce_motion + --still-reels: frame 0 held
            // paused with big play glyph and progress bar at 0.
            stage.close().await?;
            stage.lab.world.hold_clips(None);
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.click("rail-reels").await?;
            app.until_screen("reels").await?;
            // With what shows of the next reel under it, which comes once
            // that reel's first frame is decoded.
            app.until("first reel frame paused", |seen| {
                node(seen, "reels-author").is_ok()
                    && node(seen, "reels-paused-glyph").is_ok()
                    && node(seen, "reels-peek-next").is_ok()
            })
            .await?;
        }
        "reels" => {
            // Playing state: clicking play/pause removes the play glyph regardless
            // of where Tab left focus; --fixed-now keeps the progress bar at 0 for
            // pixel-stable pictures. A frame played follows the one held while
            // paused, which is decoded apart and drawn a shade off it.
            let app = stage.app()?;
            let held = app.look().await?.presented;
            app.click("reels-play-pause").await?;
            app.until("first reel playing", |seen| {
                node(seen, "reels-paused-glyph").is_err()
                    && label(seen, "reels-play-pause").is_ok_and(|l| l == "Pause")
                    && seen.presented > held
            })
            .await?;
        }
        "reels-comments" => {
            // Open the comments side panel beside the playing reel.
            let app = stage.app()?;
            app.click("reels-comments").await?;
            app.until("comments panel loaded", |seen| {
                node(seen, "reels-comments-panel").is_ok() && node(seen, "reels-comment#0").is_ok()
            })
            .await?;
        }
        "reels-share" => {
            // Close comments and open the share menu anchored to Share.
            let app = stage.app()?;
            app.press("escape").await?;
            app.until("comments closed", |seen| {
                node(seen, "reels-comments-panel").is_err()
            })
            .await?;
            app.click("reels-share").await?;
            app.until("share menu open", |seen| {
                node(seen, "reels-share-menu").is_ok() && node(seen, "reels-copy-link").is_ok()
            })
            .await?;
        }
        "reels-end" => {
            // Close share menu if open, then walk the fake's 47-reel feed to its end screen.
            let app = stage.app()?;
            let seen = app.look().await?;
            if node(&seen, "reels-share-menu").is_ok() {
                app.press("escape").await?;
                app.until("share menu closed", |seen| {
                    node(seen, "reels-share-menu").is_err()
                })
                .await?;
            }
            // Bounded by a while without a step on, not by a count: the
            // feed's next page takes what the machine's load makes it.
            let mut moved = Instant::now();
            while moved.elapsed() < Duration::from_secs(10) {
                let seen = app.look().await?;
                if node(&seen, "reels-end-text").is_ok() {
                    break;
                }
                if node(&seen, "reels-next").is_ok_and(|n| n.disabled != Some(true)) {
                    app.press("j").await?;
                    moved = Instant::now();
                } else {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            }
            app.until("end of feed", |seen| {
                node(seen, "reels-end-text").is_ok() && node(seen, "reels-back-to-first").is_ok()
            })
            .await?;
        }
        "reels-failed" => {
            // Without a browser page attached, entering /reels/ shows the
            // failure screen cleanly.
            let start = Start {
                still_reels: true,
                through_the_browser: false,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.click("rail-reels").await?;
            app.until_screen("reels").await?;
            app.until("reels failed", |seen| {
                node(seen, "reels-feed-failed-text").is_ok() && node(seen, "reels-retry").is_ok()
            })
            .await?;
        }
        "reels-paused-until" => {
            // Seed a deterministic future cooldown (2030-01-01 12:10 UTC) in
            // the active account's database so the time reads identically.
            stage.close().await?;
            seed_reels_cooldown(&stage.root, 1_893_499_800)?;
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.click("rail-reels").await?;
            app.until_screen("reels").await?;
            app.until("reels paused until", |seen| {
                node(seen, "reels-paused-text").is_ok() && node(seen, "reels-retry").is_ok()
            })
            .await?;
        }
        "reels-no-ffmpeg" => {
            // Clear the seeded cooldown and start with SNOB_FFMPEG=missing so
            // the upfront ffmpeg check renders the install command screen.
            stage.close().await?;
            clear_reels_cooldown(&stage.root)?;
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                no_ffmpeg: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.click("rail-reels").await?;
            app.until_screen("reels").await?;
            app.until("no ffmpeg screen", |seen| {
                node(seen, "reels-no-ffmpeg-text").is_ok() && node(seen, "reels-look-again").is_ok()
            })
            .await?;
        }
        "reels-no-ffmpeg-es" => {
            // Same screen in Spanish: one install command with no English prose.
            stage.close().await?;
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                no_ffmpeg: true,
                locale: Some("es".into()),
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.click("rail-reels").await?;
            app.until_screen("reels").await?;
            app.until("no ffmpeg screen in Spanish", |seen| {
                label(seen, "reels-no-ffmpeg-text").is_ok_and(|said| {
                    said.contains("Instálalo con") && !said.contains(" or ") // i18n-allow
                }) && label(seen, "reels-look-again").is_ok_and(|said| said == "Buscar de nuevo") // i18n-allow
            })
            .await?;
        }
        "home-feed" => {
            // Home with its stories, not seen first, its feed, and the
            // summary beside them with the scans stored; under the small
            // window and twice the text the summary stands above the feed.
            // The engine cannot read the tray and the feed yet: the app's
            // invented ones stand in for them.
            stage.close().await?;
            let start = Start {
                feed_fixtures: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.until("the feed beside the summary", |seen| {
                node(seen, "home-story#0").is_ok()
                    && node(seen, "home-feed-post#3").is_ok()
                    && label(seen, "home-scan#0").is_ok_and(|said| said.contains("Last scan"))
            })
            .await?;
            pictures_settled(stage).await;
        }
        "home-feed-pressed" => {
            // The first post's heart and bookmark pressed: both filled, as
            // the invented feed answers a press.
            // The page turned just far enough to bring them in.
            let app = stage.app()?;
            hovered(app, "home-post-like#0").await?;
            app.click("home-post-like#0").await?;
            app.click("home-post-bookmark#0").await?;
            pointer_away(app).await?;
            app.until("the first post liked and saved", |seen| {
                label(seen, "home-post-like#0").is_ok_and(|said| said == "Unlike")
                    && label(seen, "home-post-bookmark#0")
                        .is_ok_and(|said| said == "Remove from saved")
            })
            .await?;
        }
        "stories-liked" => {
            // The first reel of Home's tray opened and its story liked: the
            // heart filled, as the invented world answers the like.
            stage.close().await?;
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.until("the tray read", |seen| node(seen, "home-story#0").is_ok())
                .await?;
            app.click("home-story#0").await?;
            app.until("the story held, its heart up", |seen| {
                label(seen, "stories-like").is_ok_and(|said| said == "Like")
                    && node(seen, "stories-waits").is_ok()
            })
            .await?;
            hovered(app, "stories-like").await?;
            app.click("stories-like").await?;
            pointer_away(app).await?;
            app.until("the story liked", |seen| {
                label(seen, "stories-like").is_ok_and(|said| said == "Unlike")
            })
            .await?;
            pictures_settled(stage).await;
        }
        "stories-seen-on" => {
            // Incognito turned off: the first reel of Home's tray opened and
            // held, its mask an open eye that says its owner is told.
            stage.close().await?;
            let paths = snob_engine::local::paths::AppPaths::rooted_at(&stage.root);
            snob_engine::local::app_settings::change(&paths, |stored| {
                stored.incognito = Some(false);
            })?;
            let start = Start {
                still_reels: true,
                through_the_browser: true,
                ..stage.start.clone()
            };
            let app = stage.open_with(start).await?;
            app.until_screen("home").await?;
            app.until("the tray read", |seen| node(seen, "home-story#0").is_ok())
                .await?;
            app.click("home-story#0").await?;
            app.until("the story held, Incognito off", |seen| {
                label(seen, "stories-incognito")
                    .is_ok_and(|said| said.starts_with("Incognito is off"))
                    && node(seen, "stories-waits").is_ok()
            })
            .await?;
            pictures_settled(stage).await;
        }
        "repost-question" => {
            // The first post's repost pressed: the question it asks before
            // anything is sent, focus on "Cancel".
            let app = stage.app()?;
            hovered(app, "home-post-repost#0").await?;
            app.click("home-post-repost#0").await?;
            pointer_away(app).await?;
            app.until("the question a repost asks", |seen| {
                shown(seen, "home-repost-question")
            })
            .await?;
        }
        other => bail!("no screen is called {other}"),
    }
    // Whatever moves has come to rest.
    tokio::time::sleep(Duration::from_millis(350)).await;
    Ok(())
}

/// Writes a deterministic session cooldown into the active account's SQLite
/// database for the `reels-paused-until` visual baseline.
fn seed_reels_cooldown(root: &Path, until_secs: i64) -> anyhow::Result<()> {
    let paths = snob_engine::local::paths::AppPaths::rooted_at(root);
    let registry = snob_engine::session::account::load_registry(&paths)?;
    let pk = registry
        .active
        .context("no active account for reels cooldown")?;
    let until_ms = snob_core::clock::EpochMs::new(until_secs * 1_000);
    let set_at_ms = snob_core::clock::EpochMs::new((until_secs - 3_600) * 1_000);
    snob_engine::session::budget::seed_session_cooldown_for_test(
        &paths.account(pk),
        until_ms,
        set_at_ms,
        "rate_limited",
        1,
    )
}

/// A client asks while the app is open: the list shows it.
async fn a_client_asking(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    seed_a_client_asking(&stage.root)?;
    let app = stage.app()?;
    app.until("the client asking", |seen| {
        shown(seen, "settings-mcp-asking-0")
    })
    .await?;
    settings_turned_to(app, "settings-mcp-grants-label", 1.0).await
}

/// Allow… asks for the code the client's page shows.
async fn allowing_a_client(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.app()?;
    app.click("settings-mcp-allow-0").await?;
    app.until("the question", |seen| shown(seen, "mcp-allow-question"))
        .await?;
    Ok(())
}

/// The question allowing a client closed, when it is open.
async fn no_client_allowed(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.app()?;
    if shown(&app.look().await?, "mcp-allow-question") {
        app.click("mcp-allow-cancel").await?;
        app.until("the question closed", |seen| {
            !shown(seen, "mcp-allow-question")
        })
        .await?;
    }
    Ok(())
}

/// A client of Grok's asking to be allowed, as `snob mcp --listen --oauth`
/// keeps one: its code goes to grok.com. **Asked an hour ahead**: the
/// engine forgets an ask after `ANSWER_WITHIN` of the real clock, and on a
/// slow runner the walk reaches `settings-reels`, which shows it again,
/// later than that.
fn seed_a_client_asking(root: &Path) -> anyhow::Result<()> {
    use snob_engine::agents::mcp_server::oauth::{Ask, Oauth, Redirect};
    let paths = snob_engine::local::paths::AppPaths::rooted_at(root);
    let oauth = Oauth::at(&paths);
    let now = snob_core::clock::EpochMs::new(snob_core::clock::now_ms().get() + 3_600_000);
    let sends_to = "https://grok.com/oauth/callback";
    let client = oauth
        .register(&[sends_to.to_string()], now)?
        .context("the client was not registered")?;
    let redirect = Redirect::parse(sends_to).context("no redirect")?;
    oauth.ask(
        &Ask {
            client_id: &client.id,
            document: None,
            redirect: &redirect,
            state: None,
            challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        },
        now,
    )?;
    Ok(())
}

fn seed_an_offer(root: &Path) -> anyhow::Result<()> {
    let paths = snob_engine::local::paths::AppPaths::rooted_at(root);
    snob_engine::telemetry::offer::seed_for_test(&paths, snob_core::telemetry::OfferAfter::Failure)
}

fn clear_reels_cooldown(root: &Path) -> anyhow::Result<()> {
    let paths = snob_engine::local::paths::AppPaths::rooted_at(root);
    let registry = snob_engine::session::account::load_registry(&paths)?;
    if let Some(pk) = registry.active {
        snob_engine::session::budget::clear_session_cooldown_for_test(&paths.account(pk))?;
    }
    Ok(())
}

/// The scan the pictures show going: its job's directory, written as its
/// supervisor writes one, and its lock, held here until it is ended.
static SEEDED: std::sync::Mutex<Option<(PathBuf, std::fs::File)>> = std::sync::Mutex::new(None);

/// A scan of the own lists of the account in use going: a page of its
/// followers read, said in its log. **No job runs**: what goes on is
/// written down here, so a picture is the same on every run.
fn seed_a_scan(root: &Path) -> anyhow::Result<()> {
    use snob_engine::jobs;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(root);
    let account = paths.account(snob_core::Pk::new(world::SOMEONE));
    let now = snob_core::clock::now_ms().get();
    let id = jobs::id::new(u64::try_from(now)?)?;
    let dir = account.job_dir(&id);
    snob_engine::local::fs_security::create_private_dir(&dir)?;
    let job = jobs::Job {
        schema: jobs::SCHEMA,
        id: id.to_string(),
        created_at: now,
        viewer_pk: account.pk(),
        tool: None,
        arguments: serde_json::Value::Null,
        argv: ["scan", "--format", "json"].map(String::from).to_vec(),
        globals: Vec::new(),
        estimate: None,
        detached: Some(jobs::Detached::LeftJob),
        started_by: Some("the harness".into()),
        max_wait_seconds: None,
    };
    jobs::write(&dir, "job.json", &job)?;
    let page = serde_json::json!({ "progress": {
        "at": now, "event": "page", "page": 1, "accounts": 12, "of": 25, "list": "followers",
    }});
    std::fs::write(jobs::file(&dir, "err.log"), format!("{page}\n"))?;
    let lock = snob_engine::local::fs_security::try_lock_file(&jobs::file(&dir, "lock"))?
        .context("the seeded scan's lock is held")?;
    *SEEDED
        .lock()
        .map_err(|_| anyhow::anyhow!("the seeded scan poisoned"))? = Some((dir, lock));
    Ok(())
}

/// The account `someone` follows for the picture of a later read cut
/// short, and no longer after it.
const INCOMPLETE_ONE: u64 = world::FIRST_USER + 20;

/// The moment the app reads a scan's progress against: the one a test build
/// told `--fixed-storage` says every list was read at, else now.
fn scan_clock(stage: &Stage<'_>) -> i64 {
    if stage.start.fixed_storage {
        1_790_000_000
    } else {
        snob_core::clock::now().get()
    }
}

/// Writes `progress` as the newest line of the scan [`seed_a_scan`] wrote
/// down, as its walk would.
fn say_in_the_seeded_scan(progress: serde_json::Value) -> anyhow::Result<()> {
    use snob_engine::jobs;
    let seeded = SEEDED
        .lock()
        .map_err(|_| anyhow::anyhow!("the seeded scan poisoned"))?;
    let Some((dir, _)) = seeded.as_ref() else {
        bail!("no scan was seeded");
    };
    let log = jobs::file(dir, "err.log");
    let mut said = std::fs::read_to_string(&log)?;
    said.push_str(&format!(
        "{}\n",
        serde_json::json!({ "progress": progress })
    ));
    std::fs::write(&log, said)?;
    Ok(())
}

/// Ends the scan [`seed_a_scan`] wrote down, whole.
fn end_the_seeded_scan() -> anyhow::Result<()> {
    use snob_engine::jobs;
    let Some((dir, lock)) = SEEDED
        .lock()
        .map_err(|_| anyhow::anyhow!("the seeded scan poisoned"))?
        .take()
    else {
        bail!("no scan was seeded");
    };
    let now = snob_core::clock::now_ms().get();
    let state = jobs::State {
        status: jobs::Status::Succeeded,
        started_at: now,
        updated_at: now,
        finished_at: Some(now),
        exit_number: Some(0),
        cancel: false,
        failure: None,
        supervisor_pid: None,
        child_pid: None,
    };
    jobs::write(&dir, "state.json", &state)?;
    drop(lock);
    Ok(())
}

/// Waits until nothing has come into the run's caches for a while: the
/// pictures a screen asks for are all there before it is pictured. It
/// gives up waiting, without failing, after [`SETTLED_WITHIN`].
async fn pictures_settled(stage: &Stage<'_>) {
    let since = Instant::now();
    let mut kept = cached(&stage.root);
    let mut still = Instant::now();
    while since.elapsed() < SETTLED_WITHIN && still.elapsed() < Duration::from_millis(1200) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let now = cached(&stage.root);
        if now != kept {
            kept = now;
            still = Instant::now();
        }
    }
}

const SETTLED_WITHIN: Duration = Duration::from_secs(20);

/// How many files every `cache` directory under `root` holds, and their
/// bytes.
fn cached(root: &Path) -> (usize, u64) {
    let mut found = (0, 0);
    let mut folders = vec![(root.to_path_buf(), false)];
    while let Some((folder, inside)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                let cache = inside || path.file_name().is_some_and(|name| name == "cache");
                folders.push((path, cache));
            } else if inside {
                found.0 += 1;
                found.1 += entry.metadata().map_or(0, |file| file.len());
            }
        }
    }
    found
}

/// A screen not reached, with a picture of where the app was instead and
/// its log.
async fn not_reached(
    stage: &mut Stage<'_>,
    out: &Path,
    suite: &str,
    screen: &str,
    mut outcome: Outcome,
) -> Outcome {
    let failures = out.join("failures");
    if let Ok(app) = stage.app() {
        let picture = failures.join(format!("{suite}-{screen}.png"));
        if app.capture(&picture).await.is_ok() {
            outcome
                .pictures
                .push(("where it was instead".to_string(), picture));
        }
        outcome.log = app.keep_logs(&failures, &format!("{suite}-{screen}"));
    }
    outcome
}

/// How the system is set up for one picture of a screen.
#[derive(Clone, Copy)]
struct Looks {
    name: &'static str,
    dark: bool,
    contrast: bool,
    text_scale: f32,
    window: (f32, f32),
}

const USUAL: Looks = Looks {
    name: "light",
    dark: false,
    contrast: false,
    text_scale: 1.0,
    window: (1100.0, 760.0),
};

const LOOKS: [Looks; 7] = [
    USUAL,
    Looks {
        name: "dark",
        dark: true,
        ..USUAL
    },
    Looks {
        name: "light-contrast",
        contrast: true,
        ..USUAL
    },
    Looks {
        name: "dark-contrast",
        dark: true,
        contrast: true,
        ..USUAL
    },
    Looks {
        name: "text-200",
        text_scale: 2.0,
        ..USUAL
    },
    Looks {
        name: "small-window",
        window: (800.0, 600.0),
        ..USUAL
    },
    // Wider and taller than the window opens at, and than a runner's display.
    Looks {
        name: "large-window",
        window: (1600.0, 1000.0),
        ..USUAL
    },
];

/// The system set up as `looks` says and the window made its size, once the
/// app is drawn with them: what the system says and a resize reach the
/// window as tasks of their own, after the request that said them is
/// answered.
async fn look_like(app: &mut Driven, looks: Looks) -> anyhow::Result<Answer> {
    app.say(Said::Dark(looks.dark)).await?;
    app.say(Said::MoreContrast(looks.contrast)).await?;
    app.say(Said::TextScale(looks.text_scale)).await?;
    let (width, height) = looks.window;
    app.resize(width, height).await?;
    app.until(&format!("the {} look", looks.name), |seen| {
        wears(seen, looks)
    })
    .await
}

/// Whether the window is drawn as `looks` says, at its size.
fn wears(seen: &Answer, looks: Looks) -> bool {
    let (width, height) = looks.window;
    seen.dark == looks.dark
        && seen.more_contrast == looks.contrast
        && seen.text_scale == looks.text_scale
        && (seen.window[0] - width).abs() < 0.5
        && (seen.window[1] - height).abs() < 0.5
}

/// The window once three frames in a row are drawn alike and the last asks
/// for no other. What a view fits to the size it was last drawn at, as the
/// editor's canvas is, comes a frame and a task later than a resize: so
/// each look draws a frame first (`draw`), and the task a frame starts has
/// run on the window's thread before the next request, which waits behind
/// it, is answered. Three alike are then a window that no longer moves,
/// whatever the machine's load, where looks alone could be three of a
/// window not drawn again yet; and what comes in, goes or fades asks for
/// frames until it is done ([`Answer::moving`]), where its place does not
/// change. Something that keeps moving is taken as it is after
/// `SETTLE_AT_MOST`.
async fn settled(app: &mut Driven) -> anyhow::Result<Answer> {
    const SETTLE_AT_MOST: Duration = Duration::from_secs(3);
    let alike = |one: &Answer, other: &Answer| {
        one.window == other.window
            && one.nodes.len() == other.nodes.len()
            && one
                .nodes
                .iter()
                .zip(&other.nodes)
                .all(|(a, b)| a.id == b.id && a.bounds == b.bounds)
    };
    let since = Instant::now();
    let mut seen = app.draw().await?;
    let mut same = 0;
    loop {
        tokio::time::sleep(Duration::from_millis(40)).await;
        let again = app.draw().await?;
        same = if alike(&seen, &again) { same + 1 } else { 0 };
        seen = again;
        if (same >= 2 && !seen.moving) || since.elapsed() > SETTLE_AT_MOST {
            return Ok(seen);
        }
    }
}

/// Is the control `id` drawn, where a list may have it turned out of sight.
fn shown(seen: &Answer, id: &str) -> bool {
    seen.nodes.iter().any(|node| node.id == id)
}

/// How far the profile is turned under the band, and a list of people in
/// its own box, at the usual text.
const PROFILE_TURN: f32 = 240.0;
/// Past where a section's name goes into the strip over its rows.
const SETTINGS_TURN: f32 = 120.0;
const PEOPLE_TURN: f32 = 300.0;

/// A list turned to a part of it, turned again in each look: its scroll is
/// kept in pixels, which the larger text or the smaller window would leave
/// on another part. Nothing for any other screen.
async fn turned_for(app: &mut Driven, screen: &str, looks: Looks) -> anyhow::Result<()> {
    let (over, by) = match screen {
        "settings-mcp-permissions" | "settings-mcp-advanced" => {
            return settings_turned_to(app, screen, looks.text_scale).await;
        }
        "settings-mcp-exposed" => {
            return settings_turned_to(app, "settings-mcp-permissions", looks.text_scale).await;
        }
        "settings-accounts" => ("settings-list", 100_000.0),
        "settings-reels" => ("settings-list", SETTINGS_TURN * looks.text_scale),
        "profile-scrolled" => ("panel", PROFILE_TURN * looks.text_scale),
        "people-scrolled" => ("people-list", PEOPLE_TURN * looks.text_scale),
        "profile-hover" => return hovered(app, "profile-tile#0").await,
        "post-comments" => {
            panel_turned_to(app, "post-comments", 1.0).await?;
            return pointer_away(app).await;
        }
        "post" | "post-carousel" | "post-people" | "post-tags" | "profile-reels"
        | "scan-details-reels" | "post-reel" => {
            return pointer_away(app).await;
        }
        _ => return Ok(()),
    };
    turned(app, over, by).await
}

/// The pointer over `id`, the page turned first from its top just far
/// enough to bring it whole into the window, once what it shows has come in.
async fn hovered(app: &mut Driven, id: &str) -> anyhow::Result<()> {
    use snob_desktop::control::Pointing;
    let seen = app.look().await?;
    let (left, top, width, _) = crate::scenarios::bounds(&seen, id)?;
    let (x, y) = (
        left + width / 2.0,
        (top + 8.0).clamp(frame_top(&seen) + 8.0, seen.window[1] - 40.0),
    );
    app.point(x, y, Pointing::Wheel(-100_000.0)).await?;
    let seen = app.look().await?;
    let (_, top, _, height) = crate::scenarios::bounds(&seen, id)?;
    let below = top + height + UNDER_WHAT_STAYS - seen.window[1];
    if below > 0.0 {
        app.point(x, y, Pointing::Wheel(below)).await?;
    }
    // Off it first: a turn under a still pointer is no coming over it.
    pointer_away(app).await?;
    let seen = app.look().await?;
    let (left, top, width, height) = crate::scenarios::bounds(&seen, id)?;
    app.point(left + width / 2.0, top + height / 2.0, Pointing::Move)
        .await?;
    settled(app).await.map(drop)
}

/// Where what lies under the band starts.
fn frame_top(seen: &Answer) -> f32 {
    crate::scenarios::bounds(seen, "band").map_or(0.0, |(_, top, _, height)| top + height)
}

/// The post's panel turned from its top until the top of `to` is `past`
/// its own top (under it when negative), once the window rests. A
/// section's top line, a pixel past it, never doubles the header's.
async fn panel_turned_to(app: &mut Driven, to: &str, past: f32) -> anyhow::Result<()> {
    use snob_desktop::control::Pointing;
    let seen = app.look().await?;
    let (left, top, width, height) = crate::scenarios::bounds(&seen, "post-panel-scroll")?;
    let (x, y) = (left + width / 2.0, top + height / 2.0);
    app.point(x, y, Pointing::Wheel(-100_000.0)).await?;
    let seen = app.look().await?;
    let (_, at, _, _) = crate::scenarios::bounds(&seen, to)?;
    let (_, from, _, _) = crate::scenarios::bounds(&seen, "post-panel-scroll")?;
    app.point(x, y, Pointing::Wheel(at - from + past)).await?;
    settled(app).await.map(drop)
}

/// The pointer moved off what a picture shows, to the window's bottom left
/// corner: under a post it is the veil's, and on a page an empty rail's.
async fn pointer_away(app: &mut Driven) -> anyhow::Result<()> {
    let seen = app.look().await?;
    app.point(
        4.0,
        seen.window[1] - 4.0,
        snob_desktop::control::Pointing::Move,
    )
    .await?;
    Ok(())
}

/// Whether the post viewer shows a post read, its first comment in.
fn post_shown(seen: &Answer) -> bool {
    node(seen, "post-owner").is_ok()
        && node(seen, "post-comment#0").is_ok()
        && node(seen, "post-loading").is_err()
}

/// How far under what stays over a list a heading turned to is left.
const UNDER_WHAT_STAYS: f32 = 24.0;

/// The settings' section whose title is `heading`, shown by its name in
/// the column: `settings-mcp` by `settings-category-mcp`.
async fn to_the_section(app: &mut Driven, heading: &str) -> anyhow::Result<()> {
    let category = heading.replacen("settings-", "settings-category-", 1);
    app.click(&category).await?;
    app.until("the section", |seen| shown(seen, heading))
        .await?;
    Ok(())
}

/// The settings' rows turned from their top down until `to` is just under
/// what stays over them, once the window rests: the strip their X is in
/// beside the sections, or the one a section turned shows its name in where
/// they are over the rows (36 at the usual text, `STRIP_STACKED` in
/// `ui::screens::settings`). Where a row starts depends on the text's size
/// and on what is kept.
async fn settings_turned_to(app: &mut Driven, to: &str, text_scale: f32) -> anyhow::Result<()> {
    let seen = app.look().await?;
    let (left, top, width, height) = crate::scenarios::bounds(&seen, "settings-list")?;
    let (x, y) = (left + width / 2.0, top + height / 2.0);
    app.point(x, y, snob_desktop::control::Pointing::Wheel(-100_000.0))
        .await?;
    let seen = app.look().await?;
    let (_, at, _, _) = crate::scenarios::bounds(&seen, to)?;
    let (_, stays, _, tall) = crate::scenarios::bounds(&seen, "settings-close")?;
    let clear = (stays + tall).max(top + 36.0 * text_scale) + UNDER_WHAT_STAYS;
    app.point(x, y, snob_desktop::control::Pointing::Wheel(at - clear))
        .await?;
    settled(app).await.map(drop)
}

/// What `over` holds, turned from its top down by `by`, once the window
/// rests. The wheel is over its middle, or low in the window where it
/// reaches further down than the window.
async fn turned(app: &mut Driven, over: &str, by: f32) -> anyhow::Result<()> {
    let seen = app.look().await?;
    let (left, top, width, height) = crate::scenarios::bounds(&seen, over)?;
    let low = crate::scenarios::bounds(&seen, "rail")
        .map_or(f32::MAX, |(_, top, _, height)| top + height - 120.0);
    let (x, y) = (left + width / 2.0, (top + height / 2.0).min(low));
    app.point(x, y, snob_desktop::control::Pointing::Wheel(-100_000.0))
        .await?;
    if by > 0.0 {
        app.point(x, y, snob_desktop::control::Pointing::Wheel(by))
            .await?;
    }
    settled(app).await.map(drop)
}

/// The screens a reel's video, or a post's, is drawn on.
const REEL_SHOWN: [&str; 8] = [
    "post-carousel",
    "post-comments",
    "post-reel",
    "reels-paused",
    "reels",
    "reels-comments",
    "reels-share",
    "reels-end",
];

/// The screens pictured with the pointer where the test left it: what
/// shows only under it.
const POINTED: [&str; 1] = ["profile-hover"];

/// How long after its column changed a reel's video is the new size: the
/// player starts it again `RESIZE_SETTLE` after the last change and draws
/// the frames it has until the first of the new ones comes, which took well
/// under a second here (2026-12-10). The approved pictures show each look
/// over the video as the look before left it, so a look that changed the
/// column is given this long before the next one changes it again.
const VIDEO_RESIZED_WITHIN: Duration =
    snob_desktop::player::RESIZE_SETTLE.saturating_add(Duration::from_secs(1));

/// Does this look change the size of what a screen is laid out in.
fn resized(look: Looks) -> bool {
    look.window != USUAL.window || look.text_scale != USUAL.text_scale
}

/// Where the approved pictures of this system are kept.
fn approved_dir() -> PathBuf {
    app_dir()
        .join("tests")
        .join("approved")
        .join(std::env::consts::OS)
}

/// The screens whose glass is lit by the pictures under it, which a filtered
/// run drives through every look, pictured or not, even when none of their
/// pictures is wanted: a post opened later over the same pictures draws
/// their light as these looks left it. Measured: without them
/// `post-reel.large-window` differs from a whole run's by 20 pixels at the
/// video's seam, and either screen's seven looks are enough, none of their
/// subsets (2026-12-15).
///
/// A screen with a picture wanted is driven through all its looks as well,
/// those not wanted being no more than not pictured: stopped after
/// `post-reel.small-window`, `reels-comments.text-200` later differs from a
/// whole run's in 1,573 pixels, none by more than the tolerance.
const LIGHT_FROM_PICTURES: [&str; 2] = ["scan-details-reels", "settings-reels"];

/// Gives a video the time to take the size a look gave it, on the screens
/// it is drawn on.
async fn video_resized(screen: &str, look: Looks) {
    if REEL_SHOWN.contains(&screen) && resized(look) {
        tokio::time::sleep(VIDEO_RESIZED_WITHIN).await;
    }
}

/// `screen` in `look`, ready to be pictured.
async fn posed(app: &mut Driven, screen: &str, look: Looks) -> anyhow::Result<()> {
    look_like(app, look).await?;
    settled(app).await?;
    turned_for(app, screen, look).await
}

/// A picture of every screen in every look, against the approved ones: of
/// those the filter words name, when there are any, with every screen up to
/// the last of them reached as ever. A screen with a picture wanted goes
/// through all its looks, the others only not pictured.
async fn visual(lab: &Lab, asked: &Asked) -> Vec<Outcome> {
    let wanted = Wanted(&asked.filters);
    let walk = walk_to(&wanted, pictures_of);
    if walk == 0 {
        return Vec::new();
    }
    let mut outcomes = Vec::new();
    // The pictures show reels as nobody has liked them, whatever the
    // behavior suite liked in the same world before.
    lab.world.forget_likes();
    let start = Start {
        reduce_motion: true,
        fixed_storage: true,
        fixed_now: Some(scenarios::FIXED_NOW),
        ..lab.start()
    };
    let mut stage = match stage(lab, &asked.out, "visual", start) {
        Ok(stage) => stage,
        Err(e) => {
            return vec![Outcome::of("visual", "setup", Instant::now()).failed(format!("{e:#}"))];
        }
    };
    let shots = asked.out.join("shots");
    for screen in &SCREENS[..walk] {
        let screen = *screen;
        let since = Instant::now();
        if let Err(e) = reach(&mut stage, screen).await {
            let failed = Outcome::of("visual", screen, since).failed(format!("{e:#}"));
            outcomes.push(not_reached(&mut stage, &asked.out, "visual", screen, failed).await);
            break;
        }
        if NOT_PICTURED.contains(&screen) {
            continue;
        }
        let driven = LIGHT_FROM_PICTURES.contains(&screen)
            || LOOKS
                .iter()
                .any(|look| wanted.has(&picture_name(screen, *look)));
        for look in LOOKS {
            let name = picture_name(screen, look);
            if !wanted.has(&name) {
                if driven && let Ok(app) = stage.app() {
                    let _ = posed(app, screen, look).await;
                    video_resized(screen, look).await;
                }
                continue;
            }
            let since = Instant::now();
            let taken = shots.join(format!("{name}.png"));
            let outcome = Outcome::of("visual", &name, since);
            let pictured = async {
                let app = stage.app()?;
                posed(app, screen, look).await?;
                app.capture_as(&taken, POINTED.contains(&screen)).await?;
                video_resized(screen, look).await;
                anyhow::Ok(())
            }
            .await;
            outcomes.push(match pictured {
                Ok(()) => report::compared(outcome, &taken, &approved_dir(), &name, asked.approve),
                Err(e) if format!("{e:#}").contains("not implemented") => outcome
                    .noted("this system cannot draw the window to a picture: nothing compared"),
                Err(e) => outcome.failed(format!("{e:#}")),
            });
        }
        if let Ok(app) = stage.app() {
            // What fits itself to the window's size does so a frame and a
            // task after it changes: the next screen starts from it at rest.
            let _ = look_like(app, USUAL).await;
            let _ = settled(app).await;
        }
    }
    lab.world.hold_clips(None);
    let _ = stage.close().await;
    outcomes
}

/// The roles a person acts on.
fn acted_on(role: Option<&str>) -> bool {
    matches!(
        role,
        Some(
            "Button"
                | "MenuItem"
                | "Switch"
                | "TextInput"
                | "PasswordInput"
                | "Link"
                | "ComboBox"
                | "RadioButton"
                | "CheckBox"
                | "Tab"
        )
    )
}

/// What holds the controls of something open over a screen: what Tab walks
/// while it is open, and nothing under it. A list of suggestions or a
/// select's options is no such thing: **the arrows walk them, not Tab**,
/// and Tab leaves the field they hang from, which closes them.
const OVER: [&str; 23] = [
    "account-menu",
    "sign-out",
    "palette",
    "settings",
    "forget",
    "mcp-allow-question",
    "photo-viewer",
    "profile-menu",
    "profile-about",
    "people-menu",
    "people-filters-panel",
    "list-question",
    "scan-question",
    "scan-details",
    "step-dialog",
    "node-menu",
    "automation-menu",
    "reels-comments-panel",
    "reels-share-menu",
    "settings-mcp-connect",
    "stories-viewer",
    "stories-menu",
    "post-viewer",
];

/// What is wrong with a screen for somebody who does not see it, does not
/// use a pointer, or reads it at twice the size.
fn audit(seen: &Answer, whole_window: bool) -> Vec<String> {
    let mut wrong = Vec::new();
    let visible: Vec<_> = seen.nodes.iter().filter(|node| node.visible).collect();

    let titles: Vec<_> = visible
        .iter()
        .filter(|node| node.id == "title" && node.role.as_deref() == Some("Heading"))
        .collect();
    match titles.as_slice() {
        [title] => {
            if title.label.as_deref().unwrap_or_default().is_empty() {
                wrong.push("the title has no name".to_string());
            }
        }
        found => wrong.push(format!("{} titles instead of one", found.len())),
    }
    for needed in ["status", "announcements", "brand", "band", "panel"] {
        if !seen.nodes.iter().any(|node| node.id == needed) {
            wrong.push(format!("no {needed}"));
        }
    }

    let controls: Vec<_> = visible
        .iter()
        .filter(|node| acted_on(node.role.as_deref()))
        .collect();
    let mut names: Vec<&str> = Vec::new();
    for control in &controls {
        let name = control.label.as_deref().unwrap_or_default();
        if name.is_empty() {
            wrong.push(format!("{} has no name", control.id));
        } else if names.contains(&name) {
            wrong.push(format!("two controls are called \"{name}\""));
        }
        names.push(name);
        // A text field is clicked on its frame: the role is on the line of
        // text inside it, which is no target of its own.
        let field = matches!(control.role.as_deref(), Some("TextInput" | "PasswordInput"));
        let frame = control
            .inside
            .iter()
            .rev()
            .filter(|_| field)
            .find_map(|above| visible.iter().find(|node| &node.id == above));
        let [left, top, width, height] = frame.map_or(control.bounds, |frame| frame.bounds);
        // WCAG 2.5.8: a target is at least 24 by 24.
        if width < 24.0 || height < 24.0 {
            wrong.push(format!(
                "{} is {width} by {height}: under 24 by 24",
                control.id
            ));
        }
        // Turned up past the window's top under a heading that stays, a
        // control is scrolled away, not cut.
        let under = control
            .inside
            .iter()
            .any(|above| UNDER_A_HEADING.contains(&above.as_str()));
        if whole_window
            && (left < -0.5 || (top < -0.5 && !under) || left + width > seen.window[0] + 0.5)
        {
            wrong.push(format!("{} is cut by the window's edge", control.id));
        }
    }
    // **No control is drawn under a scan's filters docked beside the
    // rows**: where there is no room for both they are a sheet.
    if let Some(panel) = visible.iter().find(|node| {
        node.id == "people-filters-panel" && node.role.as_deref() == Some("Complementary")
    }) {
        let [left, top, width, height] = panel.bounds;
        for control in &controls {
            if control
                .inside
                .iter()
                .any(|above| above == "people-filters-panel")
            {
                continue;
            }
            let [x, y, w, h] = control.bounds;
            if x < left + width - 0.5
                && x + w > left + 0.5
                && y < top + height - 0.5
                && y + h > top + 0.5
            {
                wrong.push(format!("{} lies under the filters", control.id));
            }
        }
    }
    // A row's marks (verified, private, how the viewer stands with it) are
    // named and drawn whole inside their row, the larger text included.
    for mark in visible.iter().filter(|node| {
        ["person-verified#", "person-private#", "person-standing#"]
            .iter()
            .any(|kind| node.id.starts_with(kind))
    }) {
        if mark.label.as_deref().unwrap_or_default().is_empty() {
            wrong.push(format!("the mark {} has no name", mark.id));
        }
        let row = mark.inside.iter().rev().find_map(|above| {
            visible
                .iter()
                .find(|node| &node.id == above && node.id.starts_with("person#"))
        });
        let Some(row) = row else {
            wrong.push(format!("the mark {} is in no row", mark.id));
            continue;
        };
        let [left, top, width, height] = mark.bounds;
        let [row_left, row_top, row_width, row_height] = row.bounds;
        if left < row_left - 0.5
            || top < row_top - 0.5
            || left + width > row_left + row_width + 0.5
            || top + height > row_top + row_height + 0.5
        {
            wrong.push(format!("the mark {} is cut by its row", mark.id));
        }
    }
    for image in visible
        .iter()
        .filter(|node| node.role.as_deref() == Some("Image"))
    {
        if image.label.as_deref().unwrap_or_default().is_empty() {
            wrong.push(format!("the picture {} has no description", image.id));
        }
    }
    wrong
}

/// What scrolls under a heading that stays over its top
/// (`ui::scroll::Stays`): it starts at the panel's top, so what it holds
/// shows under the heading on its way out.
const UNDER_A_HEADING: [&str; 6] = [
    "settings-list",
    "people-list",
    "profile-posts",
    "automations-list",
    "automation-body",
    "reels-comments-scroll",
];

/// Every screen audited, at the default size, at twice the text and in the
/// smallest window; and every control reached with Tab alone: those the
/// filter words name, when there are any, with every screen up to the last
/// of them reached as ever.
async fn accessibility(lab: &Lab, asked: &Asked) -> Vec<Outcome> {
    let wanted = Wanted(&asked.filters);
    let walk = walk_to(&wanted, audits_of);
    if walk == 0 {
        return Vec::new();
    }
    let mut outcomes = Vec::new();
    let start = Start {
        reduce_motion: true,
        ..lab.start()
    };
    let mut stage = match stage(lab, &asked.out, "accessibility", start) {
        Ok(stage) => stage,
        Err(e) => {
            return vec![
                Outcome::of("accessibility", "setup", Instant::now()).failed(format!("{e:#}")),
            ];
        }
    };
    for screen in &SCREENS[..walk] {
        let screen = *screen;
        let since = Instant::now();
        if let Err(e) = reach(&mut stage, screen).await {
            let failed = Outcome::of("accessibility", screen, since).failed(format!("{e:#}"));
            outcomes
                .push(not_reached(&mut stage, &asked.out, "accessibility", screen, failed).await);
            break;
        }
        for look in AUDITED {
            let name = audit_name(screen, look);
            if !wanted.has(&name) {
                continue;
            }
            let since = Instant::now();
            let outcome = Outcome::of("accessibility", name, since);
            let audited = async {
                let app = stage.app()?;
                look_like(app, look).await?;
                let seen = settled(app).await?;
                let wrong = audit(&seen, true);
                expect(wrong.is_empty(), || wrong.join("; "))
            }
            .await;
            outcomes.push(match audited {
                Ok(()) => outcome.ended(),
                Err(e) => outcome.failed(format!("{e:#}")),
            });
        }
        // The keyboard alone: Tab comes to every control of the screen.
        let name = walk_name(screen);
        if !wanted.has(&name) {
            continue;
        }
        let since = Instant::now();
        let outcome = Outcome::of("accessibility", name, since);
        let walked = async {
            let app = stage.app()?;
            look_like(app, USUAL).await?;
            let seen = settled(app).await?;
            // By where each is, as well as its id: two text fields have the
            // toolkit's id for their line of text.
            let mut wanted: Vec<Vec<String>> = seen
                .nodes
                .iter()
                .filter(|node| {
                    node.visible
                        && acted_on(node.role.as_deref())
                        && node.disabled != Some(true)
                        && !node.id.starts_with("window-")
                })
                .map(|node| [node.inside.clone(), vec![node.id.clone()]].concat())
                .collect();
            // What is under an open menu or question is out of reach on
            // purpose.
            let over = seen.nodes.iter().any(|node| {
                node.visible
                    && matches!(
                        node.role.as_deref(),
                        Some("Menu" | "AlertDialog" | "Dialog")
                    )
            });
            if over {
                // Of two, one open inside the other, the inner one holds
                // Tab; of two side by side it is what the settings ask,
                // which lies over them. The nodes come in no order.
                let open: Vec<&str> = seen
                    .nodes
                    .iter()
                    .filter(|node| node.visible && OVER.contains(&node.id.as_str()))
                    .map(|node| node.id.as_str())
                    .collect();
                let inner = seen
                    .nodes
                    .iter()
                    .find(|node| {
                        open.contains(&node.id.as_str())
                            && node
                                .inside
                                .iter()
                                .any(|above| open.contains(&above.as_str()))
                    })
                    .or_else(|| {
                        seen.nodes.iter().find(|node| {
                            open.len() > 1
                                && node.id != "settings"
                                && open.contains(&node.id.as_str())
                        })
                    });
                wanted.retain(|path| {
                    path.iter().any(|above| match inner {
                        Some(inner) => *above == inner.id,
                        None => OVER.contains(&above.as_str()),
                    })
                });
            }
            // Twice around everything Tab can stop at, a list's rows
            // included, and what a list turned to its middle holds out of
            // sight, which Tab comes to on the way round.
            let stops = seen
                .nodes
                .iter()
                .filter(|node| {
                    acted_on(node.role.as_deref()) || node.role.as_deref() == Some("ListBoxOption")
                })
                .count();
            let presses = stops * 2 + 4;
            for _ in 0..presses {
                let seen = app.press("tab").await?;
                wanted.retain(|path| {
                    !seen.nodes.iter().any(|node| {
                        node.focused == Some(true)
                            && node.id == path[path.len() - 1]
                            && node.inside == path[..path.len() - 1]
                    })
                });
                if wanted.is_empty() {
                    break;
                }
            }
            expect(wanted.is_empty(), || {
                let ids: Vec<&String> = wanted.iter().filter_map(|path| path.last()).collect();
                format!("Tab never comes to {ids:?}")
            })
        }
        .await;
        outcomes.push(match walked {
            Ok(()) => outcome.ended(),
            Err(e) => outcome.failed(format!("{e:#}")),
        });
    }
    lab.world.hold_clips(None);
    let _ = stage.close().await;
    outcomes
}

/// A release build has no test mode in it: not in what it depends on, and
/// not in its binary.
fn no_test_mode_in_a_release() -> Outcome {
    let since = Instant::now();
    let outcome = Outcome::of("privacy", "a release build has no test mode", since);
    let cargo = |args: &[&str]| {
        Command::new(env!("CARGO"))
            .args(args)
            .current_dir(app_dir())
            .output()
    };
    // What the default build links, features included.
    let tree = match cargo(&["tree", "--edges", "normal,features", "--prefix", "none"]) {
        Ok(tree) if tree.status.success() => String::from_utf8_lossy(&tree.stdout).into_owned(),
        Ok(tree) => return outcome.failed(String::from_utf8_lossy(&tree.stderr).into_owned()),
        Err(e) => return outcome.failed(format!("cargo did not run: {e}")),
    };
    for seam in [
        "snob-fake-ig",
        "feature \"testing\"",
        "feature \"test-support\"",
    ] {
        if tree.contains(seam) {
            return outcome.failed(format!("the default build links {seam}"));
        }
    }
    // And what is in the binary of a build without the feature, built in
    // the test build's own target directory: every crate the feature leaves
    // alone is shared, where a directory of its own built the whole app
    // again (3.4 min and 4.5 GiB, measured 2026-12-02 on a 4-core Linux
    // container). It takes the test build's place there, which is built
    // again (a link, nothing compiled) once it has been read.
    let built = cargo(&["build", "--bin", "snob-desktop"]);
    match built {
        Ok(built) if built.status.success() => {}
        Ok(built) => {
            return outcome.failed(String::from_utf8_lossy(&built.stderr).into_owned());
        }
        Err(e) => return outcome.failed(format!("cargo did not run: {e}")),
    }
    let exe = crate::target_dir()
        .join("debug")
        .join(format!("snob-desktop{}", std::env::consts::EXE_SUFFIX));
    let read = std::fs::read(&exe);
    if let Err(e) = test_build() {
        return outcome.failed(format!("{e:#}"));
    }
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(e) => return outcome.failed(format!("{}: {e}", exe.display())),
    };
    for seam in [
        "--test-root",
        "--simulate-system",
        "--instagram",
        "--browsers",
        "--fixed-storage",
        "--fixed-now",
        "--hidden-window",
        "--still-reels",
        "--feed-fixtures",
        "--through-the-browser",
        "desktop-control",
        "--sandbox-root",
        "--ig-base-url",
    ] {
        if memchr::memmem::find(&bytes, seam.as_bytes()).is_some() {
            return outcome.failed(format!("the binary without the feature holds \"{seam}\""));
        }
    }
    outcome.noted("not among its dependencies, and none of its words in the binary")
}

/// How the run showed the app's windows, as the report and the terminal
/// say it.
fn window_mode(hidden: bool) -> &'static str {
    if hidden {
        "hidden (--window shown shows them)"
    } else if cfg!(windows) {
        "shown (--window shown)"
    } else {
        "shown: only Windows hides a window, so --window changes nothing here"
    }
}

/// Starts the installed browser once, with no window and on a profile thrown
/// away, and says how long it took to answer.
///
/// **The first start on a machine is the machine's, not snob's**: on CI's
/// new runners it took 7.3 s on Linux where the next took 0.5 s, and on
/// Windows it had not answered after 30 s where the next took 2.9 s
/// (December 2026). A step is given 30 s, so the first scenario to sign in
/// through the browser failed.
async fn browser_started_once() -> String {
    use snob_engine::browser::{self, cdp};

    let Some(found) = browser::detect() else {
        return "No browser is installed to start once before the suites.".to_string();
    };
    let since = Instant::now();
    // Each is given up on after the engine's own 30 s.
    let mut said = String::new();
    for attempt in 1..=4 {
        let started = async {
            let profile = tempfile::tempdir()?;
            let launched =
                cdp::launch_headless(&found, profile.path(), &["--headless=new".to_string()])?;
            let cancel = snob_engine::api::CancelToken::default();
            cdp::Cdp::connect(launched, &cancel).await?.close().await;
            anyhow::Ok(())
        };
        match started.await {
            Ok(()) => {
                return format!(
                    "{} started once before the suites, at try {attempt}, in {:.1} s.",
                    found.name,
                    since.elapsed().as_secs_f32()
                );
            }
            Err(e) => said = format!("{e:#}"),
        }
    }
    format!("{} did not start before the suites: {said}", found.name)
}

/// Runs what was asked, prints what was found, writes the report, and
/// answers whether everything passed. A worker (`--worker`) runs what the
/// run that started it asked of it, on the test build that run built, and
/// writes what it found for that run instead of a report.
pub async fn run(asked: Asked) -> anyhow::Result<bool> {
    let since = Instant::now();
    let worker = asked.worker.is_some();
    if !asked.demo
        && !worker
        && let Some(why) = names_nothing(&asked.suites, &asked.filters)
    {
        bail!(why);
    }
    std::fs::create_dir_all(&asked.out)?;
    let exe = match &asked.app {
        Some(app) if worker => app.clone(),
        _ if worker => test_build_built()?,
        _ => test_build()?,
    };
    let world = if asked.demo {
        World::for_the_website()
    } else {
        World::new()
    };
    let server = world.serve_web().await;
    scenarios::Pictures::serve(&server).await;
    // The demo is for a person to use: always shown.
    let lab = Lab {
        exe,
        world,
        instagram: server.uri(),
        hidden: asked.hidden && !asked.demo,
    };

    if asked.demo {
        return demo(&lab, &asked).await.map(|()| true);
    }
    // The run that started a worker watches it, in its job.
    let watch = crate::watch::Watch::start(lab.hidden && !worker);
    let window = window_mode(lab.hidden);
    if worker {
        report::lead_by_the_suite();
    } else {
        println!("The app's windows are {window}.");
    }
    if !worker && asked.suites.iter().any(|suite| *suite != "logic") {
        println!("{}", browser_started_once().await);
    }

    let groups = if asked.side_by_side && !worker {
        crate::beside::groups(&asked.suites)
    } else {
        Vec::new()
    };
    let mut found_beside = Vec::new();
    if groups.len() > 1 {
        report::lead_by_the_suite();
        let named: Vec<String> = groups.iter().map(|group| group.join(" then ")).collect();
        println!("\n== side by side: {} ==", named.join(", "));
        found_beside = crate::beside::run(&groups, &asked, &lab.exe);
    }

    let wanted = Wanted(&asked.filters);
    let matches = |scenario: &Scenario| wanted.has(scenario.name);
    let mut outcomes = Vec::new();
    for suite in &asked.suites {
        if groups.len() > 1 && crate::beside::SUITES.contains(suite) {
            let (mut found, others): (Vec<Outcome>, Vec<Outcome>) =
                std::mem::take(&mut found_beside)
                    .into_iter()
                    .partition(|outcome| outcome.suite == *suite);
            found_beside = others;
            if *suite == "privacy" {
                // No app runs while the release build takes the test
                // build's place.
                println!("\n== privacy, alone ==");
                let outcome = no_test_mode_in_a_release();
                report::line(&outcome);
                found.push(outcome);
            }
            outcomes.extend(found);
            continue;
        }
        if !worker {
            println!("\n== {suite} ==");
        }
        let found = match *suite {
            "logic" => logic(),
            "behavior" => {
                let mut found = Vec::new();
                for scenario in scenarios::all().iter().filter(|s| matches(s)) {
                    let outcome = run_scenario("behavior", &lab, &asked.out, scenario).await;
                    report::line(&outcome);
                    found.push(outcome);
                }
                found
            }
            "visual" => visual(&lab, &asked).await,
            "accessibility" => accessibility(&lab, &asked).await,
            "privacy" => {
                let mut found = Vec::new();
                for scenario in scenarios::all().iter().filter(|scenario| {
                    scenario.name.contains("secret") || scenario.name.contains("told as seen")
                }) {
                    found.push(run_scenario("privacy", &lab, &asked.out, scenario).await);
                }
                // A worker's run looks into the release build once no app
                // of any worker runs.
                if !worker {
                    found.push(no_test_mode_in_a_release());
                }
                found
            }
            "performance" => {
                let mut found = crate::report::measured(&lab, &asked).await;
                found.extend(reels_recorded(&lab, &asked).await);
                found
            }
            "endurance" => endurance(&lab, &asked).await,
            _ => Vec::new(),
        };
        if *suite != "behavior" {
            found.iter().for_each(report::line);
        }
        outcomes.extend(found);
    }
    if watch.watches() {
        let outcome = Outcome::of(
            "window",
            "nothing of the run was shown or took the foreground",
            since,
        );
        let seen = watch.stop();
        let outcome = if seen.is_empty() {
            outcome.noted("every window stayed hidden")
        } else {
            outcome.failed(seen.join("\n"))
        };
        report::line(&outcome);
        outcomes.push(outcome);
    }

    if let Some(said_to) = &asked.worker {
        crate::beside::write(said_to, &outcomes)?;
        return Ok(outcomes.iter().all(|outcome| outcome.passed));
    }
    let page = report::write(&asked.out, &outcomes, window)?;
    let failed = outcomes.iter().filter(|outcome| !outcome.passed).count();
    println!(
        "\n{} checked, {} failed. The report: {}",
        outcomes.len(),
        failed,
        page.display()
    );
    Ok(failed == 0)
}

/// The test build opened by hand on the world of readable names, until it
/// is closed.
async fn demo(lab: &Lab, asked: &Asked) -> anyhow::Result<()> {
    let root = asked.out.join("demo");
    std::fs::create_dir_all(&root)?;
    println!(
        "The test build, on the fake Instagram at {}.\nTo sign in, paste this as the session ID:\n\n  {}\n\nClose the window to end.",
        lab.instagram,
        scenarios::session_id(world::ME, "demo")
    );
    let mut child = std::process::Command::new(&lab.exe)
        .args(["--test-root", &root.display().to_string()])
        .args(["--instagram", &lab.instagram])
        .spawn()?;
    while child.try_wait()?.is_none() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Ok(())
}

/// Many sleeps and many changes of account in one run of the app, which
/// must still answer and must not have grown.
async fn endurance(lab: &Lab, asked: &Asked) -> Vec<Outcome> {
    const SLEEPS: usize = 200;
    const SWITCHES: usize = 60;
    let since = Instant::now();
    let start = Start {
        reduce_motion: true,
        ..lab.start()
    };
    let outcome = Outcome::of(
        "endurance",
        format!("{SLEEPS} sleeps and {SWITCHES} changes of account"),
        since,
    );
    let ran = async {
        let mut stage = stage(lab, &asked.out, "endurance", start)?;
        stage.open().await?;
        stage.sign_in(world::ME, "endures").await?;
        let app = stage.app()?;
        app.click("account").await?;
        app.click("menu-add").await?;
        stage.sign_in(world::SOMEONE, "endures").await?;
        let app = stage.app()?;
        let before = report::memory_of(app);
        for _ in 0..SLEEPS {
            app.say(Said::Sleeping).await?;
            app.say(Said::Woke(3600)).await?;
        }
        for _ in 0..SWITCHES {
            app.click("account").await?;
            app.click("menu-switch").await?;
            app.click("menu-account#0").await?;
            app.until("the menu closed", |seen| {
                node(seen, "account-menu").is_err()
            })
            .await?;
        }
        let seen = app.look().await?;
        expect(seen.screen == "home", || {
            format!("ended on {}", seen.screen)
        })?;
        let after = report::memory_of(app);
        stage.close().await?;
        anyhow::Ok((before, after))
    }
    .await;
    vec![match ran {
        Ok((Some(before), Some(after))) => {
            let grew = after.saturating_sub(before) / (1024 * 1024);
            let said = format!(
                "memory went from {} MiB to {} MiB",
                before / (1024 * 1024),
                after / (1024 * 1024)
            );
            // A leak per cycle shows as hundreds of MiB here.
            if grew > 150 {
                outcome.failed(said)
            } else {
                outcome.noted(said)
            }
        }
        Ok(_) => outcome.noted("memory could not be read on this system"),
        Err(e) => outcome.failed(format!("{e:#}")),
    }]
}

/// How many moves from one reel to the next the performance suite makes.
const REELS_MOVED: usize = 200;

/// How a run through [`REELS_MOVED`] reels went.
struct Watched {
    took: Duration,
    /// How many times the usage record's file was seen changed.
    writes: usize,
    /// The video's frames the app logged drawn, and the 95th percentile of
    /// their intervals, weighted by frames.
    frames: f64,
    p95_ms: f64,
}

/// What recording costs the Reels viewer: moving through [`REELS_MOVED`]
/// reels writes the usage record at most once every 2 s (the recorder's
/// batches), and draws no frame over budget against the same run with
/// nothing recorded (`SNOB_TELEMETRY=0`).
async fn reels_recorded(lab: &Lab, asked: &Asked) -> Vec<Outcome> {
    let since = Instant::now();
    let watched = async {
        let off = watch_reels(lab, asked, true).await?;
        let on = watch_reels(lab, asked, false).await?;
        anyhow::Ok((off, on))
    }
    .await;
    let (off, on) = match watched {
        Ok(both) => both,
        Err(e) => {
            return vec![
                Outcome::of(
                    "performance",
                    format!("{REELS_MOVED} reels recorded"),
                    since,
                )
                .failed(format!("{e:#}")),
            ];
        }
    };
    // A write every 2 s while something is queued; two more for a write
    // seen across two looks and the one as the app leaves.
    let most = (on.took.as_secs_f64() / 2.0).ceil() as usize + 2;
    let writes = Outcome::of(
        "performance",
        format!("{REELS_MOVED} reels write the usage record at most once every 2 s"),
        since,
    );
    let said = format!(
        "{} writes in {:.0} s recorded (at most {most}), {} with nothing recorded",
        on.writes,
        on.took.as_secs_f64(),
        off.writes
    );
    let writes = if on.writes <= most && off.writes == 0 && on.writes > 0 {
        writes.noted(said)
    } else {
        writes.failed(said)
    };
    let frames = Outcome::of(
        "performance",
        format!("recording {REELS_MOVED} reels draws no frame over budget"),
        since,
    );
    let budget = off.p95_ms * 1.10 + 2.0;
    let said = format!(
        "95% of the video's frames within {:.1} ms recorded ({:.0} frames), {:.1} ms with nothing recorded ({:.0} frames); at most {budget:.1} ms",
        on.p95_ms, on.frames, off.p95_ms, off.frames
    );
    let frames = if on.p95_ms <= budget {
        frames.noted(said)
    } else {
        frames.failed(said)
    };
    vec![writes, frames]
}

/// Moves through [`REELS_MOVED`] reels of the fake feed, forth and back,
/// each played a moment, recording or not, and reads the video's frames
/// off the app's log.
async fn watch_reels(lab: &Lab, asked: &Asked, unrecorded: bool) -> anyhow::Result<Watched> {
    use snob_fake_ig::clips::REELS_IN_THE_FEED;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let start = Start {
        reduce_motion: false,
        still_reels: true,
        through_the_browser: true,
        unrecorded,
        log: Some("warn,snob_desktop::frames=debug"),
        ..lab.start()
    };
    let name = if unrecorded {
        "performance reels unrecorded"
    } else {
        "performance reels recorded"
    };
    let mut stage = stage(lab, &asked.out, name, start)?;
    stage.open().await?;
    stage.sign_in(world::ME, "reels-measured").await?;
    let app = stage.app()?;
    let paths = app.paths.clone();
    app.until("rail visible", |seen| {
        node(seen, "rail-reels").is_ok_and(|n| n.visible)
    })
    .await?;
    app.click("rail-reels").await?;
    app.until_screen("reels").await?;
    let playing = |seen: &Answer, n: usize| {
        label(seen, "reels-viewer").is_ok_and(|said| said.contains(&format!(" {n} of ")))
            && label(seen, "reels-play-pause").is_ok_and(|said| said == "Pause")
    };
    app.until("the first reel playing", |seen| playing(seen, 1))
        .await?;

    let stop = Arc::new(AtomicBool::new(false));
    let looking = {
        let stop = Arc::clone(&stop);
        let dir = paths.telemetry_dir();
        tokio::spawn(async move {
            let seen = || {
                ["telemetry.db", "telemetry.db-wal"].map(|file| {
                    std::fs::metadata(dir.join(file))
                        .ok()
                        .map(|kept| (kept.len(), kept.modified().ok()))
                })
            };
            let mut last = seen();
            let mut changes = 0;
            while !stop.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let now = seen();
                if now != last {
                    changes += 1;
                    last = now;
                }
            }
            changes
        })
    };
    let since = Instant::now();
    let (mut at, mut forth) = (0, true);
    for moved in 0..REELS_MOVED {
        if at + 1 == REELS_IN_THE_FEED {
            forth = false;
        } else if at == 0 {
            forth = true;
        }
        if forth {
            app.press("j").await?;
            at += 1;
        } else {
            app.press("k").await?;
            at -= 1;
        }
        app.until("the next reel playing", |seen| playing(seen, at + 1))
            .await?;
        // Played a moment, untouched: its play reported. Every fifth
        // longer, its frames drawn as runs the frame meter sums up: at
        // least `state::frames::FEWEST` (10) asked for in a row, which a
        // window drawn by the processor under Xvfb gives at some 9 a
        // second.
        let played = if moved % 5 == 4 { 2000 } else { 250 };
        tokio::time::sleep(Duration::from_millis(played)).await;
    }
    let took = since.elapsed();
    stop.store(true, Ordering::Relaxed);
    let writes = looking.await?;
    stage.close().await?;

    let (mut frames, mut weighed) = (0.0, 0.0);
    let logs = snob_engine::platform::log::dir(&paths);
    for entry in std::fs::read_dir(&logs)?.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        for line in text.lines() {
            let Ok(said) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if said["msg"] != "frames drawn" || said["label"] != "video" {
                continue;
            }
            if let (Some(count), Some(p95)) = (said["frames"].as_f64(), said["p95_ms"].as_f64()) {
                frames += count;
                weighed += count * p95;
            }
        }
    }
    if frames == 0.0 {
        bail!("no video frame was logged drawn in {}", logs.display());
    }
    Ok(Watched {
        took,
        writes,
        frames,
        p95_ms: weighed / frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long a directory is that leaves a root's name `room` bytes.
    fn roots_leaving(room: usize) -> usize {
        MOST_PATH - LONGEST_IN_A_ROOT.len() - 2 - room
    }

    #[test]
    fn a_root_whose_longest_path_fits_keeps_its_name_whole() {
        assert_eq!(
            root_name(roots_leaving(17), "Sign in, then out"),
            "sign-in-then-out"
        );
    }

    #[test]
    fn a_root_whose_longest_path_would_not_fit_is_cut_to_the_budget_and_hashed() {
        let long = "The profile page scanned in the small window, then resting";
        let roots_len = roots_leaving(33);
        let short = root_name(roots_len, long);
        assert_eq!(short.len(), 33, "{short}");
        assert!(short.starts_with("the-profile-page"), "{short}");
        assert_eq!(short, root_name(roots_len, long), "the same name every run");
        let other = root_name(roots_len, &format!("{long}, again"));
        assert_ne!(short, other, "two names cut alike are told apart");
    }

    #[test]
    fn a_root_with_no_room_for_a_cut_is_its_hash_alone() {
        let name = root_name(MOST_PATH, "Any scenario at all");
        assert_eq!(name.len(), 8, "{name}");
        assert!(name.chars().all(|c| c.is_ascii_hexdigit()), "{name}");
    }

    #[test]
    fn a_look_is_worn_once_every_setting_and_the_size_are_the_ones_asked() {
        let look = LOOKS[3];
        let worn = Answer {
            dark: true,
            more_contrast: true,
            text_scale: 1.0,
            window: [1100.0, 760.0],
            ..Answer::default()
        };
        assert!(wears(&worn, look));
        for before in [
            Answer {
                dark: false,
                ..worn.clone()
            },
            Answer {
                more_contrast: false,
                ..worn.clone()
            },
            Answer {
                text_scale: 2.0,
                ..worn.clone()
            },
            Answer {
                window: [800.0, 760.0],
                ..worn.clone()
            },
            Answer {
                window: [1100.0, 600.0],
                ..worn.clone()
            },
        ] {
            assert!(!wears(&before, look), "{before:?}");
        }
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    fn wanted_of(filters: &[&str], names: Vec<String>) -> Vec<String> {
        let filters = words(filters);
        let wanted = Wanted(&filters);
        names.into_iter().filter(|name| wanted.has(name)).collect()
    }

    fn at(screen: &str) -> usize {
        SCREENS.iter().position(|one| *one == screen).unwrap()
    }

    #[test]
    fn with_no_filter_word_every_outcome_is_wanted_and_every_screen_reached() {
        let nothing = words(&[]);
        let wanted = Wanted(&nothing);
        assert!(wanted.has("anything at all"));
        assert_eq!(walk_to(&wanted, pictures_of), SCREENS.len());
        assert_eq!(walk_to(&wanted, audits_of), SCREENS.len());
    }

    #[test]
    fn a_screen_names_all_its_pictures_and_all_its_audits() {
        let pictures = wanted_of(&["post-comments"], named_in("visual"));
        assert_eq!(pictures, pictures_of("post-comments"));
        assert_eq!(pictures.len(), LOOKS.len());
        let audits = wanted_of(&["post-comments"], named_in("accessibility"));
        assert_eq!(audits, audits_of("post-comments"));
        assert_eq!(audits.len(), AUDITED.len() + 1);
    }

    #[test]
    fn a_screen_and_a_look_joined_name_the_picture_and_what_its_name_holds() {
        let one = wanted_of(&["post-comments.text-200"], named_in("visual"));
        assert_eq!(one, ["post-comments.text-200"]);
        let two = wanted_of(&["post-comments.dark"], named_in("visual"));
        assert_eq!(two, ["post-comments.dark", "post-comments.dark-contrast"]);
    }

    #[test]
    fn a_word_that_is_part_of_several_screens_names_each_of_them() {
        let pictures = wanted_of(&["settings-mcp"], named_in("visual"));
        let screens: std::collections::BTreeSet<&str> = pictures
            .iter()
            .filter_map(|name| name.split('.').next())
            .collect();
        assert!(screens.contains("settings-mcp-permissions"));
        assert!(
            screens
                .iter()
                .all(|screen| screen.starts_with("settings-mcp"))
        );
        assert!(!screens.contains("settings"));
    }

    #[test]
    fn a_word_is_matched_against_names_in_any_case_and_a_scenario_by_the_same_rule() {
        let found = wanted_of(&["first start"], named_in("behavior"));
        assert_eq!(found, ["first start with nobody signed in"]);
        let wanted = Wanted(&[]);
        assert!(wanted.has("Any Name"));
        let filters = words(&["sign in"]);
        assert!(Wanted(&filters).has("Sign In With A Pasted Session ID"));
    }

    #[test]
    fn the_keyboards_walk_of_every_screen_is_named_by_tab() {
        let walks = wanted_of(&["tab alone"], named_in("accessibility"));
        assert_eq!(walks.len(), SCREENS.len());
        assert!(walks.iter().all(|name| name.ends_with(", with Tab alone")));
        assert!(wanted_of(&["tab alone"], named_in("visual")).is_empty());
    }

    #[test]
    fn a_walk_stops_at_the_last_screen_with_something_wanted() {
        let filters = words(&["post-comments", "profile-split"]);
        let wanted = Wanted(&filters);
        assert_eq!(walk_to(&wanted, pictures_of), at("post-comments") + 1);
        assert_eq!(walk_to(&wanted, audits_of), at("post-comments") + 1);
        let filters = words(&["profile-split"]);
        assert_eq!(
            walk_to(&Wanted(&filters), pictures_of),
            at("profile-split") + 1
        );
    }

    #[test]
    fn a_screen_nothing_is_pictured_of_ends_no_walk_of_pictures_but_ends_one_of_audits() {
        let filters = words(&["settings-mcp-advanced"]);
        let wanted = Wanted(&filters);
        assert_eq!(walk_to(&wanted, pictures_of), 0);
        assert_eq!(walk_to(&wanted, audits_of), at("settings-mcp-advanced") + 1);
    }

    #[test]
    fn the_screens_driven_for_their_light_are_screens_that_are_pictured() {
        for screen in LIGHT_FROM_PICTURES {
            assert!(SCREENS.contains(&screen), "{screen}");
            assert_eq!(pictures_of(screen).len(), LOOKS.len(), "{screen}");
        }
    }

    #[test]
    fn a_word_that_names_nothing_of_a_suite_walks_none_of_its_screens() {
        let filters = words(&["a-scenario-only"]);
        assert_eq!(walk_to(&Wanted(&filters), pictures_of), 0);
        assert_eq!(walk_to(&Wanted(&filters), audits_of), 0);
    }

    #[test]
    fn a_word_no_suite_that_runs_names_is_a_failure_that_says_which() {
        let typo = words(&["no-such-screen"]);
        let said = names_nothing(&["visual"], &typo).unwrap();
        assert!(
            said.contains("no-such-screen") && said.contains("visual"),
            "{said}"
        );
        assert!(names_nothing(&["behavior", "visual", "accessibility"], &typo).is_some());
        let beside = words(&["post-comments", "no-such-screen"]);
        let said = names_nothing(&["visual"], &beside).unwrap();
        assert!(
            said.contains("no-such-screen") && !said.contains("post-comments"),
            "{said}"
        );
    }

    #[test]
    fn a_word_one_of_the_suites_that_run_names_is_no_failure() {
        let screen = words(&["post-comments"]);
        assert!(names_nothing(&["visual"], &screen).is_none());
        assert!(names_nothing(&["accessibility", "logic"], &screen).is_none());
        let scenario = words(&["first start"]);
        assert!(names_nothing(&["behavior", "visual"], &scenario).is_none());
        assert!(names_nothing(&["visual"], &scenario).is_some());
        let look = words(&["post-comments.dark"]);
        assert!(names_nothing(&["visual", "accessibility"], &look).is_none());
    }

    #[test]
    fn no_filter_word_is_never_a_failure_and_a_suite_that_takes_none_names_nothing() {
        assert!(names_nothing(&["logic"], &[]).is_none());
        assert!(names_nothing(&["logic", "endurance"], &words(&["post"])).is_some());
    }
}
