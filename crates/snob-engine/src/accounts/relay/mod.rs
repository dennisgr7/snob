//! The login shown in a browser on another machine: `snob login --remote`.
//!
//! **What crosses the tunnel is pictures and input, never the protocol.**

use std::convert::Infallible;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::store::paths::AppPaths;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use snob_core::watch::sign;
use snob_ig::login::BrowserCookies;
use snob_ig::pace::CancelToken;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::browser::cdp::{self, CALL_TIMEOUT, Cdp, Connection, Event};
use crate::foundations::host::{Progress, Wait};
use crate::platform::system::seat::Ssh;

mod http;
mod input;

const PAGE: &str = include_str!("page.html");
const SCRIPT: &str = include_str!("page.js");
const STYLE: &str = include_str!("page.css");

/// The header the event stream and input carry the key in.
const KEY_HEADER: &str = "x-snob-key";

/// How long a frame waits for a page to have sent it before the browser is told
/// it was taken anyway.
const FRAME_PATIENCE: Duration = Duration::from_secs(1);

/// How often an idle event stream says something, so that nothing along the
/// way closes it for silence.
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// How many events the screencast's subscription may fall behind.
const EVENT_ROOM: usize = 64;

/// The JPEG quality of a frame: legible text at a fraction of the size.
const QUALITY: u8 = 70;

/// How long a connection may sit between requests, or take over one, before it
/// is closed.
const IDLE: Duration = Duration::from_secs(60);

/// How many connections are served at once.
const MOST_CONNECTIONS: usize = 64;

/// Where the relay listens, and the tunnel's near end to suggest for it.
pub struct Relay {
    listener: Listener,
    token: String,
    key: String,
    /// The port on the person's machine the instructions name.
    local_port: u16,
}

impl Relay {
    /// Starts listening.
    pub fn bind(paths: &AppPaths) -> Result<Self> {
        let listener = Listener::bind(paths)?;
        let local_port = match &listener {
            Listener::Tcp(tcp) => tcp.local_addr()?.port(),
            // Anything in the dynamic range: the person's machine is unlikely
            // to be using it, and they can change it in the command.
            #[cfg(unix)]
            Listener::Socket { .. } => fastrand::u16(49_152..=65_535),
        };
        Ok(Self {
            listener,
            token: secret()?,
            key: secret()?,
            local_port,
        })
    }

    /// The command to open the tunnel with, on the person's machine.
    pub fn tunnel(&self, ssh: Option<&Ssh>) -> String {
        let far_end = match &self.listener {
            Listener::Tcp(tcp) => format!(
                "127.0.0.1:{}",
                tcp.local_addr().map(|a| a.port()).unwrap_or_default()
            ),
            #[cfg(unix)]
            Listener::Socket { path, .. } => path.display().to_string(),
        };
        tunnel_command(self.local_port, &far_end, ssh)
    }

    /// The link to open once the tunnel is up, with its token.
    pub fn link(&self) -> String {
        format!("http://127.0.0.1:{}/{}", self.local_port, self.token)
    }

    /// The link's path, for a listener that hands the relay everything
    /// under a path of its own ([`Self::door`]): relative, with its token.
    pub fn link_path(&self) -> &str {
        &self.token
    }

    /// Where the relay listens on this computer, for such a listener to
    /// connect to: never an address to hand a person.
    pub fn door(&self) -> Result<Door> {
        Ok(match &self.listener {
            Listener::Tcp(tcp) => Door::Tcp(tcp.local_addr()?),
            #[cfg(unix)]
            Listener::Socket { path, .. } => Door::Socket(path.clone()),
        })
    }

    /// Relays the tab `tab` of `cdp` to whoever opens the link, until the
    /// browser holds an Instagram session, and returns it.
    pub async fn serve(
        self,
        cdp: &Cdp,
        tab: &str,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<BrowserCookies> {
        let Self {
            listener,
            token,
            key,
            ..
        } = self;
        let shared = Arc::new(Shared {
            token,
            spent: AtomicBool::new(false),
            key,
            opened: watch::Sender::new(false),
            frame: watch::Sender::new(None),
            sent: watch::Sender::new(0),
            address: watch::Sender::new(String::new()),
            done: watch::Sender::new(false),
            connection: cdp.connection().clone(),
            tab: tab.to_string(),
        });

        // Connections are taken beside the relaying, and stop with it: the
        // listener stays this function's, so its socket file is gone by the
        // time this returns, however it returns, rather than whenever the
        // runtime gets around to a task it was told to drop.
        tokio::select! {
            relayed = relay(cdp, tab, &shared, cancel, progress) => relayed,
            never = accept(&listener, Arc::clone(&shared)) => match never {},
        }
    }
}

/// Where a relay listens ([`Relay::door`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Door {
    Tcp(std::net::SocketAddr),
    #[cfg(unix)]
    Socket(PathBuf),
}

