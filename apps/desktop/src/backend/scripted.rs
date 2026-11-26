//! A backend that answers what a test told it to, at once or when the test
//! lets it: for the tests that drive the views with no engine under them.
//! What it was asked is kept, so a test reads back that a screen called what
//! it should and nothing else. **Only a `testing` build has it.**

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use snob_core::secret::Secret;
use snob_core::{Epoch, Pk};
use snob_engine::runtime::CancelToken;
use tokio::sync::{mpsc, oneshot, watch};

use super::{
    Account, AccountStorage, Answer, Automation, Backend, Browsers, Cleared, Cost, Crossable,
    Cursor, Fate, Forgotten, Going, Highlight, ListCost, Listed, Loaded, MOST_PICTURES, Mutuals,
    Narrow, Next, NotStarted, Person, Problem, Profile, Run, Scan, ScanEnd, ScanProgress, ScanRow,
    ScanSet, Scanning, Short, SignIn, Storage, Tally, Tile, TileKind, Tiles, Unread, Walked,
    answered,
};
use crate::state::flow::{Found, Method, Named, Update};
use crate::state::prefs::{Appearance, Placement};
use crate::state::profile::{Side, Tab};

pub mod reels;

/// What the backend was asked, in order. **Never the session ID itself**:
/// only that one was handed over, and whether it was the one expected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Load,
    SignInWith {
        expected: bool,
    },
    SignInInAWindow {
        renewing: Option<Pk>,
    },
    SignOut(Pk),
    SwitchTo(Pk),
    PausedUntil,
    CheckForUpdate,
    FetchUpdate,
    SetDetailed(bool),
    RememberMethod(Option<Method>),
    RememberWindow,
    RememberAppearance(Appearance),
    DiagnosticReport,
    CrashShown,
    Storage,
    ClearCache(Option<Pk>),
    ForgetHistory(Option<Pk>),
    RememberIntroduced(Pk),
    RememberFiltersOpen(bool),
    RememberReelsMuted(bool),
    Profile(Pk),
    Tiles(Pk, Tab),
    /// A page past the first, by its number: the second is 2.
    MoreTiles(Pk, Tab, u32),
    /// The names known that begin with what was typed.
    KnownAccounts(String),
    /// The small pictures of these rows of a list.
    Pictures(Vec<Pk>),
    FullPicture(Pk),
    PictureBytes(Pk),
    SavePicture(Pk),
    List(Pk, Side),
    Automations,
    SaveAutomation(Automation),
    RemoveAutomation(String),
    NewAutomationId,
    AutomationRuns(String),
    RunAutomation(String),
    ScanCost(Pk),
    StartScan(Pk),
    ScanGoing,
    /// Where the scan of this job id is.
    ScanProgress(String),
    StopScan(String),
    ScanKept(Pk),
    ScanSet(Pk, ScanSet, Option<Narrow>),
    Scans,
}

/// A stored scan a script says there is: its crossings' sizes, from which
/// its rows are invented so they hold ([`scripted_sets`]).
#[derive(Debug, Clone)]
struct KeptScan {
    tally: Tally,
    mutuals: Mutuals,
    crossable: Crossable,
    unfinished: Option<(Side, Epoch, Short)>,
}

type Held = Box<dyn FnOnce() + Send>;

struct State {
    accounts: Vec<Account>,
    expired: Option<Named>,
    /// The account whose session the next check finds dead.
    dies: Option<Named>,
    /// How many times the session was asked about.
    session_checks: usize,
    crash: Option<String>,
    /// The session ID a paste is expected to carry.
    session_id: String,
    browsers: Browsers,
    /// The browser the last paste was said to come from.
    sent_as: Option<String>,
    sign_in: SignIn,
    update: Update,
    /// The update checks left unanswered, kept so they stay that way.
    stalled: Option<Vec<oneshot::Sender<Update>>>,
    /// The progress a fetch reports before it answers, and whether it ends
    /// ready.
    fetch: (Vec<Option<u8>>, bool),
    paused_until: Option<Epoch>,
    detailed_until: Option<Epoch>,
    resume: Option<Method>,
    placed: Option<Placement>,
    asked: Vec<Asked>,
    /// Whether answers wait for [`Scripted::release`].
    holding: bool,
    /// Whether clearing and forgetting do.
    holding_work: bool,
    /// Whether what was stored of a list does.
    holding_kept: bool,
    /// Whether a list's walk does, alone.
    holding_lists: bool,
    held: Vec<Held>,
    /// The token of the window login in flight, to see it stopped.
    window: Option<CancelToken>,
    storage: Storage,
    /// Whether forgetting finds a job of every account running.
    busy: bool,
    /// The accounts remembered as past the automations' introduction.
    introduced: Vec<Pk>,
    /// Whether a scan's results' filters were left open.
    filters_open: bool,
    /// Whether the Reels section starts muted.
    reels_muted: bool,
    /// Scripted Reels backend shared with views.
    reels: Arc<reels::ScriptedReels>,
    /// How many accounts each list holds; the people are invented.
    list_size: usize,
    /// The account whose profile answers as kept from the viewer.
    private: Option<Pk>,
    /// The highlights and first pages answered, which the cache keeps.
    kept_trays: HashMap<Pk, Vec<Highlight>>,
    kept_tiles: HashMap<(Pk, Tab), Tiles>,
    /// How many pages the posts tab has past its first: none unless a test
    /// says so.
    more_pages: u32,
    /// How many of the next pages past the first fail.
    more_fails: u32,
    /// Until when the next pages say they rest before they are read.
    rests_until: Option<Epoch>,
    /// Each cursor handed out, by its id: whose tab and which page it leads
    /// to.
    cursors: HashMap<u64, (Pk, Tab, u32)>,
    cursors_made: u64,
    /// The token of the last page past the first asked for.
    more_stop: Option<CancelToken>,
    /// The token of the last list's walk asked for.
    list_stop: Option<CancelToken>,
    /// The accounts a name typed is suggested from.
    known: Vec<Account>,
    /// The lists answered, and those a test said were stored before.
    kept_lists: HashMap<(Pk, Side), Listed>,
    /// The pictures a row's is downloaded as, by its pk.
    pictures: HashMap<Pk, PathBuf>,
    /// The picture every highlight read has as its cover, when a test says.
    highlight_cover: Option<PathBuf>,
    /// The thumbnail every post of a tab's first page has, when a test says.
    thumbnail: Option<PathBuf>,
    /// The automations kept, in the order they were kept.
    automations: Vec<Automation>,
    runs: Vec<Run>,
    /// What "Run now" puts in the history, newest first, as the engine
    /// would once the run begins.
    started_runs: Vec<Run>,
    next_run: Next,
    ids_made: u32,
    /// Why every save of an automation fails, when it does.
    save_fails: Option<String>,
    /// What a scan of each account costs, when not the default.
    scan_costs: HashMap<Pk, Cost>,
    /// The scans stored, by whose they are.
    kept_scans: HashMap<Pk, KeptScan>,
    /// Where a scan of each account is said to be, a step per
    /// [`Scripted::release`]; the last one stays.
    scan_steps: HashMap<Pk, Vec<ScanProgress>>,
    /// Why the next scans are not started, when they are not.
    start_fails: Option<NotStarted>,
    /// The job the account in use has going.
    going: Going,
    /// Whether a scan started stops if the app is closed.
    scan_ends_with_the_app: bool,
    scans_made: u64,
    /// The scans asked to stop, by their job ids: each ends stopped where
    /// it was, and the steps scripted stay for the next.
    stopped_scans: Vec<String>,
    /// What Home is answered, when a test says; else the scans stored.
    scan_rows: Option<Vec<ScanRow>>,
    /// How many of the next reads of a scan's job fail.
    scan_reads_failing: u32,
}

impl State {
    /// The account in use: the active one, else the first.
    fn viewer(&self) -> Pk {
        self.accounts
            .iter()
            .find(|account| account.active)
            .or_else(|| self.accounts.first())
            .map_or(Pk::new(0), |account| account.named.pk)
    }
}

/// The scripted backend. Clones are the same backend.
#[derive(Clone)]
pub struct Scripted(Arc<Mutex<State>>);

/// An account a script signs in.
pub fn account(pk: u64, username: &str, active: bool) -> Account {
    Account {
        named: Named {
            pk: pk.into(),
            username: Some(username.to_string()),
        },
        full_name: Some(format!("Invented {username}")),
        biography: Some(format!("the invented bio of {username}")),
        picture: None,
        picture_kept_at: None,
        active,
    }
}

