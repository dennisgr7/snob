use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use indicatif::style::ProgressTracker;
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressState, ProgressStyle};
use snob_core::model::StopReason;
use snob_engine::foundations::pager::{Event, WaitKind};
use snob_engine::platform::system::sync;

type Deadline = Arc<Mutex<Option<Instant>>>;

static PROGRESS_JSON: AtomicBool = AtomicBool::new(false);

pub fn progress_json() {
    PROGRESS_JSON.store(true, Ordering::SeqCst);
}

#[derive(Default)]
struct Told {
    page: u32,
    accounts: usize,
    of: Option<u64>,
    list: Option<&'static str>,
    sitting: Option<u32>,
    rest_until: Option<i64>,
}

#[derive(Clone)]
pub struct Progress {
    stack: MultiProgress,
    bar: Arc<Mutex<ProgressBar>>,
    frozen: Arc<AtomicBool>,
    done: Arc<Mutex<Vec<ProgressBar>>>,
    quiet: bool,
    waiting_until: Deadline,
    ticking: Arc<Mutex<Option<Duration>>>,
    since: Arc<Mutex<Option<Instant>>>,
    rich: bool,
    about: Arc<Mutex<Option<String>>>,
    told: Option<Arc<Mutex<Told>>>,
    #[cfg(test)]
    heard: Option<Arc<Mutex<Vec<String>>>>,
}

const TICK: Duration = Duration::from_millis(120);

const WAITING_TICK: Duration = Duration::from_secs(1);

impl Progress {
    pub fn new(enabled: bool) -> Self {
        Self::built(enabled, PROGRESS_JSON.load(Ordering::SeqCst))
    }

    fn built(enabled: bool, json: bool) -> Self {
        let enabled = enabled && !json;
        let stack = if enabled {
            MultiProgress::with_draw_target(ProgressDrawTarget::stderr())
        } else {
            MultiProgress::with_draw_target(ProgressDrawTarget::hidden())
        };
        let waiting_until: Deadline = Arc::new(Mutex::new(None));
        let rich = rich_glyphs();

        let quiet = !enabled || stack.is_hidden();

        let progress = Self {
            bar: Arc::new(Mutex::new(ProgressBar::no_length())),
            stack,
            frozen: Arc::new(AtomicBool::new(false)),
            done: Arc::new(Mutex::new(Vec::new())),
            quiet,
            waiting_until,
            ticking: Arc::new(Mutex::new(None)),
            since: Arc::new(Mutex::new(None)),
            rich,
            about: Arc::new(Mutex::new(None)),
            told: json.then(|| Arc::new(Mutex::new(Told::default()))),
            #[cfg(test)]
            heard: None,
        };
        *progress.lock() = progress.fresh();
        progress
    }

    fn tell(&self, event: &str, update: impl FnOnce(&mut Told), more: serde_json::Value) {
        if let Some(line) = self.line(event, update, more) {
            #[cfg(test)]
            if let Some(heard) = &self.heard {
                sync::lock(heard).push(line);
                return;
            }
            eprintln!("{line}");
        }
    }

    fn line(
        &self,
        event: &str,
        update: impl FnOnce(&mut Told),
        more: serde_json::Value,
    ) -> Option<String> {
        let told = self.told.as_ref()?;
        let mut told = sync::lock(told);
        update(&mut told);
        let mut line = serde_json::json!({
            "at": snob_core::clock::now_ms().get(),
            "event": event,
            "page": told.page,
            "accounts": told.accounts,
            "of": told.of,
            "list": told.list,
            "sitting": told.sitting,
            "rest_until": told.rest_until,
        });
        if let (Some(line), serde_json::Value::Object(more)) = (line.as_object_mut(), more) {
            line.extend(more);
        }
        Some(serde_json::json!({ "progress": line }).to_string())
    }

