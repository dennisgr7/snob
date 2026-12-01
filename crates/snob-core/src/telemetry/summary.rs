//! What many records come to, counted: per kind of event, per use case,
//! per call, per command, tool and screen, the player's distributions and
//! the failures by class ([`summarize`]), and several of those added into one
//! ([`merge`]), as the owner reads many people's exports together.
//!
//! Pure, and every list is kept sorted by its key, so merging is
//! associative and merging one summary gives it back.

use super::anon::anonymous;
use super::event::{Event, EventKind, PlayerProblem, Record, ReelEnd, StartKind, ToolOutcome};
use super::names::{AppAction, Case, CliCommand, ErrorClass, McpTool, Op, Screen};
use super::skeleton::ShapeId;
use crate::EpochMs;
use crate::doc::error::Reason;
use crate::outcome::Outcome;

anonymous! {
    #[derive(Default)]
    pub struct Summary {
        pub events: u64,
        /// Runs of a process, as numbered where the records came from.
        pub runs: u64,
        pub first: Option<EpochMs>,
        pub last: Option<EpochMs>,
        pub kinds: Vec<KindCount>,
        pub cases: Vec<CaseStats>,
        pub ops: Vec<OpStats>,
        pub commands: Vec<CommandStats>,
        pub tools: Vec<ToolStats>,
        pub screens: Vec<ScreenCount>,
        pub actions: Vec<ActionCount>,
        pub failures: Vec<FailureCount>,
        pub panics: u64,
        pub crashes: u64,
        pub reels: Reels,
        /// The structures of answers the records name, each once.
        pub shapes: Vec<ShapeId>,
    }
}

anonymous! {
    /// How long things took: `buckets[0]` counts under 1 ms, and
    /// `buckets[i]` from 2^(i-1) ms to under 2^i ms. No trailing empty
    /// bucket is kept.
    #[derive(Default)]
    pub struct Latency {
        pub buckets: Vec<u64>,
    }
}

anonymous! {
    pub struct KindCount {
        pub kind: EventKind,
        pub count: u64,
    }
}

anonymous! {
    pub struct OutcomeCount {
        pub outcome: Outcome,
        pub count: u64,
    }
}

anonymous! {
    pub struct ReasonCount {
        pub reason: Reason,
        pub count: u64,
    }
}

anonymous! {
    pub struct CaseStats {
        pub case: Case,
        pub calls: u64,
        pub outcomes: Vec<OutcomeCount>,
        pub reasons: Vec<ReasonCount>,
        pub ms: Latency,
    }
}

anonymous! {
    pub struct StatusCount {
        pub status: u16,
        pub count: u64,
    }
}

anonymous! {
    pub struct ErrorCount {
        pub error: ErrorClass,
        pub count: u64,
    }
}

anonymous! {
    pub struct OpStats {
        pub op: Op,
        pub calls: u64,
        pub statuses: Vec<StatusCount>,
        pub errors: Vec<ErrorCount>,
        pub pushed_back: u64,
        pub bytes: u64,
        pub ms: Latency,
    }
}

anonymous! {
    pub struct CommandStats {
        pub command: CliCommand,
        pub runs: u64,
        pub outcomes: Vec<OutcomeCount>,
        pub ms: Latency,
    }
}

anonymous! {
    pub struct ToolOutcomeCount {
        pub outcome: ToolOutcome,
        pub count: u64,
    }
}

anonymous! {
    pub struct ToolStats {
        pub tool: McpTool,
        pub calls: u64,
        pub outcomes: Vec<ToolOutcomeCount>,
        pub ms: Latency,
    }
}

anonymous! {
    pub struct ScreenCount {
        pub screen: Screen,
        pub count: u64,
    }
}

anonymous! {
    pub struct ActionCount {
        pub action: AppAction,
        pub count: u64,
    }
}

anonymous! {
    /// `Failed` events of one error class; `error: None` for a failure
    /// that was not Instagram's.
    pub struct FailureCount {
        pub error: Option<ErrorClass>,
        pub count: u64,
    }
}

anonymous! {
    pub struct StartCount {
        pub start: StartKind,
        pub count: u64,
    }
}

anonymous! {
    pub struct EndCount {
        pub ended: ReelEnd,
        pub count: u64,
    }
}

anonymous! {
    pub struct ProblemCount {
        pub problem: PlayerProblem,
        pub count: u64,
    }
}

