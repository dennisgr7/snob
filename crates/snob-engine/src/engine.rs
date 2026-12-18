//! The engine of one data directory, opened once per process. **The only code
//! that sets the process-wide state** (trust, the helper binary, where requests
//! leave from, the layout, attended, where notices go, the root stop, and the
//! recorder of what the process does, when the host has not begun it).

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use snob_core::Pk;
use snob_core::flags::Flags;
use snob_ig::pace::CancelToken;

use crate::foundations::exit::{ExitError, Failure};
use crate::foundations::facts::{Held, Viewer};
use crate::foundations::host::{Front, Notices};
use crate::foundations::tls::Trust;
use crate::local::layout::Settled;
use crate::session::account::{Registry, Unresolved};
use crate::session::app::{Acting, OpenConfig};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::secrets::SecretStore;
use snob_core::outcome::Outcome;
use snob_core::telemetry::Process;

/// What a host opens the engine with.
pub struct EngineConfig {
    pub paths: AppPaths,
    /// With `.with_service(..)` in a sandbox.
    pub secrets: SecretStore,
    /// What every Instagram client trusts; the platform's roots by default.
    pub trust: Trust,
    /// The binary the engine starts for its own processes: the browsers'
    /// owner (`__browser-owner`), a scan's job (`__job start`), its
    /// supervisor (`__job run`), an automation's run (`watch once
    /// --automation`), the update fetch (`__update fetch`). `None`: every
    /// start is refused (`no_helper`), never the host started in its place.
    pub helper: Option<Helper>,
    /// Where the host looks for its helper again, when it opened with none
    /// and the binary may be put in place while it runs (the app, started
    /// before the `snob` beside it was there). Asked by a start that finds
    /// none ([`Engine::helper_needed`]) and by the host
    /// ([`Engine::look_for_the_helper`]), never on the way of a request.
    pub find_helper: Option<FindHelper>,
    pub transport: Transport,
    pub layout: Layout,
    /// Somebody waits on this host now, for the pace its browsers run at.
    pub attended: bool,
    /// This host's `max_wait` and `spend_alone`, for every account it opens.
    pub limits: OpenConfig,
    /// The day's cap on an agent's writes (`mcp_acts::WRITES_A_DAY` by
    /// default): the one place the cap lives across checks ahead and act
    /// recording.
    pub writes_a_day: u32,
    /// Where notices said outside any call go.
    pub notices: Arc<dyn Notices>,
    /// The host's root stop. **The engine installs no signal handler**:
    /// every call's cancel is a child of this, and so is what the engine
    /// runs outside any call (`interrupt::root`). A host that installed the
    /// Ctrl+C handler itself hands in its token. **Canceling it is giving up
    /// what runs**: a host leaving in order calls [`Engine::close`] first,
    /// which cancels it after the browsers' cookies are kept.
    pub stop: CancelToken,
    /// What this process is, for what it records of its own use
    /// (`telemetry::begin`, which the first of a host's start and this open
    /// calls). `other`/`embedded` by default: a host with no word of its own.
    pub process: Process,
    /// Who opened it: the desktop app alone may tell Instagram what its
    /// person looked at (`crate::looked`). [`HostKind::Other`] by default.
    pub host: HostKind,
}

/// Where a host looks for its helper: the same answer as
/// [`EngineConfig::helper`] would have been, had the binary been there.
pub type FindHelper = Arc<dyn Fn() -> Option<Helper> + Send + Sync>;

/// Who opened an engine. **Only `apps/desktop/src/backend/engine/mod.rs`
/// writes [`HostKind::DesktopApp`]** (`crates/snob-core/tests/layers.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostKind {
    #[default]
    Other,
    DesktopApp,
}

