//! The owner's reading of exported telemetry (`cargo xtask telemetry
//! <file>...`): several exports' summaries added into one, the failures by
//! class and call, each panic's source file and line, each native crash with
//! the release's symbols and the command that turns its address into a line,
//! and the answers' structures that hold a key snob does not know or that
//! differ between exports. Run from a checkout, never shipped: no byte of it
//! is in `snob` (docs/engine.md, "Reading what people handed over").

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs};

use snob_core::outcome::Outcome;
use snob_core::telemetry::export::{Export, SCHEMA};
use snob_core::telemetry::summary::Latency;
use snob_core::telemetry::{
    Arch, Depth, Event, Front, Os, Record, ShapeId, Skeleton, SourceId, Summary, Version, merge,
};

const USAGE: &str = "usage: telemetry-summary [--json] <export.json>...";

/// How many rows a ranked table shows.
const TOP: usize = 25;

/// How many events before a failure its trail shows.
const TRAIL: usize = 8;

fn main() -> ExitCode {
    let mut json = false;
    let mut files = Vec::new();
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--json" => json = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if arg.starts_with('-') => {
                eprintln!("unknown flag `{arg}`\n{USAGE}");
                return ExitCode::from(2);
            }
            _ => files.push(PathBuf::from(arg)),
        }
    }
    if files.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut read = Vec::new();
    for file in &files {
        match load(file) {
            Ok(export) => read.push(Read {
                name: file.file_name().map_or_else(
                    || file.display().to_string(),
                    |n| n.to_string_lossy().into(),
                ),
                export,
            }),
            Err(why) => {
                eprintln!("{}: {why}", file.display());
                return ExitCode::FAILURE;
            }
        }
    }
    if json {
        let merged = merge(read.iter().map(|r| r.export.summary.clone()).collect());
        match serde_json::to_string_pretty(&merged) {
            Ok(text) => println!("{text}"),
            Err(why) => {
                eprintln!("{why}");
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the example sits two levels below the workspace");
    let wanted: BTreeSet<SourceId> = panics(&read).keys().map(|place| place.file).collect();
    let sources = Sources::find(root, &wanted);
    print!("{}", report(&read, &sources));
    ExitCode::SUCCESS
}

/// One export, by the name of its file.
struct Read {
    name: String,
    export: Export,
}

fn load(file: &Path) -> Result<Export, String> {
    let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
    serde_json::from_str::<Export>(&text).map_err(|why| {
        #[derive(serde::Deserialize)]
        struct Schema {
            schema: u32,
        }
        match serde_json::from_str::<Schema>(&text) {
            Ok(Schema { schema }) if schema != SCHEMA => format!(
                "written with schema {schema}; this checkout reads {SCHEMA}: check out a \
                 snob that writes it"
            ),
            _ => format!(
                "not an export this checkout reads ({why}); a newer snob's tokens need a \
                 newer checkout"
            ),
        }
    })
}

/// The whole report.
fn report(read: &[Read], sources: &Sources) -> String {
    let mut out = String::new();
    exports(&mut out, read);
    let merged = merge(read.iter().map(|r| r.export.summary.clone()).collect());
    together(&mut out, &merged);
    use_of(&mut out, &merged);
    failures(&mut out, read, &merged);
    panics_section(&mut out, read, sources);
    crashes_section(&mut out, read);
    shapes_section(&mut out, read);
    out
}

fn exports(out: &mut String, read: &[Read]) {
    let _ = writeln!(out, "{} export(s)\n", read.len());
    let _ = writeln!(
        out,
        "  {:<3} {:<40} {:<9} {:<10} {:<16} {:<23} {:>8} {:>6}",
        "#", "file", "depth", "snob", "system", "days", "events", "runs"
    );
    for (at, r) in read.iter().enumerate() {
        let e = &r.export;
        let days = match (e.covers.from_day, e.covers.to_day) {
            (Some(from), Some(to)) => format!("{}..{}", day(from.get()), day(to.get())),
            _ => "nothing".to_string(),
        };
        let _ = writeln!(
            out,
            "  {:<3} {:<40} {:<9} {:<10} {:<16} {:<23} {:>8} {:>6}",
            at + 1,
            r.name,
            e.depth.as_str(),
            version(&e.snob),
            format!(
                "{} {} {}",
                e.machine.os.as_str(),
                e.machine.os_major,
                e.machine.arch.as_str()
            ),
            days,
            e.summary.events,
            e.summary.runs
        );
    }
    let stats = read
        .iter()
        .filter(|r| r.export.depth == Depth::Stats)
        .count();
    if stats > 0 {
        let _ = writeln!(
            out,
            "\n  {stats} at `stats`: counts only, no failure's surroundings and no structure."
        );
    }
}

fn together(out: &mut String, merged: &Summary) {
    let span = match (merged.first, merged.last) {
        (Some(first), Some(last)) => format!(", {} to {}", day(first.get()), day(last.get())),
        _ => String::new(),
    };
    let _ = writeln!(
        out,
        "\nAll together: {} events in {} runs{span}; {} panic(s), {} native crash(es)",
        merged.events, merged.runs, merged.panics, merged.crashes
    );
    let mut kinds: Vec<(u64, &str)> = merged
        .kinds
        .iter()
        .map(|k| (k.count, k.kind.as_str()))
        .collect();
    kinds.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let _ = writeln!(
        out,
        "\n  {}",
        joined(kinds.iter().map(|(n, k)| format!("{k} {n}")))
    );
}

fn use_of(out: &mut String, merged: &Summary) {
    if !merged.cases.is_empty() {
        let _ = writeln!(out, "\nUse cases\n");
        for case in ranked(&merged.cases, |c| c.calls) {
            let _ = writeln!(
                out,
                "  {:<24} {:>7}  {:<40} {}",
                case.case.as_str(),
                case.calls,
                joined(
                    case.outcomes
                        .iter()
                        .map(|o| format!("{} {}", o.outcome.as_str(), o.count))
                ),
                quantiles(&case.ms)
            );
        }
    }
    if !merged.ops.is_empty() {
        let _ = writeln!(out, "\nCalls to Instagram\n");
        for op in ranked(&merged.ops, |o| o.calls) {
            let _ = writeln!(
                out,
                "  {:<24} {:>7}  {:<30} pushed back {:<4} {:>9}  {}",
                op.op.as_str(),
                op.calls,
                joined(
                    op.statuses
                        .iter()
                        .map(|s| format!("{}x{}", s.status, s.count))
                ),
                op.pushed_back,
                megabytes(op.bytes),
                quantiles(&op.ms)
            );
        }
    }
    if !merged.commands.is_empty() {
        let _ = writeln!(out, "\nCommands\n");
        for command in ranked(&merged.commands, |c| c.runs) {
            let _ = writeln!(
                out,
                "  {:<24} {:>7}  {:<40} {}",
                command.command.as_str(),
                command.runs,
                joined(command.outcomes.iter().map(|o| format!(
                    "{} {}",
                    o.outcome.as_str(),
                    o.count
                ))),
                quantiles(&command.ms)
            );
        }
    }
    if !merged.tools.is_empty() {
        let _ = writeln!(out, "\nMCP tools\n");
        for tool in ranked(&merged.tools, |t| t.calls) {
            let _ = writeln!(
                out,
                "  {:<24} {:>7}  {:<40} {}",
                tool.tool.as_str(),
                tool.calls,
                joined(
                    tool.outcomes
                        .iter()
                        .map(|o| format!("{} {}", o.outcome.as_str(), o.count))
                ),
                quantiles(&tool.ms)
            );
        }
    }
    if !merged.screens.is_empty() || !merged.actions.is_empty() {
        let _ = writeln!(out, "\nThe app");
        let screens = ranked(&merged.screens, |s| s.count);
        let _ = writeln!(
            out,
            "\n  screens: {}",
            joined(
                screens
                    .iter()
                    .map(|s| format!("{} {}", s.screen.as_str(), s.count))
            )
        );
        let actions = ranked(&merged.actions, |a| a.count);
        let _ = writeln!(
            out,
            "  controls: {}",
            joined(
                actions
                    .iter()
                    .map(|a| format!("{} {}", a.action.as_str(), a.count))
            )
        );
    }
    let reels = &merged.reels;
    if reels.played > 0 || !reels.problems.is_empty() {
        let late = if reels.frames == 0 {
            0.0
        } else {
            100.0 * reels.late as f64 / reels.frames as f64
        };
        let _ = writeln!(
            out,
            "\nReels: {} played ({} muted), {} frames, {late:.1}% late or skipped, {} stall(s) of \
             250 ms or more, {} audio underrun(s), worst wait {} ms; start {}",
            reels.played,
            reels.muted,
            reels.frames,
            reels.stalls,
            reels.underruns,
            reels.worst_ms,
            quantiles(&reels.start_ms)
        );
        let _ = writeln!(
            out,
            "  started: {}\n  ended: {}\n  problems: {}",
            joined(
                reels
                    .starts
                    .iter()
                    .map(|s| format!("{} {}", s.start.as_str(), s.count))
            ),
            joined(
                reels
                    .ends
                    .iter()
                    .map(|e| format!("{} {}", e.ended.as_str(), e.count))
            ),
            joined(
                reels
                    .problems
                    .iter()
                    .map(|p| format!("{} {}", p.problem.as_str(), p.count))
            )
        );
    }
}

fn failures(out: &mut String, read: &[Read], merged: &Summary) {
    let _ = writeln!(out, "\nFailures by class and call");
    let mut said = false;
    if !merged.failures.is_empty() {
        said = true;
        let _ = writeln!(out, "\n  what failed, by class (`none`: not Instagram's):");
        for failure in ranked(&merged.failures, |f| f.count) {
            let _ = writeln!(
                out,
                "    {:<28} {:>7}",
                failure.error.map_or("none", |e| e.as_str()),
                failure.count
            );
        }
    }
    let mut requests: Vec<(u64, &str, &str)> = merged
        .ops
        .iter()
        .flat_map(|op| {
            op.errors
                .iter()
                .map(move |e| (e.count, op.op.as_str(), e.error.as_str()))
        })
        .collect();
    requests.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(b.2)));
    if !requests.is_empty() {
        said = true;
        let _ = writeln!(out, "\n  requests, by call and class:");
        for (count, op, class) in requests {
            let _ = writeln!(out, "    {op:<28} {class:<28} {count:>7}");
        }
    }
    let unhappy: Vec<String> = merged
        .cases
        .iter()
        .filter(|case| case.outcomes.iter().any(|o| o.outcome != Outcome::Ok))
        .map(|case| {
            let outcomes = joined(
                case.outcomes
                    .iter()
                    .filter(|o| o.outcome != Outcome::Ok)
                    .map(|o| format!("{} {}", o.outcome.as_str(), o.count)),
            );
            let reasons = joined(
                case.reasons
                    .iter()
                    .map(|r| format!("{} {}", r.reason.as_str(), r.count)),
            );
            format!(
                "    {:<28} {outcomes}; reasons: {reasons}",
                case.case.as_str()
            )
        })
        .collect();
    if !unhappy.is_empty() {
        said = true;
        let _ = writeln!(out, "\n  use cases that did not end ok:");
        for line in unhappy {
            let _ = writeln!(out, "{line}");
        }
    }
    let handed = handed_over(read);
    if !handed.is_empty() {
        said = true;
        let _ = writeln!(
            out,
            "\n  handed over with what led to them (kind, call, class; the newest one's trail):"
        );
        let mut groups: Vec<(&Handed, &Group)> = handed.iter().collect();
        groups.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(a.0.cmp(b.0)));
        for (key, group) in groups {
            let _ = writeln!(
                out,
                "    {:<12} {:<28} {:<24} {:>5}  in {}",
                key.kind,
                key.call,
                key.class,
                group.count,
                numbers(&group.exports)
            );
            let _ = writeln!(out, "      {}", group.trail);
        }
    }
    if !said {
        let _ = writeln!(out, "\n  none");
    }
}