    #[cfg(test)]
    fn drawing() -> Self {
        let mut progress = Self::new(false);
        progress.quiet = false;
        progress
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ProgressBar> {
        sync::lock(&self.bar)
    }

    fn current(&self) -> ProgressBar {
        self.lock().clone()
    }

    fn fresh(&self) -> ProgressBar {
        let bar = self.stack.add(ProgressBar::no_length());
        bar.set_style(style(
            TEMPLATE_WITHOUT_TOTAL,
            &self.waiting_until,
            self.rich,
        ));
        bar
    }

    fn animate(&self) {
        if !self.quiet {
            sync::lock(&self.since).get_or_insert_with(Instant::now);
            let rate = self.rate();
            *self.ticking() = Some(rate);
            self.current().enable_steady_tick(rate);
        }
    }

    fn rate(&self) -> Duration {
        let waiting = sync::lock(&self.waiting_until).is_some();
        if waiting { WAITING_TICK } else { TICK }
    }

    fn ticking(&self) -> std::sync::MutexGuard<'_, Option<Duration>> {
        sync::lock(&self.ticking)
    }

    fn renew_if_frozen(&self) {
        if self.frozen.swap(false, Ordering::Relaxed) {
            *self.ticking() = None;
            *self.lock() = self.fresh();
        }
    }

    pub fn waiting(&self, reason: &str, duration: Duration) {
        self.wait_for("budget", reason, duration);
    }

    fn wait_for(&self, kind: &str, reason: &str, duration: Duration) {
        self.tell(
            "waiting",
            |_| {},
            serde_json::json!({ "kind": kind, "seconds": duration.as_secs() }),
        );
        self.set_deadline(Some(Instant::now() + duration));
        if self.quiet {
            eprintln!("{reason} ({} s)", seconds_left(duration));
        } else {
            self.renew_if_frozen();
            self.current().set_message(muted(reason));
            self.animate();
        }
    }

    fn set_deadline(&self, at: Option<Instant>) {
        *sync::lock(&self.waiting_until) = at;
        let rate = self.rate();
        let mut ticking = self.ticking();
        if ticking.is_some_and(|now| now != rate) {
            *ticking = Some(rate);
            drop(ticking);
            self.current().enable_steady_tick(rate);
        }
    }

    pub fn event(&self, e: &Event) {
        match e {
            Event::Started { estimated, resumed } => {
                self.tell(
                    "started",
                    |told| {
                        *told = Told {
                            of: *estimated,
                            list: told.list,
                            sitting: told.sitting,
                            rest_until: told.rest_until,
                            ..Told::default()
                        }
                    },
                    serde_json::json!({ "resumed": resumed }),
                );
                self.renew_if_frozen();
                self.animate();
                let bar = self.current();
                bar.reset();
                self.set_deadline(None);

                if !self.quiet {
                    crate::ui::notify::progress(match estimated {
                        Some(_) => crate::ui::notify::Progress::Percent(0),
                        None => crate::ui::notify::Progress::Unknown,
                    });
                }
                match estimated {
                    Some(total) => {
                        bar.set_length(*total);
                        bar.set_style(style(TEMPLATE_WITH_TOTAL, &self.waiting_until, self.rich));
                    }
                    None => {
                        bar.unset_length();
                        bar.set_style(style(
                            TEMPLATE_WITHOUT_TOTAL,
                            &self.waiting_until,
                            self.rich,
                        ));
                    }
                }

                if *resumed {
                    self.warn("continuing an interrupted walk");
                }
            }
            Event::Page {
                number,
                running_total,
                sitting,
                ..
            } => {
                self.tell(
                    "page",
                    |told| {
                        told.page = *number;
                        told.accounts = *running_total;
                        told.sitting = Some(sitting.pages);
                        told.rest_until = sitting.rest_until.map(|until| until.get());
                    },
                    serde_json::Value::Null,
                );
                let running_total = *running_total as u64;
                let bar = self.current();
                if bar.length().is_some_and(|l| running_total > l) {
                    bar.set_length(running_total);
                }
                bar.set_position(running_total);
                if !self.quiet
                    && let Some(length) = bar.length().filter(|l| *l > 0)
                {
                    let percent = (running_total.saturating_mul(100) / length).min(100);
                    crate::ui::notify::progress(crate::ui::notify::Progress::Percent(
                        u8::try_from(percent).unwrap_or(100),
                    ));
                }
                bar.set_message(if bar.length().is_some() {
                    String::new()
                } else {
                    format!("{running_total} accounts")
                });
                self.set_deadline(None);
            }
            Event::Waiting { kind, duration } => match kind {
                WaitKind::Sitting => {
                    self.wait_for("sitting", "resting between sittings", *duration);
                }
                WaitKind::Day => {
                    self.warn(&crate::report::paused_for_the_day(*duration));
                    self.wait_for("day", "waiting for the day's accounts", *duration);
                }
                WaitKind::Reconnect => {
                    self.wait_for("reconnect", "waiting for the network", *duration);
                }
                WaitKind::Step | WaitKind::Dwell => {}
            },
            Event::Retrying {
                attempt,
                after,
                error,
            } => {
                self.warn(&format!("retry {attempt} after a failure: {error}"));
                self.wait_for("retry", &format!("waiting before retry {attempt}"), *after);
            }
            Event::Warning(warning) => self.warn(&crate::report::pager_warning(*warning)),
            Event::Resumed { slept } => {
                self.warn(&crate::report::slept_during_the_walk(*slept));
            }
            Event::Finished {
                pages,
                users,
                reason,
            } => {
                self.tell(
                    "finished",
                    |told| {
                        told.page = *pages;
                        told.accounts = *users;
                    },
                    serde_json::json!({ "reason": reason.as_str() }),
                );
                self.set_deadline(None);
                self.freeze(*users, *reason);
            }
        }
    }