anonymous! {
    /// The Reels viewer's player.
    #[derive(Default)]
    pub struct Reels {
        pub played: u64,
        pub muted: u64,
        pub frames: u64,
        pub late: u64,
        pub stalls: u64,
        pub underruns: u64,
        pub loops: u64,
        pub worst_ms: u16,
        pub start_ms: Latency,
        pub watched_ms: Latency,
        pub starts: Vec<StartCount>,
        pub ends: Vec<EndCount>,
        pub problems: Vec<ProblemCount>,
    }
}

/// What `records` come to, with the structures of answers in `shapes`.
pub fn summarize(records: &[Record], shapes: &[ShapeId]) -> Summary {
    let mut summary = Summary {
        events: records.len() as u64,
        ..Summary::default()
    };
    let mut runs: Vec<u64> = records.iter().map(|record| record.run).collect();
    runs.sort_unstable();
    runs.dedup();
    summary.runs = runs.len() as u64;
    summary.first = records.iter().map(|record| record.at).min();
    summary.last = records.iter().map(|record| record.at).max();
    summary.shapes = shapes.to_vec();
    summary.shapes.sort_unstable();
    summary.shapes.dedup();

    for record in records {
        let event = &record.event;
        let kind = event.kind();
        entry(
            &mut summary.kinds,
            kind,
            |k| k.kind,
            |kind| KindCount { kind, count: 0 },
        )
        .count += 1;
        match *event {
            Event::UseCase {
                case,
                outcome,
                reason,
                ms,
                ..
            } => {
                let stats = entry(&mut summary.cases, case, |s| s.case, CaseStats::new);
                stats.calls += 1;
                count_outcome(&mut stats.outcomes, outcome);
                if let Some(reason) = reason {
                    count_reason(&mut stats.reasons, reason);
                }
                stats.ms.add(ms);
            }
            Event::Request {
                op,
                status,
                ms,
                bytes,
                error,
                pushed_back,
                ..
            } => {
                let stats = entry(&mut summary.ops, op, |s| s.op, OpStats::new);
                stats.calls += 1;
                let status = entry(
                    &mut stats.statuses,
                    status,
                    |s| s.status,
                    |status| StatusCount { status, count: 0 },
                );
                status.count += 1;
                if let Some(error) = error {
                    entry(
                        &mut stats.errors,
                        error,
                        |e| e.error,
                        |error| ErrorCount { error, count: 0 },
                    )
                    .count += 1;
                }
                stats.pushed_back += u64::from(pushed_back);
                stats.bytes += u64::from(bytes);
                if let Some(ms) = ms {
                    stats.ms.add(ms);
                }
            }
            Event::Cli {
                command,
                outcome,
                ms,
                ..
            } => {
                let stats = entry(
                    &mut summary.commands,
                    command,
                    |s| s.command,
                    CommandStats::new,
                );
                stats.runs += 1;
                count_outcome(&mut stats.outcomes, outcome);
                stats.ms.add(ms);
            }
            Event::Tool {
                tool, outcome, ms, ..
            } => {
                let stats = entry(&mut summary.tools, tool, |s| s.tool, ToolStats::new);
                stats.calls += 1;
                entry(
                    &mut stats.outcomes,
                    outcome,
                    |o| o.outcome,
                    |outcome| ToolOutcomeCount { outcome, count: 0 },
                )
                .count += 1;
                stats.ms.add(ms);
            }
            Event::Screen { screen } => {
                entry(
                    &mut summary.screens,
                    screen,
                    |s| s.screen,
                    |screen| ScreenCount { screen, count: 0 },
                )
                .count += 1;
            }
            Event::Action { action, .. } => {
                entry(
                    &mut summary.actions,
                    action,
                    |a| a.action,
                    |action| ActionCount { action, count: 0 },
                )
                .count += 1;
            }
            Event::Failed { error, .. } => {
                entry(
                    &mut summary.failures,
                    error,
                    |f| f.error,
                    |error| FailureCount { error, count: 0 },
                )
                .count += 1;
            }
            Event::Panicked { .. } => summary.panics += 1,
            Event::Crashed { .. } => summary.crashes += 1,
            Event::ReelPlayed {
                start,
                start_ms,
                watched_ms,
                frames,
                late,
                worst_ms,
                stalls,
                underruns,
                loops,
                muted,
                ended,
            } => {
                let reels = &mut summary.reels;
                reels.played += 1;
                reels.muted += u64::from(muted);
                reels.frames += u64::from(frames);
                reels.late += u64::from(late);
                reels.stalls += u64::from(stalls);
                reels.underruns += u64::from(underruns);
                reels.loops += u64::from(loops);
                reels.worst_ms = reels.worst_ms.max(worst_ms);
                reels.start_ms.add(start_ms);
                reels.watched_ms.add(watched_ms);
                entry(
                    &mut reels.starts,
                    start,
                    |s| s.start,
                    |start| StartCount { start, count: 0 },
                )
                .count += 1;
                entry(
                    &mut reels.ends,
                    ended,
                    |e| e.ended,
                    |ended| EndCount { ended, count: 0 },
                )
                .count += 1;
            }
            Event::Player { what } => {
                entry(
                    &mut summary.reels.problems,
                    what,
                    |p| p.problem,
                    |problem| ProblemCount { problem, count: 0 },
                )
                .count += 1;
            }
            _ => {}
        }
    }
    summary
}