impl Scripted {
    /// A backend with `accounts` signed in, the active one first.
    pub fn with(accounts: Vec<Account>) -> Self {
        Self(Arc::new(Mutex::new(State {
            accounts,
            expired: None,
            dies: None,
            session_checks: 0,
            crash: None,
            session_id: "42%3AAbCdEfGhIjKl%3A20".to_string(),
            browsers: Browsers {
                found: vec!["Chrome".to_string()],
                last: None,
            },
            sent_as: None,
            sign_in: SignIn::Done(account(42, "me", true)),
            update: Update::None,
            stalled: None,
            fetch: (vec![Some(0), Some(50), Some(100)], true),
            paused_until: None,
            detailed_until: None,
            resume: None,
            placed: None,
            asked: Vec::new(),
            holding: false,
            holding_work: false,
            holding_kept: false,
            holding_lists: false,
            held: Vec::new(),
            window: None,
            storage: Storage::default(),
            busy: false,
            introduced: Vec::new(),
            filters_open: false,
            reels_muted: true,
            reels: Arc::new(reels::ScriptedReels::default()),
            list_size: 30,
            private: None,
            kept_trays: HashMap::new(),
            kept_tiles: HashMap::new(),
            more_pages: 0,
            more_fails: 0,
            rests_until: None,
            cursors: HashMap::new(),
            cursors_made: 0,
            more_stop: None,
            list_stop: None,
            known: Vec::new(),
            kept_lists: HashMap::new(),
            pictures: HashMap::new(),
            highlight_cover: None,
            thumbnail: None,
            automations: Vec::new(),
            runs: Vec::new(),
            started_runs: Vec::new(),
            next_run: Next::Never,
            ids_made: 0,
            save_fails: None,
            scan_costs: HashMap::new(),
            kept_scans: HashMap::new(),
            scan_steps: HashMap::new(),
            start_fails: None,
            going: Going::Nothing,
            scan_ends_with_the_app: false,
            scans_made: 0,
            stopped_scans: Vec::new(),
            scan_rows: None,
            scan_reads_failing: 0,
        })))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many times the session was asked about.
    pub fn session_checks(&self) -> usize {
        self.state().session_checks
    }

    /// The browser the last paste was said to come from.
    pub fn sent_as(&self) -> Option<String> {
        self.state().sent_as.clone()
    }

    /// Changes what the backend answers from now on.
    pub fn script(&self, change: impl FnOnce(&mut Script<'_>)) {
        let mut state = self.state();
        change(&mut Script(&mut state));
    }

    /// What it was asked so far.
    pub fn asked(&self) -> Vec<Asked> {
        self.state().asked.clone()
    }

    /// The scripted Reels backend, so a test can seed reels, failures, or
    /// inspect recorded Reels calls.
    pub fn reels_script(&self) -> Arc<reels::ScriptedReels> {
        Arc::clone(&self.state().reels)
    }

    /// From now on an answer waits until [`Self::release`]: what a screen
    /// shows while it waits can then be looked at.
    pub fn hold(&self) {
        self.state().holding = true;
    }

    /// From now on clearing the cache, forgetting history, the end of a
    /// list's walk, a page past a tab's first, a list's pictures, a scan's
    /// cost and its start wait until [`Self::release`]; everything else is
    /// answered.
    pub fn hold_the_work(&self) {
        self.state().holding_work = true;
    }

    /// From now on what was stored of a list waits until [`Self::release`].
    pub fn hold_the_kept_lists(&self) {
        self.state().holding_kept = true;
    }

    /// From now on a list's walk alone waits until [`Self::release`]: the
    /// app's own read of a list goes on while everything else answers.
    pub fn hold_the_lists(&self) {
        self.state().holding_lists = true;
    }

    /// Whether the last list's walk asked for was told to stop.
    pub fn list_stopped(&self) -> bool {
        self.state()
            .list_stop
            .as_ref()
            .is_some_and(CancelToken::is_canceled)
    }

    /// Lets every answer held go, and stops holding; a scan scripted to go
    /// ([`Script::scan_goes`]) goes one step on.
    pub fn release(&self) {
        let held = {
            let mut state = self.state();
            state.holding = false;
            state.holding_work = false;
            state.holding_kept = false;
            state.holding_lists = false;
            for steps in state.scan_steps.values_mut() {
                if steps.len() > 1 {
                    steps.remove(0);
                }
            }
            std::mem::take(&mut state.held)
        };
        for answer in held {
            answer();
        }
    }

    /// The automations kept now.
    pub fn automations(&self) -> Vec<Automation> {
        self.state().automations.clone()
    }

    /// Where the window was last said to be.
    pub fn window(&self) -> Option<Placement> {
        self.state().placed
    }

    /// Whether the window login in flight was told to stop.
    pub fn window_was_stopped(&self) -> bool {
        self.state()
            .window
            .as_ref()
            .is_some_and(CancelToken::is_canceled)
    }

    /// Whether the last page past a tab's first asked for was told to stop.
    pub fn more_stopped(&self) -> bool {
        self.state()
            .more_stop
            .as_ref()
            .is_some_and(CancelToken::is_canceled)
    }

    fn answer<T: Send + 'static>(
        &self,
        asked: Asked,
        value: impl FnOnce(&mut State) -> T + Send + 'static,
    ) -> Answer<T> {
        let (answer, answered) = oneshot::channel();
        let backend = self.clone();
        let send = move || {
            let value = value(&mut backend.state());
            let _ = answer.send(value);
        };
        let held: Option<Held> = {
            let mut state = self.state();
            let work = matches!(
                asked,
                Asked::ClearCache(_)
                    | Asked::ForgetHistory(_)
                    | Asked::List(..)
                    | Asked::MoreTiles(..)
                    | Asked::Pictures(_)
                    | Asked::ScanCost(_)
                    | Asked::StartScan(_)
            );
            let list = matches!(asked, Asked::List(..));
            state.asked.push(asked);
            if state.holding || (state.holding_work && work) || (state.holding_lists && list) {
                state.held.push(Box::new(send));
                None
            } else {
                Some(Box::new(send))
            }
        };
        if let Some(send) = held {
            send();
        }
        answered
    }
}

/// What a test may change about a scripted backend.
pub struct Script<'a>(&'a mut State);