impl EngineConfig {
    /// `paths` and `secrets`, with nothing to start, every request from a
    /// browser of this process's own, a pending layout settled, nobody
    /// waiting, no limits, notices on standard error and a stop of its own.
    pub fn new(paths: AppPaths, secrets: SecretStore) -> Self {
        Self {
            paths,
            secrets,
            trust: Trust::default(),
            helper: None,
            find_helper: None,
            transport: Transport::InProcess,
            layout: Layout::Settle,
            attended: false,
            limits: OpenConfig::default(),
            writes_a_day: crate::agents::mcp_acts::WRITES_A_DAY,
            notices: crate::foundations::host::stderr_notices(),
            stop: CancelToken::default(),
            process: crate::telemetry::EMBEDDED,
            host: HostKind::Other,
        }
    }
}

/// The binary the engine starts for its own processes, and the flags each
/// takes ahead of its command. **Two sets**, as each front has them today:
/// a job, a supervisor or an automation's run is started with `globals`
/// (`exe::start_with`) and adds its own flags after them, while the owner
/// of the browsers is started with `owner_globals` alone. The command line
/// sets no `globals` (its lines carry its flags already) and starts the
/// owner with its sandbox root and `--verbose`; the MCP server's `globals`
/// are its settings without `--account` and `--max-wait`, and its owner's
/// the sandbox root and `--verbose`; the app gives both its sandbox's
/// flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Helper {
    pub program: PathBuf,
    /// Ahead of every line the engine starts but the owner's. Empty sets
    /// nothing.
    pub globals: Vec<OsString>,
    /// Ahead of `__browser-owner`.
    pub owner_globals: Vec<OsString>,
}

impl Helper {
    /// The running binary, which has the hidden commands itself.
    pub fn this_binary(
        globals: Vec<OsString>,
        owner_globals: Vec<OsString>,
    ) -> std::io::Result<Self> {
        Ok(Self {
            program: std::env::current_exe()?,
            globals,
            owner_globals,
        })
    }
}

/// Where the requests of every client built from now on leave from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// The owner process's browsers (needs a helper; without one, `InProcess`).
    Owner,
    /// A browser of this process's own (`SNOB_NO_OWNER`).
    InProcess,
    /// No browser (`SNOB_NO_BROWSER`).
    PlainHttp,
    /// Nothing installed: a run that sends nothing (a job's dispatch).
    Nothing,
}

impl Transport {
    /// **The one reader of `SNOB_NO_BROWSER` and `SNOB_NO_OWNER`** in a front.
    pub fn from_env() -> Self {
        use crate::platform::system::env::flag;
        if flag("SNOB_NO_BROWSER") {
            Self::PlainHttp
        } else if flag("SNOB_NO_OWNER") {
            Self::InProcess
        } else {
            Self::Owner
        }
    }
}

/// Whether a pending single-account layout is moved under its account at
/// open (`Settle`), or left for the command (`purge`, `import`, `fetch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Settle,
    LeaveAsIs,
}

/// Which account a call acts as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// The account in use here: the active one, else the only one.
    Active,
    /// As [`Who::Active`], but several accounts signed in with none active
    /// is nobody rather than a refusal: for what helps choose one (the
    /// list of the accounts here).
    ActiveIfChosen,
    /// By username or id, as typed; never widened to another.
    Named(String),
    Pk(Pk),
    /// No account, read from no file: what a purge of everything and every
    /// account signed out act as, so a list of accounts that is gone or
    /// damaged never keeps them from running.
    Nobody,
}

impl Who {
    /// The account a front was told to act as: `name` when one was given,
    /// else (absent, empty or blank, as `--account ""` is today) the active
    /// one.
    pub fn given(name: Option<&str>) -> Self {
        match name.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => Self::Named(name.to_string()),
            None => Self::Active,
        }
    }
}

/// What a use case does when its account is in a cooldown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenHeld {
    /// Refused before the account is opened: no browser starts.
    Refuse,
    /// Opened anyway, to serve what is stored with its date.
    Serve,
    /// Opened anyway, to answer how the account stands.
    Answer,
}

/// The engine, opened, and what settling a pending layout did.
pub struct Opened {
    pub engine: Engine,
    pub settled: Option<Settled>,
}

/// The engine of one data directory. Cloned freely: one per process.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