/// Several summaries as one.
pub fn merge(summaries: Vec<Summary>) -> Summary {
    let mut merged = Summary::default();
    for summary in summaries {
        merged.add(summary);
    }
    merged
}

impl Summary {
    fn add(&mut self, other: Summary) {
        self.events += other.events;
        self.runs += other.runs;
        self.first = earliest(self.first, other.first);
        self.last = latest(self.last, other.last);
        add_counts(
            &mut self.kinds,
            other.kinds,
            |k| k.kind,
            |a, b| a.count += b.count,
        );
        add_counts(
            &mut self.cases,
            other.cases,
            |s| s.case,
            |a, b| {
                a.calls += b.calls;
                add_outcomes(&mut a.outcomes, b.outcomes);
                add_counts(
                    &mut a.reasons,
                    b.reasons,
                    |r| reason_rank(r.reason),
                    |x, y| {
                        x.count += y.count;
                    },
                );
                a.ms.merge(b.ms);
            },
        );
        add_counts(
            &mut self.ops,
            other.ops,
            |s| s.op,
            |a, b| {
                a.calls += b.calls;
                add_counts(
                    &mut a.statuses,
                    b.statuses,
                    |s| s.status,
                    |x, y| x.count += y.count,
                );
                add_counts(
                    &mut a.errors,
                    b.errors,
                    |e| e.error,
                    |x, y| x.count += y.count,
                );
                a.pushed_back += b.pushed_back;
                a.bytes += b.bytes;
                a.ms.merge(b.ms);
            },
        );
        add_counts(
            &mut self.commands,
            other.commands,
            |s| s.command,
            |a, b| {
                a.runs += b.runs;
                add_outcomes(&mut a.outcomes, b.outcomes);
                a.ms.merge(b.ms);
            },
        );
        add_counts(
            &mut self.tools,
            other.tools,
            |s| s.tool,
            |a, b| {
                a.calls += b.calls;
                add_counts(
                    &mut a.outcomes,
                    b.outcomes,
                    |o| o.outcome,
                    |x, y| x.count += y.count,
                );
                a.ms.merge(b.ms);
            },
        );
        add_counts(
            &mut self.screens,
            other.screens,
            |s| s.screen,
            |a, b| a.count += b.count,
        );
        add_counts(
            &mut self.actions,
            other.actions,
            |s| s.action,
            |a, b| a.count += b.count,
        );
        add_counts(
            &mut self.failures,
            other.failures,
            |f| f.error,
            |a, b| a.count += b.count,
        );
        self.panics += other.panics;
        self.crashes += other.crashes;
        self.reels.add(other.reels);
        self.shapes.extend(other.shapes);
        self.shapes.sort_unstable();
        self.shapes.dedup();
    }
}

impl Reels {
    fn add(&mut self, other: Reels) {
        self.played += other.played;
        self.muted += other.muted;
        self.frames += other.frames;
        self.late += other.late;
        self.stalls += other.stalls;
        self.underruns += other.underruns;
        self.loops += other.loops;
        self.worst_ms = self.worst_ms.max(other.worst_ms);
        self.start_ms.merge(other.start_ms);
        self.watched_ms.merge(other.watched_ms);
        add_counts(
            &mut self.starts,
            other.starts,
            |s| s.start,
            |a, b| a.count += b.count,
        );
        add_counts(
            &mut self.ends,
            other.ends,
            |e| e.ended,
            |a, b| a.count += b.count,
        );
        add_counts(
            &mut self.problems,
            other.problems,
            |p| p.problem,
            |a, b| {
                a.count += b.count;
            },
        );
    }
}

