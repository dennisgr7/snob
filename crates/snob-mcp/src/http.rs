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

pub const PATH: &str = super::HTTP_PATH;

const MOST_CONNECTIONS: usize = 32;

const FIRST_REQUEST_WITHIN: Duration = Duration::from_secs(2);

const MOST_SESSIONS: usize = 8;

const MOST_BODY: usize = 256 * 1024;

const BODY_WITHIN: Duration = Duration::from_secs(30);

const LINGER: Duration = Duration::from_secs(1);
const LINGER_BYTES: usize = 4 * MOST_BODY;

const HEADERS_WITHIN: Duration = Duration::from_secs(10);

const BUFFER: usize = 16 * 1024;

const SESSION_IDLE: Duration = Duration::from_secs(30 * 60);

const CLOSING_WITHIN: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct Listen {
    pub at: ListenAt,
    pub public: Option<Url>,
    pub data_dir: std::path::PathBuf,
    pub oauth: bool,
}

pub use snob_engine::agents::mcp_server::{ListenAt, listen_at, loopback, public_url};

fn allowed(bound: IpAddr, public: Option<&Url>) -> (Vec<String>, Vec<String>) {
    let mut hosts = vec![
        "localhost".to_string(),
        "127.0.0.1".to_string(),
        "::1".to_string(),
    ];
    let bound = bound.to_string();
    if !hosts.contains(&bound) {
        hosts.push(bound);
    }
    let mut origins = Vec::new();
    if let Some(url) = public
        && let Some(host) = url.host_str()
    {
        hosts.push(host.trim_matches(['[', ']']).to_string());
        let port = url.port_or_known_default().unwrap_or(443);
        origins.push(format!("{}://{host}:{port}", url.scheme()));
    }
    (hosts, origins)
}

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
    let in_chat = settings.in_chat.unwrap_or(ConfirmInChat::Lists);
    let closing = snob_engine::platform::system::interrupt::install();
    crate::telemetry::serving(&mut engine, snob_core::telemetry::Role::McpHttp);
    let mut server = Server::new(engine, launch, &settings, in_chat, closing.clone())?;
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
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }

    drop(bound);
    in_flight
        .settled(child::GRACE + Duration::from_secs(5))
        .await;
    env.shutdown().await;
    snob_engine::telemetry::flush(snob_engine::telemetry::FINISH_WAIT);
    front.answering.settled(CLOSING_WITHIN).await;
    stopping.cancel();
    let ended = async { while connections.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(CLOSING_WITHIN, ended).await;
    connections.abort_all();
    Ok(Outcome::Interrupted)
}

fn config(bound: IpAddr, public: Option<&Url>) -> StreamableHttpServerConfig {
    let (hosts, origins) = allowed(bound, public);
    StreamableHttpServerConfig::default()
        .with_allowed_hosts(hosts)
        .with_allowed_origins(origins)
        .enforce_origin_validation()
        .with_max_request_body_bytes(MOST_BODY)
        .with_legacy_session_mode(true)
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

enum Bound {
    Port {
        listener: TcpListener,
        twin: Option<TcpListener>,
    },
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
                snob_engine::local::fs_security::create_private_dir(&listen.data_dir)?;
                let path = socket::path(&listen.data_dir)?;
                Ok(Self::Socket(socket::hold(&path)?))
            }
            #[cfg(not(unix))]
            ListenAt::Socket => anyhow::bail!("a socket is for Linux and macOS"),
        }
    }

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
                let _ = stream.set_nodelay(true);
                Ok(Box::new(stream))
            }
            #[cfg(unix)]
            Self::Socket(held) => Ok(Box::new(held.accept().await?)),
        }
    }
}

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

fn family_absent(e: &std::io::Error) -> bool {
    #[cfg(windows)]
    const NOT_SUPPORTED: i32 = 10047;
    #[cfg(unix)]
    const NOT_SUPPORTED: i32 = libc::EAFNOSUPPORT;
    e.kind() == std::io::ErrorKind::AddrNotAvailable || e.raw_os_error() == Some(NOT_SUPPORTED)
}