impl Script<'_> {
    pub fn accounts(&mut self, accounts: Vec<Account>) -> &mut Self {
        self.0.accounts = accounts;
        self
    }

    /// The account in use, as one whose session stopped working.
    pub fn expired(&mut self, account: Named) -> &mut Self {
        self.0.expired = Some(account);
        self
    }

    /// The browsers found installed, and the one chosen the last time.
    pub fn browsers(&mut self, found: &[&str], last: Option<&str>) -> &mut Self {
        self.0.browsers = Browsers {
            found: found.iter().map(|name| (*name).to_string()).collect(),
            last: last.map(str::to_string),
        };
        self
    }

    /// The next check of the session finds this account's dead.
    pub fn session_dies(&mut self, account: Named) -> &mut Self {
        self.0.dies = Some(account);
        self
    }

    pub fn crash(&mut self, report: &str) -> &mut Self {
        self.0.crash = Some(report.to_string());
        self
    }

    /// How the next sign-in ends.
    pub fn sign_in(&mut self, outcome: SignIn) -> &mut Self {
        self.0.sign_in = outcome;
        self
    }

    pub fn update(&mut self, update: Update) -> &mut Self {
        self.0.update = update;
        self
    }

    /// From now on the update check never answers.
    pub fn check_never_answers(&mut self) -> &mut Self {
        self.0.stalled = Some(Vec::new());
        self
    }

    pub fn fetch(&mut self, progress: Vec<Option<u8>>, ready: bool) -> &mut Self {
        self.0.fetch = (progress, ready);
        self
    }

    pub fn paused_until(&mut self, until: Option<Epoch>) -> &mut Self {
        self.0.paused_until = until;
        self
    }

    /// What is said to be kept: `kinds` by size in bytes, and each account
    /// signed in holding `each` of history and `each` of cache, on a disk of
    /// a thousand times what is kept, half of it free. Clearing the cache
    /// empties its kind and the accounts' cache; forgetting empties their
    /// history too.
    pub fn storage(
        &mut self,
        kinds: &[(snob_engine::runtime::storage::Kind, u64)],
        each: u64,
    ) -> &mut Self {
        let size = |bytes: u64| snob_engine::runtime::disk::Size { bytes, files: 1 };
        let kept: u64 = kinds.iter().map(|(_, bytes)| bytes).sum();
        self.0.storage = Storage {
            disk: Some(snob_engine::runtime::disk::Volume {
                total: kept * 1000,
                free: kept * 500,
            }),
            kinds: kinds
                .iter()
                .map(|(kind, bytes)| (*kind, size(*bytes)))
                .collect(),
            accounts: self
                .0
                .accounts
                .iter()
                .map(|account| AccountStorage {
                    pk: account.named.pk,
                    username: account.named.username.clone(),
                    signed_in: true,
                    history: size(each),
                    cache: size(each),
                })
                .collect(),
        };
        self
    }

    /// An account no longer signed in whose files are still here.
    pub fn left_behind(&mut self, pk: u64, username: &str, each: u64) -> &mut Self {
        let size = |bytes: u64| snob_engine::runtime::disk::Size { bytes, files: 1 };
        self.0.storage.accounts.push(AccountStorage {
            pk: pk.into(),
            username: Some(username.to_string()),
            signed_in: false,
            history: size(each),
            cache: size(0),
        });
        self
    }

    /// Answers every forgetting as left alone, as while a job runs.
    pub fn busy(&mut self) -> &mut Self {
        self.0.busy = true;
        self
    }

    /// The method chosen before the restart this start comes after.
    pub fn resume(&mut self, method: Method) -> &mut Self {
        self.0.resume = Some(method);
        self
    }

    /// An account remembered as past the automations' introduction.
    pub fn introduced(&mut self, pk: u64) -> &mut Self {
        self.0.introduced.push(pk.into());
        self
    }

    /// A scan's results' filters remembered as open.
    pub fn filters_open(&mut self, open: bool) -> &mut Self {
        self.0.filters_open = open;
        self
    }
    /// How many accounts every list holds.
    pub fn list_size(&mut self, size: usize) -> &mut Self {
        self.0.list_size = size;
        self
    }

    /// The account `pk` is private, and the viewer does not follow it.
    pub fn private(&mut self, pk: u64) -> &mut Self {
        self.0.private = Some(pk.into());
        self
    }

    /// An automation already kept.
    pub fn automation(&mut self, automation: Automation) -> &mut Self {
        self.0.automations.push(automation);
        self
    }

    /// A run in the history of an automation, wherever it is put.
    pub fn run(&mut self, run: Run) -> &mut Self {
        self.0.runs.push(run);
        self
    }

    /// A run that "Run now" starts, there in the history once it is pressed.
    pub fn starts_run(&mut self, run: Run) -> &mut Self {
        self.0.started_runs.push(run);
        self
    }

    /// The run `id` ends with `outcome` and `found`, as the engine writes
    /// one down: no longer going.
    pub fn finish_run(&mut self, id: i64, outcome: &str, found: Option<&str>) -> &mut Self {
        for run in self.0.runs.iter_mut().filter(|run| run.id == id) {
            run.ended_at = Some(Epoch::new(run.started_at.get() + 60));
            run.outcome = Some(outcome.to_string());
            run.running = false;
            run.found = found.map(str::to_string);
        }
        self
    }

    /// When the next run of any automation is said to be.
    pub fn next_run(&mut self, next: Next) -> &mut Self {
        self.0.next_run = next;
        self
    }

    /// From now on no automation can be kept, for this reason.
    pub fn save_fails(&mut self, why: &str) -> &mut Self {
        self.0.save_fails = Some(why.to_string());
        self
    }

    /// The posts tab has `pages` pages of twelve past its first, read on
    /// from the cursor each hands out. **None by default**: a first page
    /// hands out no cursor.
    pub fn more_pages(&mut self, pages: u32) -> &mut Self {
        self.0.more_pages = pages;
        self
    }

    /// The next `times` pages past a tab's first fail, leaving their cursor
    /// where it was.
    pub fn more_fails(&mut self, times: u32) -> &mut Self {
        self.0.more_fails = times;
        self
    }

    /// The next pages past a tab's first say they rest until `until` as
    /// soon as they are asked for, and stop saying so when they come.
    pub fn rests_until(&mut self, until: Option<Epoch>) -> &mut Self {
        self.0.rests_until = until;
        self
    }

    /// The accounts a name typed is suggested from, in the order they are
    /// suggested in.
    pub fn known(&mut self, accounts: Vec<Account>) -> &mut Self {
        self.0.known = accounts;
        self
    }

    /// `pk`'s `side` list was read before, `size` accounts long, and is
    /// stored.
    pub fn kept_list(&mut self, pk: u64, side: Side, size: usize) -> &mut Self {
        self.0
            .kept_lists
            .insert((pk.into(), side), kept(people(size)));
        self
    }

    /// What was stored of `pk`'s `side` list: `size` accounts from the
    /// `first`th of those a read finds, as if the ones before came since.
    pub fn kept_list_from(&mut self, pk: u64, side: Side, first: usize, size: usize) -> &mut Self {
        let mut rows = people(first + size);
        self.0
            .kept_lists
            .insert((pk.into(), side), kept(rows.split_off(first)));
        self
    }

    /// The small picture of the row `pk` is downloaded as `picture`.
    pub fn picture(&mut self, pk: u64, picture: PathBuf) -> &mut Self {
        self.0.pictures.insert(pk.into(), picture);
        self
    }

    /// Every highlight read has `cover` as its cover.
    pub fn highlight_cover(&mut self, cover: PathBuf) -> &mut Self {
        self.0.highlight_cover = Some(cover);
        self
    }

    /// Every post of a tab's first page has `thumbnail` as its picture.
    pub fn thumbnail(&mut self, thumbnail: PathBuf) -> &mut Self {
        self.0.thumbnail = Some(thumbnail);
        self
    }

    /// What a scan of `pk`'s lists costs.
    pub fn scan_cost(&mut self, pk: u64, cost: Cost) -> &mut Self {
        self.0.scan_costs.insert(pk.into(), cost);
        self
    }

    /// `pk`'s lists were scanned whole: its friends, fans and those not
    /// following back as `tally` counts them, its rows invented so the
    /// crossings hold, and with `tally.followed_by` who of the account in
    /// use's following follow it.
    pub fn scanned(&mut self, pk: u64, tally: Tally) -> &mut Self {
        let pk = Pk::new(pk);
        let own = self.0.viewer() == pk;
        let mutuals = match (own, tally.followed_by) {
            (true, _) => Mutuals::Own,
            (false, Some(_)) => Mutuals::Shown,
            (false, None) => Mutuals::Nothing,
        };
        self.0.kept_scans.insert(
            pk,
            KeptScan {
                tally,
                mutuals,
                crossable: Crossable::Yes,
                unfinished: None,
            },
        );
        self
    }

    /// Who of the account in use's following follow `pk`, as its stored
    /// scan says: `n` of them when they are shown.
    pub fn followed_by(&mut self, pk: u64, mutuals: Mutuals, n: u64) -> &mut Self {
        let kept = self.kept_scan(pk);
        kept.mutuals = mutuals;
        kept.tally.followed_by = (mutuals == Mutuals::Shown).then_some(n);
        self
    }

    /// `pk`'s lists were both read whole, at different moments.
    pub fn apart(&mut self, pk: u64) -> &mut Self {
        self.kept_scan(pk).crossable = Crossable::Apart;
        self
    }

    /// A scan of `pk`'s after the one stored did not finish.
    pub fn unfinished(&mut self, pk: u64, side: Side, why: Short) -> &mut Self {
        self.kept_scan(pk).unfinished =
            Some((side, SCANNED_AT + std::time::Duration::from_secs(3600), why));
        self
    }

    fn kept_scan(&mut self, pk: u64) -> &mut KeptScan {
        let size = self.0.list_size as u64;
        self.0
            .kept_scans
            .entry(Pk::new(pk))
            .or_insert_with(|| KeptScan {
                tally: tally_of_size(size),
                mutuals: Mutuals::Nothing,
                crossable: Crossable::Yes,
                unfinished: None,
            })
    }

    /// A scan of `pk`'s goes through `steps`, one each [`Scripted::release`]:
    /// the last one stays.
    pub fn scan_goes(&mut self, pk: u64, steps: Vec<ScanProgress>) -> &mut Self {
        self.0.scan_steps.insert(pk.into(), steps);
        self
    }

    /// The next `reads` reads of a scan's job fail, as a file being
    /// written can, and say nothing of it.
    pub fn scan_reads_fail(&mut self, reads: u32) -> &mut Self {
        self.0.scan_reads_failing = reads;
        self
    }

    /// A scan of `pk`'s ends with `end`, after the steps it goes through.
    pub fn scan_ends(&mut self, pk: u64, end: ScanEnd) -> &mut Self {
        let steps = self.0.scan_steps.entry(pk.into()).or_default();
        let last = steps.last().cloned().unwrap_or_default();
        steps.push(ScanProgress {
            reading: None,
            ended: Some(end),
            ..last
        });
        self
    }

    /// The next scans are not started: another job of the account is going,
    /// a scan of `of` when it is one.
    pub fn scan_busy(&mut self, of: Option<Named>) -> &mut Self {
        self.0.start_fails = Some(NotStarted::Busy(of));
        self
    }

    /// The next scans are not started, for this reason.
    pub fn start_fails(&mut self, why: NotStarted) -> &mut Self {
        self.0.start_fails = Some(why);
        self
    }

    /// No `snob` is beside the app: no scan is started.
    pub fn no_snob(&mut self) -> &mut Self {
        self.start_fails(NotStarted::NoSnob)
    }

    /// Another walk of the account in use reads `pk`'s `sides`.
    pub fn walk_going(&mut self, pk: u64, sides: Vec<Side>) -> &mut Self {
        self.0.going = Going::Walk {
            owner_pk: Some(pk.into()),
            sides,
        };
        self
    }

    /// A scan of `owner`'s is going already, as a job of the account in use.
    pub fn scan_going(&mut self, owner: Named) -> &mut Self {
        let viewer = self.0.viewer();
        self.0.scans_made += 1;
        self.0.going = Going::Scan(Scanning {
            id: job_id(self.0.scans_made),
            viewer,
            owner,
            ends_with_the_app: self.0.scan_ends_with_the_app,
        });
        self
    }

    /// Home lists `rows`, whatever scans are stored.
    pub fn scans(&mut self, rows: Vec<ScanRow>) -> &mut Self {
        self.0.scan_rows = Some(rows);
        self
    }

    /// A scan started stops if the app is closed.
    pub fn ends_with_the_app(&mut self) -> &mut Self {
        self.0.scan_ends_with_the_app = true;
        self
    }
}

