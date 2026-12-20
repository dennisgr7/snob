use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::store::paths::AppPaths;
use snob_core::Pk;
use snob_ig::client::page::PageError;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Notify, mpsc};

use super::ipc::{self, FromOwner, ToOwner};
use super::socket::{self, Listener};
use crate::browser::headless::{Headless, IDLE, Open};
use crate::platform::system::sync::lock;

#[derive(Debug, Clone, Copy)]
pub struct Linger {
    pub close_when_unused: bool,
    pub tick: Duration,
}

impl Linger {
    pub fn for_people() -> Self {
        Self {
            close_when_unused: false,
            tick: Duration::from_secs(60),
        }
    }

    pub fn for_a_sandbox() -> Self {
        Self {
            close_when_unused: true,
            tick: Duration::from_millis(100),
        }
    }
}

const FIRST_COMMAND: Duration = Duration::from_secs(30);

const HELLO_WITHIN: Duration = Duration::from_secs(10);

fn due(open: &Open, users: usize, linger: &Linger, retiring: bool) -> bool {
    open.idle >= IDLE || (users == 0 && (retiring || open.latched || linger.close_when_unused))
}

fn nap(next: Option<Duration>, first_command_left: Option<Duration>, cap: Duration) -> Duration {
    [next, first_command_left]
        .into_iter()
        .flatten()
        .fold(cap, Duration::min)
}

struct State {
    build: String,
    paths: AppPaths,
    users: std::sync::Mutex<HashMap<Pk, usize>>,
    watched: std::sync::Mutex<HashMap<Pk, usize>>,
    connections: AtomicUsize,
    reached: AtomicBool,
    retiring: AtomicBool,
    changed: Notify,
}

impl State {
    fn users(&self, pk: Pk) -> usize {
        lock(&self.users).get(&pk).copied().unwrap_or(0)
    }
}

pub async fn serve(paths: &AppPaths, linger: Linger) -> anyhow::Result<()> {
    tracing::info!(
        pid = std::process::id(),
        build = %ipc::build(),
        "the owner of the browsers is starting"
    );
    run(paths, linger, ipc::build()).await
}

pub(super) async fn run(paths: &AppPaths, linger: Linger, build: String) -> anyhow::Result<()> {
    run_on(paths, linger, build, crate::browser::headless::local(paths)).await
}

pub(super) async fn run_on(
    paths: &AppPaths,
    linger: Linger,
    build: String,
    engine: Arc<Headless>,
) -> anyhow::Result<()> {
    crate::store::fs_security::create_private_dir(paths.data_dir())?;
    let Some(listener) = socket::bind(paths)? else {
        tracing::info!("another owner of the browsers is running");
        return Ok(());
    };
    tracing::info!(
        pid = std::process::id(),
        "the owner of the browsers is listening"
    );
    crate::browser::headless::launch::told(
        snob_core::telemetry::BrowserEvent::OwnerStarted,
        None,
        None,
    );
    let state = Arc::new(State {
        build,
        paths: paths.clone(),
        users: std::sync::Mutex::new(HashMap::new()),
        watched: std::sync::Mutex::new(HashMap::new()),
        connections: AtomicUsize::new(0),
        reached: AtomicBool::new(false),
        retiring: AtomicBool::new(false),
        changed: Notify::new(),
    });

    let (accepted, mut arrivals) = mpsc::channel(16);
    let mut accepting = Some(tokio::spawn(accept(listener, accepted)));
    let started = Instant::now();
    let mut quit = std::pin::pin!(asked_to_quit());
    let mut hear = engine.hear();
    let mut sleep = linger.tick;
    loop {
        tokio::select! {
            Some(stream) = arrivals.recv() => {
                state.connections.fetch_add(1, Ordering::SeqCst);
                state.reached.store(true, Ordering::SeqCst);
                tokio::spawn(connection(stream, Arc::clone(&engine), Arc::clone(&state), linger));
            }
            () = tokio::time::sleep(sleep) => {}
            () = state.changed.notified() => {}
            _ = hear.recv() => {}
            () = &mut quit => break,
        }
        let retiring = state.retiring.load(Ordering::SeqCst);
        if retiring && let Some(accepting) = accepting.take() {
            accepting.abort();
        }
        let reaped = engine
            .reap(|open| due(open, state.users(open.pk), &linger, retiring))
            .await;
        let connected = state.connections.load(Ordering::SeqCst);
        let reached = state.reached.load(Ordering::SeqCst);
        let settled = reached || started.elapsed() >= FIRST_COMMAND;
        if connected == 0 && reaped.open == 0 && settled {
            break;
        }
        let first_command_left =
            (!reached).then(|| FIRST_COMMAND.saturating_sub(started.elapsed()));
        sleep = nap(reaped.next, first_command_left, linger.tick);
    }
    if let Some(accepting) = accepting.take() {
        accepting.abort();
    }
    engine.release(None).await;
    #[cfg(windows)]
    super::end_of_session::closed();
    tracing::info!("the owner of the browsers is leaving");
    Ok(())
}