struct Inner {
    paths: AppPaths,
    secrets: SecretStore,
    /// The open's, or the one found since ([`Engine::look_for_the_helper`]).
    helper: OnceLock<Helper>,
    find_helper: Option<FindHelper>,
    /// Whether the host asked for the owner of the browsers, which an open
    /// with no helper answers with browsers of this process's own.
    wants_the_owner: bool,
    transport: Transport,
    limits: OpenConfig,
    writes_a_day: u32,
    stop: CancelToken,
    /// What the use cases keep between this engine's calls, one value of
    /// each type ([`Engine::kept`]).
    kept: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    /// The development flags, as last read ([`Engine::flags`]).
    flags: Mutex<Flags>,
    host: HostKind,
}

/// What an open is held to by the first one in the same process: the
/// directories, the trust, the helper and the transport. The layout and the
/// limits are each open's own; the notices, attended and the root stop are
/// the first open's.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Opening {
    config: PathBuf,
    data: PathBuf,
    trust: Trust,
    helper: Option<Helper>,
    transport: Transport,
}

/// The first open's [`Opening`], recorded once its trust was taken, which
/// every later one is held to.
static OPENED: OnceLock<Opening> = OnceLock::new();

/// Whether a second open with another config is let through, first-wins,
/// rather than refused: in-process test suites open several sandboxes.
const OPENS_TWICE: bool = cfg!(any(test, feature = "testing"));

/// Refuses `opening` when it is not the `first` open's config, outside a
/// `testing` build, which logs it instead.
fn held_to(first: &Opening, opening: &Opening) -> anyhow::Result<()> {
    if first == opening {
        return Ok(());
    }
    if !OPENS_TWICE {
        return Err(ExitError::new(
            Outcome::Error,
            "the engine of this process is already open with another configuration",
        )
        .with_hint("open it once per process, and hand its clones to every caller")
        .with_reason("engine_open")
        .into());
    }
    tracing::debug!(
        first = %first.data.display(),
        second = %opening.data.display(),
        "a second engine opened with another configuration: the first one's \
         process state stands"
    );
    Ok(())
}

/// What the first open sets for the whole process, in the order the
/// command line always has: the root, the helper, the notices, then where
/// requests leave from and attended.
fn set_the_process(
    paths: &AppPaths,
    stop: CancelToken,
    helper: Option<&Helper>,
    transport: Transport,
    notices: Arc<dyn Notices>,
    attended: bool,
) {
    // The host owns its signals: what the engine runs outside a call stops
    // with this, and no handler is installed. The handler's root, installed
    // first (the command line, which hands its token in as `stop`), stays.
    if crate::platform::system::interrupt::adopt(stop).is_err() {
        tracing::debug!(
            "the engine opened under a Ctrl+C handler installed before it: \
             that handler's stop stays the process's root"
        );
    }
    match helper {
        Some(helper) => {
            crate::platform::system::exe::start_as(helper.program.clone());
            if !helper.globals.is_empty() {
                crate::platform::system::exe::start_with(helper.globals.clone());
            }
        }
        None => crate::platform::system::exe::start_nothing(),
    }
    crate::foundations::host::tell_notices_to(notices);
    // Decided here for the whole process: no later `Acting::open` installs a
    // browser of its own (`owner::ensure`), and the environment is not read
    // again for whether a client may send without one.
    let _ = snob_ig::client::page::choose_plain_http(transport == Transport::PlainHttp);
    crate::browser::owner::decided();
    match (transport, helper) {
        (Transport::Owner, Some(helper)) => {
            let start = crate::platform::system::exe::Work::BrowserOwner
                .argv(helper.owner_globals.iter().cloned());
            crate::browser::owner::install(paths, Some(start));
        }
        (Transport::Owner | Transport::InProcess, _) => {
            crate::browser::owner::install(paths, None);
        }
        (Transport::PlainHttp | Transport::Nothing, _) => {}
    }
    // A run that sends nothing has no browser to pace.
    if transport != Transport::Nothing {
        crate::browser::owner::attended(attended);
    }
}

