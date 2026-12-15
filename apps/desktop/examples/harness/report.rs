//! What a run found, said: a line per check on the terminal, and a page
//! with the pictures, the measures against their baseline, and for a check
//! that failed its frames and its log.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::drive::Driven;
use crate::scenarios::Lab;
use crate::suites::Outcome;
use crate::{Asked, app_dir};

/// Whether each line on the terminal starts with its suite's name: where
/// suites run side by side, and their lines come in between each other's.
static LED_BY_THE_SUITE: AtomicBool = AtomicBool::new(false);

/// Every line from now on starts with its suite's name.
pub fn lead_by_the_suite() {
    LED_BY_THE_SUITE.store(true, Ordering::Relaxed);
}

/// One check, on the terminal.
pub fn line(outcome: &Outcome) {
    let led = if LED_BY_THE_SUITE.load(Ordering::Relaxed) {
        format!("{:<13} ", outcome.suite)
    } else {
        String::new()
    };
    let mark = if outcome.passed { "ok  " } else { "FAIL" };
    println!(
        "{led}{mark} {:<58} {:>6.1}s",
        outcome.name,
        outcome.took.as_secs_f32()
    );
    if !outcome.passed {
        for line in outcome.detail.lines() {
            println!("{led}       {line}");
        }
    }
}

/// How far apart two channels may be and still be the same color: what one
/// machine's text rendering differs from another's by.
const SAME_WITHIN: u8 = 24;

/// The most of a picture that may differ, in parts of ten thousand.
const DIFFERENT_AT_MOST: usize = 20;

/// Whether two pixels are one color, near enough.
fn same(new: &[u8; 4], old: &[u8; 4]) -> bool {
    new.iter()
        .zip(old)
        .all(|(new, old)| new.abs_diff(*old) <= SAME_WITHIN)
}

/// How many pixels of two pictures of one size differ. A row that is the same
/// byte for byte is not looked into: nearly every row is, and this is built
/// without optimizations, where a look at each pixel of every picture adds up
/// over a run.
fn different(now: &image::RgbaImage, before: &image::RgbaImage) -> usize {
    let row = (now.width() as usize * 4).max(1);
    now.as_raw()
        .chunks_exact(row)
        .zip(before.as_raw().chunks_exact(row))
        .filter(|(new, old)| new != old)
        .map(|(new, old)| {
            let (new, old) = (new.as_chunks::<4>().0, old.as_chunks::<4>().0);
            new.iter()
                .zip(old)
                .filter(|(new, old)| !same(new, old))
                .count()
        })
        .sum()
}

/// `now` dimmed, so that what differs from `before` stands out on it.
fn marked(now: &image::RgbaImage, before: &image::RgbaImage) -> image::RgbaImage {
    let mut marked = now.clone();
    for (pixel, old) in marked.pixels_mut().zip(before.pixels()) {
        let dim = |c: u8| (u16::from(c) / 3 + 150) as u8;
        let [r, g, b, _] = pixel.0;
        pixel.0 = if same(&pixel.0, &old.0) {
            [dim(r), dim(g), dim(b), 255]
        } else {
            [255, 0, 200, 255]
        };
    }
    marked
}

/// Whether `different` pixels of `all` are no more than a picture may differ
/// from the approved one by.
fn within_the_tolerance(different: usize, all: usize) -> bool {
    different * 10_000 <= all * DIFFERENT_AT_MOST
}

/// Takes the picture `taken` as the approved one at `approved`.
fn approved_now(mut outcome: Outcome, taken: &Path, approved: &Path) -> Outcome {
    let copied = approved
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::copy(taken, approved));
    outcome.passed = copied.is_ok();
    outcome.detail = match copied {
        Ok(_) => "approved".to_string(),
        Err(e) => format!("could not be approved: {e}"),
    };
    outcome
}