/// The job id of the `n`th scan a script starts, in the engine's shape.
fn job_id(n: u64) -> String {
    format!("j{n:026}")
}

/// What a scan costs unless a test says otherwise: both lists read, 1,592
/// accounts in a quarter of an hour to half an hour, with the day's
/// accounts to spare.
fn default_cost() -> Cost {
    Cost {
        accounts: 1_592,
        seconds: (900, 1_800),
        accounts_left: 2_000,
        pauses: false,
        day_waits: 0,
        unknown: false,
        lists: vec![
            ListCost {
                side: Side::Followers,
                fate: Fate::Read,
                size: Some(1_025),
                too_long: false,
            },
            ListCost {
                side: Side::Following,
                fate: Fate::Read,
                size: Some(567),
                too_long: false,
            },
        ],
        held_until: None,
        rest_owed: 0,
    }
}

/// The crossings of a scan whose lists come out of `size` invented accounts.
fn tally_of_size(size: u64) -> Tally {
    let third = size / 3;
    Tally {
        followers: 2 * third,
        following: size - third,
        friends: third,
        fans: third,
        unfollowers: size - 2 * third,
        followed_by: None,
    }
}

/// The rows of each set of a scan, in [`ScanSet::ALL`]'s order: invented
/// accounts, its friends first, then its fans, then those it follows that
/// do not follow back, so every crossing holds.
fn scripted_sets(tally: &Tally) -> HashMap<ScanSet, Vec<Person>> {
    let (friends, fans, unfollowers) = (
        tally.friends as usize,
        tally.fans as usize,
        tally.unfollowers as usize,
    );
    let all = people(friends + fans + unfollowers);
    let (friend_rows, rest) = all.split_at(friends);
    let (fan_rows, unfollower_rows) = rest.split_at(fans);
    let followers: Vec<Person> = friend_rows.iter().chain(fan_rows).cloned().collect();
    let following: Vec<Person> = friend_rows.iter().chain(unfollower_rows).cloned().collect();
    let followed_by = followers
        .iter()
        .take(tally.followed_by.unwrap_or(0) as usize)
        .cloned()
        .collect();
    HashMap::from([
        (ScanSet::Followers, followers),
        (ScanSet::Following, following),
        (ScanSet::Friends, friend_rows.to_vec()),
        (ScanSet::Fans, fan_rows.to_vec()),
        (ScanSet::Unfollowers, unfollower_rows.to_vec()),
        (ScanSet::FollowedBy, followed_by),
    ])
}

/// Whether `person` is kept under `narrow`, as the engine's filter reads an
/// account.
fn keeps(narrow: Option<Narrow>, person: &Person) -> bool {
    match narrow {
        None => true,
        Some(Narrow::Verified) => person.is_verified,
        Some(Narrow::NotVerified) => !person.is_verified,
        Some(Narrow::Public) => !person.is_private,
        Some(Narrow::Private) => person.is_private,
        Some(Narrow::NoPfp) => person.picture_from.is_none(),
    }
}

/// The stored scan a script says there is, as the engine answers one.
fn scan_of(kept: &KeptScan) -> Scan {
    let sets = scripted_sets(&kept.tally);
    let size = |set: ScanSet, narrow| sets[&set].iter().filter(|p| keeps(narrow, p)).count() as u64;
    let tallies = if kept.crossable == Crossable::Yes {
        std::iter::once(None)
            .chain(Narrow::ALL.map(Some))
            .map(|narrow| {
                let tally = Tally {
                    followers: size(ScanSet::Followers, narrow),
                    following: size(ScanSet::Following, narrow),
                    friends: size(ScanSet::Friends, narrow),
                    fans: size(ScanSet::Fans, narrow),
                    unfollowers: size(ScanSet::Unfollowers, narrow),
                    followed_by: (kept.mutuals == Mutuals::Shown)
                        .then(|| size(ScanSet::FollowedBy, narrow)),
                };
                (narrow, tally)
            })
            .collect()
    } else {
        Vec::new()
    };
    Scan {
        taken_at: SCANNED_AT,
        read: (
            size(ScanSet::Followers, None),
            size(ScanSet::Following, None),
        ),
        tallies,
        crossable: kept.crossable,
        followed_by: kept.mutuals,
        unfinished: kept.unfinished,
    }
}

/// When every scripted list is said to have been read.
const SCANNED_AT: Epoch = Epoch::new(1_790_000_000);

/// A list stored whole, of `people`.
fn kept(people: Vec<Person>) -> Listed {
    Listed {
        people,
        whole: true,
        taken_at: SCANNED_AT,
        limited: None,
    }
}

/// The invented profile of `who`: an account signed in here says its own
/// name and bio, `someone` (9001) has a story up and three highlights.
pub fn profile_of(who: &Named, accounts: &[Account], private: Option<Pk>) -> Profile {
    let username = who.username.clone().unwrap_or_else(|| who.pk.to_string());
    let here = accounts.iter().find(|account| account.named.pk == who.pk);
    let hidden = private == Some(who.pk);
    let story_up = who.pk == Pk::new(9001);
    let highlights = if hidden {
        Vec::new()
    } else {
        ["Trips", "Food", "35mm"]
            .into_iter()
            .take(if story_up { 3 } else { 2 })
            .enumerate()
            .map(|(at, title)| Highlight {
                id: format!("1790000000000000{at}"),
                title: title.to_string(),
                cover: None,
            })
            .collect()
    };
    Profile {
        named: Named {
            pk: who.pk,
            username: Some(username.clone()),
        },
        full_name: here
            .and_then(|account| account.full_name.clone())
            .or_else(|| Some(format!("Invented {username}"))),
        biography: here
            .and_then(|account| account.biography.clone())
            .or_else(|| Some(format!("the invented bio of {username}"))),
        external_url: None,
        category: None,
        is_private: hidden,
        is_verified: false,
        followers: Some(1_234),
        following: Some(567),
        posts: Some(48),
        story_up,
        picture: here.and_then(|account| account.picture.clone()),
        highlights,
        visible: Some(!hidden),
        you_follow: here.is_none().then_some(!hidden),
        follows_you: here.is_none().then_some(true),
        read: true,
    }
}