impl Engine {
    /// Adopts the host's stop as the process's root, sets trust, the helper
    /// (or that nothing is started), the notices sink and the transport,
    /// with where requests leave from decided once for every later account,
    /// and attended, then settles a pending layout (quitting an old owner
    /// first). Sends nothing, and **installs no signal handler**.
    ///
    /// **The process's state is the first open's**, set in full before the
    /// layout is settled, so an open whose settle failed leaves it whole and
    /// a retry with the same config only settles again. A later open with
    /// the same config is another handle on that state: it sets nothing for
    /// the process (its notices, attended and stop are not the process's)
    /// and settles its own layout. **One with another config is refused**
    /// (`engine_open`) before anything; in a `testing` build it is let
    /// through, logged, as such a later open.
    pub async fn open(config: EngineConfig) -> anyhow::Result<Opened> {
        let EngineConfig {
            paths,
            secrets,
            trust,
            helper,
            find_helper,
            transport,
            layout,
            attended,
            limits,
            writes_a_day,
            notices,
            stop,
            process,
            host,
        } = config;
        let wants_the_owner = transport == Transport::Owner;
        let opening = Opening {
            config: paths.config_dir().to_path_buf(),
            data: paths.data_dir().to_path_buf(),
            trust: trust.clone(),
            helper: helper.clone(),
            transport,
        };
        let first = match OPENED.get() {
            Some(first) => {
                held_to(first, &opening)?;
                false
            }
            None => {
                // Before anything is recorded or set, and before any client
                // exists: a run cannot change what it trusts halfway through.
                if let Err(already) = crate::foundations::tls::use_trust(trust.clone())
                    && already != trust
                {
                    anyhow::bail!("the trust store was already decided for this run");
                }
                match OPENED.set(opening.clone()) {
                    Ok(()) => true,
                    // Another open came first meanwhile.
                    Err(_) => {
                        held_to(OPENED.get().expect("set"), &opening)?;
                        false
                    }
                }
            }
        };
        let transport = match (transport, &helper) {
            (Transport::Owner, None) => Transport::InProcess,
            (transport, _) => transport,
        };
        if first {
            crate::telemetry::begin(&paths, process);
            set_the_process(
                &paths,
                stop.clone(),
                helper.as_ref(),
                transport,
                notices,
                attended,
            );
        }
        // Before anything reads the layout, with no browser of an older
        // layout's owner still writing into it.
        let settled = match layout {
            Layout::Settle if crate::local::layout::pending(&paths) => {
                crate::browser::owner::quit(&paths).await;
                Some(crate::local::layout::settle(&paths, &secrets)?)
            }
            Layout::Settle | Layout::LeaveAsIs => None,
        };
        let flags = Mutex::new(crate::local::flags::read(&paths));
        Ok(Opened {
            engine: Self(Arc::new(Inner {
                paths,
                secrets,
                helper: helper.map(OnceLock::from).unwrap_or_default(),
                find_helper,
                wants_the_owner,
                transport,
                limits,
                writes_a_day,
                stop,
                kept: Mutex::default(),
                flags,
                host,
            })),
            settled,
        })
    }

    /// Writes back what the browsers kept of each session and leaves them
    /// (`owner::finish`), then cancels this engine's stop.
    ///
    /// **Close before canceling the stop**: once the root is canceled, the
    /// leave takes the requests in flight as given up and keeps none of the
    /// cookies they would rotate. And the stop of the first open is the
    /// process's root: closing that engine stops whatever runs under the
    /// root, every other handle's runs included, and a run opened after it
    /// with no stop of its own is born canceled, so a process closes its
    /// engine once, as it leaves.
    pub async fn close(&self) {
        crate::browser::owner::finish(&self.0.secrets, &self.0.paths).await;
        self.0.stop.cancel();
    }

    pub fn paths(&self) -> &AppPaths {
        &self.0.paths
    }