    fn freeze(&self, users: usize, reason: StopReason) {
        let bar = self.current();
        let complete = reason == StopReason::Completed;
        if complete {
            let n = users as u64;
            bar.set_length(n);
            bar.set_position(n);
        }
        bar.set_style(style(
            done_template(bar.length().is_some(), complete),
            &self.waiting_until,
            self.rich,
        ));
        bar.set_message(String::new());
        bar.abandon();
        *self.ticking() = None;
        sync::lock(&self.done).push(bar);
        self.frozen.store(true, Ordering::Relaxed);
    }

    pub fn begin(&self, subject: &str) {
        if !self.quiet {
            self.renew_if_frozen();
            self.current().set_prefix(subject.to_string());
            self.animate();
        }
    }

    pub fn warn(&self, text: &str) {
        if self.quiet {
            eprintln!("warning: {text}");
        } else {
            self.stack.suspend(|| eprintln!("warning: {text}"));
        }
    }

    pub fn while_paused<T>(&self, f: impl FnOnce() -> T) -> T {
        if self.quiet {
            f()
        } else {
            self.stack.suspend(f)
        }
    }

    pub fn about(&self, subject: &str) {
        *sync::lock(&self.about) = Some(subject.to_string());
    }

    pub fn walking(&self, list: snob_core::model::ListKind) {
        if let Some(told) = &self.told {
            sync::lock(told).list = Some(list.as_str());
        }
        let about = sync::lock(&self.about).clone();
        if let Some(subject) = about {
            self.begin(&crate::report::walking(list, &subject));
        }
    }

    pub fn served(&self, served: &snob_engine::foundations::host::Served<'_>) {
        let mut said = serde_json::json!({
            "list": served.list.as_str(),
            "from": served.from,
            "taken_at": served.taken_at,
            "cooldown_until": served.cooldown_until,
            "reason": served.reason.as_str(),
        });
        if served.own_changes > 0 {
            said["own_changes"] = serde_json::json!(served.own_changes);
        }
        if served.limited.is_some() {
            said["limited"] = serde_json::json!(true);
        }
        self.tell("served", |_| {}, said);
    }

    pub fn finish(&self) {
        if !self.quiet {
            crate::ui::notify::progress(crate::ui::notify::Progress::Clear);
            let since = sync::lock(&self.since).take();
            if since.is_some_and(|since| since.elapsed() >= crate::ui::notify::LONG) {
                crate::ui::notify::finished("finished reading from Instagram", false);
            }
        }
        let bar = self.current();
        bar.finish_and_clear();
        self.stack.remove(&bar);
        for done in sync::lock(&self.done).drain(..) {
            self.stack.remove(&done);
        }
        self.stack.clear().ok();
        *self.ticking() = None;
        self.frozen.store(true, Ordering::Relaxed);
    }
}

const TEMPLATE_WITHOUT_TOTAL: &str = "{spinner:.cyan} {prefix} {msg}{countdown}";
const TEMPLATE_WITH_TOTAL: &str =
    "{prefix} {bar:30.cyan/blue} {human_pos}/{human_len} {msg}{countdown}";