/// What a failure handed over is grouped by.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Handed {
    kind: &'static str,
    call: &'static str,
    class: &'static str,
}

#[derive(Debug, Default)]
struct Group {
    count: u64,
    exports: BTreeSet<usize>,
    trail: String,
}

/// Every failure handed over, by kind, call and class.
fn handed_over(read: &[Read]) -> HashMap<Handed, Group> {
    let mut groups: HashMap<Handed, Group> = HashMap::new();
    for (at, r) in read.iter().enumerate() {
        for failure in r.export.failures.iter().flatten() {
            let (call, class) = call_and_class(&failure.record.event);
            let key = Handed {
                kind: failure.record.event.kind().as_str(),
                call,
                class,
            };
            let group = groups.entry(key).or_default();
            group.count += 1;
            group.exports.insert(at + 1);
            let before: Vec<&Record> = failure
                .around
                .iter()
                .filter(|record| record.seq < failure.record.seq)
                .collect();
            let from = before.len().saturating_sub(TRAIL);
            group.trail = before[from..]
                .iter()
                .map(|record| brief(&record.event))
                .chain(std::iter::once(format!(
                    "[{}]",
                    brief(&failure.record.event)
                )))
                .collect::<Vec<_>>()
                .join(" > ");
        }
    }
    groups
}