/// Compares the picture `taken` with the approved one of `name`, and when
/// they differ marks where on a copy beside it. With `approve`, takes it as
/// approved unless the approved one is of the same size and the picture is
/// within the tolerance of it: that one, a caret's blink away, stays.
pub fn compared(
    mut outcome: Outcome,
    taken: &Path,
    approved_dir: &Path,
    name: &str,
    approve: bool,
) -> Outcome {
    outcome
        .pictures
        .push(("now".to_string(), taken.to_path_buf()));
    let approved = approved_dir.join(format!("{name}.png"));
    let (Ok(now), Ok(before)) = (image::open(taken), image::open(&approved)) else {
        if approve {
            return approved_now(outcome, taken, &approved);
        }
        outcome.detail =
            "new: no approved picture to compare with (--approve takes this one)".to_string();
        return outcome;
    };
    let (now, before) = (now.to_rgba8(), before.to_rgba8());
    if now.dimensions() != before.dimensions() {
        if approve {
            return approved_now(outcome, taken, &approved);
        }
        outcome.pictures.push(("approved".to_string(), approved));
        outcome.passed = false;
        outcome.detail = format!(
            "{:?} now, {:?} approved",
            now.dimensions(),
            before.dimensions()
        );
        return outcome;
    }
    let different = different(&now, &before);
    let all = (now.width() * now.height()) as usize;
    let within = within_the_tolerance(different, all);
    if approve && !within {
        return approved_now(outcome, taken, &approved);
    }
    outcome.pictures.push(("approved".to_string(), approved));
    if approve {
        outcome.detail = "kept: within the tolerance of the approved picture".to_string();
        return outcome.ended();
    }
    if !within {
        let diff = taken.with_extension("diff.png");
        if marked(&now, &before).save(&diff).is_ok() {
            outcome.pictures.push(("what differs".to_string(), diff));
        }
        outcome.passed = false;
        outcome.detail = format!("{different} of {all} pixels differ from the approved picture");
    }
    outcome.ended()
}

/// What the app's process holds in memory now, in bytes.
pub fn memory_of(app: &Driven) -> Option<u64> {
    let mut system = System::new();
    let pid = Pid::from_u32(app.pid());
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system.process(pid).map(sysinfo::Process::memory)
}

/// How much of one processor the app used over `over`, in percent.
async fn cpu_of(app: &Driven, over: Duration) -> Option<f32> {
    let mut system = System::new();
    let pid = Pid::from_u32(app.pid());
    let what = ProcessRefreshKind::nothing().with_cpu();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, what);
    tokio::time::sleep(over).await;
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, what);
    system.process(pid).map(sysinfo::Process::cpu_usage)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// The measures of a run, by name: milliseconds, percent, mebibytes.
type Measures = BTreeMap<String, f64>;

/// This machine's baseline: one for each way the window is run, since a
/// hidden window is never presented and costs another processor's share.
fn baseline_file(hidden: bool) -> PathBuf {
    let mode = if hidden { ".hidden" } else { "" };
    app_dir()
        .join("tests")
        .join("baseline")
        .join(format!("{}{mode}.json", std::env::consts::OS))
}

/// How much worse than its baseline a measure may be: a tenth, and never
/// less than what a busy machine adds by itself.
fn allowed(name: &str, baseline: f64) -> f64 {
    let slack = match name {
        name if name.ends_with("_ms") => 60.0,
        name if name.ends_with("_percent") => 1.5,
        _ => 8.0,
    };
    baseline * 1.10 + slack
}

async fn measure(lab: &Lab, asked: &Asked) -> anyhow::Result<Measures> {
    let start = lab.start();
    let (mut answers, mut usable, mut changes) = (Vec::new(), Vec::new(), Vec::new());
    let mut measures = Measures::new();
    for run in 0..5 {
        let root = asked.out.join("roots").join(format!("performance-{run}"));
        if root.exists() {
            std::fs::remove_dir_all(&root)?;
        }
        std::fs::create_dir_all(&root)?;
        let mut app = Driven::start(&lab.exe, &root, &start).await?;
        answers.push(app.answered_after.as_secs_f64() * 1000.0);
        app.until_screen("start").await?;
        usable.push(app.started.elapsed().as_secs_f64() * 1000.0);

        if run == 4 {
            // At rest, on the first screen: nothing moves, nobody asks, and
            // no field has a caret to blink.
            tokio::time::sleep(Duration::from_secs(2)).await;
            // Long enough that one tick of the system's clock, some 16 ms,
            // is a tenth of a percent and not a third.
            if let Some(cpu) = cpu_of(&app, Duration::from_secs(15)).await {
                measures.insert("idle_cpu_percent".to_string(), f64::from(cpu));
            }
            if let Some(memory) = memory_of(&app) {
                measures.insert(
                    "idle_memory_mib".to_string(),
                    memory as f64 / (1024.0 * 1024.0),
                );
            }
        }
        let since = Instant::now();
        app.click("start-paste").await?;
        app.until_screen("paste").await?;
        changes.push(since.elapsed().as_secs_f64() * 1000.0);

        app.quit().await?;
    }
    measures.insert("start_to_window_ms".to_string(), median(answers));
    measures.insert("start_to_usable_ms".to_string(), median(usable));
    measures.insert("screen_change_ms".to_string(), median(changes));
    if let Ok(binary) = std::fs::metadata(&lab.exe) {
        measures.insert(
            "test_binary_mib".to_string(),
            binary.len() as f64 / (1024.0 * 1024.0),
        );
    }
    Ok(measures)
}