    /// The one `T` this engine keeps between its calls, made on first use:
    /// a stored scan's pairs last crossed (`cross::Crossings`). The door
    /// holds what the use cases keep without naming it.
    pub(crate) fn kept<T: Any + Default + Send + Sync>(&self) -> Arc<T> {
        let mut kept = crate::platform::system::sync::lock(&self.0.kept);
        if let Some(held) = kept
            .get(&TypeId::of::<T>())
            .and_then(|held| Arc::clone(held).downcast::<T>().ok())
        {
            return held;
        }
        let made = Arc::new(T::default());
        kept.insert(
            TypeId::of::<T>(),
            Arc::clone(&made) as Arc<dyn Any + Send + Sync>,
        );
        made
    }

    pub fn secrets(&self) -> &SecretStore {
        &self.0.secrets
    }

    /// The development flags, as read at the open or last read again: what
    /// a front offers, and how it shows it. A front resolves none itself.
    pub fn flags(&self) -> Flags {
        *crate::platform::system::sync::lock(&self.0.flags)
    }

    /// The flags read again from the file and the environment, as a front
    /// reads its files again when its window is looked at again.
    pub fn read_flags_again(&self) -> Flags {
        let flags = crate::local::flags::read(&self.0.paths);
        *crate::platform::system::sync::lock(&self.0.flags) = flags;
        flags
    }

    pub fn limits(&self) -> OpenConfig {
        self.0.limits.clone()
    }

    pub fn writes_a_day(&self) -> u32 {
        self.0.writes_a_day
    }

    /// Who opened it.
    pub fn host(&self) -> HostKind {
        self.0.host
    }