const TEMPLATE_DONE: &str = "{prefix} {bar:30.green/blue} {human_pos} accounts in {elapsed}";
const TEMPLATE_DONE_STOPPED: &str =
    "{prefix} {bar:30.yellow/blue} {human_pos}/{human_len} in {elapsed}";
const TEMPLATE_DONE_NO_TOTAL: &str = "{prefix} {human_pos} accounts in {elapsed}";

fn done_template(has_total: bool, complete: bool) -> &'static str {
    if complete {
        TEMPLATE_DONE
    } else if has_total {
        TEMPLATE_DONE_STOPPED
    } else {
        TEMPLATE_DONE_NO_TOTAL
    }
}

pub(crate) fn rich_glyphs() -> bool {
    if !console::Term::stderr().features().is_attended() {
        return false;
    }
    !matches!(std::env::var("TERM").as_deref(), Ok("linux" | "dumb"))
}

pub(crate) fn tick_chars(rich: bool) -> &'static str {
    if rich {
        "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏ "
    } else {
        r"|/-\ "
    }
}

fn progress_chars(rich: bool) -> &'static str {
    if rich {
        "█▉▊▋▌▍▎▏ "
    } else {
        "=> "
    }
}

fn muted(text: &str) -> String {
    console::Style::new()
        .dim()
        .for_stderr()
        .apply_to(text)
        .to_string()
}

fn style(template: &str, deadline: &Deadline, rich: bool) -> ProgressStyle {
    ProgressStyle::with_template(template)
        .unwrap_or_else(|_| ProgressStyle::default_bar())
        .tick_chars(tick_chars(rich))
        .progress_chars(progress_chars(rich))
        .with_key("countdown", countdown(deadline, rich))
}

fn countdown(deadline: &Deadline, rich: bool) -> impl ProgressTracker + 'static {
    let deadline = Arc::clone(deadline);
    let separator = if rich { " · " } else { " - " };
    let quiet_ink = console::Style::new().dim().for_stderr();
    move |_: &ProgressState, w: &mut dyn std::fmt::Write| {
        let Some(end) = *sync::lock(&deadline) else {
            return;
        };
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        let _ = write!(
            w,
            "{}",
            quiet_ink.apply_to(format!("{separator}{} s", seconds_left(left)))
        );
    }
}