/// The relaying itself, for [`Relay::serve`].
async fn relay(
    cdp: &Cdp,
    tab: &str,
    shared: &Arc<Shared>,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<BrowserCookies> {
    // Everything relayed runs in these, and ends when they are dropped:
    // on the way out of this function, however it leaves.
    let mut tasks = JoinSet::new();
    // Subscribed before the screencast starts, so its first frame is not
    // missed.
    let events = cdp.connection().subscribe(Some(tab), EVENT_ROOM);
    cdp.page_call(tab, "Page.enable", json!({}), CALL_TIMEOUT)
        .await?;
    tasks.spawn(screencast(Arc::clone(shared), events));
    // The address the tab is at already: it may have navigated before the
    // events above were asked for, and no `frameNavigated` would then
    // say where it is until the next page.
    if let Some(url) = current_address(cdp, tab).await {
        shared.address.send_if_modified(|address| {
            let unset = address.is_empty();
            if unset {
                *address = url;
            }
            unset
        });
    }
    cdp.page_call(
        tab,
        "Page.startScreencast",
        json!({
            "format": "jpeg",
            "quality": QUALITY,
            "maxWidth": crate::browser::headless::SCREEN.0,
            "maxHeight": crate::browser::headless::SCREEN.1,
        }),
        CALL_TIMEOUT,
    )
    .await?;

    progress.waiting(Wait::LinkToOpen, cdp::LOGIN_TIMEOUT);
    let mut opened = shared.opened.subscribe();
    tokio::select! {
        _ = async { opened.wait_for(|opened| *opened).await.is_ok() } => {}
        () = tokio::time::sleep(cdp::LOGIN_TIMEOUT) => bail!(
            "nobody opened the link within {} minutes",
            cdp::LOGIN_TIMEOUT.as_secs() / 60
        ),
        () = cancel.canceled() => bail!("canceled"),
    }
    progress.waiting(Wait::LogIn, cdp::LOGIN_TIMEOUT);
    let cookies = cdp::wait_for_login(cdp, cancel).await?;

    // Told to the page, which says it is done, and given a moment to get
    // there before the tunnel's far end goes.
    shared.done.send_replace(true);
    cdp.connection()
        .fire(Some(tab), "Page.stopScreencast", json!({}));
    tokio::time::sleep(Duration::from_millis(500)).await;
    Ok(cookies)
}

/// `ssh` told to forward `local_port` on the person's machine to `far_end`
/// here, reaching this machine as `ssh` says the client did.
///
/// **A near end that cannot be bound ends `ssh`** (`-o
/// ExitOnForwardFailure=yes`): by default, and with `-N`, `ssh` warns and stays
/// up, and the link would open on whatever already holds the port, which can
/// serve a look-alike login and keep the password.
fn tunnel_command(local_port: u16, far_end: &str, ssh: Option<&Ssh>) -> String {
    let server = ssh.and_then(|s| s.server.as_ref());
    let host = server.map_or("this-machine", |(address, _)| address.as_str());
    let user = ssh
        .and_then(|s| s.user.as_deref())
        .map(|user| format!("{user}@"))
        .unwrap_or_default();
    let port = match server {
        Some((_, port)) if *port != 22 => format!(" -p {port}"),
        _ => String::new(),
    };
    let forward = format!("127.0.0.1:{local_port}:{far_end}");
    let forward = as_one_word(&forward).unwrap_or_else(|| format!("\"{forward}\""));
    // An account's name can hold a space (Windows), which splits the command
    // where it is typed; one a shell would read into, or `ssh` take for an
    // option, is left out, and `ssh` asks for it.
    // Asked of the word before its quotes: `ssh` reads its first character.
    let no_option = |word: &str| (!word.starts_with('-')).then(|| as_one_word(word))?;
    let destination = no_option(&format!("{user}{host}"))
        .or_else(|| no_option(host))
        .unwrap_or_else(|| "this-machine".to_string());
    format!("ssh -N -o ExitOnForwardFailure=yes -L {forward} {destination}{port}")
}

/// `word` as a shell takes it whole: as it is when plain, in double quotes
/// otherwise, and `None` when a shell still reads something inside them
/// (`$`, a backtick, a backslash, `!`) or they end at a quote of its own.
fn as_one_word(word: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-:+@".contains(c);
    if word.chars().all(plain) {
        return Some(word.to_string());
    }
    let read_inside = |c: char| c.is_control() || matches!(c, '"' | '$' | '`' | '\\' | '!');
    (!word.chars().any(read_inside)).then(|| format!("\"{word}\""))
}

/// The address of the entry the tab's history is at.
async fn current_address(cdp: &Cdp, tab: &str) -> Option<String> {
    let history = cdp
        .page_call(tab, "Page.getNavigationHistory", json!({}), CALL_TIMEOUT)
        .await
        .ok()?;
    let current = usize::try_from(history.get("currentIndex")?.as_i64()?).ok()?;
    let entry = history.get("entries")?.as_array()?.get(current)?;
    Some(entry.get("url")?.as_str()?.to_string())
}

/// What the relay's tasks share.
struct Shared {
    /// The link's token.
    token: String,
    /// The token was traded for the key, which it is only once.
    spent: AtomicBool,
    /// What the spent token was traded for, which the page sends back.
    key: String,
    /// The link was opened.
    opened: watch::Sender<bool>,
    /// The latest frame, for every page connected and the next to connect.
    frame: watch::Sender<Option<Arc<Frame>>>,
    /// The last frame a page wrote out.
    sent: watch::Sender<u64>,
    /// The tab's address, which the page shows so the person can see it is
    /// Instagram they are typing into.
    address: watch::Sender<String>,
    /// The browser holds a session.
    done: watch::Sender<bool>,
    connection: Connection,
    tab: String,
}

/// One frame of the screencast, as the page is sent it.
struct Frame {
    number: u64,
    /// `{"data": base64 JPEG, "w": width, "h": height}`, the size in the
    /// tab's CSS pixels, which is what the page's coordinates are given in.
    json: String,
}

/// Reads the tab's events: frames to relay and acknowledge, the address as it
/// changes, and dialogs to dismiss.
async fn screencast(shared: Arc<Shared>, mut events: tokio::sync::mpsc::Receiver<Event>) {
    let mut number = 0;
    while let Some(Event { method, params, .. }) = events.recv().await {
        match method.as_str() {
            "Page.screencastFrame" => {
                let Some(session) = params.get("sessionId").and_then(Value::as_i64) else {
                    continue;
                };
                let data = params.get("data").and_then(Value::as_str).unwrap_or("");
                let metadata = params.get("metadata");
                let size = |name| metadata.and_then(|m| m.get(name)).and_then(Value::as_f64);
                number += 1;
                let json = json!({
                    "data": data,
                    "w": size("deviceWidth"),
                    "h": size("deviceHeight"),
                })
                .to_string();
                shared
                    .frame
                    .send_replace(Some(Arc::new(Frame { number, json })));
                let mut sent = shared.sent.subscribe();
                let _ = tokio::time::timeout(FRAME_PATIENCE, sent.wait_for(|s| *s >= number)).await;
                shared.connection.fire(
                    Some(&shared.tab),
                    "Page.screencastFrameAck",
                    json!({ "sessionId": session }),
                );
            }
            "Page.frameNavigated" => {
                let frame = params.get("frame");
                let main = frame.is_some_and(|f| f.get("parentId").is_none());
                if let Some(url) = frame
                    .filter(|_| main)
                    .and_then(|f| f.get("url"))
                    .and_then(Value::as_str)
                {
                    shared.address.send_replace(url.to_string());
                }
            }
            "Page.javascriptDialogOpening" => shared.connection.fire(
                Some(&shared.tab),
                "Page.handleJavaScriptDialog",
                json!({ "accept": true }),
            ),
            _ => {}
        }
    }
}

/// Takes connections until dropped, each in a task of its own that ends with
/// this one.
async fn accept(listener: &Listener, shared: Arc<Shared>) -> Infallible {
    let mut connections = JoinSet::new();
    loop {
        let accepted = listener.accept().await;
        // Finished connections, before they are counted: the cap is on the
        // ones open, and the set does not grow for the length of a login.
        while connections.try_join_next().is_some() {}
        match accepted {
            // Closed at once: whoever holds that many is not one browser.
            Ok(_) if connections.len() >= MOST_CONNECTIONS => {
                tracing::debug!("refused a connection to the relay: too many open");
            }
            Ok(stream) => {
                connections.spawn(serve_connection(stream, Arc::clone(&shared)));
            }
            Err(e) => {
                tracing::debug!(error = %e, "refused a connection to the relay");
                // Not a busy loop on a listener that keeps failing.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// What a route answered.
enum Answered {
    /// Ready for the next request on the connection.
    Again,
    /// The connection is done.
    Over,
}

async fn serve_connection(mut stream: Box<dyn Stream>, shared: Arc<Shared>) {
    let mut buffered = Vec::new();
    loop {
        let read = tokio::time::timeout(IDLE, http::read(&mut stream, &mut buffered));
        let request = match read.await {
            Ok(Ok(request)) => request,
            Err(_) | Ok(Err(http::Unread::Closed)) => return,
            Ok(Err(http::Unread::Bad)) => {
                let _ = text(
                    &mut stream,
                    "400 Bad Request",
                    "Not a request snob takes.",
                    false,
                )
                .await;
                return;
            }
        };
        match route(&mut stream, &request, &shared).await {
            Ok(Answered::Again) if request.keeps_alive() => {}
            _ => return,
        }
    }
}

async fn route<S: AsyncWrite + Unpin>(
    stream: &mut S,
    request: &http::Request,
    shared: &Shared,
) -> std::io::Result<Answered> {
    let keep = request.keeps_alive();
    if !request.header("host").is_some_and(http::is_loopback_host) {
        text(
            stream,
            "403 Forbidden",
            "Open the link snob printed, as it is.",
            false,
        )
        .await?;
        return Ok(Answered::Over);
    }
    let get = request.method == "GET";
    let path = request.path.as_str();
    // The link's own path: anything that is not one of the routes below.
    if get && !matches!(path, "/" | "/page.js" | "/page.css" | "/events" | "/input") {
        return redeem(stream, request, shared).await;
    }
    if matches!(path, "/events" | "/input") && !has_the_key(request.header(KEY_HEADER), shared) {
        text(
            stream,
            "403 Forbidden",
            "This is not the page the link snob printed opened. Each link opens once, in \
             one tab; run \"snob login --remote\" again for a new one.",
            keep,
        )
        .await?;
        return Ok(Answered::Again);
    }
    match (request.method.as_str(), path) {
        ("GET", "/") => {
            http::respond(
                stream,
                "200 OK",
                "text/html; charset=utf-8",
                &[],
                PAGE.as_bytes(),
                keep,
            )
            .await?;
        }
        ("GET", "/page.js") => {
            http::respond(
                stream,
                "200 OK",
                "text/javascript; charset=utf-8",
                &[],
                SCRIPT.as_bytes(),
                keep,
            )
            .await?;
        }
        ("GET", "/page.css") => {
            http::respond(
                stream,
                "200 OK",
                "text/css; charset=utf-8",
                &[],
                STYLE.as_bytes(),
                keep,
            )
            .await?;
        }
        ("GET", "/events") => {
            events(stream, shared).await?;
            return Ok(Answered::Over);
        }
        ("POST", "/input") => {
            let origin_is_ours = request.header("origin").is_none_or(|origin| {
                origin
                    .strip_prefix("http://")
                    .is_some_and(|host| Some(host) == request.header("host"))
            });
            if !origin_is_ours {
                text(stream, "403 Forbidden", "Not from snob's page.", false).await?;
                return Ok(Answered::Over);
            }
            let Some(inputs) = input::parse(&request.body) else {
                text(
                    stream,
                    "400 Bad Request",
                    "Not input snob's page sends.",
                    keep,
                )
                .await?;
                return Ok(Answered::Again);
            };
            // A tab that has stopped answering holds one post up for this long,
            // not each of its inputs for as long again.
            let performed = tokio::time::timeout(CALL_TIMEOUT, async {
                for one in inputs {
                    if let Some(command) = input::command(one) {
                        perform(shared, command).await;
                    }
                }
            });
            if performed.await.is_err() {
                tracing::debug!("the tab took too long over a post of input; the rest dropped");
            }
            http::respond(stream, "204 No Content", "text/plain", &[], b"", keep).await?;
        }
        _ => {
            text(stream, "404 Not Found", "Nothing here.", keep).await?;
        }
    }
    Ok(Answered::Again)
}

/// Whether `given` is the key the token was traded for.
fn has_the_key(given: Option<&str>, shared: &Shared) -> bool {
    given.is_some_and(|key| sign::same(key.as_bytes(), shared.key.as_bytes()))
}

/// The link's token traded for the key, once.
async fn redeem<S: AsyncWrite + Unpin>(
    stream: &mut S,
    request: &http::Request,
    shared: &Shared,
) -> std::io::Result<Answered> {
    let keep = request.keeps_alive();
    let offered = request.path.trim_start_matches('/');
    let first = sign::same(shared.token.as_bytes(), offered.as_bytes())
        && !shared.spent.swap(true, Ordering::SeqCst);
    if first {
        shared.opened.send_replace(true);
        // Relative, as everything the page asks for is: the relay is also
        // reached under a path of somebody else's listener ([`Relay::door`]).
        let page = format!("./#{}", shared.key);
        http::respond(
            stream,
            "303 See Other",
            "text/plain",
            &[("Location", &page)],
            b"",
            keep,
        )
        .await?;
    } else {
        text(
            stream,
            "404 Not Found",
            "This link is not valid, or has been opened already. Each link opens once, in one \
             tab, which can be reloaded; run \"snob login --remote\" again for a new one.",
            keep,
        )
        .await?;
    }
    Ok(Answered::Again)
}

/// The event stream a page reads frames from, until the login is done or the
/// page goes.
async fn events<S: AsyncWrite + Unpin>(stream: &mut S, shared: &Shared) -> std::io::Result<()> {
    http::start_events(stream).await?;
    let mut frames = shared.frame.subscribe();
    frames.mark_changed();
    let mut address = shared.address.subscribe();
    address.mark_changed();
    let mut done = shared.done.subscribe();
    loop {
        tokio::select! {
            changed = frames.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
                let frame = frames.borrow_and_update().clone();
                if let Some(frame) = frame {
                    stream.write_all(http::event("frame", &frame.json).as_bytes()).await?;
                    stream.flush().await?;
                    shared.sent.send_modify(|sent| *sent = (*sent).max(frame.number));
                }
            }
            changed = address.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
                let now = address.borrow_and_update().clone();
                if !now.is_empty() {
                    let said = Value::String(now).to_string();
                    stream.write_all(http::event("address", &said).as_bytes()).await?;
                    stream.flush().await?;
                }
            }
            _ = async { done.wait_for(|done| *done).await.is_ok() } => {
                stream.write_all(http::event("done", "true").as_bytes()).await?;
                stream.flush().await?;
                return Ok(());
            }
            () = tokio::time::sleep(KEEP_ALIVE) => {
                stream.write_all(b": still here\n\n").await?;
                stream.flush().await?;
            }
        }
    }
}

/// Sends what one input became to the tab.
async fn perform(shared: &Shared, command: input::Command) {
    let tab = Some(shared.tab.as_str());
    let call = |method: &'static str, params: Value| {
        shared.connection.call(tab, method, params, CALL_TIMEOUT)
    };
    let outcome = match command {
        input::Command::Send(method, params) => call(method, params).await.map(drop),
        input::Command::Reload => call("Page.reload", json!({})).await.map(drop),
        input::Command::History(by) => match call("Page.getNavigationHistory", json!({})).await {
            Ok(history) => {
                let current = history.get("currentIndex").and_then(Value::as_i64);
                let entry = current
                    .map(|current| current + by)
                    .and_then(|wanted| usize::try_from(wanted).ok())
                    .and_then(|wanted| history.get("entries")?.as_array()?.get(wanted).cloned())
                    .and_then(|entry| entry.get("id").cloned());
                match entry {
                    Some(id) => call("Page.navigateToHistoryEntry", json!({ "entryId": id }))
                        .await
                        .map(drop),
                    None => Ok(()),
                }
            }
            Err(e) => Err(e),
        },
    };
    if let Err(e) = outcome {
        tracing::debug!(error = %e, "the tab did not take an input");
    }
}

async fn text<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: &str,
    said: &str,
    keep: bool,
) -> std::io::Result<()> {
    http::respond(
        stream,
        status,
        "text/plain; charset=utf-8",
        &[],
        said.as_bytes(),
        keep,
    )
    .await
}

/// 256 random bits from the operating system, as text that fits in a path,
/// a fragment, a query and a header.
fn secret() -> Result<String> {
    use base64::Engine as _;
    let mut bytes = [0u8; 32];
    crate::platform::system::random::fill_random(&mut bytes)
        .context("the system would not hand out random bytes")?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// A connection, whichever listener it came from.
trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// Where the relay listens.
enum Listener {
    /// A socket file only this user can reach.
    #[cfg(unix)]
    Socket {
        listener: tokio::net::UnixListener,
        path: PathBuf,
    },
    /// A port on `127.0.0.1`.
    Tcp(tokio::net::TcpListener),
}

/// The longest socket path taken, short of the 104 bytes macOS allows and
/// the 108 Linux does.
#[cfg(unix)]
const MOST_SOCKET_PATH: usize = 100;

/// Whether `path` can go into the printed `ssh -L` as it is: `ssh` splits
/// the forward at a colon, and inside the double quotes `tunnel_command`
/// puts around a space a shell still reads `$`, a backtick and a backslash,
/// and stops at a quote. A data directory with any of them gets the port.
#[cfg(unix)]
fn can_be_forwarded(path: &std::path::Path) -> bool {
    path.to_str().is_some_and(|path| {
        path.len() <= MOST_SOCKET_PATH
            && !path
                .chars()
                .any(|c| c.is_control() || matches!(c, ':' | '"' | '$' | '`' | '\\' | '!'))
    })
}

impl Listener {
    fn bind(paths: &AppPaths) -> Result<Self> {
        #[cfg(unix)]
        {
            let dir = std::path::absolute(paths.data_dir())?;
            sweep_dead_sockets(&dir);
            let name = format!("relay-{:08x}.sock", fastrand::u32(..));
            let path = dir.join(name);
            if can_be_forwarded(&path) {
                match bind_socket(&path) {
                    Ok(listener) => return Ok(Self::Socket { listener, path }),
                    Err(e) => {
                        tracing::debug!(error = %e, "no socket for the relay; a port instead");
                    }
                }
            }
        }
        #[cfg(not(unix))]
        let _ = paths;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
            .context("could not listen on 127.0.0.1 for the relay")?;
        listener.set_nonblocking(true)?;
        Ok(Self::Tcp(tokio::net::TcpListener::from_std(listener)?))
    }

    async fn accept(&self) -> std::io::Result<Box<dyn Stream>> {
        match self {
            #[cfg(unix)]
            Self::Socket { listener, .. } => {
                let (stream, _) = listener.accept().await?;
                same_user(&stream)?;
                Ok(Box::new(stream))
            }
            Self::Tcp(listener) => {
                let (stream, _) = listener.accept().await?;
                stream.set_nodelay(true)?;
                Ok(Box::new(stream))
            }
        }
    }
}

/// Removes the socket file, which is this relay's alone.
impl Drop for Listener {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Self::Socket { path, .. } = self {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Removes the sockets of relays that are gone without removing their own: a
/// process killed, or a release build's panic, which aborts.
#[cfg(unix)]
fn sweep_dead_sockets(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with("relay-") && name.ends_with(".sock")) {
            continue;
        }
        let path = entry.path();
        // A socket, not whatever a link points at, before anything connects.
        let is_socket = entry
            .file_type()
            .is_ok_and(|t| std::os::unix::fs::FileTypeExt::is_socket(&t));
        let dead = || {
            std::os::unix::net::UnixStream::connect(&path)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused)
        };
        if is_socket && dead() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(unix)]
fn bind_socket(path: &std::path::Path) -> std::io::Result<tokio::net::UnixListener> {
    use std::os::unix::fs::PermissionsExt as _;
    let listener = tokio::net::UnixListener::bind(path)?;
    // The data directory is private already; this is the leaf.
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(listener)
}

#[cfg(unix)]
fn same_user(stream: &tokio::net::UnixStream) -> std::io::Result<()> {
    let theirs = stream.peer_cred()?.uid();
    // SAFETY: takes nothing and cannot fail.
    let ours = unsafe { libc::geteuid() };
    if theirs == ours {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("the other end runs as user {theirs}, not {ours}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(connection: Connection) -> Shared {
        Shared {
            token: "the-token".to_string(),
            spent: AtomicBool::new(false),
            key: "the-key".to_string(),
            opened: watch::Sender::new(false),
            frame: watch::Sender::new(None),
            sent: watch::Sender::new(0),
            address: watch::Sender::new(String::new()),
            done: watch::Sender::new(false),
            connection,
            tab: "tab".to_string(),
        }
    }

    /// What `route` writes for `raw`, against `shared`.
    async fn answer(raw: &str, shared: &Shared) -> String {
        let mut bytes = raw.as_bytes();
        let request = http::read(&mut bytes, &mut Vec::new()).await.unwrap();
        let mut written = Vec::new();
        route(&mut written, &request, shared).await.unwrap();
        String::from_utf8(written).unwrap()
    }

    /// The token is traded for the key once, in the fragment of the page's
    /// address, and never for a cookie.
    #[tokio::test]
    async fn the_token_opens_the_page_once() {
        let shared = shared(Connection::detached());
        let first = answer(
            "GET /the-token HTTP/1.1\r\nHost: 127.0.0.1:8765\r\n\r\n",
            &shared,
        )
        .await;
        assert!(first.starts_with("HTTP/1.1 303"), "{first}");
        assert!(first.contains("Location: ./#the-key\r\n"), "{first}");
        assert!(!first.contains("Set-Cookie"), "{first}");
        assert!(*shared.opened.borrow());

        let again = answer(
            "GET /the-token HTTP/1.1\r\nHost: 127.0.0.1:8765\r\n\r\n",
            &shared,
        )
        .await;
        assert!(again.starts_with("HTTP/1.1 404"), "{again}");
        assert!(again.contains("opened already"), "{again}");
        assert!(!again.contains("the-key"), "{again}");
    }

    #[tokio::test]
    async fn a_wrong_token_is_spent_on_nothing() {
        let shared = shared(Connection::detached());
        let wrong = answer("GET /guess HTTP/1.1\r\nHost: localhost\r\n\r\n", &shared).await;
        assert!(wrong.starts_with("HTTP/1.1 404"), "{wrong}");
        assert!(!wrong.contains("the-key"), "{wrong}");
        assert!(!shared.spent.load(Ordering::SeqCst));
        assert!(!*shared.opened.borrow());
    }

    /// The page holds nothing and is served to anybody on the loopback; the
    /// event stream takes the key in its header, and never in its address.
    #[tokio::test]
    async fn the_stream_asks_for_the_key_and_the_page_does_not() {
        let shared = shared(Connection::detached());
        let page = answer("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n", &shared).await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains("<html"), "{page}");
        assert!(!page.contains("the-key"), "{page}");
        assert!(
            page.contains("Content-Security-Policy: default-src 'none'"),
            "{page}"
        );
        assert!(page.contains("Cache-Control: no-store"), "{page}");

        for refused in [
            "GET /events HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "GET /events HTTP/1.1\r\nHost: localhost\r\nX-Snob-Key: the-kez\r\n\r\n",
            "GET /events HTTP/1.1\r\nHost: localhost\r\nX-Snob-Key: the-ke\r\n\r\n",
            "GET /events?key=the-key HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "GET /events HTTP/1.1\r\nHost: localhost\r\nCookie: key=the-key\r\n\r\n",
        ] {
            let said = answer(refused, &shared).await;
            assert!(said.starts_with("HTTP/1.1 403"), "{refused:?}: {said}");
        }

        // Done already, so the stream says so and ends.
        shared.done.send_replace(true);
        let stream = answer(
            "GET /events HTTP/1.1\r\nHost: localhost\r\nX-Snob-Key: the-key\r\n\r\n",
            &shared,
        )
        .await;
        assert!(stream.starts_with("HTTP/1.1 200"), "{stream}");
        assert!(stream.contains("event: done"), "{stream}");
    }

    /// A name that only resolves here is another site's page, whatever it
    /// carries.
    #[tokio::test]
    async fn another_host_is_refused_even_with_the_token() {
        let shared = shared(Connection::detached());
        let refused = answer(
            "GET /the-token HTTP/1.1\r\nHost: rebound.example:8765\r\n\r\n",
            &shared,
        )
        .await;
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert!(
            !shared.spent.load(Ordering::SeqCst),
            "the token was not spent"
        );
    }

    /// Input takes the key in its own header, and an origin that is the
    /// page's.
    #[tokio::test]
    async fn input_from_another_page_is_refused() {
        let shared = shared(Connection::detached());
        let key = "X-Snob-Key: the-key\r\n";
        let body = r#"[{"t":"reload"}]"#;
        let post = |extra: &str| {
            format!(
                "POST /input HTTP/1.1\r\nHost: 127.0.0.1:8765\r\n{extra}Content-Length: {}\r\n\r\n{body}",
                body.len()
            )
        };
        for refused in [
            "",
            "X-Snob-Key: the-kez\r\n",
            "X-Snob-Input: 1\r\n",
            "Cookie: key=the-key\r\n",
        ] {
            let said = answer(&post(refused), &shared).await;
            assert!(said.starts_with("HTTP/1.1 403"), "{refused:?}: {said}");
        }
        let in_the_query = answer(
            &post(key)
                .replacen("POST /input ", "POST /input?key=the-key ", 1)
                .replacen(key, "", 1),
            &shared,
        )
        .await;
        assert!(in_the_query.starts_with("HTTP/1.1 403"), "{in_the_query}");
        let elsewhere = answer(
            &post(&format!("{key}Origin: https://site.example\r\n")),
            &shared,
        )
        .await;
        assert!(elsewhere.starts_with("HTTP/1.1 403"), "{elsewhere}");
        let ours = answer(
            &post(&format!("{key}Origin: http://127.0.0.1:8765\r\n")),
            &shared,
        )
        .await;
        assert!(ours.starts_with("HTTP/1.1 204"), "{ours}");
        let garbage = format!(
            "POST /input HTTP/1.1\r\nHost: 127.0.0.1:8765\r\n{key}\
             Content-Length: 3\r\n\r\nnot"
        );
        let bad = answer(&garbage, &shared).await;
        assert!(bad.starts_with("HTTP/1.1 400"), "{bad}");
    }

    /// A connection that sends nothing, or stops halfway through a request,
    /// is closed once it has been quiet for `IDLE`, and not before.
    #[tokio::test(start_paused = true)]
    async fn a_connection_left_open_is_closed_after_a_while() {
        use tokio::io::AsyncReadExt as _;
        for sent in ["", "GET / HTTP/1.1\r\nHost: local"] {
            let shared = Arc::new(shared(Connection::detached()));
            let (mut ours, theirs) = tokio::io::duplex(1024);
            ours.write_all(sent.as_bytes()).await.unwrap();
            let started = tokio::time::Instant::now();
            let served = tokio::spawn(serve_connection(Box::new(theirs), shared));
            let mut byte = [0u8; 1];
            assert_eq!(ours.read(&mut byte).await.unwrap(), 0, "{sent:?}");
            assert!(started.elapsed() >= IDLE, "{sent:?}");
            served.await.unwrap();
        }
    }

    /// Past the cap a connection is closed at once, and the ones that ended
    /// make room again: the cap counts the connections open, not the ones
    /// served since the last was taken.
    #[tokio::test]
    async fn connections_past_the_cap_are_closed_until_some_end() {
        use tokio::io::AsyncReadExt as _;
        let shared = Arc::new(shared(Connection::detached()));
        let tcp = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = tcp.local_addr().unwrap();
        let listener = Listener::Tcp(tcp);
        let connect = || tokio::net::TcpStream::connect(address);
        // Whether the relay serves a connection, which it answers, or
        // closes it unread.
        let served = async |mut stream: tokio::net::TcpStream| {
            stream
                .write_all(b"GET /events HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            let mut answer = Vec::new();
            let _ = stream.read_to_end(&mut answer).await;
            String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 403")
        };
        let checks = async {
            let mut open = Vec::new();
            for _ in 0..MOST_CONNECTIONS {
                open.push(connect().await.unwrap());
            }
            // Each of those is being served by the time this one is taken.
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(!served(connect().await.unwrap()).await, "one past the cap");
            open.truncate(MOST_CONNECTIONS - 8);
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(served(connect().await.unwrap()).await, "room made");
        };
        tokio::select! {
            () = checks => {}
            never = accept(&listener, shared) => match never {},
        }
    }

    /// A tab that answers nothing holds a post of input up for one call's
    /// patience in all, not for one per input, and the post is still
    /// answered.
    #[tokio::test(start_paused = true)]
    async fn a_tab_that_does_not_answer_holds_a_post_up_once() {
        let (connection, _ends) = Connection::unanswered();
        let shared = shared(connection);
        let body = r#"[{"t":"mouse","kind":"move","x":1,"y":1},
                       {"t":"mouse","kind":"move","x":2,"y":2},
                       {"t":"mouse","kind":"move","x":3,"y":3}]"#;
        let post = format!(
            "POST /input HTTP/1.1\r\nHost: 127.0.0.1:8765\r\nX-Snob-Key: the-key\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let started = tokio::time::Instant::now();
        let answered = answer(&post, &shared).await;
        let took = started.elapsed();
        assert!(answered.starts_with("HTTP/1.1 204"), "{answered}");
        assert!(took >= CALL_TIMEOUT && took < 2 * CALL_TIMEOUT, "{took:?}");
    }

    /// A path `ssh -L` would split, or a shell would read inside the quotes,
    /// is not offered as a socket; a space, which the quotes hold, is.
    #[cfg(unix)]
    #[test]
    fn only_a_path_that_survives_the_command_is_a_socket() {
        use std::path::Path;
        assert!(can_be_forwarded(Path::new(
            "/Users/someone/Library/Application Support/snob-ig/relay-1.sock"
        )));
        for path in [
            "/home/some:one/.local/share/snob-ig/relay-1.sock",
            "/home/$HOME/relay-1.sock",
            "/home/a\"b/relay-1.sock",
            "/home/a`b`/relay-1.sock",
            "/home/a\\b/relay-1.sock",
            "/home/a\nb/relay-1.sock",
        ] {
            assert!(!can_be_forwarded(Path::new(path)), "{path}");
        }
        let deep = format!("/{}/relay-1.sock", "d".repeat(MOST_SOCKET_PATH));
        assert!(!can_be_forwarded(Path::new(&deep)));
    }

    #[test]
    fn secrets_are_long_and_different() {
        let a = secret().unwrap();
        let b = secret().unwrap();
        assert_eq!(a.len(), 43, "{a}");
        assert_ne!(a, b);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    /// The tunnel names this machine as the SSH client reached it, with the
    /// port only when it is not the usual one, and the link the port the
    /// tunnel opens.
    #[tokio::test]
    async fn the_tunnel_and_the_link_name_the_same_port() {
        let temporary = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(temporary.path());
        paths.ensure_dirs().unwrap();
        let relay = Relay::bind(&paths).unwrap();
        let ssh = Ssh {
            server: Some(("192.168.1.50".to_string(), 2222)),
            user: Some("someone".to_string()),
        };
        let tunnel = relay.tunnel(Some(&ssh));
        let port = relay.local_port.to_string();
        assert!(
            tunnel.starts_with(&format!(
                "ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:{port}:"
            )),
            "{tunnel}"
        );
        assert!(
            tunnel.ends_with(" someone@192.168.1.50 -p 2222"),
            "{tunnel}"
        );
        assert!(
            relay
                .link()
                .starts_with(&format!("http://127.0.0.1:{port}/"))
        );
        assert!(relay.link().ends_with(&relay.token));

        let usual = Ssh {
            server: Some(("10.0.0.1".to_string(), 22)),
            user: None,
        };
        assert!(relay.tunnel(Some(&usual)).ends_with(" 10.0.0.1"));
        assert!(relay.tunnel(None).ends_with(" this-machine"));
    }

    /// The near end, on the person's machine, is what the link names; when
    /// `ssh` cannot bind it, something else holds it, so the command makes
    /// `ssh` exit there rather than stay up and leave the link to that.
    #[test]
    fn a_near_end_that_cannot_be_bound_ends_the_tunnel() {
        let ssh = Ssh {
            server: Some(("192.168.1.50".to_string(), 2222)),
            user: Some("someone".to_string()),
        };
        for tunnel in [
            tunnel_command(51234, "127.0.0.1:40000", None),
            tunnel_command(51234, "/home/someone/relay-1.sock", Some(&ssh)),
            tunnel_command(
                51234,
                "/Users/someone/Application Support/relay-1.sock",
                None,
            ),
        ] {
            let words: Vec<&str> = tunnel.split_whitespace().collect();
            let option = words
                .windows(2)
                .position(|pair| pair == ["-o", "ExitOnForwardFailure=yes"]);
            let forward = words.iter().position(|word| *word == "-L");
            assert!(option.is_some(), "{tunnel}");
            assert!(option < forward, "{tunnel}");
        }
    }

    /// A far end a shell would split — a Mac's data directory is under
    /// `Application Support` — is quoted whole; a plain one is left as it is.
    #[test]
    fn a_far_end_with_a_space_is_quoted() {
        let ssh = Ssh {
            server: Some(("192.168.1.50".to_string(), 22)),
            user: Some("someone".to_string()),
        };
        assert_eq!(
            tunnel_command(
                51234,
                "/Users/someone/Library/Application Support/snob-ig/relay-1.sock",
                Some(&ssh)
            ),
            "ssh -N -o ExitOnForwardFailure=yes -L \"127.0.0.1:51234:/Users/someone/Library/Application Support/snob-ig/relay-1.sock\" \
             someone@192.168.1.50"
        );
        assert_eq!(
            tunnel_command(
                51234,
                "/home/someone/.local/share/snob-ig/relay-1.sock",
                None
            ),
            "ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:51234:/home/someone/.local/share/snob-ig/relay-1.sock this-machine"
        );
        assert_eq!(
            tunnel_command(51234, "127.0.0.1:40000", None),
            "ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:51234:127.0.0.1:40000 this-machine"
        );
    }

    /// The account's name comes from the environment and goes into a command
    /// the person types: a name with a space (Windows) is quoted with the
    /// host, where it split the command before, and one a shell would read
    /// into or `ssh` take for an option is left out.
    #[test]
    fn an_account_name_cannot_break_the_command_it_is_printed_in() {
        let as_user = |user: &str| {
            let ssh = Ssh {
                server: Some(("192.168.1.50".to_string(), 2222)),
                user: Some(user.to_string()),
            };
            tunnel_command(51234, "127.0.0.1:40000", Some(&ssh))
        };
        let start = "ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:51234:127.0.0.1:40000";
        assert_eq!(
            as_user("Some One"),
            format!("{start} \"Some One@192.168.1.50\" -p 2222")
        );
        for hostile in [
            "a$(id)",
            "a`id`",
            "a\"b",
            "a\\b",
            "-oProxyCommand=x",
            "a\nb",
        ] {
            assert_eq!(
                as_user(hostile),
                format!("{start} 192.168.1.50 -p 2222"),
                "{hostile:?}"
            );
        }
    }

    /// A socket left by a relay that is gone is removed when the next one
    /// starts; one a relay still listens on is not.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_socket_of_a_relay_that_is_gone_is_swept() {
        let temporary = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(temporary.path());
        paths.ensure_dirs().unwrap();
        let dir = std::path::absolute(paths.data_dir()).unwrap();
        let dead = dir.join("relay-00000000.sock");
        drop(std::os::unix::net::UnixListener::bind(&dead).unwrap());
        assert!(dead.exists(), "a listener leaves its file behind");
        let unrelated = dir.join("relay-notes.txt");
        std::fs::write(&unrelated, "kept").unwrap();
        let alive = Relay::bind(&paths).unwrap();
        let Listener::Socket {
            path: alive_path, ..
        } = &alive.listener
        else {
            panic!("a temporary directory is short enough for a socket");
        };

        let next = Relay::bind(&paths).unwrap();
        assert!(!dead.exists());
        assert!(alive_path.exists(), "a live relay's socket is kept");
        assert!(unrelated.exists());
        drop(next);
    }

    /// On Unix the relay is a socket only this user can open, and it goes
    /// with the relay.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_socket_is_private_and_removed_after() {
        use std::os::unix::fs::PermissionsExt as _;
        let temporary = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(temporary.path());
        paths.ensure_dirs().unwrap();
        let relay = Relay::bind(&paths).unwrap();
        let Listener::Socket { path, .. } = &relay.listener else {
            panic!("a temporary directory is short enough for a socket");
        };
        let path = path.clone();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(relay.tunnel(None).contains(&path.display().to_string()));
        drop(relay);
        assert!(!path.exists());
    }
}