    /// An engine on `paths` with nothing installed, opened by `host`.
    #[cfg(test)]
    pub(crate) fn hosted_for_test(paths: AppPaths, host: HostKind) -> Self {
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-engine-hosted-{}",
            std::process::id()
        ));
        Engine(Arc::new(Inner {
            paths,
            secrets,
            helper: OnceLock::new(),
            find_helper: None,
            wants_the_owner: false,
            transport: Transport::Nothing,
            limits: OpenConfig::default(),
            writes_a_day: crate::agents::mcp_acts::WRITES_A_DAY,
            stop: CancelToken::default(),
            kept: Mutex::default(),
            flags: Mutex::new(snob_core::flags::Flags::shipped(crate::local::flags::BUILD)),
            host,
        }))
    }

    pub fn stop(&self) -> &CancelToken {
        &self.0.stop
    }

    /// Whether the engine has a binary to start for its own processes: the
    /// open's, or one found since. Reads nothing.
    pub fn has_helper(&self) -> bool {
        self.0.helper.get().is_some()
    }

    /// Asks the host for its helper again when the engine has none
    /// ([`EngineConfig::find_helper`]), and says whether it has one now.
    /// With one already, nothing is asked.
    ///
    /// **One found is the engine's from then on, as if the open had had
    /// it**: every start goes through it, and where the host asked for the
    /// owner of the browsers, requests go through the owner
    /// (`owner::start_the_owner_with`). Called on a tokio runtime, which
    /// closes the browsers this process ran itself meanwhile.
    pub fn look_for_the_helper(&self) -> bool {
        if self.has_helper() {
            return true;
        }
        let Some(found) = self.0.find_helper.as_ref().and_then(|find| find()) else {
            return false;
        };
        if self.0.helper.set(found.clone()).is_err() {
            return true;
        }
        tracing::info!(
            program = %found.program.display(),
            "the binary the engine starts was found after it opened"
        );
        crate::platform::system::exe::found_later(found.program);
        if !found.globals.is_empty() {
            crate::platform::system::exe::start_with(found.globals);
        }
        if self.0.wants_the_owner {
            crate::browser::owner::start_the_owner_with(
                crate::platform::system::exe::Work::BrowserOwner.argv(found.owner_globals),
            );
        }
        true
    }

    /// Refuses `doing` (a scan's job, an automation's run) with reason
    /// `no_helper` when the engine has no binary to start it with, before
    /// anything is made: the refusal every start gives without one. The
    /// host is asked for it again first ([`Self::look_for_the_helper`]).
    pub fn helper_needed(&self, doing: &str) -> Result<(), Failure> {
        if self.look_for_the_helper() {
            return Ok(());
        }
        Err(Failure::of(
            ExitError::new(
                Outcome::Error,
                format!("{doing} runs in a process of its own, and this program starts none"),
            )
            .with_reason("no_helper")
            .into(),
        ))
    }

    /// Whether a request built now leaves from a browser: decided by the
    /// transport the engine was opened with.
    pub fn sends_from_a_browser(&self) -> bool {
        matches!(self.0.transport, Transport::Owner | Transport::InProcess)
    }

    /// Somebody waits on this host now, or nobody does.
    pub fn set_attended(&self, attended: bool) {
        crate::browser::owner::attended(attended);
    }

    /// Closes the browser `pk`'s requests leave from, once the one in flight
    /// on it is answered: what a host that shows one account at a time says
    /// of the account it left, rather than keep a whole browser for
    /// [`crate::browser::headless::IDLE`] with nobody reading through it.
    /// The account's next request, whoever sends it, starts it again.
    pub async fn let_go_of_the_browser(&self, pk: Pk) {
        crate::browser::owner::release(self.paths(), Some(pk)).await;
    }

    /// Which account `who` is, from files only: `None` when nobody is
    /// signed in here (or, for [`Who::ActiveIfChosen`], none is chosen). A
    /// name or a pk not signed in here is `no_such_account`, never another
    /// account, and so is an empty name ([`Who::given`] reads one as the
    /// active account).
    pub fn resolve(&self, who: &Who) -> Result<Option<Viewer>, Failure> {
        let registry = || Registry::load(self.paths()).map_err(anyhow::Error::from);
        let found = match who {
            // Before the list is read: it may be gone or damaged.
            Who::Nobody => return Ok(None),
            Who::Active => crate::session::account::resolve(None, None, &registry()?),
            Who::ActiveIfChosen => {
                match crate::session::account::resolve(None, None, &registry()?) {
                    Err(Unresolved::NoneChosen) => Err(Unresolved::NoAccount),
                    found => found,
                }
            }
            Who::Named(name) => crate::session::account::named(name, &registry()?),
            Who::Pk(pk) => {
                let registry = registry()?;
                if registry.accounts.is_empty() {
                    Err(Unresolved::NoAccount)
                } else {
                    registry
                        .get(*pk)
                        .map(Viewer::from)
                        .ok_or_else(|| Unresolved::Unknown(pk.to_string()))
                }
            }
        };
        match found {
            Ok(viewer) => Ok(Some(viewer)),
            Err(Unresolved::NoAccount) => Ok(None),
            Err(other) => Err(Failure::of(other.into_error())),
        }
    }

    /// One account to act as, resolved once; no session stored here is the
    /// refusal every command gives.
    pub fn account(&self, who: &Who) -> Result<Account, Failure> {
        let viewer = self
            .resolve(who)?
            .ok_or_else(crate::foundations::sentences::no_session)?;
        Ok(self.account_of(viewer))
    }

    /// The account `viewer` resolved to.
    pub(crate) fn account_of(&self, viewer: Viewer) -> Account {
        Account {
            engine: self.clone(),
            paths: self.paths().account(viewer.pk),
            viewer,
        }
    }
}

/// One account the engine can act as.
pub struct Account {
    engine: Engine,
    viewer: Viewer,
    paths: AccountPaths,
}

impl Account {
    pub fn viewer(&self) -> &Viewer {
        &self.viewer
    }

    pub fn paths(&self) -> &AccountPaths {
        &self.paths
    }

    /// From files: until when this account may send nothing.
    pub fn held(&self) -> Result<Option<Held>, Failure> {
        let now = snob_core::clock::now_ms();
        let (_, budget) = crate::session::app::standing(&self.paths, now)?;
        Ok(crate::session::app::held_in(&budget, &self.paths, now))
    }