/// Measures the app and holds each measure to its baseline.
pub async fn measured(lab: &Lab, asked: &Asked) -> Vec<Outcome> {
    let since = Instant::now();
    let measures = match measure(lab, asked).await {
        Ok(measures) => measures,
        Err(e) => {
            return vec![Outcome::of("performance", "measuring", since).failed(format!("{e:#}"))];
        }
    };
    let baseline_file = || baseline_file(lab.hidden);
    let window = if lab.hidden {
        "a hidden window"
    } else {
        "a shown window"
    };
    let baseline: Measures = std::fs::read_to_string(baseline_file())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();

    // The history a report draws: one line a run.
    let history = asked.out.join("performance-history.jsonl");
    if let Ok(line) = serde_json::to_string(&measures) {
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&history)
        {
            let _ = writeln!(file, "{line}");
        }
    }
    if asked.approve {
        let kept = baseline_file()
            .parent()
            .map(std::fs::create_dir_all)
            .transpose()
            .ok()
            .and_then(|_| serde_json::to_string_pretty(&measures).ok())
            .map(|text| std::fs::write(baseline_file(), text + "\n"));
        if !matches!(kept, Some(Ok(()))) {
            eprintln!("the baseline could not be written");
        }
    }

    measures
        .iter()
        .map(|(name, value)| {
            let (passed, detail) = match baseline.get(name) {
                _ if asked.approve => (
                    true,
                    format!("{value:.1}: taken as the baseline of {window}"),
                ),
                Some(before) => (
                    *value <= allowed(name, *before),
                    format!("{value:.1} now, {before:.1} the baseline of {window}"),
                ),
                None => (
                    true,
                    format!("{value:.1}: no baseline of {window} yet (--approve takes this one)"),
                ),
            };
            // A number read off one run of the app: it took no time of its
            // own.
            let mut outcome = Outcome::of("performance", name.clone(), Instant::now());
            outcome.passed = passed;
            outcome.detail = detail;
            outcome
        })
        .collect()
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `path` as the page links to it: from the folder the page is in.
fn linked(out: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(out).unwrap_or(path);
    let said = relative.display().to_string().replace('\\', "/");
    if relative.is_absolute() {
        format!("file:///{}", said.trim_start_matches('/'))
    } else {
        said
    }
}

/// A bar for each measure beside its baseline.
fn bars(outcomes: &[&Outcome]) -> String {
    let mut drawn = String::new();
    for outcome in outcomes {
        let mut numbers = outcome
            .detail
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter_map(|word| word.parse::<f64>().ok());
        let (Some(now), before) = (numbers.next(), numbers.next()) else {
            continue;
        };
        let most = before.unwrap_or(now).max(now).max(0.001);
        let bar = |value: f64, class: &str| {
            format!(
                "<rect class=\"{class}\" x=\"0\" width=\"{:.0}\" height=\"10\"/>",
                value / most * 300.0
            )
        };
        drawn.push_str(&format!(
            "<figure><figcaption>{}: {}</figcaption><svg viewBox=\"0 0 300 24\" width=\"300\" height=\"24\" role=\"img\" aria-label=\"{}\"><g>{}</g><g transform=\"translate(0 13)\">{}</g></svg></figure>",
            escaped(&outcome.name),
            escaped(&outcome.detail),
            escaped(&outcome.detail),
            bar(now, "now"),
            before.map(|before| bar(before, "before")).unwrap_or_default(),
        ));
    }
    drawn
}

