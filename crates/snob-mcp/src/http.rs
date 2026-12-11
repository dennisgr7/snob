//! `snob mcp --listen`: the same server over Streamable HTTP, on a loopback
//! address, behind the key `snob mcp key` keeps, for a tunnel of the person's
//! own (docs/mcp.md, "Over HTTP").
//!
//! **Loopback only** ([`loopback`]); TLS is the tunnel's job. **A credential
//! is mandatory**: a TCP port on loopback is open to every local user, and
//! against a caller that is not a browser the credential is the only control.
//! It is the key, or with `--oauth` the access token of a client the person
//! allowed (`http/oauth.rs`), and a server with neither does not start.
//!
//! Each request, in this order:
//!
//! 1. **The path**: `/mcp` and nothing else, `/.well-known/` included; but
//!    for the relay page of a sign-in under way, under `/login/`, which asks
//!    for no key and has its own (`http/login.rs`), and, with `--oauth`, the
//!    endpoints of `http/oauth.rs`, which are answered after the next step
//!    and ask for no credential, being how one is had.
//! 2. **The `Host`** and **`Origin`**, ahead of the key: a missing or malformed
//!    `Host` is 400 and a disallowed `Host` or `Origin` is 403, whether or not
//!    the key comes with it ([`check_host`], [`foreign_origin`]).
//! 3. **The key or a token**, in `Authorization: Bearer`, **before any of the
//!    body is read** and before a session exists ([`Gate`],
//!    `oauth::Authorization::authorized`).
//! 4. **The body**, read here, at most [`MOST_BODY`] bytes within
//!    [`BODY_WITHIN`]: hyper's header timeout does not cover the body.
//! 5. **Sessions**: at most [`MOST_SESSIONS`]; a new one past them closes the
//!    one left idle longest with no call running ([`idlest`]).
//!
//! **A connection that has not shown the key holds no place.** **The server
//! does not prove itself to its clients**; on Unix, `--listen socket`
//! (`http/socket.rs`) closes that. **The other loopback family is held too**
//! ([`twin`]), since `localhost` may resolve to either.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{self, Poll};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use bytes::Bytes;
use http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use rmcp::transport::streamable_http_server::session::SessionManager as _;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use snob_core::secret::Secret;
use snob_core::watch::sign;
use snob_engine::agents::mcp_server::{Writes, key};
use snob_engine::api::CancelToken;
use snob_engine::platform::system::sync;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{AbortHandle, JoinSet};
use url::Url;

use super::{InFlight, Running, Server, Settings, child};
use crate::args::ConfirmInChat;
use crate::exit::ExitError;
use crate::ui;
use snob_core::outcome::Outcome;

mod login;
mod oauth;
#[cfg(unix)]
mod socket;

/// The one path served.
pub const PATH: &str = super::HTTP_PATH;

/// Connections open at once. **Counted against the connections that have shown
/// the key**: a new one past this closes the oldest that has not
/// ([`Open::admit`]), so a process without the key that holds idle connections
/// only pushes out its own.
const MOST_CONNECTIONS: usize = 32;

/// How long a new connection has to send the head of its first request.
const FIRST_REQUEST_WITHIN: Duration = Duration::from_secs(2);

/// Sessions open at once (the revisions before 2026-07-28 open one per
/// conversation). **A new one past these closes the one left idle longest with
/// no call running** ([`idlest`]), as a new connection closes one that never
/// showed the key: a client that crashed, slept or closed without a `DELETE`
/// keeps its session until [`SESSION_IDLE`], and eight reconnections of that
/// kind in half an hour locked every new conversation out, with nothing anybody
/// could close (seen against a test server: `200 x8, 503 503`). A client whose
/// session was closed is answered 404 on its next request, which the protocol
/// has it meet with a new session.
const MOST_SESSIONS: usize = 8;

/// The largest request body taken.
const MOST_BODY: usize = 256 * 1024;

/// How long a body may take to arrive, from when it is first read.
const BODY_WITHIN: Duration = Duration::from_secs(30);

/// How long, and how much of, a body refused as too large is still read
/// after its refusal was written ([`Lingering`]). Bounded, so a refusal
/// holds a socket a moment longer and never a task for long.
const LINGER: Duration = Duration::from_secs(1);
const LINGER_BYTES: usize = 4 * MOST_BODY;

/// How long a request's headers may take to arrive, and so how long a
/// connection may sit idle between two requests: hyper counts both from when it
/// starts waiting for a request.
const HEADERS_WITHIN: Duration = Duration::from_secs(10);

/// hyper's read buffer, which bounds the headers of a request. 16 KiB is
/// twice hyper's floor (8 KiB, below which it panics) and far past what a
/// client sends.
const BUFFER: usize = 16 * 1024;

/// How long a session no request reaches is kept: a conversation left open
/// over a coffee keeps its session, one abandoned does not hold a place
/// among [`MOST_SESSIONS`] for the life of the server.
const SESSION_IDLE: Duration = Duration::from_secs(30 * 60);

/// Once the calls have settled on the way out: how long their answers get to
/// be written, and then how long the connections still open get to end.
const CLOSING_WITHIN: Duration = Duration::from_secs(2);

/// Where to listen, and the address a tunnel reaches it at, if one does.
#[derive(Debug, Clone)]
pub struct Listen {
    pub at: ListenAt,
    pub public: Option<Url>,
    /// snob's data directory, where the socket of [`ListenAt::Socket`] is,
    /// and what `--oauth` keeps.
    pub data_dir: std::path::PathBuf,
    /// `--oauth`: clients the person allows are let in with a token of
    /// their own (`http/oauth.rs`). Needs [`Listen::public`].
    pub oauth: bool,
}

pub use snob_engine::agents::mcp_server::{ListenAt, listen_at, loopback, public_url};

/// The `Host` values and browser origins taken: loopback's names, the
/// address the server is bound to (any of 127/8 may be, and a client told
/// that address names it), and the public URL's host and origin. **Never an
/// empty list of hosts**, which the SDK reads as any host at all.
fn allowed(bound: IpAddr, public: Option<&Url>) -> (Vec<String>, Vec<String>) {
    let mut hosts = vec![
        "localhost".to_string(),
        "127.0.0.1".to_string(),
        "::1".to_string(),
    ];
    // Without brackets, as the SDK compares an IPv6 host.
    let bound = bound.to_string();
    if !hosts.contains(&bound) {
        hosts.push(bound);
    }
    let mut origins = Vec::new();
    if let Some(url) = public
        && let Some(host) = url.host_str()
    {
        hosts.push(host.trim_matches(['[', ']']).to_string());
        // With the port written out: an origin entry without one is read
        // by the SDK as any port, a reading it says it will drop.
        let port = url.port_or_known_default().unwrap_or(443);
        origins.push(format!("{}://{host}:{port}", url.scheme()));
    }
    (hosts, origins)
}