    /// The account opened for a run, on the engine's secrets and limits.
    /// Under [`WhenHeld::Refuse`] a missing session and then a cooldown are
    /// refused **before the account is opened**, so no browser starts
    /// (`gate`). A front with no cancel of its own gets a child of the
    /// engine's stop, or under the Ctrl+C handler's root that root, as
    /// `Acting::open_with` gives one (`interrupt::run_stop_under`).
    pub fn begin(&self, front: Front, held: WhenHeld) -> Result<Acting, Failure> {
        self.begin_with(front, held, self.engine.limits())
    }

    /// What [`begin`](Self::begin) would refuse under `held`, from files,
    /// with nothing opened: for a front that holds a use case to a
    /// stricter rule than its own (the app walks no list in a cooldown,
    /// where the list itself serves what is stored).
    pub fn refused(&self, held: WhenHeld) -> Result<(), Failure> {
        self.gate(held, crate::store::db::rate_budget::ignoring_cooldowns())
    }

    pub(crate) fn begin_with(
        &self,
        mut front: Front,
        held: WhenHeld,
        config: OpenConfig,
    ) -> Result<Acting, Failure> {
        self.gate(held, crate::store::db::rate_budget::ignoring_cooldowns())?;
        if front.cancel.is_none() {
            front.cancel = Some(crate::platform::system::interrupt::run_stop_under(
                self.engine.stop(),
            ));
        }
        let secrets = self.engine.secrets().session_of(&self.paths);
        Acting::open_with(&secrets, &self.paths, move || front, config)?
            .ok_or_else(|| crate::foundations::sentences::no_session().into())
    }

    /// What [`begin`](Self::begin) refuses under [`WhenHeld::Refuse`], from
    /// files: no session stored here, or one signed out of, first (exit 3,
    /// as `Acting::open_with` refuses them), then a cooldown in
    /// [`REFUSED_IN_A_COOLDOWN`]'s words, **unless `SNOB_IGNORE_COOLDOWN`
    /// is set** (`ignoring_cooldowns`), which the pacer's own check skips
    /// the same way.
    fn gate(&self, held: WhenHeld, ignoring_cooldowns: bool) -> Result<(), Failure> {
        if held != WhenHeld::Refuse {
            return Ok(());
        }
        let secrets = self.engine.secrets().session_of(&self.paths);
        crate::agents::mcp_acts::session_ahead(&secrets, &self.paths)?;
        if ignoring_cooldowns {
            return Ok(());
        }
        match self.held()? {
            Some(held) => {
                Err(crate::foundations::sentences::refuse_held(&held, REFUSED_IN_A_COOLDOWN).into())
            }
            None => Ok(()),
        }
    }
}

