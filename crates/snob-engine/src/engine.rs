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

pub struct EngineConfig {
    pub paths: AppPaths,
    pub secrets: SecretStore,
    pub trust: Trust,
    pub helper: Option<Helper>,
    pub find_helper: Option<FindHelper>,
    pub transport: Transport,
    pub layout: Layout,
    pub attended: bool,
    pub limits: OpenConfig,
    pub writes_a_day: u32,
    pub notices: Arc<dyn Notices>,
    pub stop: CancelToken,
    pub process: Process,
    pub host: HostKind,
}

pub type FindHelper = Arc<dyn Fn() -> Option<Helper> + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostKind {
    #[default]
    Other,
    DesktopApp,
}

impl EngineConfig {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Helper {
    pub program: PathBuf,
    pub globals: Vec<OsString>,
    pub owner_globals: Vec<OsString>,
}

impl Helper {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Owner,
    InProcess,
    PlainHttp,
    Nothing,
}

impl Transport {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Settle,
    LeaveAsIs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    Active,
    ActiveIfChosen,
    Named(String),
    Pk(Pk),
    Nobody,
}

impl Who {
    pub fn given(name: Option<&str>) -> Self {
        match name.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => Self::Named(name.to_string()),
            None => Self::Active,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenHeld {
    Refuse,
    Serve,
    Answer,
}

pub struct Opened {
    pub engine: Engine,
    pub settled: Option<Settled>,
}

#[derive(Clone)]
pub struct Engine(Arc<Inner>);

struct Inner {
    paths: AppPaths,
    secrets: SecretStore,
    helper: OnceLock<Helper>,
    find_helper: Option<FindHelper>,
    wants_the_owner: bool,
    transport: Transport,
    limits: OpenConfig,
    writes_a_day: u32,
    stop: CancelToken,
    kept: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    flags: Mutex<Flags>,
    host: HostKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Opening {
    config: PathBuf,
    data: PathBuf,
    trust: Trust,
    helper: Option<Helper>,
    transport: Transport,
}

static OPENED: OnceLock<Opening> = OnceLock::new();

const OPENS_TWICE: bool = cfg!(any(test, feature = "testing"));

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

fn set_the_process(
    paths: &AppPaths,
    stop: CancelToken,
    helper: Option<&Helper>,
    transport: Transport,
    notices: Arc<dyn Notices>,
    attended: bool,
) {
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
    if transport != Transport::Nothing {
        crate::browser::owner::attended(attended);
    }
}

impl Engine {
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
                if let Err(already) = crate::foundations::tls::use_trust(trust.clone())
                    && already != trust
                {
                    anyhow::bail!("the trust store was already decided for this run");
                }
                match OPENED.set(opening.clone()) {
                    Ok(()) => true,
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

    pub async fn close(&self) {
        crate::browser::owner::finish(&self.0.secrets, &self.0.paths).await;
        self.0.stop.cancel();
    }

    pub fn paths(&self) -> &AppPaths {
        &self.0.paths
    }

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

    pub fn flags(&self) -> Flags {
        *crate::platform::system::sync::lock(&self.0.flags)
    }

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

    pub fn host(&self) -> HostKind {
        self.0.host
    }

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

    pub fn has_helper(&self) -> bool {
        self.0.helper.get().is_some()
    }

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

    pub fn sends_from_a_browser(&self) -> bool {
        matches!(self.0.transport, Transport::Owner | Transport::InProcess)
    }

    pub fn set_attended(&self, attended: bool) {
        crate::browser::owner::attended(attended);
    }

    pub async fn let_go_of_the_browser(&self, pk: Pk) {
        crate::browser::owner::release(self.paths(), Some(pk)).await;
    }

    pub fn resolve(&self, who: &Who) -> Result<Option<Viewer>, Failure> {
        let registry = || Registry::load(self.paths()).map_err(anyhow::Error::from);
        let found = match who {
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

    pub fn account(&self, who: &Who) -> Result<Account, Failure> {
        let viewer = self
            .resolve(who)?
            .ok_or_else(crate::foundations::sentences::no_session)?;
        Ok(self.account_of(viewer))
    }

    pub(crate) fn account_of(&self, viewer: Viewer) -> Account {
        Account {
            engine: self.clone(),
            paths: self.paths().account(viewer.pk),
            viewer,
        }
    }
}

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

    pub fn held(&self) -> Result<Option<Held>, Failure> {
        let now = snob_core::clock::now_ms();
        let (_, budget) = crate::session::app::standing(&self.paths, now)?;
        Ok(crate::session::app::held_in(&budget, &self.paths, now))
    }

    pub fn begin(&self, front: Front, held: WhenHeld) -> Result<Acting, Failure> {
        self.begin_with(front, held, self.engine.limits())
    }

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