/// Serves `snob mcp` over HTTP on `listen` until asked to stop (Ctrl+C, the
/// system, or standard input closing under `--stop-when-stdin-closes`), then
/// gives the calls still running their grace and exits 130.
pub async fn serve(
    mut engine: snob_engine::EngineConfig,
    launch: child::Launch,
    settings: Settings,
    listen: Listen,
) -> Result<Outcome> {
    let authorization = match (&listen.public, listen.oauth) {
        (Some(public), true) => Some(oauth::Authorization::new(
            &listen.data_dir,
            public,
            Arc::new(|address| {
                Box::pin(snob_engine::agents::mcp_server::client_document::fetch(
                    address,
                ))
            }),
        )),
        (None, true) => {
            return Err(ExitError::new(
                Outcome::Error,
                "snob mcp --oauth needs the address its clients reach it at",
            )
            .with_hint("give it with --public-url")
            .into());
        }
        (_, false) => None,
    };
    // With `--oauth` a server with no key is one that lets in the clients
    // the person allowed and nobody else, and no keyring is no key.
    let key = match key::look(&engine.secrets)? {
        key::Looked::Found(key, source) => Some((key, source)),
        key::Looked::Nothing => None,
        key::Looked::NoKeyring if authorization.is_some() => None,
        key::Looked::NoKeyring => return Err(key::no_keyring().into()),
    };
    if key.is_none() && authorization.is_none() {
        return Err(ExitError::new(
            Outcome::Error,
            "snob mcp --listen needs a key for its clients to present, and there is none",
        )
        .with_hint(
            "make one with \"snob mcp key new\", or serve with --oauth and --public-url for \
             clients that ask to be allowed",
        )
        .into());
    }
    let source = key.as_ref().map(|(_, source)| *source);
    // Narrower than on standard input and output: whoever holds the key
    // can call, and a yes in the chat may be theirs. **This narrows the chat
    // only**: a client that declares a form answers it as it likes
    // (`Server::consent` asks a form first), so whoever holds the key can
    // confirm a write whatever this says, which [`writes_warning`] tells.
    let in_chat = settings.in_chat.unwrap_or(ConfirmInChat::Lists);
    let closing = snob_engine::platform::system::interrupt::install();
    crate::telemetry::serving(&mut engine, snob_core::telemetry::Role::McpHttp);
    let mut server = Server::new(engine, launch, &settings, in_chat, closing.clone())?;
    // Where a person somewhere else is handed a sign-in's link (`login.rs`).
    server.public = listen
        .public
        .as_ref()
        .map(|public| Arc::from(public.origin().ascii_serialization()));
    let in_flight = Arc::clone(&server.in_flight);
    let env = Arc::clone(&server.env);

    let bound = Bound::new(&listen, source).await?;
    let gate = match &key {
        Some((key, _)) => Some(Gate::new(key)?),
        None => None,
    };
    drop(key);

    let config = config(bound.host(), listen.public.as_ref());
    let stopping = config.cancellation_token.clone();
    let front = Arc::new(Front::new(server, gate, config).with_oauth(authorization));

    started(
        &bound,
        source,
        front.gate.as_ref().map(|gate| gate.fingerprint.as_str()),
        &listen,
        &settings,
        in_chat,
    );

    let mut connections = JoinSet::new();
    let mut open = Open::default();
    loop {
        let accepted = tokio::select! {
            accepted = bound.accept() => accepted,
            () = closing.canceled() => break,
        };
        // Finished connections, before they are counted.
        while connections.try_join_next().is_some() {}
        match accepted {
            Ok(_) if !open.admit() => {
                tracing::debug!(
                    "refused a connection to snob mcp: every one open has shown the key"
                );
            }
            Ok(stream) => {
                let seen = Arc::new(Seen::default());
                let task = connections.spawn(connection(
                    stream,
                    Arc::clone(&front),
                    closing.clone(),
                    Arc::clone(&seen),
                ));
                open.push(seen, task);
            }
            Err(e) => {
                tracing::debug!(error = %e, "refused a connection to snob mcp");
                // Not a busy loop on a listener that keeps failing.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }

    // Stopping: nothing new is taken, and each call's child has been asked to
    // stop (the handlers race their child against the same token) and gets its
    // grace. **Then the answers are written, and only then are the streams
    // ended**: the SDK's own token, canceled, drops an answer it has not yet
    // handed to its response (a 500, or a stream with no result), so the server
    // first waits for every response to a request to have been sent
    // ([`Front::answering`]), which a connection told to close finishes
    // writing.
    drop(bound);
    in_flight
        .settled(child::GRACE + Duration::from_secs(5))
        .await;
    env.shutdown().await;
    // Written; the process's end is its host's to record.
    snob_engine::telemetry::flush(snob_engine::telemetry::FINISH_WAIT);
    front.answering.settled(CLOSING_WITHIN).await;
    stopping.cancel();
    let ended = async { while connections.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(CLOSING_WITHIN, ended).await;
    connections.abort_all();
    Ok(Outcome::Interrupted)
}

/// The SDK's configuration for a server bound to `bound`, and reached
/// through `public` when given.
fn config(bound: IpAddr, public: Option<&Url>) -> StreamableHttpServerConfig {
    let (hosts, origins) = allowed(bound, public);
    StreamableHttpServerConfig::default()
        .with_allowed_hosts(hosts)
        .with_allowed_origins(origins)
        // With no public URL there is no origin to allow, and an empty
        // list would otherwise mean no check at all: a page in a browser
        // on this machine has no business here.
        .enforce_origin_validation()
        .with_max_request_body_bytes(MOST_BODY)
        // Sessions for the revisions before 2026-07-28, which is where a
        // question asked with `elicitation/create` travels, on the stream of
        // the call that asks it.
        .with_legacy_session_mode(true)
}

/// A connection, whichever listener it came from.
trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// What the server listens on.
enum Bound {
    /// A loopback port, and the same port of the other family ([`twin`]).
    Port {
        listener: TcpListener,
        twin: Option<TcpListener>,
    },
    /// The socket in the data directory.
    #[cfg(unix)]
    Socket(socket::Held),
}

impl Bound {
    async fn new(listen: &Listen, source: Option<key::Source>) -> Result<Self> {
        match listen.at {
            ListenAt::Address(address) => {
                let listener = TcpListener::bind(address)
                    .await
                    .with_context(|| format!("could not listen on {address}"))?;
                let bound = listener.local_addr()?;
                let twin = twin(bound, address.port() != 0, source).await?;
                Ok(Self::Port { listener, twin })
            }
            #[cfg(unix)]
            ListenAt::Socket => {
                // Made here when nothing has made it yet (the server opens
                // no store), and private either way: the directory being
                // `0700` is what keeps everybody else from the socket.
                snob_engine::local::fs_security::create_private_dir(&listen.data_dir)?;
                let path = socket::path(&listen.data_dir)?;
                Ok(Self::Socket(socket::hold(&path)?))
            }
            // `listen_at` takes `socket` only where there are sockets.
            #[cfg(not(unix))]
            ListenAt::Socket => anyhow::bail!("a socket is for Linux and macOS"),
        }
    }

    /// The address a client names in `Host`: the one bound, or for the
    /// socket the loopback a client on the far end of `ssh -L` names.
    fn host(&self) -> IpAddr {
        match self {
            Self::Port { listener, .. } => listener
                .local_addr()
                .map_or(IpAddr::V4(Ipv4Addr::LOCALHOST), |a| a.ip()),
            #[cfg(unix)]
            Self::Socket(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
        }
    }

    async fn accept(&self) -> std::io::Result<Box<dyn Stream>> {
        match self {
            Self::Port { listener, twin } => {
                let (stream, _) = tokio::select! {
                    accepted = listener.accept() => accepted,
                    accepted = accept(twin.as_ref()) => accepted,
                }?;
                // Small writes are the stream of a call: a heartbeat, an answer.
                let _ = stream.set_nodelay(true);
                Ok(Box::new(stream))
            }
            #[cfg(unix)]
            Self::Socket(held) => Ok(Box::new(held.accept().await?)),
        }
    }
}

/// The listener on the same port of the other loopback family, when the server
/// is bound to `127.0.0.1` or `[::1]`: those are what `localhost` resolves to,
/// in an order the client's resolver picks, and a port left free on one of them
/// is one another user of the machine can listen on to be handed the key by a
/// client told `localhost`.
///
/// **Not to be had, on a port the person named, the server does not start**:
/// whatever holds it is not this server, and may be listening for exactly that.
async fn twin(
    bound: SocketAddr,
    named: bool,
    source: Option<key::Source>,
) -> Result<Option<TcpListener>> {
    let other = match bound.ip() {
        IpAddr::V4(ip) if ip == Ipv4Addr::LOCALHOST => IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V6(ip) if ip == Ipv6Addr::LOCALHOST => IpAddr::V4(Ipv4Addr::LOCALHOST),
        _ => return Ok(None),
    };
    let address = SocketAddr::new(other, bound.port());
    match TcpListener::bind(address).await {
        Ok(listener) => Ok(Some(listener)),
        Err(e) if !named || family_absent(&e) => {
            tracing::debug!(error = %e, %address, "not listening on the other loopback family");
            Ok(None)
        }
        Err(e) => {
            let why = match e.kind() {
                std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied => {
                    "is taken by another process".to_owned()
                }
                _ => format!("cannot be held ({e}), so another process may hold it"),
            };
            Err(ExitError::new(
                Outcome::Error,
                format!(
                    "{address} {why}, and a client told localhost may reach it rather than \
                     {bound} and hand it the key"
                ),
            )
            .with_hint(format!(
                "find what listens there and stop it, or listen on another port; if a client \
                 may have sent the key to it already, {}",
                replace_it(source)
            ))
            .into())
        }
    }
}

/// Whether a bind failed because the address's family is not there at all:
/// the address is not one of the machine's (IPv6 turned off in the system),
/// or the family is not supported (no IPv6 stack), which `WSAEAFNOSUPPORT` on
/// Windows and `EAFNOSUPPORT` elsewhere say. Nobody can listen there either.
fn family_absent(e: &std::io::Error) -> bool {
    #[cfg(windows)]
    const NOT_SUPPORTED: i32 = 10047; // WSAEAFNOSUPPORT, from winerror.h
    #[cfg(unix)]
    const NOT_SUPPORTED: i32 = libc::EAFNOSUPPORT;
    e.kind() == std::io::ErrorKind::AddrNotAvailable || e.raw_os_error() == Some(NOT_SUPPORTED)
}

/// The next connection on the twin listener, or never when there is none.
async fn accept(twin: Option<&TcpListener>) -> std::io::Result<(TcpStream, SocketAddr)> {
    match twin {
        Some(listener) => listener.accept().await,
        None => std::future::pending().await,
    }
}

/// What a connection has done so far, which the accept loop counts it by.
#[derive(Default)]
struct Seen {
    /// The head of a request has arrived on it.
    asked: AtomicBool,
    /// A request on it has shown the key ([`Gate::lets_in`]).
    keyed: AtomicBool,
    /// A body on it was refused as too large while it was still arriving,
    /// so what is left of it is read on after the close ([`Lingering`]).
    cut: AtomicBool,
}

/// A connection that, once the server is done with it, **reads on what is
/// left of a body refused as too large** before it closes, for at most
/// [`LINGER`] and [`LINGER_BYTES`]: a socket closed over bytes not yet read
/// is reset, and a reset can cost the client the refusal it was just sent.
struct Lingering {
    stream: Option<Box<dyn Stream>>,
    seen: Arc<Seen>,
}

impl AsyncRead for Lingering {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.stream.as_mut() {
            Some(stream) => Pin::new(stream).poll_read(cx, buffer),
            None => Poll::Ready(Ok(())),
        }
    }
}

impl AsyncWrite for Lingering {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.stream.as_mut() {
            Some(stream) => Pin::new(stream).poll_write(cx, bytes),
            None => Poll::Ready(Err(io::ErrorKind::BrokenPipe.into())),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<io::Result<()>> {
        match self.stream.as_mut() {
            Some(stream) => Pin::new(stream).poll_flush(cx),
            None => Poll::Ready(Ok(())),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<io::Result<()>> {
        match self.stream.as_mut() {
            Some(stream) => Pin::new(stream).poll_shutdown(cx),
            None => Poll::Ready(Ok(())),
        }
    }
}

impl Drop for Lingering {
    fn drop(&mut self) {
        let Some(mut stream) = self.stream.take() else {
            return;
        };
        if !self.seen.cut.load(Ordering::SeqCst) {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        runtime.spawn(async move {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let rest = async {
                let _ = stream.shutdown().await;
                let mut buffer = [0u8; 8192];
                let mut left = LINGER_BYTES;
                while left > 0 {
                    match stream.read(&mut buffer).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => left = left.saturating_sub(read),
                    }
                }
            };
            let _ = tokio::time::timeout(LINGER, rest).await;
        });
    }
}

/// The connections open, oldest first.
#[derive(Default)]
struct Open(VecDeque<(Arc<Seen>, AbortHandle)>);

impl Open {
    /// Whether a new connection may be taken: always while fewer than
    /// [`MOST_CONNECTIONS`] are open, and otherwise once **the oldest that has
    /// not shown the key** has been closed to make room.
    fn admit(&mut self) -> bool {
        self.0.retain(|(_, task)| !task.is_finished());
        if self.0.len() < MOST_CONNECTIONS {
            return true;
        }
        let Some(oldest) = self
            .0
            .iter()
            .position(|(seen, _)| !seen.keyed.load(Ordering::SeqCst))
        else {
            return false;
        };
        if let Some((_, task)) = self.0.remove(oldest) {
            // Its task dropped, its connection is closed.
            task.abort();
        }
        true
    }

    fn push(&mut self, seen: Arc<Seen>, task: AbortHandle) {
        self.0.push_back((seen, task));
    }
}

/// What the person running the server is told when it starts, on standard
/// error: where it listens, which key it takes (by fingerprint), what
/// whoever holds that key may do, and that the server does not prove itself
/// to its clients.
fn started(
    bound: &Bound,
    source: Option<key::Source>,
    fingerprint: Option<&str>,
    listen: &Listen,
    settings: &Settings,
    in_chat: ConfirmInChat,
) {
    let whom = match (source, fingerprint) {
        (Some(source), Some(fingerprint)) => format!(
            "clients that present the MCP key from {} (fingerprint {fingerprint})",
            source.describe()
        ),
        _ => "the clients you allow over OAuth, there being no MCP key".to_owned(),
    };
    match bound {
        Bound::Port { listener, twin } => {
            let at = listener
                .local_addr()
                .map_or_else(|_| "loopback".to_owned(), |a| a.to_string());
            ui::info(&format!(
                "snob mcp is serving on http://{at}{PATH}, for {whom}."
            ));
            if let Some(twin) = twin.as_ref().and_then(|t| t.local_addr().ok()) {
                ui::info(&format!(
                    "It also holds {twin}, where a client told localhost may connect first."
                ));
            }
            ui::info(&format!(
                "Clients send the key to whatever answers on this port, and another user of this \
                 machine who listens on it while snob is not running is handed it: serve this \
                 only on a machine where nobody else can run code, and if the port could have \
                 been taken, {}.",
                replace_it(source)
            ));
            #[cfg(unix)]
            ui::info(
                "On this system --listen socket serves on a socket only you can reach, which \
                 nobody else can take while snob is not running.",
            );
        }
        #[cfg(unix)]
        Bound::Socket(held) => {
            let path = held.path().display();
            ui::info(&format!(
                "snob mcp is serving on the socket {path}, at {PATH}, for {whom}."
            ));
            ui::info(&format!(
                "Only you, and root, can connect to it. A tunnel of your own brings it \
                 elsewhere: ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:8750:\"{path}\" \
                 to this machine, which stops at once if that port is taken there, and then \
                 http://127.0.0.1:8750{PATH} there, or cloudflared with the service \
                 unix:{path}."
            ));
        }
    }
    if let Some(public) = &listen.public {
        ui::info(&format!(
            "It takes requests addressed to {}. Where the tunnel's provider ends TLS \
             (cloudflared, ngrok), it sees the key and every answer; Tailscale Funnel ends it \
             on this computer. A sign-in an agent starts opens snob's window here, and a link \
             through the tunnel only when the person chooses one.",
            public.origin().ascii_serialization()
        ));
    }
    if let (true, Some(public)) = (listen.oauth, &listen.public) {
        ui::info(&format!(
            "With --oauth, a client given {}{PATH} and no key asks to be allowed: its page \
             shows a code, and nobody can allow it there. You allow it on this computer with \
             \"snob mcp grants approve <code>\", only when you opened that page yourself; \
             \"snob mcp grants\" lists who is allowed and \"snob mcp grants revoke\" ends one. \
             A client you allow can do what whoever holds the key can.",
            public.origin().ascii_serialization()
        ));
    }
    if settings.writes.any() {
        ui::warn(&writes_warning(settings.writes, in_chat));
    }
    if settings.any_account {
        ui::warn(
            "with --any-account, whoever holds the key can read as any account signed in \
             here, and sign any of them out after a yes; start it with --account to hold it \
             to one.",
        );
    }
    if let Some(directory) = &settings.downloads {
        ui::warn(&format!(
            "with --downloads-dir, whoever holds the key can have posts' photos and videos \
             saved into {directory}, on this machine, and is told the names of the files \
             there that it saved: nothing of them travels in an answer."
        ));
    }
    ui::info("Ctrl+C stops it, giving the calls still running their grace.");
}

/// What to do with the credentials that may have been handed to another
/// process: the key, by where it came from, or with no key the grants.
fn replace_it(source: Option<key::Source>) -> &'static str {
    match source {
        Some(source) => source.replace_it(),
        None => {
            "revoke every grant (\"snob mcp grants revoke --all\") and connect the clients \
             again"
        }
    }
}

/// What startup warns of with `--allow-writes`. **Whoever holds the key can
/// confirm a write whatever `--confirm-in-chat` says**: it is the client,
/// and a client that declares a form answers the form itself, which the
/// server cannot tell from a person ticking a box (and records as a yes
/// given in a form). `--confirm-in-chat` closes the chat only.
fn writes_warning(writes: Writes, in_chat: ConfirmInChat) -> String {
    let what = match (writes.follows, writes.likes) {
        (true, false) => "follow and unfollow",
        (false, true) => "like",
        _ => "follow, unfollow and like",
    };
    let how = if in_chat == ConfirmInChat::All {
        "in the chat or in a form it answers itself"
    } else {
        "in a form it answers itself, whatever --confirm-in-chat says, which closes only the \
         chat"
    };
    format!(
        "with the writes offered, whoever holds the key can call {what} and confirm them, \
         {how}; keep the key to clients you trust."
    )
}

/// One connection, served until it ends or the server stops, when it is told to
/// finish the response it is writing and take no other.
async fn connection(
    stream: Box<dyn Stream>,
    front: Arc<Front>,
    closing: CancelToken,
    seen: Arc<Seen>,
) {
    let service = {
        let seen = Arc::clone(&seen);
        hyper::service::service_fn(move |request| {
            let front = Arc::clone(&front);
            let seen = Arc::clone(&seen);
            async move { Ok::<_, Infallible>(front.answer(request, &seen).await) }
        })
    };
    let mut builder = http1::Builder::new();
    // **Without a timer, the header timeout panics** rather than timing out
    // (hyper's `common/time.rs`), and a buffer under hyper's 8 KiB floor
    // panics too (`max_buf_size`).
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(HEADERS_WITHIN)
        .max_buf_size(BUFFER);
    let stream = Lingering {
        stream: Some(stream),
        seen: Arc::clone(&seen),
    };
    let serving = builder.serve_connection(TokioIo::new(stream), service);
    let mut serving = std::pin::pin!(serving);
    let unasked = async {
        tokio::time::sleep(FIRST_REQUEST_WITHIN).await;
        if seen.asked.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        _ = serving.as_mut() => return,
        // Dropped, which closes it.
        () = unasked => return,
        () = closing.canceled() => {}
    }
    serving.as_mut().graceful_shutdown();
    let _ = serving.await;
}

/// A response, as the SDK writes them.
type Response = http::Response<BoxBody<Bytes, Infallible>>;

/// What stands in front of the SDK's service.
struct Front {
    /// The key, when there is one.
    gate: Option<Gate>,
    /// `--oauth`: what lets a client ask for a token, and tells whose a
    /// token is.
    oauth: Option<oauth::Authorization>,
    /// The `Host` names taken ([`allowed`]), checked ahead of the key.
    hosts: Vec<String>,
    /// The browser origins taken ([`allowed`]), checked ahead of the key.
    origins: Vec<String>,
    service: StreamableHttpService<Server, LocalSessionManager>,
    manager: Arc<LocalSessionManager>,
    /// The sign-in under way, whose relay page [`crate::login::PATH`] reaches.
    logins: Arc<crate::login::Desk>,
    /// The responses to a `POST` not yet sent whole, from when the request
    /// was let in until its body has been written or dropped: what the server
    /// waits for on its way out before it ends the streams.
    answering: Arc<InFlight>,
    /// When each session was last asked anything, and how many of its calls
    /// are being answered: what decides which session a new one closes.
    activity: Activity,
    /// Held from the count of the sessions until the SDK has made the new
    /// one, so that sessions are opened one at a time: of two opened at once
    /// each saw room for itself, and [`MOST_SESSIONS`] was passed.
    opening: tokio::sync::Mutex<()>,
}

impl Front {
    /// What stands in front of `server`, behind `gate`.
    fn new(
        server: Server,
        gate: impl Into<Option<Gate>>,
        config: StreamableHttpServerConfig,
    ) -> Self {
        // Both `#[non_exhaustive]`: built from their defaults, then changed.
        let mut manager = LocalSessionManager::default();
        manager.session_config.keep_alive = Some(SESSION_IDLE);
        let manager = Arc::new(manager);
        let hosts = config.allowed_hosts.clone();
        let origins = config.allowed_origins.clone();
        let logins = Arc::clone(&server.logins);
        let service =
            StreamableHttpService::new(move || Ok(server.clone()), Arc::clone(&manager), config);
        Self {
            gate: gate.into(),
            oauth: None,
            hosts,
            origins,
            service,
            manager,
            logins,
            answering: Arc::new(InFlight::default()),
            activity: Activity::default(),
            opening: tokio::sync::Mutex::new(()),
        }
    }

    /// The same, letting in the clients the person allowed over OAuth too.
    fn with_oauth(mut self, oauth: Option<oauth::Authorization>) -> Self {
        self.oauth = oauth;
        self
    }

    /// A request for the relay page of the sign-in under way (`http/login.rs`):
    /// the `Host` and the `Origin` as for every request, then the relay's
    /// own answer, and nothing when no sign-in is under way.
    async fn relayed(&self, request: Request<Incoming>) -> Response {
        if let Err((status, message)) = check_host(request.headers(), &self.hosts) {
            return plain(status, message, true);
        }
        if foreign_origin(request.headers(), &self.origins) {
            return plain(
                StatusCode::FORBIDDEN,
                "Forbidden: Origin header is not allowed",
                true,
            );
        }
        let Some(at) = self.logins.relayed() else {
            return plain(StatusCode::NOT_FOUND, "Not Found", false);
        };
        let (parts, body) = request.into_parts();
        let Ok(body) = read(&parts.headers, body, MOST_BODY).await else {
            return plain(StatusCode::BAD_REQUEST, "Bad Request", true);
        };
        // As the relay knows it: without this listener's prefix.
        let path = parts
            .uri
            .path_and_query()
            .map_or("/", |path| path.as_str())
            .strip_prefix(crate::login::PATH.trim_end_matches('/'))
            .unwrap_or("/");
        match login::forward(&at.door, path, &parts, body).await {
            Some(answered) => answered,
            None => plain(StatusCode::BAD_GATEWAY, "Bad Gateway", true),
        }
    }

    /// Answers one request, in the order the header gives, noting on `seen`
    /// that it came, and whether it showed the key.
    async fn answer(&self, mut request: Request<Incoming>, seen: &Seen) -> Response {
        seen.asked.store(true, Ordering::SeqCst);
        if request.uri().path().starts_with(crate::login::PATH) {
            return self.relayed(request).await;
        }
        let route = match &self.oauth {
            Some(_) => oauth::Authorization::route(request.uri().path()),
            None => None,
        };
        if request.uri().path() != PATH && route.is_none() {
            return plain(StatusCode::NOT_FOUND, "Not Found", false);
        }
        if let Err((status, message)) = check_host(request.headers(), &self.hosts) {
            tracing::debug!("refused a request to snob mcp: {message}");
            return plain(status, message, true);
        }
        if foreign_origin(request.headers(), &self.origins) {
            tracing::debug!("refused a request to snob mcp: an origin it does not take");
            return plain(
                StatusCode::FORBIDDEN,
                "Forbidden: Origin header is not allowed",
                true,
            );
        }
        if let (Some(oauth), Some(route)) = (&self.oauth, route) {
            return oauth.answer(route, request).await;
        }
        let keyed = self
            .gate
            .as_ref()
            .is_some_and(|gate| gate.lets_in(request.headers()));
        if !keyed {
            let granted = match &self.oauth {
                Some(oauth) => oauth.authorized(request.headers()).await,
                None => None,
            };
            let Some(granted) = granted else {
                tracing::debug!("refused a request to snob mcp: no key or token that is taken");
                return unauthorized(self.oauth.as_ref());
            };
            // The agent the grant names, for the record of what agents did
            // (`agent_of`): the key names none.
            request.extensions_mut().insert(granted.agent);
        }
        seen.keyed.store(true, Ordering::SeqCst);
        // A `GET` is a stream only the server's stopping ends, and is not
        // waited for.
        let answering = (request.method() == Method::POST).then(|| self.answering.enter());
        // A request in a session is that session alive; a `POST` is one of its
        // calls until its answer has been sent, and its session is never closed
        // under it.
        let session = request
            .headers()
            .get("mcp-session-id")
            .and_then(|id| id.to_str().ok())
            .map(Arc::<str>::from);
        let call = match &session {
            Some(id) => {
                self.activity
                    .touch_held(&self.manager, id, request.method() == Method::POST)
                    .await
            }
            None => None,
        };
        let (parts, body) = request.into_parts();
        let body = match read(&parts.headers, body, MOST_BODY).await {
            Ok(body) => body,
            Err(Unread::TooLarge) => {
                seen.cut.store(true, Ordering::SeqCst);
                return plain(StatusCode::PAYLOAD_TOO_LARGE, "Payload Too Large", true);
            }
            Err(Unread::TooSlow) => {
                return plain(StatusCode::REQUEST_TIMEOUT, "Request Timeout", true);
            }
            Err(Unread::Broken) => return plain(StatusCode::BAD_REQUEST, "Bad Request", true),
        };
        let opens = opens_a_session(&parts.method, &parts.headers, &body);
        // The SDK answers an `initialize` once the session is made and has
        // said hello, which asks nobody anything: held for moments.
        let _opening = if opens {
            Some(self.opening.lock().await)
        } else {
            None
        };
        if opens && !self.room_for_a_session().await {
            return plain(
                StatusCode::SERVICE_UNAVAILABLE,
                "Service Unavailable: every session open has a call running; try again once \
                 one has ended",
                false,
            );
        }
        let response = self
            .service
            .handle(Request::from_parts(parts, Full::new(body)))
            .await;
        // The session it opened, alive from now.
        if opens
            && let Some(id) = response
                .headers()
                .get("mcp-session-id")
                .and_then(|id| id.to_str().ok())
        {
            self.activity.touch(&Arc::from(id), false);
        }
        match answering {
            Some(running) => response.map(|body| {
                Answering {
                    body,
                    _running: running,
                    _call: call,
                }
                .boxed()
            }),
            None => response,
        }
    }

    /// Whether a session may be opened now: while fewer than [`MOST_SESSIONS`]
    /// are, and otherwise once the one left idle longest with no call running
    /// has been closed for it.
    async fn room_for_a_session(&self) -> bool {
        let open: Vec<Arc<str>> = self.manager.sessions.read().await.keys().cloned().collect();
        self.activity.keep_only(&open);
        if open.len() < MOST_SESSIONS {
            return true;
        }
        let Some(idlest) = self.activity.idlest(&open) else {
            return false;
        };
        tracing::debug!("closed the session of snob mcp left idle longest, for a new one");
        // Gone already is as good: the place is free either way.
        let _ = self.manager.close_session(&idlest).await;
        self.activity.forget(&idlest);
        true
    }
}

/// What each session has done lately, by its id: when it was last asked
/// anything, and how many of its calls are being answered.
///
/// **Only sessions the manager holds are kept**: the id is whatever the
/// client's `Mcp-Session-Id` says, up to the size of [`BUFFER`], and every
/// request with an id nobody was given is answered 404 by the SDK without a
/// tool being called, so none of the call limits counts it.
#[derive(Default)]
struct Activity(Arc<Mutex<HashMap<Arc<str>, Lately>>>);

#[derive(Debug, Clone, Copy)]
struct Lately {
    last: Instant,
    calls: usize,
}

impl Activity {
    fn seen(&self) -> std::sync::MutexGuard<'_, HashMap<Arc<str>, Lately>> {
        sync::lock(&self.0)
    }

    /// Notes that session `id` was asked something now; for a call, the
    /// call too, until the guard handed back is dropped.
    fn touch(&self, id: &Arc<str>, call: bool) -> Option<Call> {
        let mut seen = self.seen();
        let lately = seen.entry(Arc::clone(id)).or_insert(Lately {
            last: Instant::now(),
            calls: 0,
        });
        lately.last = Instant::now();
        if !call {
            return None;
        }
        lately.calls += 1;
        Some(Call {
            of: Arc::clone(&self.0),
            id: Arc::clone(id),
        })
    }

    /// [`Activity::touch`], for the session a request names, only if `manager`
    /// holds it; an id it does not hold is noted nowhere.
    async fn touch_held(
        &self,
        manager: &LocalSessionManager,
        id: &Arc<str>,
        call: bool,
    ) -> Option<Call> {
        let sessions = manager.sessions.read().await;
        if !sessions.contains_key(id) {
            return None;
        }
        self.touch(id, call)
    }

    /// Forgets the sessions that are not in `open`, so what is kept is
    /// never more than the sessions there are.
    fn keep_only(&self, open: &[Arc<str>]) {
        self.seen().retain(|id, _| open.contains(id));
    }

    fn forget(&self, id: &Arc<str>) {
        self.seen().remove(id);
    }

    /// The session of `open` to close for a new one ([`idlest`]).
    fn idlest(&self, open: &[Arc<str>]) -> Option<Arc<str>> {
        idlest(open, &self.seen())
    }
}

/// Of the sessions `open`, the one with no call running that was asked anything
/// longest ago, a session never seen counting as the oldest.
fn idlest(open: &[Arc<str>], seen: &HashMap<Arc<str>, Lately>) -> Option<Arc<str>> {
    open.iter()
        .filter(|id| seen.get(*id).is_none_or(|lately| lately.calls == 0))
        .min_by_key(|id| seen.get(*id).map(|lately| lately.last))
        .cloned()
}

/// A call of a session being answered, until its answer has been sent or
/// dropped, which is the session's last moment of activity too.
struct Call {
    of: Arc<Mutex<HashMap<Arc<str>, Lately>>>,
    id: Arc<str>,
}

impl Drop for Call {
    fn drop(&mut self) {
        let mut seen = sync::lock(&self.of);
        if let Some(lately) = seen.get_mut(&self.id) {
            lately.calls = lately.calls.saturating_sub(1);
            lately.last = Instant::now();
        }
    }
}

/// A response's body that counts as being answered ([`Front::answering`])
/// until it has been sent whole, or dropped with its connection.
struct Answering {
    body: BoxBody<Bytes, Infallible>,
    /// Held for its drop, which ends the count.
    _running: Running,
    /// The session's call it answers, held for the same reason.
    _call: Option<Call>,
}

impl hyper::body::Body for Answering {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Infallible>>> {
        std::pin::Pin::new(&mut self.body).poll_frame(context)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.body.size_hint()
    }
}

/// Whether a request would open a session: an `initialize` sent with no
/// session, which is what opens one on the revisions before 2026-07-28.
fn opens_a_session(method: &Method, headers: &HeaderMap, body: &[u8]) -> bool {
    method == Method::POST
        && !headers.contains_key("mcp-session-id")
        && serde_json::from_slice::<serde_json::Value>(body).is_ok_and(|message| {
            message.get("method").and_then(|m| m.as_str()) == Some("initialize")
        })
}

/// Why a body was not read.
#[derive(Debug, PartialEq, Eq)]
enum Unread {
    TooLarge,
    TooSlow,
    Broken,
}

/// The body, whole, if it is at most `most` bytes and arrives within
/// [`BODY_WITHIN`].
async fn read(headers: &HeaderMap, mut body: Incoming, most: usize) -> Result<Bytes, Unread> {
    let announced = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok())
        .and_then(|length| length.parse::<u64>().ok());
    if announced.is_some_and(|length| length > most as u64) {
        return Err(Unread::TooLarge);
    }
    let whole = async {
        let mut collected = Vec::new();
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|_| Unread::Broken)?;
            if let Ok(data) = frame.into_data() {
                if data.len() > most - collected.len() {
                    return Err(Unread::TooLarge);
                }
                collected.extend_from_slice(&data);
            }
        }
        Ok(Bytes::from(collected))
    };
    tokio::time::timeout(BODY_WITHIN, whole)
        .await
        .unwrap_or(Err(Unread::TooSlow))
}

/// A short answer of ours.
fn plain(status: StatusCode, said: &'static str, close: bool) -> Response {
    let mut response = http::Response::new(Full::new(Bytes::from_static(said.as_bytes())).boxed());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if close {
        headers.insert(
            header::CONNECTION,
            header::HeaderValue::from_static("close"),
        );
    }
    response
}

/// Checks the request's `Host` header against `hosts`, ahead of the key:
/// missing or malformed is 400, and one not in `hosts` is 403, matching the
/// SDK's own host check (case-insensitive, IPv6 brackets dropped, port ignored).
fn check_host(headers: &HeaderMap, hosts: &[String]) -> Result<(), (StatusCode, &'static str)> {
    let Some(raw) = headers.get(header::HOST) else {
        return Err((StatusCode::BAD_REQUEST, "Bad Request: Missing Host header"));
    };
    let Some(host) = raw.to_str().ok().and_then(host_of) else {
        return Err((StatusCode::BAD_REQUEST, "Bad Request: Invalid Host header"));
    };
    let taken = hosts
        .iter()
        .any(|allowed| allowed.trim_matches(['[', ']']).eq_ignore_ascii_case(&host));
    if taken {
        Ok(())
    } else {
        Err((
            StatusCode::FORBIDDEN,
            "Forbidden: Host header is not allowed",
        ))
    }
}

/// A `Host` header's host part, without brackets or port, as [`check_host`]
/// compares it. Rejects userinfo, empty hosts, and trailing garbage.
fn host_of(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains('@') {
        return None;
    }
    let authority = http::uri::Authority::try_from(trimmed).ok()?;
    let host = authority.host().trim_matches(['[', ']']);
    if host.is_empty() {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// Whether the request names an `Origin` that is none of `origins`: "If the
/// `Origin` header is present and invalid, servers MUST respond with HTTP 403
/// Forbidden", ahead of any key. Read as the SDK reads it (scheme and host in
/// any case, a host's brackets dropped, a port left out the scheme's own), so
/// that what is refused here is what the SDK refuses behind the key; one
/// that is not text, not an origin, or `null` is refused too.
fn foreign_origin(headers: &HeaderMap, origins: &[String]) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return false;
    };
    let Some(origin) = origin.to_str().ok().and_then(origin_of) else {
        return true;
    };
    !origins
        .iter()
        .filter_map(|taken| origin_of(taken))
        .any(|taken| taken == origin)
}

/// An origin's scheme, host and port, as [`foreign_origin`] compares them.
fn origin_of(text: &str) -> Option<(String, String, u16)> {
    let uri = http::Uri::try_from(text.trim()).ok()?;
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    let authority = uri.authority()?;
    let port = authority.port_u16().or(match scheme.as_str() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    })?;
    let host = authority
        .host()
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    Some((scheme, host, port))
}

/// No key, or not the key: 401, with the scheme a client is to use, and the
/// connection closed, so that guessing costs a connection a guess. With
/// `--oauth` it also says where a client finds how to be allowed.
fn unauthorized(oauth: Option<&oauth::Authorization>) -> Response {
    let mut response = plain(StatusCode::UNAUTHORIZED, "Unauthorized", true);
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        match oauth {
            Some(oauth) => oauth.challenge(),
            None => header::HeaderValue::from_static("Bearer realm=\"snob\""),
        },
    );
    response
}