/// What [`Account::begin`] says is not done in a cooldown: the words the
/// command line's reads (`profile`, `pfp`, `stories`, `highlights`) say
/// today.
pub(crate) const REFUSED_IN_A_COOLDOWN: &str = "no request can be made";

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn opening_the_engine_settles_an_old_layout() {
        use snob_core::session::{Session, SessionOrigin};
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-engine-layout-{}",
            std::process::id()
        ));
        // The single-account layout: its database and its session file.
        crate::local::layout::testing::write_marker(&paths.data_dir().join("snob.db"), "old");
        let me = paths.account(Pk::new(42));
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        secrets.session_of(&me).save(&session).unwrap();
        std::fs::rename(me.session_file(), paths.data_dir().join("session.json")).unwrap();
        let _ = std::fs::remove_file(me.signed_in());
        let _ = std::fs::remove_file(me.dir().join(".session.json.tmp.lock"));
        let _ = std::fs::remove_dir(me.dir());
        assert!(
            crate::local::layout::pending(&paths),
            "an old layout is laid"
        );

        let Opened { engine, settled } = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths.clone(), secrets.clone())
        })
        .await
        .unwrap();

        assert!(settled.is_some(), "the open said it settled one");
        assert!(!crate::local::layout::pending(&paths));
        assert!(!paths.data_dir().join("snob.db").exists());
        assert_eq!(
            crate::local::layout::testing::read_marker(&me.db_file()).as_deref(),
            Some("old"),
            "the database moved under its account"
        );
        assert_eq!(
            engine
                .resolve(&Who::Active)
                .unwrap()
                .map(|viewer| viewer.pk),
            Some(Pk::new(42))
        );
        assert!(!engine.sends_from_a_browser());
        assert!(!engine.has_helper());
        let _ = secrets.session_of(&me).delete();
    }

    /// An engine on `tmp` with nothing installed, and account 42 signed in
    /// there when `signed_in`.
    fn engine_with_one_account(
        tmp: &std::path::Path,
        name: &str,
        signed_in: bool,
    ) -> (Engine, AccountPaths) {
        use snob_core::session::{Session, SessionOrigin};
        let paths = AppPaths::rooted_at(tmp);
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-engine-{name}-{}",
            std::process::id()
        ));
        let me = paths.account(Pk::new(42));
        if signed_in {
            let session =
                Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste)
                    .unwrap();
            me.admit_session(session.created_at).unwrap();
            secrets.session_of(&me).save(&session).unwrap();
        }
        let engine = Engine(Arc::new(Inner {
            paths,
            secrets,
            helper: OnceLock::new(),
            find_helper: None,
            wants_the_owner: false,
            transport: Transport::Nothing,
            limits: OpenConfig::default(),
            writes_a_day: crate::agents::mcp_acts::WRITES_A_DAY,
            stop: CancelToken::default(),
            kept: Mutex::default(),
            flags: Mutex::new(snob_core::flags::Flags::shipped(crate::local::flags::BUILD)),
            host: HostKind::Other,
        }));
        (engine, me)
    }

    fn me() -> Viewer {
        Viewer {
            pk: Pk::new(42),
            username: Some("me".into()),
        }
    }

    #[test]
    fn a_cooldown_is_refused_ahead_unless_the_escape_hatch_is_set() {
        use snob_core::outcome::Outcome;
        let tmp = tempfile::tempdir().unwrap();
        let (engine, me_paths) = engine_with_one_account(tmp.path(), "hatch", true);
        crate::session::budget::start_cooldown_for_test(
            &me_paths,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        let account = engine.account_of(me());

        let refused = account
            .gate(WhenHeld::Refuse, false)
            .expect_err("a cooldown refuses");
        assert_eq!(refused.kind(), Outcome::RateLimited);
        assert!(
            refused.to_string().ends_with(REFUSED_IN_A_COOLDOWN),
            "{refused}"
        );
        account
            .gate(WhenHeld::Refuse, true)
            .expect("SNOB_IGNORE_COOLDOWN lets it through, as the pacer does");
        account.gate(WhenHeld::Serve, false).unwrap();
        account.gate(WhenHeld::Answer, false).unwrap();
        let _ = engine.secrets().session_of(&me_paths).delete();
    }

    #[test]
    fn no_session_is_said_before_a_cooldown() {
        use snob_core::outcome::Outcome;
        let tmp = tempfile::tempdir().unwrap();
        let (engine, me_paths) = engine_with_one_account(tmp.path(), "no-session", false);
        crate::session::budget::start_cooldown_for_test(
            &me_paths,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();

        let refused = engine
            .account_of(me())
            .gate(WhenHeld::Refuse, false)
            .expect_err("nobody is signed in");
        assert_eq!(refused.kind(), Outcome::NoSession, "{refused}");
    }

    #[test]
    fn an_empty_or_blank_name_is_the_active_account() {
        assert_eq!(Who::given(None), Who::Active);
        assert_eq!(Who::given(Some("")), Who::Active);
        assert_eq!(Who::given(Some("  ")), Who::Active);
        assert_eq!(Who::given(Some(" me ")), Who::Named("me".into()));
    }

    #[tokio::test]
    async fn a_layout_left_as_is_is_not_moved() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-engine-as-is-{}", std::process::id()));
        crate::local::layout::testing::write_marker(&paths.data_dir().join("snob.db"), "old");
        assert!(crate::local::layout::pending(&paths));

        let Opened { settled, .. } = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap();

        assert!(settled.is_none());
        assert!(crate::local::layout::pending(&paths));
    }
}