fn seconds_left(left: Duration) -> u128 {
    left.as_millis().div_ceil(1_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_json_wins_over_no_progress() {
        let silent = Progress::built(false, false);
        assert_eq!(silent.line("page", |_| {}, serde_json::Value::Null), None);

        let p = Progress::built(false, true);
        assert!(p.quiet && p.stack.is_hidden());
        let started = p
            .line(
                "started",
                |told| told.of = Some(120),
                serde_json::json!({ "resumed": false }),
            )
            .unwrap();
        let page = p
            .line(
                "page",
                |told| {
                    told.page = 3;
                    told.accounts = 36;
                },
                serde_json::Value::Null,
            )
            .unwrap();
        let started: serde_json::Value = serde_json::from_str(&started).unwrap();
        let page: serde_json::Value = serde_json::from_str(&page).unwrap();
        assert_eq!(started["progress"]["event"], "started");
        assert_eq!(page["progress"]["event"], "page");
        assert_eq!(page["progress"]["page"], 3);
        assert_eq!(page["progress"]["accounts"], 36);
        assert_eq!(page["progress"]["of"], 120, "the total is carried on");
        assert!(page["progress"]["at"].as_i64().is_some());
        assert!(Progress::built(true, true).stack.is_hidden());
    }

    #[test]
    fn the_progress_lines_written_read_back_through_the_engine() {
        use snob_engine::jobs::scan::{Line, ServedLine, Wait};
        let heard = Arc::new(Mutex::new(Vec::new()));
        let p = Progress {
            heard: Some(Arc::clone(&heard)),
            ..Progress::built(false, true)
        };
        p.walking(snob_core::model::ListKind::Following);
        p.event(&Event::Started {
            estimated: Some(380),
            resumed: false,
        });
        p.event(&Event::Page {
            number: 3,
            received: 12,
            added: 12,
            running_total: 36,
            sitting: snob_core::budget::Sitting {
                pages: 3,
                last_page_at: snob_core::EpochMs::new(0),
                rest_until: Some(snob_core::EpochMs::new(1_800_000_600_000)),
            },
        });
        p.event(&Event::Waiting {
            kind: WaitKind::Day,
            duration: Duration::from_secs(3_600),
        });
        p.event(&Event::Waiting {
            kind: WaitKind::Sitting,
            duration: Duration::from_secs(600),
        });
        p.served(&snob_engine::foundations::host::Served {
            list: snob_core::model::ListKind::Following,
            from: "walked",
            taken_at: snob_core::Epoch::new(1_800_000_000),
            cooldown_until: None,
            reason: StopReason::Truncated,
            own_changes: 0,
            limited: Some(snob_engine::foundations::pager::Limited {
                shown: 36,
                declared: Some(380),
            }),
        });
        let lines = heard.lock().unwrap().clone();
        assert_eq!(lines.len(), 5, "{lines:?}");

        let started = Line::parse(&lines[0]).unwrap();
        assert_eq!(started.list, Some(snob_core::model::ListKind::Following));
        assert_eq!((started.accounts, started.of), (0, Some(380)));
        let page = Line::parse(&lines[1]).unwrap();
        assert_eq!((page.accounts, page.of), (36, Some(380)));
        assert_eq!(page.rest_until, Some(snob_core::Epoch::new(1_800_000_600)));
        assert_eq!(page.waiting, None);
        let day = Line::parse(&lines[2]).unwrap();
        assert_eq!(day.waiting, Some((Wait::Day, 3_600)));
        assert_eq!(day.list, Some(snob_core::model::ListKind::Following));
        let rest = Line::parse(&lines[3]).unwrap();
        assert_eq!(rest.waiting, Some((Wait::Sitting, 600)));
        assert!(
            Line::parse(&lines[4]).is_none(),
            "a served line is no progress"
        );
        let served = ServedLine::parse(&lines[4]).unwrap();
        assert_eq!(served.list, snob_core::model::ListKind::Following);
        assert_eq!(served.from, "walked");
        assert_eq!(served.taken_at, Some(snob_core::Epoch::new(1_800_000_000)));
        assert_eq!(served.reason.as_deref(), Some("truncated"));
        assert!(served.limited);
    }

    const EVERY_TEMPLATE: [&str; 5] = [
        TEMPLATE_WITHOUT_TOTAL,
        TEMPLATE_WITH_TOTAL,
        TEMPLATE_DONE,
        TEMPLATE_DONE_STOPPED,
        TEMPLATE_DONE_NO_TOTAL,
    ];

    #[test]
    fn every_template_parses() {
        for template in EVERY_TEMPLATE {
            assert!(
                ProgressStyle::with_template(template).is_ok(),
                "{template} does not parse, so the bar would silently lose it"
            );
        }
    }

    #[test]
    fn the_live_templates_keep_every_key_they_need() {
        for template in [TEMPLATE_WITHOUT_TOTAL, TEMPLATE_WITH_TOTAL] {
            assert!(
                template.contains("{countdown}"),
                "{template} lost the pause countdown"
            );
            assert!(
                template.contains("{msg}"),
                "{template} lost the pause announcement"
            );
            assert!(
                template.contains("{prefix}"),
                "{template} lost the name of what is being walked"
            );
        }
        for template in [TEMPLATE_DONE, TEMPLATE_DONE_STOPPED, TEMPLATE_DONE_NO_TOTAL] {
            assert!(
                template.contains("{prefix}"),
                "{template} lost the name of what was walked"
            );
            assert!(
                !template.contains("{spinner"),
                "{template} animates, and a finished line must not"
            );
        }
    }

    #[test]
    fn every_glyph_set_builds() {
        let deadline: Deadline = Arc::new(Mutex::new(None));
        for rich in [true, false] {
            for template in EVERY_TEMPLATE {
                let _ = style(template, &deadline, rich);
            }
        }
    }

    fn page(number: u32, running_total: usize) -> Event {
        Event::Page {
            number,
            running_total,
            added: 50,
            received: 50,
            sitting: snob_core::budget::Sitting {
                pages: number % 40,
                last_page_at: snob_core::EpochMs::new(0),
                rest_until: None,
            },
        }
    }

    #[test]
    fn the_bar_says_what_it_is_walking_and_keeps_saying_it() {
        let p = Progress::drawing();
        p.begin("@someone followers");
        assert_eq!(p.current().prefix(), "@someone followers");

        p.event(&page(1, 50));
        p.waiting("resting", Duration::from_secs(5));
        assert_eq!(p.current().prefix(), "@someone followers");
    }

    #[test]
    fn the_pages_are_counted_in_accounts_and_never_in_pages() {
        let p = Progress::new(false);

        p.event(&Event::Started {
            estimated: Some(400),
            resumed: false,
        });
        p.event(&page(7, 350));
        assert_eq!(p.current().message(), "");

        p.event(&Event::Finished {
            pages: 7,
            users: 350,
            reason: StopReason::Completed,
        });
        p.event(&Event::Started {
            estimated: None,
            resumed: false,
        });
        p.event(&page(7, 350));
        assert_eq!(p.current().message(), "350 accounts");
    }

    #[test]
    fn the_seconds_remaining_round_up() {
        assert_eq!(seconds_left(Duration::from_millis(1)), 1);
        assert_eq!(seconds_left(Duration::from_millis(999)), 1);
        assert_eq!(seconds_left(Duration::from_millis(1_000)), 1);
        assert_eq!(seconds_left(Duration::from_millis(1_001)), 2);
        assert_eq!(seconds_left(Duration::from_secs(15)), 15);
        assert_eq!(seconds_left(Duration::ZERO), 0);
    }

    fn finished(users: usize, reason: StopReason) -> Event {
        Event::Finished {
            pages: 1,
            users,
            reason,
        }
    }

    fn deadline_of(p: &Progress) -> Option<Instant> {
        *p.waiting_until.lock().unwrap()
    }

    #[test]
    fn a_wait_sets_a_deadline_and_anything_else_clears_it() {
        let p = Progress::new(false);
        assert_eq!(deadline_of(&p), None, "nothing is being waited for yet");

        p.waiting("resting", Duration::from_secs(10));
        let set = deadline_of(&p).expect("a wait has to leave a deadline");
        assert!(set > Instant::now(), "the deadline is in the future");

        p.event(&page(7, 350));
        assert_eq!(deadline_of(&p), None);
    }

    fn ticking_of(p: &Progress) -> Option<Duration> {
        *p.ticking.lock().unwrap()
    }

    #[test]
    fn a_countdown_ticks_once_a_second_and_pages_tick_fast() {
        let p = Progress::drawing();
        p.waiting("resting", Duration::from_secs(10));
        assert_eq!(ticking_of(&p), Some(WAITING_TICK));

        p.event(&page(7, 350));
        assert_eq!(ticking_of(&p), Some(TICK));

        p.finish();
        assert_eq!(ticking_of(&p), None);
        p.set_deadline(Some(Instant::now() + Duration::from_secs(5)));
        assert_eq!(ticking_of(&p), None, "a finished bar is not started again");
    }

    #[test]
    fn a_walks_bar_is_named_when_the_engine_says_which_list_it_reads() {
        use snob_core::model::ListKind;
        let p = Progress::drawing();
        p.about("@someone");
        assert_eq!(
            p.current().prefix(),
            "",
            "nothing is drawn for the account alone"
        );
        p.walking(ListKind::Following);
        assert_eq!(p.current().prefix(), "@someone following");
        p.event(&finished(300, StopReason::Completed));
        p.walking(ListKind::Followers);
        assert_eq!(p.current().prefix(), "@someone followers");

        let unnamed = Progress::drawing();
        unnamed.walking(ListKind::Followers);
        assert_eq!(unnamed.current().prefix(), "");
    }

    #[test]
    fn a_finished_walk_keeps_its_line_and_the_next_walk_gets_its_own() {
        let p = Progress::drawing();
        p.begin("@someone followers");
        p.event(&Event::Started {
            estimated: Some(300),
            resumed: false,
        });
        p.event(&page(1, 300));
        let first = p.current();
        p.event(&finished(300, StopReason::Completed));
        assert!(first.is_finished(), "the finished walk's line froze");

        p.begin("@someone following");
        let second = p.current();
        assert_eq!(second.prefix(), "@someone following");
        assert!(
            !second.is_finished(),
            "the second walk needs a bar that draws"
        );
        assert_eq!(second.position(), 0, "the first list's position leaked");
        assert!(
            second.length().is_none(),
            "the first list's total leaked into a list that has none"
        );
        assert_eq!(first.prefix(), "@someone followers");
    }

    #[test]
    fn a_second_walk_gets_a_fresh_bar_even_unnamed() {
        let p = Progress::new(false);
        p.event(&Event::Started {
            estimated: Some(300),
            resumed: false,
        });
        p.event(&page(1, 50));
        p.event(&finished(50, StopReason::Canceled));

        p.event(&Event::Started {
            estimated: None,
            resumed: false,
        });
        let bar = p.current();
        assert!(!bar.is_finished(), "the second list would draw nothing");
        assert_eq!(bar.position(), 0, "the first list's position leaked");
        assert!(
            bar.length().is_none(),
            "the first list's total leaked into a list that has none"
        );
    }

    #[test]
    fn a_complete_walk_freezes_full_and_a_stopped_one_keeps_its_fraction() {
        let p = Progress::drawing();
        p.event(&Event::Started {
            estimated: Some(400),
            resumed: false,
        });
        p.event(&page(7, 350));
        p.event(&finished(350, StopReason::Completed));
        let done = p.current();
        assert_eq!(done.length(), Some(350), "the estimate was the lie");
        assert_eq!(done.position(), 350);

        p.event(&Event::Started {
            estimated: Some(400),
            resumed: false,
        });
        p.event(&page(2, 100));
        p.event(&finished(100, StopReason::RateLimit));
        let stopped = p.current();
        assert_eq!(
            stopped.length(),
            Some(400),
            "an incomplete walk keeps its honest fraction"
        );
        assert_eq!(stopped.position(), 100);
    }

    #[test]
    fn a_wait_between_walks_draws_on_a_fresh_bar() {
        let p = Progress::drawing();
        p.event(&Event::Started {
            estimated: None,
            resumed: false,
        });
        p.event(&finished(10, StopReason::Completed));
        let frozen = p.current();

        p.waiting("the request budget is rationing", Duration::from_secs(3));
        assert!(
            !p.current().is_finished(),
            "the announcement needs a bar that draws"
        );
        assert!(
            frozen.message().is_empty(),
            "the frozen line stays a receipt"
        );
    }

    #[test]
    fn the_frozen_line_matches_how_the_walk_ended() {
        assert_eq!(done_template(true, true), TEMPLATE_DONE);
        assert_eq!(done_template(false, true), TEMPLATE_DONE);
        assert_eq!(done_template(true, false), TEMPLATE_DONE_STOPPED);
        assert_eq!(done_template(false, false), TEMPLATE_DONE_NO_TOTAL);
    }

    #[test]
    fn the_stack_survives_a_finish_and_walks_again() {
        let p = Progress::drawing();
        p.begin("@someone followers");
        p.event(&Event::Started {
            estimated: Some(300),
            resumed: false,
        });
        p.event(&page(1, 300));
        p.event(&finished(300, StopReason::Completed));
        p.finish();

        p.begin("@someone following");
        let bar = p.current();
        assert!(!bar.is_finished(), "the next walk needs a bar that draws");
        assert_eq!(bar.prefix(), "@someone following");
        assert_eq!(bar.position(), 0, "the finished walk's position leaked");
        assert!(
            p.done.lock().unwrap().is_empty(),
            "finish left receipts behind to redraw over the next walk"
        );
    }

    #[test]
    fn the_short_waits_do_not_take_over_the_line() {
        let p = Progress::new(false);
        p.event(&Event::Waiting {
            kind: WaitKind::Step,
            duration: Duration::from_secs(2),
        });
        assert_eq!(deadline_of(&p), None, "a step should stay quiet");

        p.event(&Event::Waiting {
            kind: WaitKind::Sitting,
            duration: Duration::from_secs(600),
        });
        assert!(
            deadline_of(&p).is_some(),
            "the sitting's rest is worth saying"
        );
    }
}