async fn accept(twin: Option<&TcpListener>) -> std::io::Result<(TcpStream, SocketAddr)> {
    match twin {
        Some(listener) => listener.accept().await,
        None => std::future::pending().await,
    }
}

#[derive(Default)]
struct Seen {
    asked: AtomicBool,
    keyed: AtomicBool,
    cut: AtomicBool,
}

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

#[derive(Default)]
struct Open(VecDeque<(Arc<Seen>, AbortHandle)>);

impl Open {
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
            task.abort();
        }
        true
    }

    fn push(&mut self, seen: Arc<Seen>, task: AbortHandle) {
        self.0.push_back((seen, task));
    }
}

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

fn replace_it(source: Option<key::Source>) -> &'static str {
    match source {
        Some(source) => source.replace_it(),
        None => {
            "revoke every grant (\"snob mcp grants revoke --all\") and connect the clients \
             again"
        }
    }
}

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
        () = unasked => return,
        () = closing.canceled() => {}
    }
    serving.as_mut().graceful_shutdown();
    let _ = serving.await;
}

type Response = http::Response<BoxBody<Bytes, Infallible>>;

struct Front {
    gate: Option<Gate>,
    oauth: Option<oauth::Authorization>,
    hosts: Vec<String>,
    origins: Vec<String>,
    service: StreamableHttpService<Server, LocalSessionManager>,
    manager: Arc<LocalSessionManager>,
    logins: Arc<crate::login::Desk>,
    answering: Arc<InFlight>,
    activity: Activity,
    opening: tokio::sync::Mutex<()>,
}

impl Front {
    fn new(
        server: Server,
        gate: impl Into<Option<Gate>>,
        config: StreamableHttpServerConfig,
    ) -> Self {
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

    fn with_oauth(mut self, oauth: Option<oauth::Authorization>) -> Self {
        self.oauth = oauth;
        self
    }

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
            request.extensions_mut().insert(granted.agent);
        }
        seen.keyed.store(true, Ordering::SeqCst);
        let answering = (request.method() == Method::POST).then(|| self.answering.enter());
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
        let _ = self.manager.close_session(&idlest).await;
        self.activity.forget(&idlest);
        true
    }
}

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

    fn keep_only(&self, open: &[Arc<str>]) {
        self.seen().retain(|id, _| open.contains(id));
    }

    fn forget(&self, id: &Arc<str>) {
        self.seen().remove(id);
    }

    fn idlest(&self, open: &[Arc<str>]) -> Option<Arc<str>> {
        idlest(open, &self.seen())
    }
}

fn idlest(open: &[Arc<str>], seen: &HashMap<Arc<str>, Lately>) -> Option<Arc<str>> {
    open.iter()
        .filter(|id| seen.get(*id).is_none_or(|lately| lately.calls == 0))
        .min_by_key(|id| seen.get(*id).map(|lately| lately.last))
        .cloned()
}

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

struct Answering {
    body: BoxBody<Bytes, Infallible>,
    _running: Running,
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

fn opens_a_session(method: &Method, headers: &HeaderMap, body: &[u8]) -> bool {
    method == Method::POST
        && !headers.contains_key("mcp-session-id")
        && serde_json::from_slice::<serde_json::Value>(body).is_ok_and(|message| {
            message.get("method").and_then(|m| m.as_str()) == Some("initialize")
        })
}

#[derive(Debug, PartialEq, Eq)]
enum Unread {
    TooLarge,
    TooSlow,
    Broken,
}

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

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
}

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

    #[tokio::test]
    async fn the_other_loopback_family_is_held_or_the_server_does_not_start() {
        let Ok(stranger) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await else {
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

    #[cfg(windows)]
    #[tokio::test]
    async fn a_wildcard_held_with_exclusive_use_is_taken_too() {
        if std::env::var_os("CI").is_none() && std::env::var_os("SNOB_TEST_WILDCARD").is_none() {
            eprintln!("skipped: set SNOB_TEST_WILDCARD=1 to listen on [::] here");
            return;
        }
        let Some(stranger) = exclusive_ipv6_wildcard() else {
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