/// The call an event was about and the class of its error, as tokens.
fn call_and_class(event: &Event) -> (&'static str, &'static str) {
    let class = |error: Option<snob_core::telemetry::ErrorClass>| error.map_or("-", |e| e.as_str());
    match *event {
        Event::Request { op, error, .. } => (op.as_str(), class(error)),
        Event::Undecoded { op, .. } => (op.as_str(), "decode"),
        Event::UseCase { case, error, .. } => (case.as_str(), class(error)),
        Event::Failed { error, .. } => ("-", class(error)),
        Event::Cooldown { cause, .. } => ("-", cause.as_str()),
        _ => ("-", "-"),
    }
}

/// An event in a few words.
fn brief(event: &Event) -> String {
    let kind = event.kind().as_str();
    match event {
        Event::UseCase { case, outcome, .. } => {
            format!("{kind}:{} {}", case.as_str(), outcome.as_str())
        }
        Event::Request {
            op, status, error, ..
        } => format!(
            "{kind}:{} {status}{}",
            op.as_str(),
            error.map_or(String::new(), |e| format!(" {}", e.as_str()))
        ),
        Event::Undecoded { op, .. } => format!("{kind}:{}", op.as_str()),
        Event::Cli {
            command, outcome, ..
        } => format!("{kind}:{} {}", command.as_str(), outcome.as_str()),
        Event::Tool { tool, outcome, .. } => {
            format!("{kind}:{} {}", tool.as_str(), outcome.as_str())
        }
        Event::Screen { screen } => format!("{kind}:{}", screen.as_str()),
        Event::Action { action, .. } => format!("{kind}:{}", action.as_str()),
        Event::Failed { error, .. } => format!("{kind}:{}", error.map_or("none", |e| e.as_str())),
        Event::Started { process, .. } => format!(
            "{kind}:{}/{}",
            process.front.as_str(),
            process.role.as_str()
        ),
        _ => kind.to_string(),
    }
}