/// The invented accounts of a list `size` long.
fn people(size: usize) -> Vec<Person> {
    (0..size)
        .map(|n| Person {
            named: Named {
                pk: Pk::new(1000 + n as u64),
                username: Some(format!("user{n}")),
            },
            full_name: Some(format!("Invented user{n}")),
            is_private: n % 7 == 3,
            is_verified: false,
            picture: None,
            picture_from: Some(format!(
                "https://scontent.cdninstagram.com/v/invented/{n}.jpg"
            )),
            you_follow: Some(n % 4 == 0),
            you_requested: Some(n % 9 == 5 && n % 4 != 0),
        })
        .collect()
}

/// The invented posts `from` to `to` of a tab, numbered from its newest.
fn posts(tab: Tab, from: usize, to: usize) -> Vec<Tile> {
    let kinds = [
        TileKind::Photo,
        TileKind::Carousel(3),
        TileKind::Reel,
        TileKind::Video,
    ];
    (from..to)
        .map(|n| Tile {
            code: format!("C{n:02}invented"),
            kind: kinds[n % kinds.len()],
            thumb: None,
            caption: Some(format!("an invented caption, number {n}")),
            owner: (tab != Tab::Posts).then(|| format!("user{n}")),
            taken_at: Some(Epoch::new(1_790_000_000 - n as i64 * 86_400)),
            likes: Some(100 + n as u64 * 7),
            comments: Some(n as u64),
            pinned: tab == Tab::Posts && n == 0,
            ai_label: None,
        })
        .collect()
}

/// The invented first page of a tab: twelve posts, more past them.
fn tiles(tab: Tab) -> Tiles {
    let count = match tab {
        Tab::Posts => 12,
        Tab::Reposts => 5,
        Tab::Tagged => 0,
    };
    Tiles {
        tiles: posts(tab, 0, count),
        more: count == 12,
        next: None,
    }
}

/// A cursor to `pk`'s `tab` at `page`, held by `state`.
fn hand_out(state: &mut State, pk: Pk, tab: Tab, page: u32) -> Cursor {
    state.cursors_made += 1;
    state.cursors.insert(state.cursors_made, (pk, tab, page));
    Cursor(state.cursors_made)
}

/// What a sign-in that ended well leaves signed in.
fn signed_in(state: &mut State, outcome: &SignIn) {
    if let SignIn::Done(account) = outcome {
        state.expired = None;
        for other in &mut state.accounts {
            other.active = false;
        }
        state.accounts.retain(|a| a.named.pk != account.named.pk);
        state.accounts.insert(0, account.clone());
    }
}

impl Backend for Scripted {
    fn load(&self) -> Answer<Loaded> {
        self.answer(Asked::Load, |state| Loaded {
            found: match (&state.expired, state.accounts.first()) {
                (Some(expired), _) => Found::Expired(expired.clone()),
                (None, Some(active)) => Found::SignedIn(active.named.clone()),
                (None, None) => Found::Nobody,
            },
            accounts: state.accounts.clone(),
            crash: state.crash.clone(),
            resume: state.resume,
            introduced: state.introduced.clone(),
            filters_open: state.filters_open,
            reels_muted: state.reels_muted,
        })
    }

    // Not among what was asked, as the session's check is not.
    fn browsers(&self) -> Answer<Browsers> {
        answered(self.state().browsers.clone())
    }

    fn sign_in_with(&self, session_id: Secret, browser: Option<String>) -> Answer<SignIn> {
        self.state().cursors.clear();
        let expected = session_id.expose() == self.state().session_id;
        self.state().sent_as = browser;
        self.answer(Asked::SignInWith { expected }, |state| {
            let outcome = state.sign_in.clone();
            signed_in(state, &outcome);
            outcome
        })
    }

    fn sign_in_in_a_window(&self, renewing: Option<Pk>, stop: CancelToken) -> Answer<SignIn> {
        self.state().cursors.clear();
        self.state().window = Some(stop.clone());
        self.answer(Asked::SignInInAWindow { renewing }, move |state| {
            if stop.is_canceled() {
                return SignIn::GaveUp;
            }
            let outcome = state.sign_in.clone();
            signed_in(state, &outcome);
            outcome
        })
    }

    fn sign_out(&self, pk: Pk) -> Answer<Vec<Account>> {
        use super::reels::Reels as _;
        self.state().cursors.clear();
        let reels = Arc::clone(&self.state().reels);
        reels.leave();
        self.answer(Asked::SignOut(pk), move |state| {
            state.accounts.retain(|account| account.named.pk != pk);
            if let Some(first) = state.accounts.first_mut() {
                first.active = true;
            }
            state.accounts.clone()
        })
    }

    fn switch_to(&self, pk: Pk) -> Answer<Vec<Account>> {
        use super::reels::Reels as _;
        self.state().cursors.clear();
        let reels = Arc::clone(&self.state().reels);
        reels.leave();
        self.answer(Asked::SwitchTo(pk), move |state| {
            if state.accounts.iter().any(|account| account.named.pk == pk) {
                for account in &mut state.accounts {
                    account.active = account.named.pk == pk;
                }
                state.accounts.sort_by_key(|account| !account.active);
            }
            state.accounts.clone()
        })
    }

    fn paused_until(&self) -> Answer<Option<Epoch>> {
        self.answer(Asked::PausedUntil, |state| state.paused_until)
    }

    // Not among what was asked: a view may ask it at any time, and a test
    // counts it apart (`session_checks`).
    fn expired_session(&self) -> Answer<Option<Named>> {
        let mut state = self.state();
        state.session_checks += 1;
        let dead = state.dies.take();
        if dead.is_some() {
            state.expired = dead.clone();
        }
        answered(dead)
    }

    fn remember_method(&self, method: Option<Method>) {
        let mut state = self.state();
        state.asked.push(Asked::RememberMethod(method));
        state.resume = method;
    }

    fn remember_window(&self, placement: Placement) {
        let mut state = self.state();
        state.asked.push(Asked::RememberWindow);
        state.placed = Some(placement);
    }

    fn remember_appearance(&self, appearance: Appearance) {
        self.state()
            .asked
            .push(Asked::RememberAppearance(appearance));
    }

    fn remember_introduced(&self, pk: Pk) {
        let mut state = self.state();
        state.asked.push(Asked::RememberIntroduced(pk));
        if !state.introduced.contains(&pk) {
            state.introduced.push(pk);
        }
    }

    fn remember_filters_open(&self, open: bool) {
        let mut state = self.state();
        state.asked.push(Asked::RememberFiltersOpen(open));
        state.filters_open = open;
    }

    fn remember_reels_muted(&self, muted: bool) {
        let mut state = self.state();
        state.asked.push(Asked::RememberReelsMuted(muted));
        state.reels_muted = muted;
    }

    fn storage(&self) -> Answer<Storage> {
        self.answer(Asked::Storage, |state| state.storage.clone())
    }

    fn clear_cache(&self, only: Option<Pk>) -> Answer<Cleared> {
        self.answer(Asked::ClearCache(only), move |state| {
            let mut freed = snob_engine::runtime::disk::Size::default();
            for account in &mut state.storage.accounts {
                if only.is_none_or(|pk| pk == account.pk) {
                    freed += std::mem::take(&mut account.cache);
                }
            }
            for (kind, size) in &mut state.storage.kinds {
                if kind.clearable() {
                    // All of it, the cache no account holds included.
                    if only.is_none() {
                        freed = std::mem::take(size);
                    } else {
                        size.bytes = size.bytes.saturating_sub(freed.bytes);
                    }
                }
            }
            Cleared { freed, whole: true }
        })
    }

    fn forget_history(&self, only: Option<Pk>) -> Answer<Forgotten> {
        self.answer(Asked::ForgetHistory(only), move |state| {
            let mut forgotten = Forgotten::default();
            for account in &mut state.storage.accounts {
                if only.is_some_and(|pk| pk != account.pk) {
                    continue;
                }
                if state.busy {
                    forgotten.busy += 1;
                    continue;
                }
                forgotten.freed += std::mem::take(&mut account.history);
                forgotten.freed += std::mem::take(&mut account.cache);
            }
            for (kind, size) in &mut state.storage.kinds {
                if matches!(
                    kind,
                    snob_engine::runtime::storage::Kind::Databases
                        | snob_engine::runtime::storage::Kind::Jobs
                        | snob_engine::runtime::storage::Kind::Cache
                ) {
                    size.bytes = size.bytes.saturating_sub(forgotten.freed.bytes);
                }
            }
            forgotten
        })
    }