impl Latency {
    /// Counts one that took `ms`.
    pub fn add(&mut self, ms: u32) {
        let bucket = (u32::BITS - ms.leading_zeros()) as usize;
        if self.buckets.len() <= bucket {
            self.buckets.resize(bucket + 1, 0);
        }
        self.buckets[bucket] += 1;
    }

    pub fn merge(&mut self, other: Latency) {
        if self.buckets.len() < other.buckets.len() {
            self.buckets.resize(other.buckets.len(), 0);
        }
        for (mine, theirs) in self.buckets.iter_mut().zip(other.buckets) {
            *mine += theirs;
        }
    }

    pub fn count(&self) -> u64 {
        self.buckets.iter().sum()
    }
}

impl CaseStats {
    fn new(case: Case) -> Self {
        Self {
            case,
            calls: 0,
            outcomes: Vec::new(),
            reasons: Vec::new(),
            ms: Latency::default(),
        }
    }
}

impl OpStats {
    fn new(op: Op) -> Self {
        Self {
            op,
            calls: 0,
            statuses: Vec::new(),
            errors: Vec::new(),
            pushed_back: 0,
            bytes: 0,
            ms: Latency::default(),
        }
    }
}

impl CommandStats {
    fn new(command: CliCommand) -> Self {
        Self {
            command,
            runs: 0,
            outcomes: Vec::new(),
            ms: Latency::default(),
        }
    }
}

impl ToolStats {
    fn new(tool: McpTool) -> Self {
        Self {
            tool,
            calls: 0,
            outcomes: Vec::new(),
            ms: Latency::default(),
        }
    }
}

/// The entry of `list`, sorted by `key_of`, for `key`, made by `new` when
/// there is none yet.
fn entry<T, K: Ord + Copy>(
    list: &mut Vec<T>,
    key: K,
    key_of: impl Fn(&T) -> K,
    new: impl FnOnce(K) -> T,
) -> &mut T {
    let at = match list.binary_search_by(|item| key_of(item).cmp(&key)) {
        Ok(at) => at,
        Err(at) => {
            list.insert(at, new(key));
            at
        }
    };
    &mut list[at]
}

/// `from` added into `into`, both sorted by `key_of`.
fn add_counts<T, K: Ord + Copy>(
    into: &mut Vec<T>,
    from: Vec<T>,
    key_of: impl Fn(&T) -> K,
    add: impl Fn(&mut T, T),
) {
    for item in from {
        match into.binary_search_by(|mine| key_of(mine).cmp(&key_of(&item))) {
            Ok(at) => add(&mut into[at], item),
            Err(at) => into.insert(at, item),
        }
    }
}

fn outcome_rank(outcome: Outcome) -> usize {
    Outcome::ALL
        .iter()
        .position(|known| *known == outcome)
        .unwrap_or(usize::MAX)
}

fn reason_rank(reason: Reason) -> usize {
    Reason::ALL
        .iter()
        .position(|known| *known == reason)
        .unwrap_or(usize::MAX)
}

fn count_outcome(outcomes: &mut Vec<OutcomeCount>, outcome: Outcome) {
    let at =
        match outcomes.binary_search_by_key(&outcome_rank(outcome), |o| outcome_rank(o.outcome)) {
            Ok(at) => at,
            Err(at) => {
                outcomes.insert(at, OutcomeCount { outcome, count: 0 });
                at
            }
        };
    outcomes[at].count += 1;
}

fn count_reason(reasons: &mut Vec<ReasonCount>, reason: Reason) {
    let at = match reasons.binary_search_by_key(&reason_rank(reason), |r| reason_rank(r.reason)) {
        Ok(at) => at,
        Err(at) => {
            reasons.insert(at, ReasonCount { reason, count: 0 });
            at
        }
    };
    reasons[at].count += 1;
}

fn add_outcomes(into: &mut Vec<OutcomeCount>, from: Vec<OutcomeCount>) {
    add_counts(
        into,
        from,
        |o| outcome_rank(o.outcome),
        |a, b| a.count += b.count,
    );
}

fn earliest(a: Option<EpochMs>, b: Option<EpochMs>) -> Option<EpochMs> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

fn latest(a: Option<EpochMs>, b: Option<EpochMs>) -> Option<EpochMs> {
    a.max(b)
}