/// Where a panic happened, by the snob that panicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    snob: Option<(u16, u16, u16, bool)>,
    file: SourceId,
    line: u32,
}

/// Every panic handed over, with how often and in which exports.
fn panics(read: &[Read]) -> BTreeMap<Place, (u64, BTreeSet<usize>)> {
    let mut places: BTreeMap<Place, (u64, BTreeSet<usize>)> = BTreeMap::new();
    for (at, r) in read.iter().enumerate() {
        for record in handed_records(&r.export) {
            if let Event::Panicked { file, line } = record.event {
                let snob = started(&r.export, record.run).map(|(v, _)| key_of(&v));
                let entry = places.entry(Place { snob, file, line }).or_default();
                entry.0 += 1;
                entry.1.insert(at + 1);
            }
        }
    }
    places
}

fn panics_section(out: &mut String, read: &[Read], sources: &Sources) {
    let places = panics(read);
    if places.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "\nPanics (lines as of this checkout; `git show v<version>:<file>` for the panicking one)\n"
    );
    for (place, (count, exports)) in &places {
        let snob = place.snob.map_or("snob ?".to_string(), |v| {
            format!("snob {}", version(&of_key(v)))
        });
        let found = sources.of(place.file);
        let at = match found {
            [] => format!(
                "unknown source {:#010x} (a dependency or the standard library not found here)",
                place.file.get()
            ),
            [one] => format!("{one}:{}", place.line),
            many => format!(
                "{}:{} (the same hash names {})",
                many[0],
                place.line,
                joined(many[1..].iter().cloned())
            ),
        };
        let _ = writeln!(out, "  {at}  {snob}  {count}x  in {}", numbers(exports));
    }
}

/// The records an export hands over: its timeline, else its failures and
/// their surroundings, each once.
fn handed_records(export: &Export) -> Vec<&Record> {
    if let Some(timeline) = &export.timeline {
        return timeline.iter().collect();
    }
    let mut seen = BTreeSet::new();
    export
        .failures
        .iter()
        .flatten()
        .flat_map(|f| std::iter::once(&f.record).chain(&f.around))
        .chain(
            export
                .performance
                .iter()
                .flat_map(|p| p.played.iter().chain(&p.frames)),
        )
        .filter(|record| seen.insert((record.run, record.seq)))
        .collect()
}

/// The version and front of the process of `run`, when its start was
/// handed over.
fn started(export: &Export, run: u64) -> Option<(Version, Front)> {
    handed_records(export)
        .into_iter()
        .find_map(|record| match &record.event {
            Event::Started {
                process, version, ..
            } if record.run == run => Some((version.clone(), process.front)),
            _ => None,
        })
}

/// A native crash, by what turns its address into a line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Crash {
    snob: (u16, u16, u16, bool),
    /// Whose version that is: the crashed run's own, or, when its start was
    /// not handed over, the exporting snob's.
    own: bool,
    os: &'static str,
    arch: &'static str,
    /// `None` when the crashed process's start was not handed over.
    app: Option<bool>,
    code: u32,
    offset: Option<u64>,
}

fn crashes(read: &[Read]) -> BTreeMap<Crash, (u64, BTreeSet<usize>, Os, Arch)> {
    let mut crashes = BTreeMap::new();
    for (at, r) in read.iter().enumerate() {
        let export = &r.export;
        for record in handed_records(export) {
            let Event::Crashed { code, offset, .. } = record.event else {
                continue;
            };
            let start = started(export, record.run);
            let crash = Crash {
                snob: key_of(start.as_ref().map_or(&export.snob, |(v, _)| v)),
                own: start.is_some(),
                os: export.machine.os.as_str(),
                arch: export.machine.arch.as_str(),
                app: start.as_ref().map(|(_, front)| *front == Front::App),
                code,
                offset,
            };
            let entry = crashes.entry(crash).or_insert((
                0,
                BTreeSet::new(),
                export.machine.os,
                export.machine.arch,
            ));
            entry.0 += 1;
            entry.1.insert(at + 1);
        }
    }
    crashes
}