    // Not among what was asked: it reads files alone.
    fn profile_kept(&self, who: Named) -> Answer<Option<Profile>> {
        let state = self.state();
        let kept = state
            .accounts
            .iter()
            .any(|account| account.named.pk == who.pk)
            .then(|| Profile {
                read: false,
                story_up: false,
                highlights: state.kept_trays.get(&who.pk).cloned().unwrap_or_default(),
                visible: None,
                ..profile_of(&who, &state.accounts, state.private)
            });
        answered(kept)
    }

    fn profile(&self, who: Named) -> Answer<Result<Profile, Unread>> {
        self.answer(Asked::Profile(who.pk), move |state| {
            let mut profile = profile_of(&who, &state.accounts, state.private);
            for highlight in &mut profile.highlights {
                highlight.cover.clone_from(&state.highlight_cover);
            }
            state.kept_trays.insert(who.pk, profile.highlights.clone());
            Ok(profile)
        })
    }

    fn tiles(&self, who: Named, tab: Tab) -> Answer<Result<Tiles, Unread>> {
        self.answer(Asked::Tiles(who.pk, tab), move |state| {
            if state.private == Some(who.pk) {
                return Err(Unread::Hidden);
            }
            let mut tiles = tiles(tab);
            for tile in &mut tiles.tiles {
                tile.thumb.clone_from(&state.thumbnail);
            }
            state.kept_tiles.insert((who.pk, tab), tiles.clone());
            if tab == Tab::Posts && state.more_pages > 0 {
                tiles.next = Some(hand_out(state, who.pk, tab, 2));
            }
            Ok(tiles)
        })
    }

    fn more_tiles(
        &self,
        who: Named,
        tab: Tab,
        after: Cursor,
        resting: watch::Sender<Option<Epoch>>,
        stop: CancelToken,
    ) -> Answer<Result<Tiles, Unread>> {
        let page = {
            let mut state = self.state();
            // A page stopped while held still comes, its cursor spent, as
            // the engine's does when stopped while its pictures load.
            state.more_stop = Some(stop);
            if let Some(until) = state.rests_until {
                resting.send_replace(Some(until));
            }
            state
                .cursors
                .get(&after.0)
                .filter(|(pk, on, _)| *pk == who.pk && *on == tab)
                .map(|(_, _, page)| *page)
        };
        // A cursor no longer held is asked as page 0, which reads nothing.
        let asked = Asked::MoreTiles(who.pk, tab, page.unwrap_or(0));
        self.answer(asked, move |state| {
            resting.send_replace(None);
            let Some(page) = page.filter(|_| state.cursors.contains_key(&after.0)) else {
                return Err(Unread::Failed(String::new()));
            };
            if state.more_fails > 0 {
                state.more_fails -= 1;
                return Err(Unread::Failed("7K2Q-PAGE".to_string()));
            }
            state.cursors.remove(&after.0);
            let at = (page as usize - 1) * 12;
            let more = page <= state.more_pages;
            Ok(Tiles {
                tiles: posts(tab, at, at + 12),
                more,
                next: more.then(|| hand_out(state, who.pk, tab, page + 1)),
            })
        })
    }

    fn known_accounts(&self, typed: String, limit: usize) -> Answer<Vec<Account>> {
        self.answer(Asked::KnownAccounts(typed.clone()), move |state| {
            let typed = typed.trim();
            let typed = typed.strip_prefix('@').unwrap_or(typed).to_lowercase();
            if typed.is_empty() {
                return Vec::new();
            }
            state
                .known
                .iter()
                .filter(|account| {
                    account
                        .named
                        .username
                        .as_deref()
                        .is_some_and(|name| name.to_lowercase().starts_with(&typed))
                })
                .take(limit)
                .cloned()
                .collect()
        })
    }

    // Not among what was asked: it reads files alone.
    fn list_kept(&self, owner: Named, side: Side) -> Answer<Option<Listed>> {
        let (answer, answered) = oneshot::channel();
        let backend = self.clone();
        let send = move || {
            let kept = backend.state().kept_lists.get(&(owner.pk, side)).cloned();
            let _ = answer.send(kept);
        };
        let mut state = self.state();
        if state.holding_kept {
            state.held.push(Box::new(send));
        } else {
            drop(state);
            send();
        }
        answered
    }

    fn pictures(
        &self,
        wanted: Vec<(Pk, String)>,
        came: mpsc::UnboundedSender<(Pk, PathBuf, bool)>,
        stop: CancelToken,
    ) -> Answer<()> {
        let rows = wanted.iter().map(|(pk, _)| *pk).collect();
        self.answer(Asked::Pictures(rows), move |state| {
            for (pk, _) in wanted.into_iter().take(MOST_PICTURES) {
                if stop.is_canceled() {
                    return;
                }
                if let Some(picture) = state.pictures.get(&pk)
                    && came.send((pk, picture.clone(), true)).is_err()
                {
                    return;
                }
            }
        })
    }

    // Not among what was asked: it reads files alone.
    fn tiles_kept(&self, who: Named, tab: Tab) -> Answer<Option<Tiles>> {
        answered(self.state().kept_tiles.get(&(who.pk, tab)).cloned())
    }

    fn full_picture(&self, who: Named) -> Answer<Option<PathBuf>> {
        self.answer(Asked::FullPicture(who.pk), move |state| {
            state
                .accounts
                .iter()
                .find(|account| account.named.pk == who.pk)
                .and_then(|account| account.picture.clone())
        })
    }

    fn picture_bytes(&self, who: Named) -> Answer<Option<Vec<u8>>> {
        self.answer(Asked::PictureBytes(who.pk), |_| {
            Some(b"\x89PNG invented".to_vec())
        })
    }

    fn save_picture(&self, who: Named, folder: PathBuf) -> Answer<Option<PathBuf>> {
        let name = format!("{}.jpg", who.username.as_deref().unwrap_or("picture"));
        self.answer(Asked::SavePicture(who.pk), move |_| Some(folder.join(name)))
    }

    fn list(
        &self,
        owner: Named,
        side: Side,
        walked: watch::Sender<Walked>,
        stop: CancelToken,
    ) -> Answer<Result<Listed, Unread>> {
        let all = {
            let mut state = self.state();
            state.list_stop = Some(stop.clone());
            people(state.list_size)
        };
        let expected = Some(all.len() as u64);
        // The first page at once; the rest, and the end, when the answer is
        // let go.
        let first: Vec<Person> = all.iter().take(12).cloned().collect();
        let _ = walked.send(Walked {
            people: first,
            expected,
        });
        self.answer(Asked::List(owner.pk, side), move |state| {
            if state.private == Some(owner.pk) {
                return Err(Unread::Hidden);
            }
            let whole = !stop.is_canceled();
            let _ = walked.send(Walked {
                people: all.clone(),
                expected,
            });
            if whole {
                state.kept_lists.insert((owner.pk, side), kept(all.clone()));
            }
            Ok(Listed {
                people: all,
                whole,
                taken_at: SCANNED_AT,
                limited: None,
            })
        })
    }

    fn check_for_update(&self) -> Answer<Update> {
        {
            let mut state = self.state();
            if let Some(stalled) = &mut state.stalled {
                let (answer, answered) = oneshot::channel();
                stalled.push(answer);
                state.asked.push(Asked::CheckForUpdate);
                return answered;
            }
        }
        self.answer(Asked::CheckForUpdate, |state| state.update)
    }

    fn fetch_update(&self, progress: watch::Sender<Option<u8>>) -> Answer<bool> {
        self.answer(Asked::FetchUpdate, move |state| {
            for percent in &state.fetch.0 {
                let _ = progress.send(*percent);
            }
            state.fetch.1
        })
    }

    fn detailed_until(&self) -> Option<Epoch> {
        self.state().detailed_until
    }

    fn set_detailed(&self, on: bool) {
        let mut state = self.state();
        state.asked.push(Asked::SetDetailed(on));
        state.detailed_until = on.then(|| Epoch::new(snob_core::clock::now().get() + 24 * 60 * 60));
    }

    fn logs_dir(&self) -> PathBuf {
        PathBuf::from("logs")
    }

    fn diagnostic_report(&self) -> Answer<String> {
        self.answer(Asked::DiagnosticReport, |_| {
            "snob desktop: diagnostic report\n(a scripted one)\n".to_string()
        })
    }

    fn crash_shown(&self) {
        let mut state = self.state();
        state.asked.push(Asked::CrashShown);
        state.crash = None;
    }

