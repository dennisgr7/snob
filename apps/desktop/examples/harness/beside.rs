//! The suites that measure nothing, run side by side: each group in a
//! harness of its own (`--worker`), started from this one once the test
//! build is built, and all of them waited for before anything else runs.
//!
//! **A worker shares nothing with another but the test build and `--out`.**
//! It serves a fake Instagram of its own, on a port of its own, so what one
//! suite does to the world (a like, a follow, clips held back) is never in
//! another's; the app it drives keeps its data, its control pipe, its
//! browser's profile and its secrets under a root named for the scenario or
//! the walk, and its clipboard, links and notifications in its simulated
//! system. Logic, behavior and privacy run one after another in one worker
//! ([`CHAINED`]), beside a worker for each walk. What is process-wide in a
//! harness, as the scan the pictures show going, stays in one.
//!
//! **This harness keeps what a run is to its person**: the watch, whose job
//! every worker and every app it starts is in; privacy's look into a
//! release build, which takes the test build's place in the app's target
//! and so waits for every worker to end; the measuring suites, alone after
//! them; and the report,
//! whose suites keep the order they were asked in. A worker's lines lead
//! with their suite's name, and it writes what it found in a file this
//! harness reads.

use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::Asked;
use crate::suites::Outcome;

/// The suites that can run beside each other.
pub const SUITES: [&str; 5] = ["logic", "behavior", "visual", "accessibility", "privacy"];

/// The fewest threads a machine runs the suites side by side on when
/// nothing says, from whole `quick` runs on one 16-thread machine held to
/// fewer (2026-12-15, Windows 11, other tests on the threads left): on 8,
/// two side by side failed nothing and took 682 and 901 s, where one in
/// order took 1,485 s; on 4, two side by side failed, in the app's own
/// tests and at the end of the reels, where one in order failed nothing.
pub const FEWEST_THREADS: usize = 8;

/// Whether the suites run side by side when nothing says: on Windows with
/// the windows hidden, on [`FEWEST_THREADS`] threads or more. A shown
/// window takes the foreground, which another suite's window then loses,
/// and under Xvfb a window manager focuses each window as it opens: the app
/// plays a reel only while its window is looked at.
pub fn by_default(hidden: bool) -> bool {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    cfg!(windows) && hidden && threads >= FEWEST_THREADS
}

/// The suites that run one after another in one harness, in this order,
/// those of them asked. Privacy's scenarios are behavior's own, with the
/// same roots. Logic's build and tests slow the app's closing after a sign
/// in from 0.29 s at most in order to 7.3 s beside them, and once past the
/// 10 s `Driven::quit` gives it (2026-12-15, on 16 threads): they run before
/// the scenarios, beside the walks alone, whose apps closed within 0.27 s.
pub const CHAINED: [&str; 3] = ["logic", "behavior", "privacy"];