fn crashes_section(out: &mut String, read: &[Read]) {
    let crashes = crashes(read);
    if crashes.is_empty() {
        return;
    }
    let _ = writeln!(out, "\nNative crashes\n");
    for (crash, (count, exports, os, arch)) in &crashes {
        let snob = of_key(crash.snob);
        let whose = if crash.own {
            ""
        } else {
            " (the exporting snob's: the crashed run's start was not handed over)"
        };
        let _ = writeln!(
            out,
            "  {} on {} {}, snob {}{whose}: {count}x in {}",
            code_name(*os, crash.code),
            crash.os,
            crash.arch,
            version(&snob),
            numbers(exports)
        );
        let Some(offset) = crash.offset else {
            let _ = writeln!(
                out,
                "    outside snob's executable (a system library or a driver) or not read on \
                 this architecture: no address to read"
            );
            continue;
        };
        let binaries: &[bool] = match crash.app {
            Some(app) => {
                if app {
                    &[true]
                } else {
                    &[false]
                }
            }
            None => &[false, true],
        };
        if crash.app.is_none() {
            let _ = writeln!(
                out,
                "    which program crashed was not handed over: snob, or the app"
            );
        }
        for &app in binaries {
            match symbolicate(*os, *arch, app, &snob, offset) {
                Some(how) => {
                    let _ = writeln!(out, "    {}", how.asset);
                    let _ = writeln!(out, "      {}", how.command);
                    if let Some(note) = how.note {
                        let _ = writeln!(out, "      {note}");
                    }
                }
                None => {
                    let _ = writeln!(
                        out,
                        "    offset {offset:#x}: snob publishes no symbols for this system"
                    );
                }
            }
        }
        if snob.pre {
            let _ = writeln!(
                out,
                "    a pre-release: symbols exist only if it was released as one"
            );
        }
    }
}

/// What turns an address into a line: the release asset and the command.
struct Symbolicate {
    asset: String,
    command: String,
    note: Option<&'static str>,
}

/// The release's symbols for the program that crashed and the command to
/// read `offset` with them. The offset is the distance from the start of
/// the executable's image (docs/release.md, "Debug symbols").
fn symbolicate(os: Os, arch: Arch, app: bool, snob: &Version, offset: u64) -> Option<Symbolicate> {
    let triple = match (os, arch, app) {
        (Os::Linux, Arch::Amd64, false) => "x86_64-unknown-linux-musl",
        (Os::Linux, Arch::Arm64, false) => "aarch64-unknown-linux-musl",
        (Os::Linux, Arch::Amd64, true) => "x86_64-unknown-linux-gnu",
        (Os::Linux, Arch::Arm64, true) => "aarch64-unknown-linux-gnu",
        (Os::Macos, Arch::Arm64, false) => "aarch64-apple-darwin",
        (Os::Windows, Arch::Amd64, _) => "x86_64-pc-windows-msvc",
        (Os::Windows, Arch::Arm64, _) => "aarch64-pc-windows-msvc",
        _ => return None,
    };
    let edition = if app { "snob-desktop" } else { "snob" };
    let v = format!("{}.{}.{}", snob.major, snob.minor, snob.patch);
    let archive = if os == Os::Windows { "zip" } else { "tar.gz" };
    let asset = format!("{edition}-v{v}-{triple}.symbols.{archive}");
    let (command, note) = match os {
        Os::Linux => (
            format!("addr2line -C -f -i -e {edition}.debug {offset:#x}"),
            None,
        ),
        Os::Macos => (
            format!(
                "atos -o snob.dSYM/Contents/Resources/DWARF/snob -arch arm64 -l 0x100000000 {:#x}",
                0x1_0000_0000_u64 + offset
            ),
            None,
        ),
        _ => {
            let exe = if app { "snob-desktop" } else { "snob" };
            (
                format!("llvm-symbolizer --obj={exe}.exe --relative-address {offset:#x}"),
                Some(
                    "run where the release archive's executable and the .pdb of the symbols \
                     lie together",
                ),
            )
        }
    };
    Some(Symbolicate {
        asset,
        command,
        note,
    })
}

/// A crash's code in words: a Unix signal, or a Windows exception.
fn code_name(os: Os, code: u32) -> String {
    let name = match (os, code) {
        (Os::Windows, 0xC000_0005) => "access violation",
        (Os::Windows, 0xC000_00FD) => "stack overflow",
        (Os::Windows, 0xC000_001D) => "illegal instruction",
        (Os::Windows, 0xC000_0094) => "integer divided by zero",
        (Os::Windows, 0xC000_0409) => "stack buffer overrun (fail fast)",
        (Os::Windows, 0xC000_0374) => "heap corruption",
        (Os::Windows, 0x8000_0003) => "breakpoint",
        (Os::Windows, _) => return format!("exception {code:#010x}"),
        (_, 11) => "SIGSEGV",
        (Os::Macos, 10) | (Os::Linux, 7) => "SIGBUS",
        (_, 4) => "SIGILL",
        (_, 8) => "SIGFPE",
        (_, 6) => "SIGABRT",
        _ => return format!("signal {code}"),
    };
    name.to_string()
}

/// A structure of an answer, once across the exports.
struct Kept<'a> {
    op: Option<&'static str>,
    skeleton: &'a Skeleton,
    times: u64,
    exports: BTreeSet<usize>,
}