    fn automations(&self) -> Answer<Vec<Automation>> {
        self.answer(Asked::Automations, |state| state.automations.clone())
    }

    fn automation_problems(&self, automation: Automation) -> Answer<Vec<Problem>> {
        answered(automation.problems())
    }

    fn save_automation(&self, automation: Automation) -> Answer<Result<(), String>> {
        self.answer(Asked::SaveAutomation(automation.clone()), move |state| {
            if let Some(why) = &state.save_fails {
                return Err(why.clone());
            }
            match state
                .automations
                .iter_mut()
                .find(|kept| kept.id == automation.id)
            {
                Some(kept) => *kept = automation,
                None => state.automations.push(automation),
            }
            Ok(())
        })
    }

    fn remove_automation(&self, id: String) -> Answer<bool> {
        self.answer(Asked::RemoveAutomation(id.clone()), move |state| {
            let before = state.automations.len();
            state.automations.retain(|kept| kept.id != id);
            before != state.automations.len()
        })
    }

    fn new_automation_id(&self) -> Answer<String> {
        self.answer(Asked::NewAutomationId, |state| {
            state.ids_made += 1;
            format!("{:08x}", 0xa0_0000 + state.ids_made)
        })
    }

    fn automation_runs(&self, id: String) -> Answer<Vec<Run>> {
        self.answer(Asked::AutomationRuns(id.clone()), move |state| {
            state
                .runs
                .iter()
                .filter(|run| run.automation == id)
                .cloned()
                .collect()
        })
    }

    fn next_automation_run(&self, _: Automation) -> Answer<Next> {
        answered(self.state().next_run)
    }

    fn run_automation(&self, id: String) -> Answer<Result<(), String>> {
        self.answer(Asked::RunAutomation(id), |state| {
            let started = std::mem::take(&mut state.started_runs);
            state.runs.splice(0..0, started);
            Ok(())
        })
    }

    fn scan_cost(&self, owner: Named) -> Answer<Result<Cost, Unread>> {
        self.answer(Asked::ScanCost(owner.pk), move |state| {
            Ok(state
                .scan_costs
                .get(&owner.pk)
                .cloned()
                .unwrap_or_else(default_cost))
        })
    }

    fn start_scan(&self, owner: Named) -> Answer<Result<Scanning, NotStarted>> {
        self.answer(Asked::StartScan(owner.pk), move |state| {
            if let Some(why) = state.start_fails.clone() {
                return Err(why);
            }
            if state.private == Some(owner.pk) {
                return Err(NotStarted::Hidden);
            }
            let viewer = state.viewer();
            state.scans_made += 1;
            let scanning = Scanning {
                id: job_id(state.scans_made),
                viewer,
                owner,
                ends_with_the_app: state.scan_ends_with_the_app,
            };
            state.going = Going::Scan(scanning.clone());
            Ok(scanning)
        })
    }

    fn scan_going(&self) -> Answer<Going> {
        self.answer(Asked::ScanGoing, |state| state.going.clone())
    }

    fn scan_progress(&self, scan: Scanning) -> Answer<Result<Option<ScanProgress>, Unread>> {
        let id = scan.id.clone();
        self.answer(Asked::ScanProgress(id), move |state| {
            if state.scan_reads_failing > 0 {
                state.scan_reads_failing -= 1;
                return Err(Unread::Failed("scan_unread".into()));
            }
            let going = matches!(&state.going, Going::Scan(now) if now.id == scan.id);
            let mut step = state
                .scan_steps
                .get(&scan.owner.pk)
                .and_then(|steps| steps.first().cloned())
                .unwrap_or_else(|| ScanProgress {
                    reading: Some(Side::Followers),
                    ..ScanProgress::default()
                });
            if state.stopped_scans.contains(&scan.id) {
                step = ScanProgress {
                    reading: None,
                    resting_until: None,
                    day_until: None,
                    ended: Some(ScanEnd::Stopped),
                    ..step
                };
            }
            if !going && step.ended.is_none() {
                // Its job is gone, and nothing says how it ended.
                return Ok(None);
            }
            if let Some(end) = &step.ended {
                if going {
                    state.going = Going::Nothing;
                }
                if *end == ScanEnd::Whole && !state.kept_scans.contains_key(&scan.owner.pk) {
                    let tally = tally_of_size(state.list_size as u64);
                    state.kept_scans.insert(
                        scan.owner.pk,
                        KeptScan {
                            tally,
                            mutuals: Mutuals::Nothing,
                            crossable: Crossable::Yes,
                            unfinished: None,
                        },
                    );
                }
            }
            Ok(Some(step))
        })
    }

    fn stop_scan(&self, scan: Scanning) -> Answer<bool> {
        let id = scan.id.clone();
        self.answer(Asked::StopScan(id), move |state| {
            if !matches!(&state.going, Going::Scan(now) if now.id == scan.id) {
                return false;
            }
            state.stopped_scans.push(scan.id);
            true
        })
    }

    fn scan_kept(&self, owner: Named) -> Answer<Option<Scan>> {
        self.answer(Asked::ScanKept(owner.pk), move |state| {
            state.kept_scans.get(&owner.pk).map(scan_of)
        })
    }

    fn scan_set(
        &self,
        owner: Named,
        set: ScanSet,
        narrow: Option<Narrow>,
    ) -> Answer<Option<Listed>> {
        self.answer(Asked::ScanSet(owner.pk, set, narrow), move |state| {
            let stored = state.kept_scans.get(&owner.pk)?;
            if stored.crossable != Crossable::Yes {
                return None;
            }
            let people = scripted_sets(&stored.tally)
                .remove(&set)
                .unwrap_or_default()
                .into_iter()
                .filter(|person| keeps(narrow, person))
                .collect();
            Some(kept(people))
        })
    }

    fn has_snob(&self) -> bool {
        self.state().start_fails != Some(NotStarted::NoSnob)
    }

    fn scans(&self) -> Answer<Vec<ScanRow>> {
        self.answer(Asked::Scans, |state| {
            if let Some(rows) = &state.scan_rows {
                return rows.clone();
            }
            let viewer = state.viewer();
            let mut rows: Vec<ScanRow> = state
                .kept_scans
                .iter()
                .map(|(pk, kept)| {
                    let scan = scan_of(kept);
                    ScanRow {
                        owner: Named {
                            pk: *pk,
                            username: scripted_name(*pk, &state.accounts),
                        },
                        own: *pk == viewer,
                        taken_at: Some(scan.taken_at),
                        counts: scan.tally(None).map(|tally| Tally {
                            followed_by: None,
                            ..*tally
                        }),
                        changes: None,
                        apart: kept.crossable == Crossable::Apart,
                        missing: match kept.crossable {
                            Crossable::Missing(side) => Some(side),
                            _ => None,
                        },
                        unfinished: kept.unfinished.is_some(),
                    }
                })
                .collect();
            rows.sort_by_key(|row| (!row.own, row.owner.pk));
            rows
        })
    }

    fn reels(&self) -> Arc<dyn super::reels::Reels> {
        Arc::clone(&self.state().reels) as Arc<dyn super::reels::Reels>
    }
}