async fn accept(mut listener: Listener, accepted: mpsc::Sender<socket::ServerStream>) {
    loop {
        match listener.accept().await {
            Ok(stream) => {
                if accepted.send(stream).await.is_err() {
                    return;
                }
            }
            Err(e) => {
                tracing::debug!(error = %e, "could not accept a command");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn asked_to_quit() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut hangup), Ok(mut interrupt)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
            signal(SignalKind::interrupt()),
        ) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = hangup.recv() => {}
            _ = interrupt.recv() => {}
        }
    }
    #[cfg(windows)]
    match super::end_of_session::listen() {
        Some(ending) => ending.heard().await,
        None => std::future::pending::<()>().await,
    }
    #[cfg(not(any(unix, windows)))]
    std::future::pending::<()>().await
}

async fn connection<S>(stream: S, engine: Arc<Headless>, state: Arc<State>, linger: Linger)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut from, mut to) = tokio::io::split(stream);
    let (outgoing, mut queue) = mpsc::unbounded_channel::<FromOwner>();
    let writer = tokio::spawn(async move {
        while let Some(message) = queue.recv().await {
            let Ok(frame) = ipc::frame(&message) else {
                continue;
            };
            if ipc::write(&mut to, &frame).await.is_err() {
                return;
            }
        }
    });
    let mut hear = engine.hear();
    let tell = outgoing.clone();
    let telling = tokio::spawn(async move {
        loop {
            match hear.recv().await {
                Ok((pk, cause)) => {
                    if tell.send(FromOwner::Heard { pk, cause }).is_err() {
                        return;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });

    let mut used = HashSet::new();
    let mut attended = true;
    let hello = tokio::time::timeout(HELLO_WITHIN, ipc::read::<ToOwner>(&mut from)).await;
    if let Ok(Ok(Some(ToOwner::Hello { .. }))) = hello {
        let _ = outgoing.send(FromOwner::Welcome {
            build: state.build.clone(),
            others: state.connections.load(Ordering::SeqCst).saturating_sub(1),
        });
        serve_commands(
            &mut from,
            &outgoing,
            &engine,
            &state,
            &linger,
            &mut used,
            &mut attended,
        )
        .await;
    }

    leave(&engine, &state, &linger, &mut used, attended).await;
    telling.abort();
    drop(outgoing);
    let _ = writer.await;
    state.connections.fetch_sub(1, Ordering::SeqCst);
    state.changed.notify_one();
}

#[derive(Default)]
struct Reads(Arc<std::sync::Mutex<HashMap<u64, Arc<AtomicBool>>>>);

impl Reads {
    fn given_up(&self, id: u64) {
        if let Some(left) = lock(&self.0).get(&id) {
            left.store(true, Ordering::SeqCst);
        }
    }
}

impl Drop for Reads {
    fn drop(&mut self) {
        for left in lock(&self.0).values() {
            left.store(true, Ordering::SeqCst);
        }
    }
}

async fn serve_commands<R: AsyncRead + Unpin>(
    from: &mut R,
    outgoing: &mpsc::UnboundedSender<FromOwner>,
    engine: &Arc<Headless>,
    state: &Arc<State>,
    linger: &Linger,
    used: &mut HashSet<Pk>,
    attended: &mut bool,
) {
    let reads = Reads::default();
    loop {
        let message = match ipc::read::<ToOwner>(from).await {
            Ok(Some(message)) => message,
            Ok(None) => return,
            Err(e) => {
                tracing::debug!(error = %e, "a command sent something unreadable");
                return;
            }
        };
        match message {
            ToOwner::Hello { .. } => {}
            ToOwner::Ask { id, session, call } => {
                if super::signed_out(&state.paths, &session) {
                    let told = Err(PageError::SignedOutHere);
                    let _ = outgoing.send(FromOwner::Told { id, told });
                    continue;
                }
                uses(engine, state, used, session.ds_user_id, *attended);
                let left = Arc::new(AtomicBool::new(false));
                let read = !call.ask.writes();
                if read {
                    lock(&reads.0).insert(id, Arc::clone(&left));
                }
                let (engine, outgoing) = (Arc::clone(engine), outgoing.clone());
                let waiting = Arc::clone(&reads.0);
                tokio::spawn(async move {
                    let told = engine.ask_unless(&session, *call, &left).await;
                    if read {
                        lock(&waiting).remove(&id);
                    }
                    let told = told.map(Box::new);
                    let _ = outgoing.send(FromOwner::Told { id, told });
                });
            }
            ToOwner::GaveUp { id } => reads.given_up(id),
            ToOwner::Cookies { id, pk, handed } => {
                let (engine, outgoing) = (Arc::clone(engine), outgoing.clone());
                tokio::spawn(async move {
                    let cookies = engine.cookies_of(pk, &handed).await;
                    let _ = outgoing.send(FromOwner::Cookies { id, cookies });
                });
            }
            ToOwner::Leave { id } => {
                leave(engine, state, linger, used, *attended).await;
                let _ = outgoing.send(FromOwner::Done { id });
            }
            ToOwner::Release { id, pk } => {
                let (engine, outgoing, state) =
                    (Arc::clone(engine), outgoing.clone(), Arc::clone(state));
                tokio::spawn(async move {
                    engine.release(pk).await;
                    state.changed.notify_one();
                    let _ = outgoing.send(FromOwner::Done { id });
                });
            }
            ToOwner::Retire => {
                tracing::debug!("asked to leave once the commands connected are done");
                state.retiring.store(true, Ordering::SeqCst);
                state.changed.notify_one();
            }
            ToOwner::Attention { attended: now } => {
                if now != *attended {
                    *attended = now;
                    for pk in used.iter() {
                        watch(state, *pk, now);
                    }
                    for pk in used.iter() {
                        reconsider(engine, state, *pk);
                    }
                }
            }
        }
    }
}

fn uses(engine: &Headless, state: &State, used: &mut HashSet<Pk>, pk: Pk, attended: bool) {
    if used.insert(pk) {
        *lock(&state.users).entry(pk).or_default() += 1;
        if attended {
            watch(state, pk, true);
        }
        reconsider(engine, state, pk);
    }
}

fn watch(state: &State, pk: Pk, more: bool) {
    let mut watched = lock(&state.watched);
    let count = watched.entry(pk).or_default();
    *count = if more {
        *count + 1
    } else {
        count.saturating_sub(1)
    };
}

fn reconsider(engine: &Headless, state: &State, pk: Pk) {
    let (this, any) = {
        let watched = lock(&state.watched);
        (
            watched.get(&pk).copied().unwrap_or(0) > 0,
            watched.values().any(|n| *n > 0),
        )
    };
    engine.attend(pk, this);
    crate::platform::system::power::qos::own(
        crate::platform::system::power::qos::Mode::for_attention(any),
    );
}

async fn leave(
    engine: &Headless,
    state: &State,
    linger: &Linger,
    used: &mut HashSet<Pk>,
    attended: bool,
) {
    for pk in used.drain() {
        if attended {
            watch(state, pk, false);
        }
        let remaining = {
            let mut users = lock(&state.users);
            let count = users.entry(pk).or_default();
            *count = count.saturating_sub(1);
            *count
        };
        if remaining == 0 && linger.close_when_unused {
            engine.release(Some(pk)).await;
        }
        reconsider(engine, state, pk);
    }
    state.changed.notify_one();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(idle: u64, latched: bool) -> Open {
        Open {
            pk: Pk::new(42),
            idle: Duration::from_secs(idle),
            latched,
        }
    }

    #[test]
    fn a_browser_in_use_is_kept_until_it_idles() {
        let people = Linger::for_people();
        assert!(!due(&open(10, false), 1, &people, false));
        assert!(
            !due(&open(10, false), 0, &people, false),
            "kept for the next command"
        );
        assert!(due(&open(5 * 60, false), 0, &people, false));
        assert!(
            due(&open(5 * 60, false), 2, &people, false),
            "an open view does not hold a browser for ever"
        );
    }

    #[test]
    fn a_browser_pushed_back_on_goes_when_its_commands_have() {
        let people = Linger::for_people();
        assert!(
            !due(&open(0, true), 1, &people, false),
            "not under a command that has yet to hear why"
        );
        assert!(due(&open(0, true), 0, &people, false));
    }

    #[test]
    fn a_sandbox_closes_what_nobody_uses() {
        let sandbox = Linger::for_a_sandbox();
        assert!(due(&open(0, false), 0, &sandbox, false));
        assert!(!due(&open(0, false), 1, &sandbox, false));
    }

    fn state() -> State {
        State {
            build: "test".to_string(),
            paths: AppPaths::rooted_at("/nowhere"),
            users: std::sync::Mutex::new(HashMap::new()),
            watched: std::sync::Mutex::new(HashMap::new()),
            connections: AtomicUsize::new(0),
            reached: AtomicBool::new(false),
            retiring: AtomicBool::new(false),
            changed: Notify::new(),
        }
    }

    #[tokio::test]
    async fn a_browser_is_efficient_while_nobody_waits_on_it() {
        use crate::platform::system::power::qos::Mode;

        let tmp = tempfile::tempdir().unwrap();
        let engine = Headless::apart(&AppPaths::rooted_at(tmp.path()));
        let state = state();
        let people = Linger::for_people();
        let pk = Pk::new(42);

        let (mut script, mut person) = (HashSet::new(), HashSet::new());
        uses(&engine, &state, &mut script, pk, false);
        assert_eq!(engine.mode_of(pk), Mode::Eco, "a script waits on nobody");

        uses(&engine, &state, &mut person, pk, true);
        assert_eq!(
            engine.mode_of(pk),
            Mode::Normal,
            "a person at a terminal does"
        );

        leave(&engine, &state, &people, &mut person, true).await;
        assert_eq!(engine.mode_of(pk), Mode::Eco, "the person is gone");

        leave(&engine, &state, &people, &mut script, false).await;
        assert_eq!(engine.mode_of(pk), Mode::Eco, "lingering for nobody");
        assert_eq!(state.watched.lock().unwrap().get(&pk).copied(), Some(0));
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_says_nothing_is_not_a_command_for_long() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Headless::apart(&AppPaths::rooted_at(tmp.path()));
        let state = Arc::new(state());
        state.connections.store(1, Ordering::SeqCst);
        let (_silent, served) = tokio::io::duplex(64);

        let started = tokio::time::Instant::now();
        connection(served, engine, Arc::clone(&state), Linger::for_people()).await;
        assert_eq!(started.elapsed(), HELLO_WITHIN);
        assert_eq!(state.connections.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_owner_sleeps_until_the_first_thing_due() {
        let cap = Duration::from_secs(60);
        let secs = Duration::from_secs;
        assert_eq!(nap(None, None, cap), cap, "nothing open, already reached");
        assert_eq!(nap(Some(secs(240)), None, cap), cap);
        assert_eq!(nap(Some(secs(7)), None, cap), secs(7));
        assert_eq!(nap(None, Some(secs(12)), cap), secs(12));
        assert_eq!(nap(Some(secs(30)), Some(secs(12)), cap), secs(12));
        assert_eq!(nap(Some(Duration::ZERO), None, cap), Duration::ZERO);
    }

    #[test]
    fn a_retiring_owner_keeps_only_what_a_connected_command_uses() {
        let people = Linger::for_people();
        assert!(due(&open(0, false), 0, &people, true));
        assert!(
            !due(&open(0, false), 1, &people, true),
            "not under a command of the old build still using it"
        );
    }
}