const STYLE: &str = "
:root{color-scheme:light dark;--bg:#fff;--fg:#111;--dim:#52525b;--line:#e4e4e7;--bad:#b42318;--ok:#15803d;--pink:#f472b6}
@media(prefers-color-scheme:dark){:root{--bg:#000;--fg:#e6e8ec;--dim:#9aa1ab;--line:#23272f;--bad:#ff8a80;--ok:#86efac}}
body{background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,sans-serif;margin:0 auto;max-width:1100px;padding:24px 16px}
h1,h2{font-family:ui-monospace,monospace}h1 i{color:var(--pink)}
table{border-collapse:collapse;width:100%}td,th{border-bottom:1px solid var(--line);padding:6px 8px;text-align:left;vertical-align:top}
.ok{color:var(--ok)}.bad{color:var(--bad);font-weight:600}.dim{color:var(--dim)}
pre{white-space:pre-wrap;margin:4px 0;font-size:13px}
img{max-width:320px;border:1px solid var(--line);border-radius:6px;display:block}
.shots{display:flex;flex-wrap:wrap;gap:10px}figure{margin:6px 0}figcaption{font-size:12px;color:var(--dim)}
rect.now{fill:var(--pink)}rect.before{fill:var(--dim)}
";

/// Writes the page of a run, and answers where it is.
pub fn write(out: &Path, outcomes: &[Outcome], window: &str) -> anyhow::Result<PathBuf> {
    let failed = outcomes.iter().filter(|outcome| !outcome.passed).count();
    let mut page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>snob desktop: test report</title><style>{STYLE}</style><h1><i>snob.</i> desktop: test report</h1><p>{} checked on {} {}, <span class=\"{}\">{} failed</span>.</p><p class=\"dim\">The app's windows are {}.</p>",
        outcomes.len(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        if failed == 0 { "ok" } else { "bad" },
        failed,
        escaped(window),
    );
    let mut suites: Vec<&'static str> = Vec::new();
    for outcome in outcomes {
        if !suites.contains(&outcome.suite) {
            suites.push(outcome.suite);
        }
    }
    for suite in suites {
        let of_suite: Vec<&Outcome> = outcomes.iter().filter(|o| o.suite == suite).collect();
        let bad = of_suite.iter().filter(|outcome| !outcome.passed).count();
        page.push_str(&format!(
            "<h2>{suite} <span class=\"dim\">{} checked, {bad} failed</span></h2>",
            of_suite.len()
        ));
        if suite == "performance" {
            page.push_str(&bars(&of_suite));
        }
        page.push_str(
            "<table><tr><th>check</th><th>result</th><th>time</th><th>what was found</th></tr>",
        );
        for outcome in of_suite {
            let (class, result) = if outcome.passed {
                ("ok", "passed")
            } else {
                ("bad", "FAILED")
            };
            page.push_str(&format!(
                "<tr><td>{}</td><td class=\"{class}\">{result}</td><td class=\"dim\">{:.1}s</td><td>",
                escaped(&outcome.name),
                outcome.took.as_secs_f32()
            ));
            if !outcome.detail.is_empty() {
                page.push_str(&format!("<pre>{}</pre>", escaped(&outcome.detail)));
            }
            if !outcome.pictures.is_empty() {
                page.push_str("<div class=\"shots\">");
                for (what, picture) in &outcome.pictures {
                    let link = linked(out, picture);
                    page.push_str(&format!(
                        "<figure><a href=\"{link}\"><img loading=\"lazy\" src=\"{link}\" alt=\"{}: {}\"></a><figcaption>{}</figcaption></figure>",
                        escaped(&outcome.name),
                        escaped(what),
                        escaped(what),
                    ));
                }
                page.push_str("</div>");
            }
            if let Some(log) = &outcome.log {
                page.push_str(&format!("<a href=\"{}\">its log</a>", linked(out, log)));
            }
            page.push_str("</td></tr>");
        }
        page.push_str("</table>");
    }
    page.push_str("</html>\n");
    let file = out.join("report.html");
    std::fs::write(&file, page)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use std::path::Path;
    use std::time::Instant;

    use super::{
        DIFFERENT_AT_MOST, SAME_WITHIN, compared, different, marked, within_the_tolerance,
    };
    use crate::suites::Outcome;

    /// A 100 by 100 picture, gray but for `blots` pixels it paints white.
    fn gray_with(blots: u32, at: &Path) {
        let mut picture = RgbaImage::from_pixel(100, 100, Rgba([100, 100, 100, 255]));
        for blot in 0..blots {
            picture.put_pixel(blot, 0, Rgba([255, 255, 255, 255]));
        }
        picture.save(at).unwrap();
    }

    fn approving(taken: &Path, approved_dir: &Path) -> Outcome {
        let outcome = Outcome::of("visual", "home.light", Instant::now());
        compared(outcome, taken, approved_dir, "home.light", true)
    }

    #[test]
    fn a_picture_is_within_the_tolerance_up_to_the_parts_of_ten_thousand_it_allows() {
        assert!(within_the_tolerance(0, 10_000));
        assert!(within_the_tolerance(DIFFERENT_AT_MOST, 10_000));
        assert!(!within_the_tolerance(DIFFERENT_AT_MOST + 1, 10_000));
        assert!(within_the_tolerance(2 * DIFFERENT_AT_MOST, 20_000));
        assert!(!within_the_tolerance(2 * DIFFERENT_AT_MOST + 1, 20_000));
    }

    #[test]
    fn approving_keeps_the_approved_file_when_the_picture_is_within_the_tolerance() {
        let dir = tempfile::tempdir().unwrap();
        let (taken, approved) = (
            dir.path().join("taken.png"),
            dir.path().join("home.light.png"),
        );
        gray_with(0, &approved);
        gray_with(DIFFERENT_AT_MOST as u32, &taken);
        let before = std::fs::read(&approved).unwrap();
        let outcome = approving(&taken, dir.path());
        assert!(outcome.passed);
        assert!(outcome.detail.starts_with("kept"), "{}", outcome.detail);
        assert_eq!(std::fs::read(&approved).unwrap(), before);
    }

    #[test]
    fn approving_writes_the_picture_over_the_approved_one_past_the_tolerance() {
        let dir = tempfile::tempdir().unwrap();
        let (taken, approved) = (
            dir.path().join("taken.png"),
            dir.path().join("home.light.png"),
        );
        gray_with(0, &approved);
        gray_with(DIFFERENT_AT_MOST as u32 + 1, &taken);
        let outcome = approving(&taken, dir.path());
        assert!(outcome.passed);
        assert_eq!(outcome.detail, "approved");
        assert_eq!(
            std::fs::read(&approved).unwrap(),
            std::fs::read(&taken).unwrap()
        );
    }

    #[test]
    fn approving_writes_a_picture_that_has_no_approved_one_or_is_of_another_size() {
        let dir = tempfile::tempdir().unwrap();
        let (taken, approved) = (
            dir.path().join("taken.png"),
            dir.path().join("home.light.png"),
        );
        gray_with(0, &taken);
        let outcome = approving(&taken, dir.path());
        assert_eq!(outcome.detail, "approved");
        assert!(approved.is_file());
        RgbaImage::from_pixel(50, 50, Rgba([100, 100, 100, 255]))
            .save(&approved)
            .unwrap();
        let outcome = approving(&taken, dir.path());
        assert_eq!(outcome.detail, "approved");
        assert_eq!(image::open(&approved).unwrap().width(), 100);
    }

    #[test]
    fn without_approving_a_picture_within_the_tolerance_passes_and_past_it_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (taken, approved) = (
            dir.path().join("taken.png"),
            dir.path().join("home.light.png"),
        );
        gray_with(0, &approved);
        let compare = |blots: u32| {
            gray_with(blots, &taken);
            let outcome = Outcome::of("visual", "home.light", Instant::now());
            compared(outcome, &taken, dir.path(), "home.light", false)
        };
        assert!(compare(DIFFERENT_AT_MOST as u32).passed);
        assert!(!compare(DIFFERENT_AT_MOST as u32 + 1).passed);
    }

    #[test]
    fn a_pixel_counts_as_different_only_past_what_rendering_differs_by() {
        let before = RgbaImage::from_pixel(3, 2, Rgba([100, 100, 100, 255]));
        let mut now = before.clone();
        assert_eq!(different(&now, &before), 0);
        now.put_pixel(0, 0, Rgba([100 + SAME_WITHIN, 100, 100, 255]));
        now.put_pixel(2, 1, Rgba([100, 100 - SAME_WITHIN, 100, 255]));
        assert_eq!(different(&now, &before), 0);
        now.put_pixel(1, 0, Rgba([100, 100, 101 + SAME_WITHIN, 255]));
        now.put_pixel(1, 1, Rgba([100, 100, 100, 0]));
        assert_eq!(different(&now, &before), 2);
    }

    #[test]
    fn what_differs_is_painted_and_the_rest_dimmed() {
        let before = RgbaImage::from_pixel(2, 1, Rgba([0, 90, 255, 255]));
        let mut now = before.clone();
        now.put_pixel(1, 0, Rgba([255, 255, 255, 255]));
        let marked = marked(&now, &before);
        assert_eq!(marked.get_pixel(0, 0).0, [150, 180, 235, 255]);
        assert_eq!(marked.get_pixel(1, 0).0, [255, 0, 200, 255]);
    }
}