/// The groups of `suites` that run beside each other: the [`CHAINED`]
/// ones asked, then each walk asked, as they were. A walk asked twice, as
/// in `quick visual`, runs once: two of it would share its root.
pub fn groups(suites: &[&'static str]) -> Vec<Vec<&'static str>> {
    let chained: Vec<&'static str> = CHAINED
        .into_iter()
        .filter(|suite| suites.contains(suite))
        .collect();
    let walks = suites
        .iter()
        .enumerate()
        .filter(|(at, suite)| {
            SUITES.contains(suite) && !CHAINED.contains(suite) && !suites[..*at].contains(suite)
        })
        .map(|(_, suite)| vec![*suite]);
    (!chained.is_empty())
        .then_some(chained)
        .into_iter()
        .chain(walks)
        .collect()
}

/// Runs each of `groups` in a harness of its own, all at once, on a copy
/// of the test build `exe`, saying what each says as it says it, and
/// answers what they found.
pub fn run(groups: &[Vec<&'static str>], asked: &Asked, exe: &Path) -> Vec<Outcome> {
    let said_in = asked.out.join("side-by-side");
    let _ = std::fs::remove_dir_all(&said_in);
    let app = match copied(exe, &said_in.join("app")) {
        Ok(app) => app,
        Err(e) => {
            let outcome = Outcome::of(groups[0][0], "its harness", Instant::now())
                .failed(format!("no copy of the test build to run: {e:#}"));
            crate::report::line(&outcome);
            return vec![outcome];
        }
    };
    let started: Vec<_> = groups
        .iter()
        .map(|group| {
            let said_to = said_in.join(format!("{}.json", group.join("-")));
            let since = Instant::now();
            let child = started(group, asked, &app, &said_to);
            let named = group.join(" then ");
            let first = group[0];
            // Each waited for on its own, so that it is said to end when it does.
            let ended = std::thread::spawn(move || {
                let (mut child, relays) = child?;
                let status = child.wait()?;
                for relay in relays {
                    let _ = relay.join();
                }
                println!(
                    "{first:<13} {named} ended after {:.0} s",
                    since.elapsed().as_secs_f32()
                );
                anyhow::Ok(status)
            });
            (group, since, ended, said_to)
        })
        .collect();
    let mut found = Vec::new();
    for (group, since, ended, said_to) in started {
        let ended = ended
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("waiting for it panicked")));
        let process = Outcome::of(group[0], "its harness", since);
        match ended {
            Ok(status) => match read(&said_to) {
                Ok(outcomes) => found.extend(outcomes),
                Err(e) => {
                    let outcome = process.failed(format!(
                        "{} ended ({status}) without saying what it found: {e:#}",
                        group.join(" then ")
                    ));
                    crate::report::line(&outcome);
                    found.push(outcome);
                }
            },
            Err(e) => {
                let outcome = process.failed(format!("{e:#}"));
                crate::report::line(&outcome);
                found.push(outcome);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&said_in);
    found
}

/// The test build `exe` copied into `to`, with what it finds beside
/// itself: the `snob` it starts, and an `ffmpeg` when one is there. **Any
/// cargo in the app's target links the app there again**, even with
/// nothing to build, and logic's runs beside the walks.
fn copied(exe: &Path, to: &Path) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(to)?;
    let suffix = std::env::consts::EXE_SUFFIX;
    for (name, needed) in [
        (format!("snob-desktop{suffix}"), true),
        (format!("snob{suffix}"), true),
        (format!("ffmpeg{suffix}"), false),
    ] {
        let from = exe.with_file_name(&name);
        if needed || from.is_file() {
            std::fs::copy(&from, to.join(&name))
                .map_err(|e| anyhow::anyhow!("copying {}: {e}", from.display()))?;
        }
    }
    Ok(to.join(format!("snob-desktop{suffix}")))
}

/// A harness started for `group`, and the threads that say what it says.
fn started(
    group: &[&'static str],
    asked: &Asked,
    app: &Path,
    said_to: &Path,
) -> anyhow::Result<(std::process::Child, Vec<std::thread::JoinHandle<()>>)> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(group)
        .args(&asked.filters)
        .arg("--out")
        .arg(&asked.out)
        .arg("--in-order")
        .arg("--worker")
        .arg(said_to)
        .arg("--app")
        .arg(app)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if cfg!(windows) {
        command
            .arg("--window")
            .arg(if asked.hidden { "hidden" } else { "shown" });
    }
    if asked.approve {
        command.arg("--approve");
    }
    let mut child = command.spawn()?;
    let first = group[0];
    let mut relays = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        relays.push(relay(stdout, String::new()));
    }
    if let Some(stderr) = child.stderr.take() {
        relays.push(relay(stderr, format!("{first:<13} ")));
    }
    Ok((child, relays))
}

/// Says each line `from` says, whole, after `led`.
fn relay(from: impl std::io::Read + Send + 'static, led: String) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut from = std::io::BufReader::new(from);
        let mut line = Vec::new();
        while from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
            let said = String::from_utf8_lossy(&line);
            println!("{led}{}", said.trim_end_matches(['\r', '\n']));
            line.clear();
        }
    })
}