fn shapes_section(out: &mut String, read: &[Read]) {
    let mut shapes: BTreeMap<ShapeId, Kept<'_>> = BTreeMap::new();
    for (at, r) in read.iter().enumerate() {
        for shape in r.export.shapes.iter().flatten() {
            let kept = shapes.entry(shape.id).or_insert(Kept {
                op: None,
                skeleton: &shape.skeleton,
                times: 0,
                exports: BTreeSet::new(),
            });
            kept.times += shape.times;
            kept.exports.insert(at + 1);
            kept.op = kept.op.or(shape.op.map(|op| op.as_str()));
        }
    }
    if shapes.is_empty() {
        return;
    }
    let _ = writeln!(out, "\nAnswers' structures: {} kept", shapes.len());
    let mut unknown = false;
    for (id, kept) in &shapes {
        let paths: Vec<String> = paths_of(kept.skeleton)
            .into_iter()
            .filter(|path| path.split(['.', '[']).any(|part| part == "unknown"))
            .collect();
        if paths.is_empty() {
            continue;
        }
        if !unknown {
            unknown = true;
            let _ = writeln!(
                out,
                "\n  with a key snob's dictionary does not hold (learn its name with \
                 tools/capture):"
            );
        }
        let _ = writeln!(
            out,
            "    {:<24} {:016x}  {}x  in {}",
            kept.op.unwrap_or("?"),
            id.get(),
            kept.times,
            numbers(&kept.exports)
        );
        let _ = writeln!(out, "      {}", joined(paths.into_iter()));
    }
    let mut by_op: BTreeMap<&str, Vec<ShapeId>> = BTreeMap::new();
    for (id, kept) in &shapes {
        by_op.entry(kept.op.unwrap_or("?")).or_default().push(*id);
    }
    let mut differ = false;
    for (op, ids) in by_op.iter().filter(|(_, ids)| ids.len() > 1) {
        let of: Vec<(ShapeId, BTreeSet<String>)> = ids
            .iter()
            .map(|id| (*id, paths_of(shapes[id].skeleton)))
            .collect();
        let every: BTreeSet<String> = of
            .iter()
            .map(|(_, paths)| paths.clone())
            .reduce(|a, b| a.intersection(&b).cloned().collect())
            .unwrap_or_default();
        if !differ {
            differ = true;
            let _ = writeln!(
                out,
                "\n  calls answered in more than one structure (what not every one of them holds):"
            );
        }
        let _ = writeln!(out, "    {op}");
        for (id, paths) in &of {
            let kept = &shapes[id];
            let own: Vec<String> = paths.difference(&every).cloned().collect();
            let _ = writeln!(
                out,
                "      {:016x}  {}x  in {}: {}",
                id.get(),
                kept.times,
                numbers(&kept.exports),
                if own.is_empty() {
                    "nothing more".to_string()
                } else {
                    joined(own.into_iter())
                }
            );
        }
    }
}

/// Every path of keys a structure holds: `data.users[].pk`.
fn paths_of(skeleton: &Skeleton) -> BTreeSet<String> {
    fn walk(skeleton: &Skeleton, at: &str, into: &mut BTreeSet<String>) {
        for field in skeleton.fields() {
            let path = if at.is_empty() {
                field.key().as_str().to_string()
            } else {
                format!("{at}.{}", field.key().as_str())
            };
            into.insert(path.clone());
            walk(field.value(), &path, into);
        }
        if let Some(items) = skeleton.items() {
            walk(items, &format!("{at}[]"), into);
        }
    }
    let mut paths = BTreeSet::new();
    walk(skeleton, "", &mut paths);
    paths
}

/// The source files a panic's [`SourceId`] may name: this checkout's, and,
/// for what is left, the standard library's and the dependencies' found on
/// this machine.
struct Sources {
    named: HashMap<SourceId, Vec<String>>,
}

impl Sources {
    fn find(root: &Path, wanted: &BTreeSet<SourceId>) -> Sources {
        let mut sources = Sources {
            named: HashMap::new(),
        };
        if wanted.is_empty() {
            return sources;
        }
        sources.add_tree(root, Some(root), wanted);
        if wanted.iter().all(|id| sources.named.contains_key(id)) {
            return sources;
        }
        for elsewhere in elsewhere() {
            sources.add_tree(&elsewhere, None, wanted);
        }
        sources
    }

    /// Every `.rs` under `dir`, named from `relative_to` when given, else by
    /// its whole path.
    fn add_tree(&mut self, dir: &Path, relative_to: Option<&Path>, wanted: &BTreeSet<SourceId>) {
        let mut stack = vec![dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    // A checkout inside this one (an agent's worktree) holds the
                    // same files under the same hashes, and is another tree.
                    if !matches!(
                        name.to_str(),
                        Some("target" | ".git" | "node_modules" | ".cargo-home")
                    ) && !path.join(".git").exists()
                    {
                        stack.push(path);
                    }
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let shown = match relative_to.and_then(|root| path.strip_prefix(root).ok()) {
                    Some(relative) => relative.to_string_lossy().replace('\\', "/"),
                    None => path.to_string_lossy().replace('\\', "/"),
                };
                let id = SourceId::of(&shown);
                if wanted.contains(&id) {
                    let named = self.named.entry(id).or_default();
                    if !named.contains(&shown) {
                        named.push(shown);
                    }
                }
            }
        }
    }

    fn of(&self, id: SourceId) -> &[String] {
        self.named.get(&id).map_or(&[], Vec::as_slice)
    }
}