/// The name an invented account goes by: one signed in here says its own,
/// `someone` is 9001, and a list's people are `user<n>` from 1000.
fn scripted_name(pk: Pk, accounts: &[Account]) -> Option<String> {
    if let Some(account) = accounts.iter().find(|account| account.named.pk == pk) {
        return account.named.username.clone();
    }
    match pk.get() {
        9001 => Some("someone".to_string()),
        n if n >= 1000 => Some(format!("user{}", n - 1000)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_engine::runtime::login::Failure;

    #[test]
    fn it_answers_what_it_was_told_to_and_remembers_what_it_was_asked() {
        let backend = Scripted::with(Vec::new());
        assert_eq!(backend.load().blocking_recv().unwrap().found, Found::Nobody);

        backend.script(|script| {
            script.sign_in(SignIn::Failed {
                why: Failure::Rejected,
                id: "7K2Q-9FMX".into(),
                until: None,
            });
        });
        let failed = backend
            .sign_in_with(Secret::new("not the one".to_string()), None)
            .blocking_recv()
            .unwrap();
        assert!(matches!(failed, SignIn::Failed { .. }));

        backend.script(|script| {
            script.sign_in(SignIn::Done(account(42, "me", true)));
        });
        let done = backend
            .sign_in_with(Secret::new("42%3AAbCdEfGhIjKl%3A20".to_string()), None)
            .blocking_recv()
            .unwrap();
        assert_eq!(done, SignIn::Done(account(42, "me", true)));
        assert_eq!(
            backend.load().blocking_recv().unwrap().found,
            Found::SignedIn(account(42, "me", true).named)
        );

        assert_eq!(
            backend.asked(),
            [
                Asked::Load,
                Asked::SignInWith { expected: false },
                Asked::SignInWith { expected: true },
                Asked::Load,
            ]
        );
    }

    #[test]
    fn an_answer_held_arrives_only_once_it_is_let_go() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.hold();
        let mut answer = backend.check_for_update();
        assert!(answer.try_recv().is_err(), "still held");
        backend.release();
        assert_eq!(answer.try_recv().unwrap(), Update::None);
    }

    #[test]
    fn a_window_login_stopped_ends_as_given_up() {
        let backend = Scripted::with(Vec::new());
        backend.hold();
        let stop = CancelToken::default();
        let mut answer = backend.sign_in_in_a_window(None, stop.clone());
        stop.cancel();
        assert!(backend.window_was_stopped());
        backend.release();
        assert_eq!(answer.try_recv().unwrap(), SignIn::GaveUp);
    }

    fn someone() -> Named {
        Named {
            pk: 9001.into(),
            username: Some("someone".into()),
        }
    }

    fn more(backend: &Scripted, after: Cursor) -> Result<Tiles, Unread> {
        let (resting, _) = watch::channel(None);
        backend
            .more_tiles(
                someone(),
                Tab::Posts,
                after,
                resting,
                CancelToken::default(),
            )
            .blocking_recv()
            .unwrap()
    }

    #[test]
    fn a_scripted_scan_s_sets_hold_its_crossings_and_its_counts() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.script(|script| {
            script.scanned(
                9001,
                Tally {
                    followers: 0,
                    following: 0,
                    friends: 4,
                    fans: 7,
                    unfollowers: 3,
                    followed_by: Some(2),
                },
            );
        });
        let kept = backend
            .scan_kept(someone())
            .blocking_recv()
            .unwrap()
            .unwrap();
        let all = *kept.tally(None).unwrap();
        assert_eq!((all.followers, all.following), (11, 7));
        assert_eq!(kept.followed_by, Mutuals::Shown);
        let set = |set, narrow| {
            backend
                .scan_set(someone(), set, narrow)
                .blocking_recv()
                .unwrap()
                .unwrap()
                .people
        };
        let (followers, following) = (set(ScanSet::Followers, None), set(ScanSet::Following, None));
        for fan in set(ScanSet::Fans, None) {
            assert!(followers.contains(&fan) && !following.contains(&fan));
        }
        assert_eq!(set(ScanSet::Fans, None).len(), 7);
        assert_eq!(set(ScanSet::FollowedBy, None).len(), 2);
        let private = set(ScanSet::Followers, Some(Narrow::Private));
        assert_eq!(
            private.len() as u64,
            kept.tally(Some(Narrow::Private)).unwrap().followers,
            "a subfilter's rows are as many as its count"
        );
        assert!(private.iter().all(|person| person.is_private));
        assert!(backend.has_snob());
        backend.script(|script| {
            script.no_snob();
        });
        assert!(!backend.has_snob());
        assert_eq!(
            backend.start_scan(someone()).blocking_recv().unwrap(),
            Err(NotStarted::NoSnob)
        );
    }

    #[test]
    fn a_scripted_scan_goes_a_step_a_release_and_a_stop_ends_it_where_it_was() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        let step = |read| ScanProgress {
            reading: Some(Side::Followers),
            read,
            of: Some(30),
            ..ScanProgress::default()
        };
        backend.script(|script| {
            script.scan_goes(9001, vec![step(0), step(12)]);
        });
        let started = backend
            .start_scan(someone())
            .blocking_recv()
            .unwrap()
            .unwrap();
        assert_eq!(started.viewer, Pk::new(42));
        assert_eq!(
            backend.scan_going().blocking_recv().unwrap(),
            Going::Scan(started.clone())
        );
        let progress = || {
            backend
                .scan_progress(started.clone())
                .blocking_recv()
                .unwrap()
                .unwrap()
        };
        assert_eq!(progress(), Some(step(0)));
        backend.release();
        assert_eq!(progress(), Some(step(12)));

        assert!(backend.stop_scan(started.clone()).blocking_recv().unwrap());
        let stopped = progress().expect("its end is said");
        assert_eq!(stopped.ended, Some(ScanEnd::Stopped));
        assert_eq!((stopped.reading, stopped.read), (None, 12), "where it was");
        assert_eq!(
            backend.scan_going().blocking_recv().unwrap(),
            Going::Nothing
        );
        assert!(!backend.stop_scan(started).blocking_recv().unwrap(), "over");

        let next = backend
            .start_scan(someone())
            .blocking_recv()
            .unwrap()
            .unwrap();
        assert_eq!(
            backend.scan_progress(next).blocking_recv().unwrap(),
            Ok(Some(step(12))),
            "the next goes on as scripted"
        );
    }

    #[test]
    fn a_first_page_hands_out_no_cursor_unless_a_test_says_there_are_more() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        let first = backend
            .tiles(someone(), Tab::Posts)
            .blocking_recv()
            .unwrap();
        assert_eq!(first.unwrap().next, None);
    }

    #[test]
    fn pages_past_the_first_come_from_each_cursor_and_a_failed_one_keeps_it() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.script(|script| {
            script.more_pages(2).more_fails(1);
        });
        let first = backend
            .tiles(someone(), Tab::Posts)
            .blocking_recv()
            .unwrap();
        let after = first.unwrap().next.expect("a second page");

        assert!(more(&backend, after).is_err(), "the page fails once");
        let second = more(&backend, after).expect("asked again from the same place");
        assert_eq!(second.tiles[0].code, "C12invented");
        let third = more(&backend, second.next.expect("a third page")).unwrap();
        assert_eq!(third.tiles[11].code, "C35invented");
        assert_eq!(third.next, None, "the tab has ended");
        assert!(more(&backend, after).is_err(), "a cursor is spent once");

        let pages: Vec<u32> = backend
            .asked()
            .into_iter()
            .filter_map(|asked| match asked {
                Asked::MoreTiles(_, _, page) => Some(page),
                _ => None,
            })
            .collect();
        assert_eq!(pages, [2, 2, 3, 0]);
    }

    #[test]
    fn a_list_read_whole_is_kept_and_answered_with_nothing_asked() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        let me = account(42, "me", true).named;
        assert_eq!(
            backend
                .list_kept(me.clone(), Side::Followers)
                .blocking_recv()
                .unwrap(),
            None
        );
        let (walked, _) = watch::channel(Walked::default());
        let read = backend
            .list(me.clone(), Side::Followers, walked, CancelToken::default())
            .blocking_recv()
            .unwrap()
            .unwrap();
        let asked = backend.asked();

        let kept = backend
            .list_kept(me, Side::Followers)
            .blocking_recv()
            .unwrap()
            .expect("kept");
        assert_eq!(kept.people, read.people);
        assert_eq!(kept.taken_at, read.taken_at);
        assert_eq!(backend.asked(), asked, "nothing more was asked");
    }

    #[test]
    fn known_accounts_are_the_ones_whose_name_begins_with_what_was_typed() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.script(|script| {
            script.known(vec![
                account(1, "anna", false),
                account(2, "Annabel", false),
                account(3, "bob", false),
            ]);
        });
        let named = |typed: &str, limit: usize| -> Vec<String> {
            backend
                .known_accounts(typed.to_string(), limit)
                .blocking_recv()
                .unwrap()
                .into_iter()
                .filter_map(|account| account.named.username)
                .collect()
        };
        assert_eq!(named("@ann", 6), ["anna", "Annabel"]);
        assert_eq!(named("ANN", 1), ["anna"]);
        assert!(named("", 6).is_empty());
    }

    #[test]
    fn signing_out_and_switching_keep_one_account_in_use() {
        let backend = Scripted::with(vec![
            account(42, "me", true),
            account(9001, "someone", false),
        ]);
        let switched = backend.switch_to(9001.into()).blocking_recv().unwrap();
        assert_eq!(switched[0], account(9001, "someone", true));
        assert!(!switched[1].active);

        let left = backend.sign_out(9001.into()).blocking_recv().unwrap();
        assert_eq!(left, [account(42, "me", true)]);
    }
}