/// Writes what a worker found, for the run that started it.
pub fn write(to: &Path, outcomes: &[Outcome]) -> anyhow::Result<()> {
    let said: Vec<serde_json::Value> = outcomes
        .iter()
        .map(|outcome| {
            serde_json::json!({
                "suite": outcome.suite,
                "name": outcome.name,
                "passed": outcome.passed,
                "took": outcome.took.as_secs_f64(),
                "detail": outcome.detail,
                "pictures": outcome.pictures,
                "log": outcome.log,
            })
        })
        .collect();
    std::fs::write(to, serde_json::to_vec(&said)?)?;
    Ok(())
}

/// What a worker wrote it found.
fn read(from: &Path) -> anyhow::Result<Vec<Outcome>> {
    let said: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(from)?)?;
    said.into_iter()
        .map(|said| {
            let suite = said["suite"].as_str().unwrap_or_default();
            let suite = SUITES
                .into_iter()
                .find(|known| *known == suite)
                .ok_or_else(|| anyhow::anyhow!("no suite is called {suite:?}"))?;
            let mut outcome = Outcome::of(
                suite,
                said["name"].as_str().unwrap_or_default(),
                Instant::now(),
            );
            outcome.passed = said["passed"].as_bool().unwrap_or(false);
            outcome.took = Duration::from_secs_f64(said["took"].as_f64().unwrap_or(0.0));
            outcome.detail = said["detail"].as_str().unwrap_or_default().to_string();
            outcome.pictures = serde_json::from_value(said["pictures"].clone())?;
            outcome.log = serde_json::from_value::<Option<PathBuf>>(said["log"].clone())?;
            Ok(outcome)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logic_behavior_and_privacy_run_in_one_harness_in_that_order_and_each_walk_in_its_own() {
        assert_eq!(
            groups(&["logic", "behavior", "visual", "accessibility", "privacy"]),
            vec![
                vec!["logic", "behavior", "privacy"],
                vec!["visual"],
                vec!["accessibility"],
            ]
        );
        assert_eq!(
            groups(&["privacy", "accessibility", "behavior", "visual"]),
            vec![
                vec!["behavior", "privacy"],
                vec!["accessibility"],
                vec!["visual"]
            ]
        );
        assert_eq!(
            groups(&["visual", "logic"]),
            vec![vec!["logic"], vec!["visual"]]
        );
    }

    #[test]
    fn a_walk_asked_twice_runs_in_one_harness() {
        assert_eq!(
            groups(&["logic", "visual", "accessibility", "visual"]),
            vec![vec!["logic"], vec!["visual"], vec!["accessibility"]]
        );
    }

    #[test]
    fn the_measuring_suites_run_in_no_group() {
        assert_eq!(
            groups(&["performance", "visual", "endurance"]),
            vec![vec!["visual"]]
        );
    }

    #[test]
    fn what_a_worker_found_is_read_back_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("found.json");
        let mut failed = Outcome::of("visual", "home.light", Instant::now())
            .failed("3 of 10 pixels differ\nfrom the approved picture");
        failed
            .pictures
            .push(("now".into(), dir.path().join("home.light.png")));
        failed.log = Some(dir.path().join("visual-home.log"));
        let passed = Outcome::of("privacy", "no secret", Instant::now());
        write(&file, &[failed, passed]).unwrap();
        let read = read(&file).unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].suite, "visual");
        assert!(!read[0].passed);
        assert_eq!(
            read[0].detail,
            "3 of 10 pixels differ\nfrom the approved picture"
        );
        assert_eq!(read[0].pictures[0].0, "now");
        assert_eq!(
            read[0].log.as_deref(),
            Some(dir.path().join("visual-home.log").as_path())
        );
        assert!(read[1].passed && read[1].suite == "privacy" && read[1].log.is_none());
    }
}