/// The standard library's sources (`rust-src`) and the dependencies
/// unpacked by cargo, where this machine has them.
fn elsewhere() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    if let Ok(out) = std::process::Command::new(rustc)
        .args(["--print", "sysroot"])
        .output()
    {
        let sysroot = String::from_utf8_lossy(&out.stdout).trim().to_string();
        dirs.push(Path::new(&sysroot).join("lib/rustlib/src/rust/library"));
    }
    let home = env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| {
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(|home| Path::new(&home).join(".cargo"))
    });
    if let Some(home) = home {
        dirs.push(home.join("registry").join("src"));
    }
    dirs
}

/// The `n` largest of `list` by `count`, largest first.
fn ranked<T>(list: &[T], count: impl Fn(&T) -> u64) -> Vec<&T> {
    let mut ranked: Vec<&T> = list.iter().collect();
    ranked.sort_by_key(|item| std::cmp::Reverse(count(item)));
    ranked.truncate(TOP);
    ranked
}

/// The median and the 95th percentile, as the bucket each falls in.
fn quantiles(latency: &Latency) -> String {
    let total = latency.count();
    if total == 0 {
        return String::new();
    }
    let at = |q: f64| {
        let wanted = ((total as f64) * q).ceil().max(1.0) as u64;
        let mut seen = 0;
        for (bucket, count) in latency.buckets.iter().enumerate() {
            seen += count;
            if seen >= wanted {
                return bucket;
            }
        }
        latency.buckets.len().saturating_sub(1)
    };
    let under = |bucket: usize| match bucket {
        0 => "<1 ms".to_string(),
        b if b < 11 => format!("<{} ms", 1u64 << b),
        b => format!("<{:.0} s", (1u64 << b) as f64 / 1000.0),
    };
    format!("p50 {} p95 {}", under(at(0.5)), under(at(0.95)))
}

fn joined(items: impl Iterator<Item = String>) -> String {
    let all: Vec<String> = items.collect();
    if all.is_empty() {
        "-".to_string()
    } else {
        all.join(", ")
    }
}