/// What a request presents in `Authorization: Bearer`, the scheme in any
/// case, as RFC 9110 has it.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
}

/// The key, as the server holds it to check a request: not the key itself, but
/// its signature under a key drawn at start, against which what a client
/// presents is signed and compared.
struct Gate {
    under: Secret,
    expected: String,
    fingerprint: String,
}

impl Gate {
    fn new(key: &key::Key) -> Result<Self> {
        use base64::Engine as _;
        let mut bytes = [0u8; 32];
        crate::random::fill_random(&mut bytes)
            .context("the system would not hand out random bytes")?;
        let under = Secret::new(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes));
        zeroize::Zeroize::zeroize(&mut bytes);
        Ok(Self {
            expected: sign::sign(key.expose(), &under),
            under,
            fingerprint: key.fingerprint(),
        })
    }

    /// Whether the request carries the key: `Authorization: Bearer <key>`.
    fn lets_in(&self, headers: &HeaderMap) -> bool {
        let Some(presented) = bearer(headers) else {
            return false;
        };
        sign::same(
            sign::sign(presented, &self.under).as_bytes(),
            self.expected.as_bytes(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bound to one loopback family, the server holds the same port of the
    /// other, and does not start on a named port somebody else holds there;
    /// bound anywhere else in 127/8 it holds nothing more.
    #[tokio::test]
    async fn the_other_loopback_family_is_held_or_the_server_does_not_start() {
        let Ok(stranger) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await else {
            // No IPv6 here: nobody can listen on it either.
            return;
        };
        let port = stranger.local_addr().unwrap().port();
        let ours = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let refused = twin(ours, true, Some(key::Source::Keyring))
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("taken by another process"));
        assert!(
            twin(ours, false, Some(key::Source::Keyring))
                .await
                .unwrap()
                .is_none()
        );
        drop(stranger);

        let held = twin(ours, true, Some(key::Source::Keyring))
            .await
            .unwrap()
            .expect("[::1] is free now");
        assert_eq!(
            held.local_addr().unwrap(),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port)
        );
        let elsewhere = SocketAddr::new("127.0.0.2".parse().unwrap(), port);
        assert!(
            twin(elsewhere, true, Some(key::Source::Keyring))
                .await
                .unwrap()
                .is_none()
        );
    }

    /// A process holding the other family's wildcard with exclusive use, as
    /// any user may on Windows, is handed the connections to `[::1]`, though
    /// binding `[::1]` then fails with access denied rather than in use: the
    /// server does not start on a named port.
    ///
    /// Listening on `[::]` makes Windows Firewall ask about the test binary,
    /// a new path on every build, so it runs on CI or with
    /// `SNOB_TEST_WILDCARD=1` only.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_wildcard_held_with_exclusive_use_is_taken_too() {
        if std::env::var_os("CI").is_none() && std::env::var_os("SNOB_TEST_WILDCARD").is_none() {
            eprintln!("skipped: set SNOB_TEST_WILDCARD=1 to listen on [::] here");
            return;
        }
        let Some(stranger) = exclusive_ipv6_wildcard() else {
            // No IPv6 here: nobody can listen on it either.
            return;
        };
        let port = stranger.local_addr().unwrap().port();
        let ours = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let refused = twin(ours, true, Some(key::Source::Keyring))
            .await
            .unwrap_err();
        assert!(
            refused.to_string().contains("taken by another process"),
            "{refused}"
        );
        assert!(
            twin(ours, false, Some(key::Source::Keyring))
                .await
                .unwrap()
                .is_none()
        );
    }

    /// A listener on `[::]` and a port the system picks, bound with
    /// `SO_EXCLUSIVEADDRUSE`; none where IPv6 is not there.
    #[cfg(windows)]
    fn exclusive_ipv6_wildcard() -> Option<std::net::TcpListener> {
        use std::os::windows::io::{FromRawSocket, RawSocket};
        use windows_sys::Win32::Networking::WinSock::{
            AF_INET6, INVALID_SOCKET, IPPROTO_TCP, SO_EXCLUSIVEADDRUSE, SOCK_STREAM, SOCKADDR_IN6,
            SOL_SOCKET, WSADATA, WSAStartup, bind, listen, setsockopt, socket,
        };
        // SAFETY: `WSADATA` is a plain C structure, for which all zeros is a
        // valid value; `WSAStartup` fills it in.
        let mut data: WSADATA = unsafe { std::mem::zeroed() };
        // SAFETY: `data` is a valid, writable `WSADATA` for the whole call.
        // Winsock counts its starts, so this one alongside std's is harmless.
        if unsafe { WSAStartup(0x0202, &mut data) } != 0 {
            return None;
        }
        // SAFETY: a plain call with constant arguments; the result is checked.
        let raw = unsafe { socket(i32::from(AF_INET6), SOCK_STREAM, IPPROTO_TCP) };
        if raw == INVALID_SOCKET {
            return None;
        }
        // SAFETY: `raw` is a socket just opened that nothing else owns; from
        // here on the listener owns it and closes it on drop.
        let listener = unsafe { std::net::TcpListener::from_raw_socket(raw as RawSocket) };
        let on: i32 = 1;
        // SAFETY: the option points at an `i32` that outlives the call, and
        // the length given is its size.
        let set = unsafe {
            setsockopt(
                raw,
                SOL_SOCKET,
                SO_EXCLUSIVEADDRUSE,
                (&raw const on).cast(),
                size_of::<i32>() as i32,
            )
        };
        assert_eq!(set, 0, "SO_EXCLUSIVEADDRUSE");
        // SAFETY: all zeros in a `SOCKADDR_IN6` is `[::]` and port 0, once
        // the family is set.
        let mut any: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
        any.sin6_family = AF_INET6;
        // SAFETY: the address points at a `SOCKADDR_IN6` that outlives the
        // call, and the length given is its size.
        let bound = unsafe {
            bind(
                raw,
                (&raw const any).cast(),
                size_of::<SOCKADDR_IN6>() as i32,
            )
        };
        if bound != 0 {
            return None;
        }
        // SAFETY: `raw` is the bound socket the listener owns.
        assert_eq!(unsafe { listen(raw, 1) }, 0, "listen");
        Some(listener)
    }

    /// The warning with `--allow-writes` says that whoever holds the key can
    /// confirm the writes, through a form it answers, whatever
    /// `--confirm-in-chat` says, and through the chat too only under `all`.
    #[test]
    fn the_writes_warning_says_a_key_holder_confirms_them_whatever_the_chat_allows() {
        for in_chat in [
            ConfirmInChat::None,
            ConfirmInChat::Lists,
            ConfirmInChat::All,
        ] {
            let said = writes_warning(Writes::both(true), in_chat);
            assert!(
                said.contains(
                    "whoever holds the key can call follow, unfollow and like and confirm"
                ),
                "{said}"
            );
            assert!(said.contains("a form it answers itself"), "{said}");
            assert_eq!(
                said.contains("in the chat or"),
                in_chat == ConfirmInChat::All,
                "{said}"
            );
        }
        assert!(
            writes_warning(Writes::both(true), ConfirmInChat::Lists)
                .contains("closes only the chat")
        );
    }

    /// A request naming a session the manager does not hold, which the SDK
    /// answers 404 past every call limit, leaves nothing behind however many
    /// come and however long their ids; one the manager holds is noted, and
    /// its call counted.
    #[tokio::test]
    async fn only_a_session_the_manager_holds_is_noted() {
        let manager = LocalSessionManager::default();
        let activity = Activity::default();
        for n in 0..1_000 {
            let made_up: Arc<str> = Arc::from(format!("{n}{}", "x".repeat(BUFFER / 2)));
            assert!(
                activity
                    .touch_held(&manager, &made_up, true)
                    .await
                    .is_none()
            );
            assert!(
                activity
                    .touch_held(&manager, &made_up, false)
                    .await
                    .is_none()
            );
        }
        assert!(activity.seen().is_empty(), "made-up ids were kept");

        let (id, _transport) = manager.create_session().await.unwrap();
        let call = activity.touch_held(&manager, &id, true).await;
        assert!(call.is_some(), "a held session's call is counted");
        assert_eq!(activity.seen().get(&id).map(|lately| lately.calls), Some(1));
        drop(call);
        assert_eq!(activity.seen().get(&id).map(|lately| lately.calls), Some(0));
        assert_eq!(activity.seen().len(), 1);
        manager.close_session(&id).await.unwrap();
    }

    /// The same, through the request path: over HTTP to a [`Front`] as
    /// [`serve`] builds it, requests that name a session nobody was given,
    /// each answered 404, leave nothing in what [`Front::answer`] notes, and
    /// the one session opened is all it holds. [`Activity::touch`] called on
    /// a request's own header would keep every one of them.
    #[tokio::test]
    async fn a_request_naming_a_session_nobody_was_given_is_noted_nowhere() {
        let key = key::Key::generate().unwrap();
        let settings = Settings {
            writes: Writes::default(),
            downloads: None,
            any_account: false,
            naming: false,
            pinned: None,
            in_chat: None,
            writes_a_day: None,
            max_wait: None,
            card: false,
        };
        // No tool is called, so the binary is never started.
        let launch = child::Launch::new(std::path::PathBuf::from("snob"), Vec::new());
        let closing = CancelToken::default();
        let server = Server::new(
            crate::front::sandboxed(
                &std::env::temp_dir().join("snob-mcp-never-opened"),
                "snob".into(),
            ),
            launch,
            &settings,
            ConfirmInChat::Lists,
            closing.clone(),
        )
        .unwrap();
        let front = Arc::new(Front::new(
            server,
            Gate::new(&key).unwrap(),
            config(IpAddr::V4(Ipv4Addr::LOCALHOST), None),
        ));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}{PATH}", listener.local_addr().unwrap());
        let serving = {
            let front = Arc::clone(&front);
            let closing = closing.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(connection(
                        Box::new(stream),
                        Arc::clone(&front),
                        closing.clone(),
                        Arc::new(Seen::default()),
                    ));
                }
            })
        };

        let http = reqwest::Client::new();
        let post = async |session: Option<&str>, message: String| {
            let mut request = http
                .post(&url)
                .bearer_auth(key.expose())
                .header("Content-Type", "application/json")
                .header("Accept", "application/json, text/event-stream")
                .body(message);
            if let Some(id) = session {
                request = request
                    .header("Mcp-Session-Id", id)
                    .header("MCP-Protocol-Version", "2025-11-25");
            }
            let response = request.send().await.unwrap();
            let status = response.status().as_u16();
            let session = response
                .headers()
                .get("mcp-session-id")
                .and_then(|id| id.to_str().ok())
                .map(str::to_string);
            // Read whole, so the call it answered has ended.
            let _ = response.bytes().await;
            (status, session)
        };

        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
        let (status, session) = post(None, hello.to_string()).await;
        assert_eq!(status, 200);
        let session = session.expect("a session id");
        let initialized = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        let (status, _) = post(Some(&session), initialized.to_string()).await;
        assert_eq!(status, 202);

        for n in 0..64 {
            let made_up = format!("{n}{}", "x".repeat(BUFFER / 4));
            let ping = format!(r#"{{"jsonrpc":"2.0","id":{},"method":"ping"}}"#, n + 2);
            let (status, _) = post(Some(&made_up), ping).await;
            assert_eq!(status, 404, "a session nobody was given");
        }
        let ping = r#"{"jsonrpc":"2.0","id":100,"method":"ping"}"#;
        let (status, _) = post(Some(&session), ping.to_string()).await;
        assert_eq!(status, 200, "the session opened is still served");

        let noted: Vec<Arc<str>> = front.activity.seen().keys().cloned().collect();
        assert_eq!(noted.len(), 1, "sessions nobody was given were noted");
        assert_eq!(&*noted[0], session.as_str());

        closing.cancel();
        serving.abort();
        let _ = front.manager.close_session(&Arc::from(session)).await;
    }

    /// Sessions opened at the same moment are still at most
    /// [`MOST_SESSIONS`]: each one that finds no room closes the idlest
    /// before it is made, and no two count the same room as theirs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sessions_opened_at_once_do_not_pass_the_most_there_may_be() {
        let key = key::Key::generate().unwrap();
        let settings = Settings {
            writes: Writes::default(),
            downloads: None,
            any_account: false,
            naming: false,
            pinned: None,
            in_chat: None,
            writes_a_day: None,
            max_wait: None,
            card: false,
        };
        // No tool is called, so the binary is never started.
        let launch = child::Launch::new(std::path::PathBuf::from("snob"), Vec::new());
        let closing = CancelToken::default();
        let server = Server::new(
            crate::front::sandboxed(
                &std::env::temp_dir().join("snob-mcp-never-opened"),
                "snob".into(),
            ),
            launch,
            &settings,
            ConfirmInChat::Lists,
            closing.clone(),
        )
        .unwrap();
        let front = Arc::new(Front::new(
            server,
            Gate::new(&key).unwrap(),
            config(IpAddr::V4(Ipv4Addr::LOCALHOST), None),
        ));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}{PATH}", listener.local_addr().unwrap());
        let serving = {
            let front = Arc::clone(&front);
            let closing = closing.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(connection(
                        Box::new(stream),
                        Arc::clone(&front),
                        closing.clone(),
                        Arc::new(Seen::default()),
                    ));
                }
            })
        };

        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
        for _ in 0..4 {
            let mut opening = JoinSet::new();
            for _ in 0..MOST_SESSIONS * 2 {
                let (url, key) = (url.clone(), key.expose().to_string());
                opening.spawn(async move {
                    let response = reqwest::Client::new()
                        .post(&url)
                        .bearer_auth(key)
                        .header("Content-Type", "application/json")
                        .header("Accept", "application/json, text/event-stream")
                        .body(hello)
                        .send()
                        .await
                        .unwrap();
                    assert_eq!(response.status().as_u16(), 200);
                    let _ = response.bytes().await;
                });
            }
            while let Some(opened) = opening.join_next().await {
                opened.unwrap();
            }
            let open = front.manager.sessions.read().await.len();
            assert!(open <= MOST_SESSIONS, "{open} sessions are open");
        }

        closing.cancel();
        serving.abort();
        let open: Vec<Arc<str>> = front
            .manager
            .sessions
            .read()
            .await
            .keys()
            .cloned()
            .collect();
        for id in open {
            let _ = front.manager.close_session(&id).await;
        }
    }

    /// A new session closes the one asked anything longest ago that has no
    /// call running, one never seen first; with a call running in every one,
    /// none.
    #[test]
    fn the_session_closed_for_a_new_one_is_the_idlest_with_no_call_running() {
        let activity = Activity::default();
        let [a, b, c]: [Arc<str>; 3] = ["a", "b", "c"].map(Arc::from);
        let open = [a.clone(), b.clone(), c.clone()];
        let _a = activity.touch(&a, false);
        let _b = activity.touch(&b, false);
        assert_eq!(activity.idlest(&open), Some(c.clone()), "never seen");
        let _c = activity.touch(&c, false);
        assert_eq!(activity.idlest(&open), Some(a.clone()));
        let call = activity.touch(&a, true);
        assert_eq!(activity.idlest(&open), Some(b.clone()), "a has a call");
        let calls = [activity.touch(&b, true), activity.touch(&c, true)];
        assert_eq!(activity.idlest(&open), None, "every one has a call");
        drop(call);
        drop(calls);
        assert_eq!(activity.idlest(&open), Some(a.clone()), "a ended first");
        activity.keep_only(std::slice::from_ref(&b));
        assert_eq!(activity.seen().len(), 1);
    }

    #[test]
    fn only_a_loopback_address_with_a_port_is_listened_on() {
        assert_eq!(
            loopback("127.0.0.1:8750").unwrap(),
            "127.0.0.1:8750".parse().unwrap()
        );
        assert_eq!(loopback("[::1]:0").unwrap(), "[::1]:0".parse().unwrap());
        assert_eq!(
            loopback("localhost:8750").unwrap(),
            "127.0.0.1:8750".parse().unwrap()
        );
        assert!(
            loopback("127.0.0.2:8750").is_ok(),
            "all of 127/8 is loopback"
        );
        for refused in [
            "0.0.0.0:8750",
            "[::]:8750",
            "192.168.1.10:8750",
            "8.8.8.8:443",
            "example.com:8750",
            "127.0.0.1",
            "localhost",
            "localhost:x",
        ] {
            let why = loopback(refused).unwrap_err();
            assert!(why.contains("tunnel"), "{refused}: {why}");
        }
    }

    #[test]
    fn a_socket_is_listened_on_only_where_there_are_sockets() {
        assert_eq!(
            listen_at("127.0.0.1:8750").unwrap(),
            ListenAt::Address("127.0.0.1:8750".parse().unwrap())
        );
        let refused = listen_at("0.0.0.0:8750").unwrap_err();
        assert!(refused.contains("tunnel"), "{refused}");
        if cfg!(unix) {
            assert_eq!(listen_at("socket").unwrap(), ListenAt::Socket);
            assert!(refused.contains("\"socket\""), "{refused}");
        } else {
            let refused = listen_at("socket").unwrap_err();
            assert!(refused.contains("127.0.0.1:8750"), "{refused}");
        }
        // The word itself, not a path to a socket.
        assert!(listen_at("/tmp/mcp.sock").is_err());
    }

    #[test]
    fn a_public_url_is_https_with_a_host() {
        assert!(public_url("https://snob.example.com").is_ok());
        assert!(public_url("https://snob.example.com:8443/mcp").is_ok());
        assert!(public_url("http://snob.example.com").is_err());
        assert!(public_url("snob.example.com").is_err());
        assert!(public_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn loopback_and_the_public_host_are_the_hosts_taken() {
        let home = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let (hosts, origins) = allowed(home, None);
        assert_eq!(hosts, ["localhost", "127.0.0.1", "::1"]);
        assert!(origins.is_empty(), "no browser origin at all");
        let (hosts, _) = allowed("::1".parse().unwrap(), None);
        assert_eq!(hosts, ["localhost", "127.0.0.1", "::1"]);

        // Bound elsewhere in 127/8, the address a client is told is taken.
        let (hosts, _) = allowed("127.0.0.2".parse().unwrap(), None);
        assert_eq!(hosts, ["localhost", "127.0.0.1", "::1", "127.0.0.2"]);

        let public = public_url("https://snob.example.com/mcp").unwrap();
        let (hosts, origins) = allowed(home, Some(&public));
        assert_eq!(hosts.last().unwrap(), "snob.example.com");
        assert_eq!(origins, ["https://snob.example.com:443"]);

        let public = public_url("https://snob.example.com:8443").unwrap();
        let (_, origins) = allowed(home, Some(&public));
        assert_eq!(origins, ["https://snob.example.com:8443"]);
    }

    /// At the cap, the oldest connection that has not shown the key makes
    /// room; when every one has shown it, a new one is refused.
    #[tokio::test]
    async fn a_connection_without_the_key_makes_room_for_one_with_it() {
        let mut tasks = JoinSet::new();
        let mut open = Open::default();
        let mut seen = Vec::new();
        for _ in 0..MOST_CONNECTIONS {
            assert!(open.admit());
            let one = Arc::new(Seen::default());
            let task = tasks.spawn(std::future::pending::<()>());
            open.push(Arc::clone(&one), task);
            seen.push(one);
        }
        // Every one but the third has shown the key.
        for (n, one) in seen.iter().enumerate() {
            one.keyed.store(n != 2, Ordering::SeqCst);
        }
        assert!(open.admit(), "the one without the key makes room");
        assert_eq!(open.0.len(), MOST_CONNECTIONS - 1);
        assert!(
            open.0
                .iter()
                .all(|(one, _)| one.keyed.load(Ordering::SeqCst)),
            "the one without the key is the one that went"
        );
        let keyed = Arc::new(Seen::default());
        keyed.keyed.store(true, Ordering::SeqCst);
        open.push(keyed, tasks.spawn(std::future::pending::<()>()));
        assert!(!open.admit(), "every one open has shown the key");
        tasks.abort_all();
    }

    #[test]
    fn only_the_key_as_a_bearer_lets_a_request_in() {
        let key = key::Key::generate().unwrap();
        let gate = Gate::new(&key).unwrap();
        let with = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, value.parse().unwrap());
            gate.lets_in(&headers)
        };
        assert!(with(&format!("Bearer {}", key.expose())));
        assert!(with(&format!("bearer {}", key.expose())), "any case");
        assert!(with(&format!("BEARER {} ", key.expose())));
        assert!(!with(&format!("Basic {}", key.expose())));
        assert!(!with(key.expose()), "no scheme");
        assert!(!with(&format!("Bearer {}x", key.expose())));
        assert!(!with("Bearer "));
        let other = key::Key::generate().unwrap();
        assert!(!with(&format!("Bearer {}", other.expose())));
        assert!(!gate.lets_in(&HeaderMap::new()));
        // What the server keeps is not the key.
        assert!(!gate.expected.contains(key.expose()));
    }

    #[test]
    fn an_origin_is_foreign_unless_it_is_one_taken() {
        let taken = ["https://snob.example.com:443".to_string()];
        let with = |origin: Option<&str>| {
            let mut headers = HeaderMap::new();
            if let Some(origin) = origin {
                headers.insert(header::ORIGIN, origin.parse().unwrap());
            }
            foreign_origin(&headers, &taken)
        };
        assert!(!with(None), "no origin is no browser");
        assert!(!with(Some("https://snob.example.com")));
        assert!(!with(Some("https://snob.example.com:443")));
        assert!(!with(Some("HTTPS://Snob.Example.com")), "any case");
        for foreign in [
            "https://snob.example.com:8443",
            "http://snob.example.com",
            "https://evil.example.com",
            "https://snob.example.com.evil.example",
            "null",
            "not an origin",
            "",
        ] {
            assert!(with(Some(foreign)), "{foreign:?}");
        }
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ORIGIN,
            header::HeaderValue::from_bytes(b"https://\xffsnob").unwrap(),
        );
        assert!(foreign_origin(&headers, &taken), "not text");
        assert!(
            foreign_origin(&headers, &[]),
            "with no origin taken, every one is foreign"
        );
    }

    /// A relay that answers every request with the head it was sent.
    async fn echoing_relay() -> SocketAddr {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut seen = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !seen.windows(4).any(|end| end == b"\r\n\r\n") {
                        match stream.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => seen.extend_from_slice(&chunk[..read]),
                        }
                    }
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\n\r\n",
                        seen.len()
                    );
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&seen).await;
                });
            }
        });
        at
    }

    /// The login page of the sign-in under way is reached under `/login/`
    /// with no MCP key, and of nothing else: not before one runs, not after
    /// it ended, not from a foreign origin. The relay is asked under its own
    /// computer's name, and is handed neither the MCP key nor a cookie.
    #[tokio::test]
    async fn the_login_page_is_reached_while_a_sign_in_is_under_way() {
        let key = key::Key::generate().unwrap();
        let settings = Settings {
            writes: Writes::default(),
            downloads: None,
            any_account: false,
            naming: false,
            pinned: None,
            in_chat: None,
            writes_a_day: None,
            max_wait: None,
            card: false,
        };
        let launch = child::Launch::new(std::path::PathBuf::from("snob"), Vec::new());
        let closing = CancelToken::default();
        let server = Server::new(
            crate::front::sandboxed(
                &std::env::temp_dir().join("snob-mcp-never-opened"),
                "snob".into(),
            ),
            launch,
            &settings,
            ConfirmInChat::Lists,
            closing.clone(),
        )
        .unwrap();
        let public = public_url("https://snob.example.com/mcp").unwrap();
        let front = Arc::new(Front::new(
            server,
            Gate::new(&key).unwrap(),
            config(IpAddr::V4(Ipv4Addr::LOCALHOST), Some(&public)),
        ));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let here = format!("http://{}", listener.local_addr().unwrap());
        {
            let front = Arc::clone(&front);
            let closing = closing.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(connection(
                        Box::new(stream),
                        Arc::clone(&front),
                        closing.clone(),
                        Arc::new(Seen::default()),
                    ));
                }
            });
        }
        let get = async |path: &str, origin: Option<&str>| {
            let mut request = reqwest::Client::new()
                .get(format!("{here}{path}"))
                .bearer_auth(key.expose())
                .header("Cookie", "sessionid=never")
                .header("X-Snob-Key", "the-page-key");
            if let Some(origin) = origin {
                request = request.header("Origin", origin);
            }
            let response = request.send().await.unwrap();
            let status = response.status().as_u16();
            (status, response.text().await.unwrap_or_default())
        };

        assert_eq!(get("/login/token", None).await.0, 404, "no sign-in runs");

        let under = front.logins.relaying(
            snob_engine::accounts::relay::Door::Tcp(echoing_relay().await),
            "token",
        );
        let (status, asked) = get("/login/events?since=3", None).await;
        assert_eq!(status, 200, "{asked}");
        let asked = asked.to_ascii_lowercase();
        assert!(
            asked.starts_with("get /events?since=3 http/1.1\r\n"),
            "{asked}"
        );
        assert!(asked.contains("host: 127.0.0.1\r\n"), "{asked}");
        assert!(asked.contains("x-snob-key: the-page-key\r\n"), "{asked}");
        assert!(
            !asked.contains("authorization") && !asked.contains("cookie"),
            "{asked}"
        );

        let (status, asked) = get("/login/input", Some("https://snob.example.com")).await;
        assert_eq!(status, 200, "{asked}");
        assert!(
            asked
                .to_ascii_lowercase()
                .contains("origin: http://127.0.0.1\r\n"),
            "the relay takes input from its own page alone: {asked}"
        );
        assert_eq!(
            get("/login/input", Some("https://evil.example.com"))
                .await
                .0,
            403
        );

        front.logins.ended(&under);
        assert_eq!(get("/login/token", None).await.0, 404, "it ended");
    }

    /// An `Origin` not taken is answered 403 whether the key comes with it
    /// or not, before the key is looked at; with no `Origin`, or one taken,
    /// the key decides as before: 401 without it, served with it.
    #[tokio::test]
    async fn a_foreign_origin_is_forbidden_before_the_key_is_looked_at() {
        let key = key::Key::generate().unwrap();
        let settings = Settings {
            writes: Writes::default(),
            downloads: None,
            any_account: false,
            naming: false,
            pinned: None,
            in_chat: None,
            writes_a_day: None,
            max_wait: None,
            card: false,
        };
        // No tool is called, so the binary is never started.
        let launch = child::Launch::new(std::path::PathBuf::from("snob"), Vec::new());
        let closing = CancelToken::default();
        let server = Server::new(
            crate::front::sandboxed(
                &std::env::temp_dir().join("snob-mcp-never-opened"),
                "snob".into(),
            ),
            launch,
            &settings,
            ConfirmInChat::Lists,
            closing.clone(),
        )
        .unwrap();
        let public = public_url("https://snob.example.com/mcp").unwrap();
        let front = Arc::new(Front::new(
            server,
            Gate::new(&key).unwrap(),
            config(IpAddr::V4(Ipv4Addr::LOCALHOST), Some(&public)),
        ));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}{PATH}", listener.local_addr().unwrap());
        let serving = {
            let front = Arc::clone(&front);
            let closing = closing.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(connection(
                        Box::new(stream),
                        Arc::clone(&front),
                        closing.clone(),
                        Arc::new(Seen::default()),
                    ));
                }
            })
        };

        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
        let wrong = key::Key::generate().unwrap();
        let post = async |origin: Option<&str>, bearer: Option<&str>| {
            let mut request = reqwest::Client::new()
                .post(&url)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json, text/event-stream")
                .body(hello);
            if let Some(origin) = origin {
                request = request.header("Origin", origin);
            }
            if let Some(bearer) = bearer {
                request = request.bearer_auth(bearer);
            }
            let response = request.send().await.unwrap();
            let status = response.status().as_u16();
            let _ = response.bytes().await;
            status
        };

        let foreign = Some("https://evil.example.com");
        assert_eq!(post(foreign, None).await, 403, "a foreign origin, no key");
        assert_eq!(
            post(foreign, Some(wrong.expose())).await,
            403,
            "a foreign origin, not the key"
        );
        assert_eq!(
            post(foreign, Some(key.expose())).await,
            403,
            "a foreign origin, the key"
        );
        assert_eq!(post(Some("null"), None).await, 403, "an opaque origin");
        let taken = Some("https://snob.example.com");
        assert_eq!(post(None, None).await, 401, "no origin, no key");
        assert_eq!(post(taken, None).await, 401, "an origin taken, no key");
        assert_eq!(
            post(taken, Some(wrong.expose())).await,
            401,
            "an origin taken, not the key"
        );
        assert_eq!(post(taken, Some(key.expose())).await, 200);
        assert_eq!(post(None, Some(key.expose())).await, 200);

        closing.cancel();
        serving.abort();
        let open: Vec<Arc<str>> = front
            .manager
            .sessions
            .read()
            .await
            .keys()
            .cloned()
            .collect();
        for id in open {
            let _ = front.manager.close_session(&id).await;
        }
    }

    #[test]
    fn host_header_is_checked_case_insensitively_and_without_port_or_brackets() {
        let taken = vec![
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
            "snob.example.com".to_string(),
        ];
        let with = |value: Option<&str>| {
            let mut headers = HeaderMap::new();
            if let Some(value) = value {
                headers.insert(header::HOST, value.parse().unwrap());
            }
            check_host(&headers, &taken)
        };
        for ok in [
            "localhost",
            "LOCALHOST:8750",
            "127.0.0.1:8750",
            "[::1]",
            "[::1]:8750",
            "Snob.Example.Com:443",
        ] {
            assert_eq!(with(Some(ok)), Ok(()), "{ok:?}");
        }
        assert_eq!(with(None).unwrap_err().0, StatusCode::BAD_REQUEST);
        for malformed in ["", "user@localhost", "bad host:80", "localhost/mcp"] {
            assert_eq!(
                with(Some(malformed)).unwrap_err().0,
                StatusCode::BAD_REQUEST,
                "{malformed:?}"
            );
        }
        for foreign in ["evil.example.com", "evil.example.com:8750", "192.168.1.20"] {
            assert_eq!(
                with(Some(foreign)).unwrap_err().0,
                StatusCode::FORBIDDEN,
                "{foreign:?}"
            );
        }
    }

    /// A `Host` not taken is answered 403 whether the key comes with it or not,
    /// before the key is looked at.
    #[tokio::test]
    async fn a_foreign_host_is_forbidden_before_the_key_is_looked_at() {
        let key = key::Key::generate().unwrap();
        let settings = Settings {
            writes: Writes::default(),
            downloads: None,
            any_account: false,
            naming: false,
            pinned: None,
            in_chat: None,
            writes_a_day: None,
            max_wait: None,
            card: false,
        };
        let launch = child::Launch::new(std::path::PathBuf::from("snob"), Vec::new());
        let closing = CancelToken::default();
        let server = Server::new(
            crate::front::sandboxed(
                &std::env::temp_dir().join("snob-mcp-never-opened"),
                "snob".into(),
            ),
            launch,
            &settings,
            ConfirmInChat::Lists,
            closing.clone(),
        )
        .unwrap();
        let front = Arc::new(Front::new(
            server,
            Gate::new(&key).unwrap(),
            config(IpAddr::V4(Ipv4Addr::LOCALHOST), None),
        ));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let serving = {
            let front = Arc::clone(&front);
            let closing = closing.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(connection(
                        Box::new(stream),
                        Arc::clone(&front),
                        closing.clone(),
                        Arc::new(Seen::default()),
                    ));
                }
            })
        };

        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
        let wrong = key::Key::generate().unwrap();
        let raw_post = async |host: &str, bearer: Option<&str>| {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut tcp = TcpStream::connect(addr).await.unwrap();
            let auth =
                bearer.map_or_else(String::new, |k| format!("Authorization: Bearer {k}\r\n"));
            let req = format!(
                "POST {PATH} HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{hello}",
                hello.len()
            );
            tcp.write_all(req.as_bytes()).await.unwrap();
            let mut buf = Vec::new();
            tcp.read_to_end(&mut buf).await.unwrap();
            let head = String::from_utf8_lossy(&buf);
            let status: u16 = head
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            status
        };

        assert_eq!(raw_post("evil.example.com", None).await, 403);
        assert_eq!(
            raw_post("evil.example.com", Some(wrong.expose())).await,
            403
        );
        assert_eq!(raw_post("evil.example.com", Some(key.expose())).await, 403);
        assert_eq!(
            raw_post(&format!("127.0.0.1:{}", addr.port()), None).await,
            401
        );
        assert_eq!(
            raw_post(&format!("127.0.0.1:{}", addr.port()), Some(key.expose())).await,
            200
        );

        closing.cancel();
        serving.abort();
        let open: Vec<Arc<str>> = front
            .manager
            .sessions
            .read()
            .await
            .keys()
            .cloned()
            .collect();
        for id in open {
            let _ = front.manager.close_session(&id).await;
        }
    }

    #[test]
    fn only_an_initialize_with_no_session_opens_one() {
        let mut none = HeaderMap::new();
        let hello = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let call = br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{}}"#;
        assert!(opens_a_session(&Method::POST, &none, hello));
        assert!(!opens_a_session(&Method::POST, &none, call));
        assert!(!opens_a_session(&Method::GET, &none, hello));
        assert!(!opens_a_session(&Method::POST, &none, b"not json"));
        none.insert("mcp-session-id", "abc".parse().unwrap());
        assert!(!opens_a_session(&Method::POST, &none, hello));
    }

    #[test]
    fn a_refusal_closes_its_connection() {
        let refused = unauthorized(None);
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(refused.headers()[header::CONNECTION], "close");
        assert_eq!(
            refused.headers()[header::WWW_AUTHENTICATE],
            "Bearer realm=\"snob\""
        );
        assert!(
            plain(StatusCode::PAYLOAD_TOO_LARGE, "x", true)
                .headers()
                .contains_key(header::CONNECTION)
        );
        assert!(
            !plain(StatusCode::NOT_FOUND, "x", false)
                .headers()
                .contains_key(header::CONNECTION)
        );
    }
}