fn numbers(exports: &BTreeSet<usize>) -> String {
    let all: Vec<String> = exports.iter().map(|n| format!("#{n}")).collect();
    all.join(" ")
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

fn day(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|at| at.strftime("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| ms.to_string())
}

fn version(v: &Version) -> String {
    format!(
        "{}.{}.{}{}",
        v.major,
        v.minor,
        v.patch,
        if v.pre { "-pre" } else { "" }
    )
}

fn key_of(v: &Version) -> (u16, u16, u16, bool) {
    (v.major, v.minor, v.patch, v.pre)
}

fn of_key((major, minor, patch, pre): (u16, u16, u16, bool)) -> Version {
    Version {
        major,
        minor,
        patch,
        pre,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::doc::telemetry::export as sample;
    use snob_core::telemetry::Op;
    use snob_core::telemetry::export::Shape;

    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
    }

    fn read(name: &str, export: Export) -> Read {
        Read {
            name: name.to_string(),
            export,
        }
    }

    fn shape(op: Op, body: &str) -> Shape {
        let skeleton = Skeleton::of(body).unwrap();
        Shape {
            id: skeleton.id(),
            op: Some(op),
            skeleton,
            times: 3,
        }
    }

    #[test]
    fn several_exports_are_summed_into_one_report() {
        let both = [
            read("a.json", sample(Depth::Failures)),
            read("b.json", sample(Depth::Stats)),
        ];
        let events = both[0].export.summary.events + both[1].export.summary.events;
        let report = report(&both, &Sources::find(root(), &BTreeSet::new()));
        assert!(report.starts_with("2 export(s)"), "{report}");
        assert!(
            report.contains(&format!("All together: {events} events")),
            "{report}"
        );
        assert!(report.contains("1 at `stats`"), "{report}");
        assert!(report.contains("Failures by class and call"), "{report}");
        assert!(
            report.contains("error 2; reasons: consent_required 2"),
            "{report}"
        );
        assert!(report.contains("[undecoded:profile_page]"), "{report}");
    }

    #[test]
    fn a_panic_is_turned_back_into_its_file_and_line() {
        let one = [read("a.json", sample(Depth::Failures))];
        let wanted: BTreeSet<SourceId> = panics(&one).keys().map(|place| place.file).collect();
        assert_eq!(
            wanted,
            BTreeSet::from([SourceId::of("crates/snob-engine/src/engine.rs")])
        );
        let report = report(&one, &Sources::find(root(), &wanted));
        assert!(
            report.contains("crates/snob-engine/src/engine.rs:120  snob 0.40.1  1x  in #1"),
            "{report}"
        );
    }

    #[test]
    fn a_checkout_inside_this_one_names_no_source() {
        let dir = tempfile::tempdir().unwrap();
        let file = "crates/snob-engine/src/engine.rs";
        for tree in ["", "nested/"] {
            let path = dir.path().join(format!("{tree}{file}"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        fs::write(dir.path().join("nested/.git"), "gitdir: elsewhere").unwrap();
        let wanted = BTreeSet::from([SourceId::of(file)]);
        let sources = Sources::find(dir.path(), &wanted);
        assert_eq!(sources.of(SourceId::of(file)), [file.to_string()]);
    }

    #[test]
    fn a_source_found_nowhere_is_said_to_be_unknown() {
        let sources = Sources {
            named: HashMap::new(),
        };
        let report = report(&[read("a.json", sample(Depth::Failures))], &sources);
        assert!(report.contains("unknown source 0x"), "{report}");
    }

    #[test]
    fn a_native_crash_names_its_symbols_and_the_command_that_reads_it() {
        let report = report(
            &[read("a.json", sample(Depth::Failures))],
            &Sources::find(root(), &BTreeSet::new()),
        );
        assert!(
            report.contains("SIGSEGV on linux aarch64, snob 0.40.1: 1x in #1"),
            "{report}"
        );
        assert!(
            report.contains("snob-v0.40.1-aarch64-unknown-linux-musl.symbols.tar.gz"),
            "{report}"
        );
        assert!(
            report.contains("addr2line -C -f -i -e snob.debug 0x42a10"),
            "{report}"
        );
    }

    #[test]
    fn each_system_reads_the_offset_its_own_way() {
        let v = Version {
            major: 1,
            minor: 2,
            patch: 3,
            pre: false,
        };
        let mac = symbolicate(Os::Macos, Arch::Arm64, false, &v, 0x42a10).unwrap();
        assert_eq!(mac.asset, "snob-v1.2.3-aarch64-apple-darwin.symbols.tar.gz");
        assert!(
            mac.command.ends_with("-l 0x100000000 0x100042a10"),
            "{}",
            mac.command
        );
        let windows = symbolicate(Os::Windows, Arch::Arm64, true, &v, 0x42a10).unwrap();
        assert_eq!(
            windows.asset,
            "snob-desktop-v1.2.3-aarch64-pc-windows-msvc.symbols.zip"
        );
        assert_eq!(
            windows.command,
            "llvm-symbolizer --obj=snob-desktop.exe --relative-address 0x42a10"
        );
        let app = symbolicate(Os::Linux, Arch::Amd64, true, &v, 0x10).unwrap();
        assert_eq!(
            app.asset,
            "snob-desktop-v1.2.3-x86_64-unknown-linux-gnu.symbols.tar.gz"
        );
        assert!(symbolicate(Os::Macos, Arch::Amd64, false, &v, 0x10).is_none());
        assert_eq!(code_name(Os::Macos, 10), "SIGBUS");
        assert_eq!(code_name(Os::Linux, 7), "SIGBUS");
        assert_eq!(code_name(Os::Windows, 0xC000_0005), "access violation");
    }

    #[test]
    fn an_unknown_key_and_a_structure_that_differs_between_exports_are_shown() {
        let mut first = sample(Depth::Failures);
        first.shapes = Some(vec![shape(
            Op::Followers,
            r#"{"users":[{"pk":1,"username":"x"}],"next_max_id":null}"#,
        )]);
        let mut second = sample(Depth::Full);
        second.shapes = Some(vec![shape(
            Op::Followers,
            r#"{"users":[{"pk":1,"username":"x","4340136074":{"pk":2}}],"big_list":true}"#,
        )]);
        let report = report(
            &[read("a.json", first), read("b.json", second)],
            &Sources::find(root(), &BTreeSet::new()),
        );
        assert!(
            report.contains("with a key snob's dictionary does not hold"),
            "{report}"
        );
        assert!(report.contains("users[].unknown"), "{report}");
        assert!(
            report.contains("calls answered in more than one structure"),
            "{report}"
        );
        assert!(report.contains("big_list"), "{report}");
        assert!(report.contains("next_max_id"), "{report}");
        assert!(!report.contains("4340136074"), "{report}");
    }

    #[test]
    fn the_quantiles_name_the_bucket_each_falls_in() {
        let mut latency = Latency::default();
        for ms in [0, 3, 3, 3, 900] {
            latency.add(ms);
        }
        assert_eq!(quantiles(&latency), "p50 <4 ms p95 <1024 ms");
        latency.add(5_000);
        assert!(
            quantiles(&latency).ends_with("p95 <8 s"),
            "{}",
            quantiles(&latency)
        );
        assert_eq!(quantiles(&Latency::default()), "");
    }

    #[test]
    fn an_export_of_another_schema_is_refused_saying_which() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.json");
        fs::write(&file, r#"{"schema":9,"depth":"stats"}"#).unwrap();
        let why = load(&file).unwrap_err();
        assert!(why.contains("schema 9"), "{why}");
        fs::write(&file, serde_json::to_string(&sample(Depth::Stats)).unwrap()).unwrap();
        assert!(load(&file).is_ok());
    }
}
