//! What `snob mcp --listen --oauth` keeps of OAuth: the clients that
//! registered, the ones asking to be allowed, and the grants the person gave
//! ([`FILE`], in the data directory, readable by this user alone).
//!
//! **Only the person allows a client, and never on the page.** The consent
//! page is served through the person's tunnel, where anybody reaches it, so
//! it holds no button: it shows a code ([`Oauth::ask`]) that is taken on
//! this computer alone ([`Oauth::answer`]: `snob mcp grants approve`, or
//! the app), by whoever can already run snob as this user. A code shown on a
//! page somebody else opened allows that somebody's client, so the question
//! names where the client's authorization code is sent.
//!
//! **Which agent a client is, is read from what can be checked**
//! ([`identify`]): the host its authorization code is sent to, and the host
//! its metadata document was fetched from. Never the name it gives itself,
//! and a client that answers on the browser's own computer is an agent like
//! any other, whatever document it presents.
//!
//! **No token is kept**: a token is 256 random bits handed to the client
//! once, as a [`Secret`], and what is written here is its SHA-256
//! ([`digest`]), from which nothing presents the token. So the file is
//! shared by the server, the command line and the app with no secret in it,
//! and the keyring, which holds one entry a name, is left alone. An access
//! token lasts [`ACCESS_FOR`]; a refresh token is replaced each time it is
//! used (OAuth 2.1, 4.3.1), and one presented again past [`REFRESH_GRACE`]
//! ends its grant, as a stolen one would be.
//!
//! **A token is good for one address** ([`resource_of`]): a grant given
//! through one `--public-url` is refused by a server started with another.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use snob_core::EpochMs;
use snob_core::doc::mcp::{AgentKind, McpGrant, McpGrantAsked, McpGrants};
use snob_core::secret::Secret;
use url::Url;

use crate::local::paths::AppPaths;

/// The file, in the data directory.
pub const FILE: &str = "mcp-oauth.json";

/// The one scope: what the server's settings let every agent do.
pub const SCOPE: &str = "mcp";

/// How long an access token is good for: an hour, the usual life of one, so
/// a token read off a log or a tunnel is soon worth nothing while a client
/// in use refreshes without the person noticing.
pub const ACCESS_FOR: Duration = Duration::from_secs(3600);

/// How long a grant lasts with no refresh: two months, past which a client
/// nobody uses any more asks again.
pub const REFRESH_IDLE: Duration = Duration::from_secs(60 * 24 * 3600);

/// How long the refresh token just replaced is still taken: a client whose
/// answer was lost on the way asks again with the one it has.
pub const REFRESH_GRACE: Duration = Duration::from_secs(60);

/// How long a client asking waits for the person's answer.
pub const ASKED_FOR: Duration = super::ANSWER_WITHIN;

/// How long an authorization code is good for, from when the page hands it
/// over: clients exchange it at once (OAuth 2.1 has ten minutes at most).
pub const CODE_FOR: Duration = Duration::from_secs(120);

/// The most clients asking at once. **A new one past these takes the place
/// of the oldest the person has not answered**: the page is public, and a
/// stranger who fills the list would otherwise lock the person out until
/// theirs expire; one already allowed is never pushed out.
pub const MOST_ASKING: usize = 8;

/// The most registrations kept; a new one past these takes the place of the
/// oldest that holds no grant and is not asking.
pub const MOST_CLIENTS: usize = 32;

/// The most grants: far past the clients one person uses.
pub const MOST_GRANTS: usize = 32;

/// The most redirect addresses one registration keeps.
pub const MOST_REDIRECTS: usize = 8;

/// The longest text taken for a `state`, a client id or a redirect address.
pub const MOST_TEXT: usize = 2048;

const ACCESS_PREFIX: &str = "snob_at_";
const REFRESH_PREFIX: &str = "snob_rt_";
const CODE_PREFIX: &str = "snob_ac_";
/// What a registered client's id starts with.
pub const CLIENT_PREFIX: &str = "snob_dc_";

/// The letters of the code a page shows: no `I`, `L`, `O`, `U`, `0` or `1`,
/// which are misread aloud and on a screen.
const CODE_LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";
const CODE_LENGTH: usize = 8;

/// Where a company's clients have their authorization codes sent, and where
/// its metadata documents are: the hosts read from each client's own
/// documentation and requests (the notes of 2026-12-11 list the sources).
const HOSTS: [(&str, AgentKind); 6] = [
    ("claude.ai", AgentKind::Claude),
    ("claude.com", AgentKind::Claude),
    ("chatgpt.com", AgentKind::Chatgpt),
    ("grok.com", AgentKind::Grok),
    ("cursor.com", AgentKind::Grok),
    ("www.cursor.com", AgentKind::Grok),
];

fn company(host: &str) -> Option<AgentKind> {
    HOSTS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(host))
        .map(|(_, kind)| *kind)
}

/// Which agent a client is. `document` is the address its metadata document
/// was fetched from, for a client that has one.
///
/// - **A code sent to the browser's own computer names nobody**: whatever
///   listens there receives it, and any program can present a company's
///   public document.
/// - Otherwise the company whose host the code is sent to, and failing that
///   the company whose own document lists that address.
pub fn identify(document: Option<&Url>, redirect: &Redirect) -> AgentKind {
    if redirect.loopback {
        return AgentKind::Agent;
    }
    redirect
        .url
        .host_str()
        .and_then(company)
        .or_else(|| document.and_then(Url::host_str).and_then(company))
        .unwrap_or(AgentKind::Agent)
}

/// A redirect address a client may be sent its authorization code at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub url: Url,
    /// `http` on the browser's own computer.
    pub loopback: bool,
}

impl Redirect {
    /// The address, if a code may be sent there: `https`, or `http` on
    /// loopback (RFC 8252). **A scheme of an app's own is refused**: any app
    /// on a device can claim one.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MOST_TEXT {
            return None;
        }
        let url = Url::parse(text).ok()?;
        if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let host = url.host_str().filter(|host| !host.is_empty())?;
        match url.scheme() {
            "https" => Some(Self {
                url,
                loopback: false,
            }),
            "http" if matches!(host, "localhost" | "127.0.0.1" | "[::1]") => Some(Self {
                url,
                loopback: true,
            }),
            _ => None,
        }
    }

    /// The host a person is told the code goes to.
    pub fn sends_to(&self) -> String {
        self.url.host_str().unwrap_or_default().to_string()
    }

    /// Whether `asked` is this registered address: the same text, or for
    /// loopback the same but for the port, which a client on a computer
    /// picks as it starts (RFC 8252, 7.3).
    fn takes(&self, asked: &Redirect) -> bool {
        if !self.loopback {
            return self.url.as_str() == asked.url.as_str();
        }
        asked.loopback
            && self.url.host_str() == asked.url.host_str()
            && self.url.path() == asked.url.path()
            && self.url.query() == asked.url.query()
    }
}

/// The redirect `asked` for, if it is one of `registered`.
pub fn allowed_redirect<S: AsRef<str>>(registered: &[S], asked: &str) -> Option<Redirect> {
    let asked = Redirect::parse(asked)?;
    registered
        .iter()
        .filter_map(|known| Redirect::parse(known.as_ref()))
        .any(|known| known.takes(&asked))
        .then_some(asked)
}

/// The address a client's metadata document is fetched from, if `client_id`
/// is one: `https`, a host that is a name, the default port, a path, and no
/// fragment, credentials or dot segments (the draft's section 3).
pub fn document_address(client_id: &str) -> Option<Url> {
    if client_id.len() > MOST_TEXT || !client_id.starts_with("https://") {
        return None;
    }
    let url = Url::parse(client_id).ok()?;
    let named = matches!(url.host(), Some(url::Host::Domain(name)) if name.contains('.'));
    let plain = url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.path().len() > 1
        // Parsing resolves dot segments: one that had any no longer reads
        // as it was written.
        && url.as_str() == client_id;
    (named && plain).then_some(url)
}

/// The redirect addresses in a client's metadata document fetched from
/// `address`, if the document is one this server takes: it repeats its own
/// address as `client_id`, lists `redirect_uris`, and is a public client's
/// (`none` among the ways it authenticates at the token endpoint).
pub fn document_redirects(address: &Url, body: &str) -> Result<Vec<String>, &'static str> {
    let document: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "the client's metadata document is not JSON")?;
    if document.get("client_id").and_then(|id| id.as_str()) != Some(address.as_str()) {
        return Err("the client's metadata document names another client_id than its address");
    }
    let method = document
        .get("token_endpoint_auth_method")
        .and_then(|method| method.as_str());
    let methods: Vec<&str> = document
        .get("token_endpoint_auth_methods_supported")
        .and_then(|methods| methods.as_array())
        .map(|methods| {
            methods
                .iter()
                .filter_map(|method| method.as_str())
                .collect()
        })
        .unwrap_or_default();
    if !(method.is_none_or(|method| method == "none") || methods.contains(&"none")) {
        return Err("the client's metadata document is not a public client's");
    }
    let redirects: Vec<String> = document
        .get("redirect_uris")
        .and_then(|uris| uris.as_array())
        .map(|uris| {
            uris.iter()
                .filter_map(|uri| uri.as_str())
                .filter(|uri| Redirect::parse(uri).is_some())
                .take(MOST_REDIRECTS * 4)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if redirects.is_empty() {
        return Err("the client's metadata document lists no redirect address this server takes");
    }
    Ok(redirects)
}

/// The issuer a server reached at `public` names itself: its origin.
pub fn issuer_of(public: &Url) -> String {
    public.origin().ascii_serialization()
}

/// The address a server reached at `public` hands tokens for: its origin and
/// the one path it serves.
pub fn resource_of(public: &Url) -> String {
    format!("{}{}", issuer_of(public), super::HTTP_PATH)
}

/// Whether the `resource` a client names is `ours`: the same origin, and
/// the server's path or none (a client names "the most specific URI it
/// can", which for some is the origin).
pub fn same_resource(asked: &str, ours: &str) -> bool {
    let (Ok(asked), Ok(ours)) = (Url::parse(asked), Url::parse(ours)) else {
        return false;
    };
    asked.origin() == ours.origin()
        && asked.query().is_none()
        && asked.fragment().is_none()
        && matches!(asked.path().trim_end_matches('/'), "" | super::HTTP_PATH)
}

/// Whether `verifier` is the one `challenge` was made from (RFC 7636,
/// `S256`).
pub fn pkce(verifier: &str, challenge: &str) -> bool {
    let unreserved = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_' | b'~');
    if !(43..=128).contains(&verifier.len()) || !verifier.bytes().all(unreserved) {
        return false;
    }
    let made = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    snob_core::watch::sign::same(made.as_bytes(), challenge.as_bytes())
}

/// Whether `challenge` has the form of an `S256` one: 32 bytes in base64url.
pub fn is_challenge(challenge: &str) -> bool {
    challenge.len() == 43
        && base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(challenge)
            .is_ok_and(|bytes| bytes.len() == 32)
}

/// What is kept of a token: its SHA-256, in hex.
fn digest(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `prefix` and 256 random bits of the operating system's.
fn random(prefix: &str) -> Result<Secret> {
    let mut bytes = [0u8; 32];
    crate::platform::system::random::fill_random(&mut bytes)?;
    let mut text = String::with_capacity(prefix.len() + 43);
    text.push_str(prefix);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode_string(bytes, &mut text);
    zeroize::Zeroize::zeroize(&mut bytes);
    Ok(Secret::new(text))
}

/// A code for a page to show: eight of [`CODE_LETTERS`], each drawn evenly.
fn page_code() -> Result<String> {
    let mut code = String::with_capacity(CODE_LENGTH);
    // The largest multiple of the alphabet's size a byte holds: a byte past
    // it is drawn again, so no letter is likelier than another.
    let even = u8::try_from(256 - 256 % CODE_LETTERS.len()).unwrap_or(u8::MAX);
    while code.len() < CODE_LENGTH {
        let mut bytes = [0u8; 16];
        crate::platform::system::random::fill_random(&mut bytes)?;
        for byte in bytes.into_iter().filter(|byte| *byte < even) {
            if code.len() < CODE_LENGTH {
                code.push(char::from(
                    CODE_LETTERS[usize::from(byte) % CODE_LETTERS.len()],
                ));
            }
        }
    }
    Ok(code)
}

/// A page's code as it is kept: its letters alone, in capitals, however it
/// was typed.
fn typed(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// A page's code as it is shown: in two halves.
fn shown(code: &str) -> String {
    match code.split_at_checked(CODE_LENGTH / 2) {
        Some((first, second)) if !second.is_empty() => format!("{first}-{second}"),
        _ => code.to_string(),
    }
}

fn after(now: EpochMs, wait: Duration) -> i64 {
    now.get()
        .saturating_add(i64::try_from(wait.as_millis()).unwrap_or(i64::MAX))
}

/// A digest, and the moment it stops being taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    digest: String,
    until: i64,
}

impl Held {
    fn is(&self, digest: &str, now: EpochMs) -> bool {
        self.until > now.get()
            && snob_core::watch::sign::same(self.digest.as_bytes(), digest.as_bytes())
    }
}

/// A client that registered (RFC 7591).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    pub redirect_uris: Vec<String>,
    registered_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Asking {
    /// The digest of the page's own address.
    request: String,
    code: String,
    agent: AgentKind,
    client_id: String,
    redirect: String,
    sends_to: String,
    loopback: bool,
    state: Option<String>,
    challenge: String,
    asked_at: i64,
    /// The person's answer, once given.
    allowed: Option<bool>,
    /// The authorization code, once the page handed it over.
    handed: Option<Held>,
}

impl Asking {
    fn until(&self) -> i64 {
        self.asked_at
            .saturating_add(i64::try_from(ASKED_FOR.as_millis()).unwrap_or(i64::MAX))
    }

    /// What a front names it by: the start of its page's digest, which a
    /// page is not found by and no code is read from.
    fn id(&self) -> &str {
        self.request.get(..ASKING_ID).unwrap_or(&self.request)
    }

    fn told(&self) -> McpGrantAsked {
        McpGrantAsked {
            id: self.id().to_string(),
            agent: self.agent,
            client_id: self.client_id.clone(),
            sends_to: self.sends_to.clone(),
            loopback: self.loopback,
            asked_at: EpochMs::new(self.asked_at),
            expires_at: EpochMs::new(self.until()),
            approved: self.allowed == Some(true),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Grant {
    id: String,
    agent: AgentKind,
    client_id: String,
    sends_to: String,
    resource: String,
    granted_at: i64,
    last_used_at: Option<i64>,
    access: Option<Held>,
    refresh: String,
    refreshed_at: i64,
    /// The refresh token replaced last, for [`REFRESH_GRACE`].
    previous: Option<Held>,
    /// Every refresh token replaced before that one, each a digest: one
    /// presented again is a copy somebody kept.
    #[serde(default)]
    spent: Vec<String>,
    /// The authorization code it was given for: one presented twice ends the
    /// grant (OAuth 2.1, 4.1.3).
    from_code: Option<Held>,
}

/// The most spent refresh tokens remembered a grant: a day of hourly
/// refreshes.
const MOST_SPENT: usize = 24;

impl Grant {
    fn until(&self) -> i64 {
        self.refreshed_at
            .saturating_add(i64::try_from(REFRESH_IDLE.as_millis()).unwrap_or(i64::MAX))
    }

    fn told(&self) -> McpGrant {
        McpGrant {
            id: self.id.clone(),
            agent: self.agent,
            client_id: self.client_id.clone(),
            sends_to: self.sends_to.clone(),
            resource: self.resource.clone(),
            granted_at: EpochMs::new(self.granted_at),
            last_used_at: self.last_used_at.map(EpochMs::new),
            expires_at: EpochMs::new(self.until()),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    clients: Vec<Client>,
    asking: Vec<Asking>,
    grants: Vec<Grant>,
}

impl Kept {
    /// Drops what has run out.
    fn sweep(&mut self, now: EpochMs) {
        self.asking.retain(|asking| match &asking.handed {
            Some(code) => code.until > now.get(),
            None => asking.until() > now.get(),
        });
        self.grants.retain(|grant| grant.until() > now.get());
    }

    fn told(&self) -> McpGrants {
        McpGrants {
            grants: self.grants.iter().map(Grant::told).collect(),
            asking: self
                .asking
                .iter()
                .filter(|asking| asking.allowed != Some(false) && asking.handed.is_none())
                .map(Asking::told)
                .collect(),
        }
    }
}

/// What a client asks to be allowed, already checked by the server: the
/// client is known and the redirect is one of its own.
#[derive(Debug, Clone)]
pub struct Ask<'a> {
    pub client_id: &'a str,
    /// Where its metadata document was fetched from, if it has one.
    pub document: Option<&'a Url>,
    pub redirect: &'a Redirect,
    pub state: Option<&'a str>,
    pub challenge: &'a str,
}

/// A client now asking.
pub struct Asked {
    /// The page's own address part: whoever holds it is shown the code, and
    /// is sent on to the client once the person has answered.
    pub request: Secret,
    /// The code the page shows, and the person types on this computer.
    pub code: String,
    pub told: McpGrantAsked,
}

/// What the page of a client asking does next.
pub enum Page {
    /// Still waiting for the person, under the code the page shows.
    Waiting { code: String, told: McpGrantAsked },
    /// Allowed: send the browser to `redirect` with this code, once.
    Allowed {
        redirect: String,
        state: Option<String>,
        code: Secret,
    },
    /// Refused: send the browser back to say so.
    Refused {
        redirect: String,
        state: Option<String>,
    },
    /// Its code was handed over already.
    Handed,
    /// Unknown here, or run out.
    Gone,
}

/// The tokens of a grant, handed to its client once.
pub struct Tokens {
    pub access: Secret,
    pub refresh: Secret,
    pub agent: AgentKind,
}

/// Why a token request is refused, as OAuth names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The code or the refresh token is not one that is taken.
    InvalidGrant,
    /// The token would be for another address than this server's.
    InvalidTarget,
    /// The request could not be answered now.
    ServerError,
}

impl Refused {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidGrant => "invalid_grant",
            Self::InvalidTarget => "invalid_target",
            Self::ServerError => "server_error",
        }
    }
}

/// Who a request with an access token comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorized {
    pub grant: String,
    pub agent: AgentKind,
}

/// How many hex digits of a request's digest name it: 48 bits, past any
/// clash among [`MOST_ASKING`] requests.
const ASKING_ID: usize = 12;

/// How often a grant's last use is written: a request does not write the
/// file each time.
const USE_NOTED_EVERY_MS: i64 = 5 * 60 * 1000;

/// The file, and what is done with it.
#[derive(Debug, Clone)]
pub struct Oauth {
    file: PathBuf,
}

impl Oauth {
    pub fn at(paths: &AppPaths) -> Self {
        Self::in_dir(paths.data_dir())
    }

    /// The file in `dir`, snob's data directory.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            file: dir.join(FILE),
        }
    }

    fn read(&self) -> Result<Kept> {
        match std::fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| {
                format!(
                    "{} does not read as what snob keeps of OAuth",
                    self.file.display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
            Err(e) => Err(e).with_context(|| format!("could not read {}", self.file.display())),
        }
    }

    /// Reads the file, changes it and writes it back, one process at a time.
    fn change<T>(&self, now: EpochMs, change: impl FnOnce(&mut Kept) -> Result<T>) -> Result<T> {
        if let Some(dir) = self.file.parent() {
            crate::store::fs_security::create_private_dir(dir)?;
        }
        let lock = self.file.with_extension("json.lock");
        let _held = crate::store::fs_security::lock_file(&lock)
            .with_context(|| format!("could not lock {}", lock.display()))?;
        let mut kept = self.read()?;
        kept.sweep(now);
        let done = change(&mut kept)?;
        let text = serde_json::to_vec_pretty(&kept)?;
        crate::store::fs_security::replace_private(
            &self.file,
            &self.file.with_extension("json.new"),
            &text,
        )
        .map_err(|(path, source)| {
            anyhow::anyhow!("could not write {}: {source}", path.display())
        })?;
        Ok(done)
    }

    /// The grants there are and the clients asking.
    pub fn told(&self, now: EpochMs) -> Result<McpGrants> {
        let mut kept = self.read()?;
        kept.sweep(now);
        Ok(kept.told())
    }

    /// Registers a client by the redirect addresses it sent. **Those this
    /// server does not take are left out rather than the registration
    /// refused**: a client that lists an app's own scheme beside its `https`
    /// one still connects. `None` when none is left.
    pub fn register(&self, redirect_uris: &[String], now: EpochMs) -> Result<Option<Client>> {
        let mut taken: Vec<String> = Vec::new();
        for uri in redirect_uris {
            if Redirect::parse(uri).is_some()
                && !taken.contains(uri)
                && taken.len() < MOST_REDIRECTS
            {
                taken.push(uri.clone());
            }
        }
        if taken.is_empty() {
            return Ok(None);
        }
        let id = random(CLIENT_PREFIX)?.expose().to_string();
        self.change(now, |kept| {
            while kept.clients.len() >= MOST_CLIENTS {
                let in_use = |client: &Client| {
                    kept.grants.iter().any(|grant| grant.client_id == client.id)
                        || kept
                            .asking
                            .iter()
                            .any(|asking| asking.client_id == client.id)
                };
                let Some(idle) = kept.clients.iter().position(|client| !in_use(client)) else {
                    anyhow::bail!("every registered client holds a grant");
                };
                kept.clients.remove(idle);
            }
            let client = Client {
                id,
                redirect_uris: taken,
                registered_at: now.get(),
            };
            kept.clients.push(client.clone());
            Ok(Some(client))
        })
    }

    /// The client registered as `id`.
    pub fn registered(&self, id: &str) -> Result<Option<Client>> {
        Ok(self
            .read()?
            .clients
            .into_iter()
            .find(|client| client.id == id))
    }

    /// Takes a client's request to be allowed, and hands back the page's
    /// address part and the code the page shows.
    pub fn ask(&self, ask: &Ask<'_>, now: EpochMs) -> Result<Asked> {
        let request = random("")?;
        let asking = Asking {
            request: digest(request.expose()),
            code: page_code()?,
            agent: identify(ask.document, ask.redirect),
            client_id: ask.client_id.to_string(),
            redirect: ask.redirect.url.to_string(),
            sends_to: ask.redirect.sends_to(),
            loopback: ask.redirect.loopback,
            state: ask.state.map(str::to_string),
            challenge: ask.challenge.to_string(),
            asked_at: now.get(),
            allowed: None,
            handed: None,
        };
        let told = asking.told();
        let code = shown(&asking.code);
        self.change(now, |kept| {
            while kept.asking.len() >= MOST_ASKING {
                let Some(oldest) = kept
                    .asking
                    .iter()
                    .position(|asking| asking.allowed.is_none())
                else {
                    anyhow::bail!("every client asking has been answered and none has collected");
                };
                kept.asking.remove(oldest);
            }
            kept.asking.push(asking);
            Ok(())
        })?;
        Ok(Asked {
            request,
            code,
            told,
        })
    }

    /// What the page at `request` does next. **An authorization code is
    /// handed over once**: the page asked again says so.
    pub fn page(&self, request: &str, now: EpochMs) -> Result<Page> {
        let request = digest(request);
        let found = |kept: &Kept| {
            kept.asking
                .iter()
                .position(|asking| asking.request == request)
        };
        // Read first: a page waiting asks every few seconds, and writes
        // nothing.
        let mut kept = self.read()?;
        kept.sweep(now);
        let Some(at) = found(&kept) else {
            return Ok(Page::Gone);
        };
        match (kept.asking[at].allowed, &kept.asking[at].handed) {
            (None, _) => {
                return Ok(Page::Waiting {
                    code: shown(&kept.asking[at].code),
                    told: kept.asking[at].told(),
                });
            }
            (Some(true), Some(_)) => return Ok(Page::Handed),
            _ => {}
        }
        self.change(now, |kept| {
            let Some(at) = found(kept) else {
                return Ok(Page::Gone);
            };
            let asking = &mut kept.asking[at];
            match (asking.allowed, &asking.handed) {
                (None, _) => Ok(Page::Waiting {
                    code: shown(&asking.code),
                    told: asking.told(),
                }),
                (Some(true), Some(_)) => Ok(Page::Handed),
                (Some(true), None) => {
                    let code = random(CODE_PREFIX)?;
                    asking.handed = Some(Held {
                        digest: digest(code.expose()),
                        until: after(now, CODE_FOR),
                    });
                    Ok(Page::Allowed {
                        redirect: asking.redirect.clone(),
                        state: asking.state.clone(),
                        code,
                    })
                }
                (Some(false), _) => {
                    let asking = kept.asking.remove(at);
                    Ok(Page::Refused {
                        redirect: asking.redirect,
                        state: asking.state,
                    })
                }
            }
        })
    }

    /// The client asking under the page code `code`, however it is typed,
    /// if the person has not answered it yet.
    pub fn asking(&self, code: &str, now: EpochMs) -> Result<Option<McpGrantAsked>> {
        let code = typed(code);
        let mut kept = self.read()?;
        kept.sweep(now);
        Ok(kept
            .asking
            .iter()
            .find(|asking| asking.code == code && asking.allowed.is_none())
            .map(Asking::told))
    }

    /// The person's answer to the client asking under `code`. `None` when no
    /// client is asking under it, or it was answered already.
    pub fn answer(&self, code: &str, allow: bool, now: EpochMs) -> Result<Option<McpGrantAsked>> {
        let code = typed(code);
        self.answer_where(now, allow, |asking| asking.code == code)
    }

    /// The person's answer to the request named `id` ([`McpGrantAsked::id`]),
    /// as a front that lists them gives it. **Allowing it takes the code its
    /// page shows too**, so what is allowed is the request on the page the
    /// person has in front of them, never one picked from a list: `None`
    /// when `code` is not that request's. Refusing takes none, since refusing
    /// a stranger's request gives nothing away.
    pub fn answer_asking(
        &self,
        id: &str,
        code: Option<&str>,
        allow: bool,
        now: EpochMs,
    ) -> Result<Option<McpGrantAsked>> {
        let code = code.map(typed);
        if allow && code.as_deref().is_none_or(str::is_empty) {
            return Ok(None);
        }
        self.answer_where(now, allow, |asking| {
            asking.id().eq_ignore_ascii_case(id)
                && code.as_deref().is_none_or(|code| {
                    snob_core::watch::sign::same(asking.code.as_bytes(), code.as_bytes())
                })
        })
    }

    fn answer_where(
        &self,
        now: EpochMs,
        allow: bool,
        which: impl Fn(&Asking) -> bool,
    ) -> Result<Option<McpGrantAsked>> {
        self.change(now, |kept| {
            let Some(asking) = kept
                .asking
                .iter_mut()
                .find(|asking| asking.allowed.is_none() && which(asking))
            else {
                return Ok(None);
            };
            if allow && kept.grants.len() >= MOST_GRANTS {
                anyhow::bail!(
                    "there are {MOST_GRANTS} grants already; revoke one with \"snob mcp grants \
                     revoke\" first"
                );
            }
            asking.allowed = Some(allow);
            Ok(Some(asking.told()))
        })
    }

    /// Exchanges an authorization code for a grant's first tokens.
    /// `redirect_uri` is checked when the client repeats it, which OAuth 2.1
    /// no longer asks of one that sends the verifier.
    pub fn exchange(
        &self,
        code: &str,
        verifier: &str,
        client_id: &str,
        redirect_uri: Option<&str>,
        resource: &str,
        now: EpochMs,
    ) -> Result<Tokens, Refused> {
        let presented = digest(code);
        let access = random(ACCESS_PREFIX).map_err(|_| Refused::ServerError)?;
        let refresh = random(REFRESH_PREFIX).map_err(|_| Refused::ServerError)?;
        let id = random("")
            .map(|id| digest(id.expose())[..8].to_string())
            .map_err(|_| Refused::ServerError)?;
        self.change(now, |kept| {
            // A code presented again: whoever holds the grant it made may
            // not be who was meant to.
            let before = kept.grants.len();
            kept.grants.retain(|grant| {
                !grant
                    .from_code
                    .as_ref()
                    .is_some_and(|from| from.is(&presented, now))
            });
            if kept.grants.len() != before {
                return Ok(Err(Refused::InvalidGrant));
            }
            let Some(at) = kept.asking.iter().position(|asking| {
                asking
                    .handed
                    .as_ref()
                    .is_some_and(|handed| handed.is(&presented, now))
            }) else {
                return Ok(Err(Refused::InvalidGrant));
            };
            // Whatever else is wrong, the code is spent.
            let asking = kept.asking.remove(at);
            let same_redirect = redirect_uri.is_none_or(|uri| {
                Redirect::parse(uri)
                    .is_some_and(|redirect| redirect.url.as_str() == asking.redirect)
            });
            if asking.client_id != client_id || !same_redirect || !pkce(verifier, &asking.challenge)
            {
                return Ok(Err(Refused::InvalidGrant));
            }
            kept.grants.push(Grant {
                id,
                agent: asking.agent,
                client_id: asking.client_id,
                sends_to: asking.sends_to,
                resource: resource.to_string(),
                granted_at: now.get(),
                last_used_at: None,
                access: Some(Held {
                    digest: digest(access.expose()),
                    until: after(now, ACCESS_FOR),
                }),
                refresh: digest(refresh.expose()),
                refreshed_at: now.get(),
                previous: None,
                spent: Vec::new(),
                from_code: asking.handed,
            });
            Ok(Ok(Tokens {
                access,
                refresh,
                agent: asking.agent,
            }))
        })
        .unwrap_or(Err(Refused::ServerError))
    }

    /// Replaces a grant's tokens for its refresh token. **One already
    /// replaced, presented past its grace, ends the grant.**
    pub fn refresh(
        &self,
        token: &str,
        client_id: Option<&str>,
        resource: &str,
        now: EpochMs,
    ) -> Result<Tokens, Refused> {
        let presented = digest(token);
        let access = random(ACCESS_PREFIX).map_err(|_| Refused::ServerError)?;
        let refresh = random(REFRESH_PREFIX).map_err(|_| Refused::ServerError)?;
        self.change(now, |kept| {
            let same =
                |kept: &str| snob_core::watch::sign::same(kept.as_bytes(), presented.as_bytes());
            if let Some(copied) = kept.grants.iter().position(|grant| {
                grant.spent.iter().any(|spent| same(spent))
                    || grant.previous.as_ref().is_some_and(|previous| {
                        same(&previous.digest) && previous.until <= now.get()
                    })
            }) {
                kept.grants.remove(copied);
                return Ok(Err(Refused::InvalidGrant));
            }
            let Some(grant) = kept.grants.iter_mut().find(|grant| {
                same(&grant.refresh)
                    || grant
                        .previous
                        .as_ref()
                        .is_some_and(|previous| previous.is(&presented, now))
            }) else {
                return Ok(Err(Refused::InvalidGrant));
            };
            if client_id.is_some_and(|id| id != grant.client_id) {
                return Ok(Err(Refused::InvalidGrant));
            }
            if grant.resource != resource {
                return Ok(Err(Refused::InvalidTarget));
            }
            if same(&grant.refresh) {
                if let Some(previous) = grant.previous.take() {
                    grant.spent.push(previous.digest);
                    let extra = grant.spent.len().saturating_sub(MOST_SPENT);
                    grant.spent.drain(..extra);
                }
                grant.previous = Some(Held {
                    digest: presented.clone(),
                    until: after(now, REFRESH_GRACE),
                });
            } else {
                // The one before, asked with again within its grace: the
                // token its answer carried never arrived, and is spent.
                grant.spent.push(grant.refresh.clone());
            }
            grant.refresh = digest(refresh.expose());
            grant.refreshed_at = now.get();
            grant.access = Some(Held {
                digest: digest(access.expose()),
                until: after(now, ACCESS_FOR),
            });
            Ok(Ok(Tokens {
                access,
                refresh,
                agent: grant.agent,
            }))
        })
        .unwrap_or(Err(Refused::ServerError))
    }

    /// Whose access token `token` is, if it is one in force for `resource`.
    pub fn authorized(&self, token: &str, resource: &str, now: EpochMs) -> Option<Authorized> {
        if !token.starts_with(ACCESS_PREFIX) {
            return None;
        }
        let presented = digest(token);
        let kept = self.read().ok()?;
        let grant = kept.grants.iter().find(|grant| {
            grant.until() > now.get()
                && grant.resource == resource
                && grant
                    .access
                    .as_ref()
                    .is_some_and(|access| access.is(&presented, now))
        })?;
        let authorized = Authorized {
            grant: grant.id.clone(),
            agent: grant.agent,
        };
        let stale = grant
            .last_used_at
            .is_none_or(|last| now.get().saturating_sub(last) >= USE_NOTED_EVERY_MS);
        if stale {
            let noted = self.change(now, |kept| {
                if let Some(grant) = kept
                    .grants
                    .iter_mut()
                    .find(|grant| grant.id == authorized.grant)
                {
                    grant.last_used_at = Some(now.get());
                }
                Ok(())
            });
            if let Err(e) = noted {
                tracing::debug!(error = %e, "a grant's last use could not be noted");
            }
        }
        Some(authorized)
    }

    /// Ends the grant `token`, an access or a refresh token, belongs to
    /// (RFC 7009). Silent about a token that is nobody's.
    pub fn revoke_token(&self, token: &str, now: EpochMs) -> Result<()> {
        let presented = digest(token);
        self.change(now, |kept| {
            kept.grants.retain(|grant| {
                grant.refresh != presented
                    && grant
                        .access
                        .as_ref()
                        .is_none_or(|access| access.digest != presented)
            });
            Ok(())
        })
    }

    /// Ends the grants named `id`, or every one with `None`, and says which
    /// went.
    pub fn revoke(&self, id: Option<&str>, now: EpochMs) -> Result<Vec<McpGrant>> {
        self.change(now, |kept| {
            let (gone, left): (Vec<Grant>, Vec<Grant>) = std::mem::take(&mut kept.grants)
                .into_iter()
                .partition(|grant| id.is_none_or(|id| grant.id.eq_ignore_ascii_case(id)));
            kept.grants = left;
            Ok(gone.iter().map(Grant::told).collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESOURCE: &str = "https://snob.example.com/mcp";
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    /// RFC 7636, appendix B.
    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    fn at(ms: i64) -> EpochMs {
        EpochMs::new(ms)
    }

    fn oauth() -> (tempfile::TempDir, Oauth) {
        let tmp = tempfile::tempdir().unwrap();
        let oauth = Oauth::in_dir(tmp.path());
        (tmp, oauth)
    }

    fn redirect(text: &str) -> Redirect {
        Redirect::parse(text).unwrap()
    }

    /// A client asking with `redirect`, allowed, its code in hand.
    fn allowed(oauth: &Oauth, client: &str, to: &str, now: EpochMs) -> Secret {
        let asked = oauth
            .ask(
                &Ask {
                    client_id: client,
                    document: None,
                    redirect: &redirect(to),
                    state: Some("s"),
                    challenge: CHALLENGE,
                },
                now,
            )
            .unwrap();
        oauth.answer(&asked.code, true, now).unwrap().unwrap();
        match oauth.page(asked.request.expose(), now).unwrap() {
            Page::Allowed { code, .. } => code,
            _ => panic!("an allowed request hands its code over"),
        }
    }

    /// Each client is told apart by where its code is sent and where its
    /// document is, from the requests each really sends, and never by a
    /// name: one that answers on the browser's computer, or anywhere
    /// unknown, is an agent.
    #[test]
    fn each_client_is_told_apart_by_what_can_be_checked() {
        let document = |text: &str| Url::parse(text).unwrap();
        // (the document's address, the redirect, who it is)
        let cases = [
            // claude.ai and Claude Desktop, CIMD.
            (
                Some("https://claude.ai/oauth/mcp-oauth-client-metadata"),
                "https://claude.ai/api/mcp/auth_callback",
                AgentKind::Claude,
            ),
            // Claude through registration.
            (
                None,
                "https://claude.ai/api/mcp/auth_callback",
                AgentKind::Claude,
            ),
            (
                None,
                "https://claude.com/api/mcp/auth_callback",
                AgentKind::Claude,
            ),
            // Claude Code: its document is Claude's, its code goes to a port
            // on the computer.
            (
                Some("https://claude.ai/oauth/claude-code-client-metadata"),
                "http://localhost:61264/callback",
                AgentKind::Agent,
            ),
            // ChatGPT, both redirect forms and both documents.
            (
                Some("https://chatgpt.com/oauth/client.json"),
                "https://chatgpt.com/connector_platform_oauth_redirect",
                AgentKind::Chatgpt,
            ),
            (
                Some("https://chatgpt.com/oauth/BpZIpxL-aggt/client.json"),
                "https://chatgpt.com/connector/oauth/BpZIpxL-aggt",
                AgentKind::Chatgpt,
            ),
            (
                None,
                "https://chatgpt.com/connector_platform_oauth_redirect",
                AgentKind::Chatgpt,
            ),
            // Codex: ChatGPT's document, a loopback callback.
            (
                Some("https://chatgpt.com/oauth/codex/client.json"),
                "http://127.0.0.1:1455/callback",
                AgentKind::Agent,
            ),
            // grok.com's registration, verbatim.
            (
                None,
                "https://grok.com/connectors-oauth-exchange-code/",
                AgentKind::Grok,
            ),
            // Grok Bot, CIMD and registration.
            (
                Some("https://cursor.com/oauth/mcp-client.json"),
                "https://www.cursor.com/agents/mcp/oauth/callback",
                AgentKind::Grok,
            ),
            (
                None,
                "https://www.cursor.com/bot/mcp/oauth/callback",
                AgentKind::Grok,
            ),
            (
                Some("https://cursor.com/oauth/mcp-client.json"),
                "http://localhost:8787/callback",
                AgentKind::Agent,
            ),
            // Anybody else.
            (
                Some("https://vscode.dev/oauth/client-metadata.json"),
                "https://vscode.dev/redirect",
                AgentKind::Agent,
            ),
            (None, "https://agent.example/callback", AgentKind::Agent),
            // A host that only looks like a company's.
            (None, "https://claude.ai.evil.example/cb", AgentKind::Agent),
            (None, "https://notgrok.com/cb", AgentKind::Agent),
            // A stranger's document that lists a company's callback: the code
            // goes to that company.
            (
                Some("https://evil.example/client.json"),
                "https://claude.ai/api/mcp/auth_callback",
                AgentKind::Claude,
            ),
            // A company's document vouches for a host of its own.
            (
                Some("https://chatgpt.com/oauth/client.json"),
                "https://auth.openai.example/cb",
                AgentKind::Chatgpt,
            ),
        ];
        for (from, to, who) in cases {
            let from = from.map(document);
            assert_eq!(
                identify(from.as_ref(), &redirect(to)),
                who,
                "{from:?} -> {to}"
            );
        }
    }

    #[test]
    fn a_code_is_sent_over_https_or_to_loopback_only() {
        for taken in [
            "https://claude.ai/api/mcp/auth_callback",
            "https://grok.com/connectors-oauth-exchange-code/",
            "http://localhost:8787/callback",
            "http://127.0.0.1:8787/callback",
            "http://[::1]:8787/callback",
            "http://localhost/callback",
        ] {
            assert!(Redirect::parse(taken).is_some(), "{taken}");
        }
        for refused in [
            "cursor://anysphere.cursor-mcp/oauth/callback",
            "http://example.com/callback",
            "http://192.168.1.10/callback",
            "https://user@claude.ai/cb",
            "https://claude.ai/cb#fragment",
            "javascript:alert(1)",
            "data:text/html,x",
            "/relative",
            "",
        ] {
            assert!(Redirect::parse(refused).is_none(), "{refused}");
        }
    }

    /// A redirect is one registered, to the letter; on loopback the port is
    /// the client's to pick, and nothing else is.
    #[test]
    fn a_redirect_is_matched_exactly_but_for_a_loopback_port() {
        let registered = [
            "https://claude.ai/api/mcp/auth_callback".to_string(),
            "http://localhost/callback".to_string(),
        ];
        let allowed = |asked: &str| allowed_redirect(&registered, asked).is_some();
        assert!(allowed("https://claude.ai/api/mcp/auth_callback"));
        assert!(allowed("http://localhost:61264/callback"));
        assert!(allowed("http://localhost/callback"));
        for refused in [
            "https://claude.ai/api/mcp/auth_callback/",
            "https://claude.ai/api/mcp/auth_callback?x=1",
            "https://claude.ai:8443/api/mcp/auth_callback",
            "https://claude.com/api/mcp/auth_callback",
            "http://127.0.0.1:61264/callback",
            "http://localhost:61264/other",
            "http://localhost:61264/callback?x=1",
            "https://localhost/callback",
        ] {
            assert!(!allowed(refused), "{refused}");
        }
    }

    #[test]
    fn a_metadata_document_is_fetched_from_a_plain_https_address_only() {
        for taken in [
            "https://claude.ai/oauth/mcp-oauth-client-metadata",
            "https://chatgpt.com/oauth/BpZIpxL-aggt/client.json",
            "https://cursor.com/oauth/mcp-client.json",
        ] {
            assert!(document_address(taken).is_some(), "{taken}");
        }
        for refused in [
            "snob_dc_abc",
            "http://claude.ai/oauth/client.json",
            "https://claude.ai",
            "https://claude.ai/",
            "https://127.0.0.1/client.json",
            "https://[::1]/client.json",
            "https://localhost/client.json",
            "https://claude.ai:8443/client.json",
            "https://user:pass@claude.ai/client.json",
            "https://claude.ai/client.json#x",
            "https://claude.ai/a/../client.json",
            "https://claude.ai/./client.json",
        ] {
            assert!(document_address(refused).is_none(), "{refused}");
        }
    }

    /// The documents the clients publish are taken, with the redirects this
    /// server sends a code to; one that names another client, lists none, or
    /// is a confidential client's is not.
    #[test]
    fn the_clients_own_documents_are_taken() {
        let claude = Url::parse("https://claude.ai/oauth/mcp-oauth-client-metadata").unwrap();
        let body = r#"{"client_id":"https://claude.ai/oauth/mcp-oauth-client-metadata",
            "client_name":"Claude","client_uri":"https://claude.ai",
            "redirect_uris":["https://claude.ai/api/mcp/auth_callback"],
            "grant_types":["authorization_code","refresh_token"],
            "response_types":["code"],"token_endpoint_auth_method":"none"}"#;
        assert_eq!(
            document_redirects(&claude, body).unwrap(),
            ["https://claude.ai/api/mcp/auth_callback"]
        );

        // ChatGPT prefers `private_key_jwt` and can use `none`.
        let chatgpt = Url::parse("https://chatgpt.com/oauth/BpZIpxL-aggt/client.json").unwrap();
        let body = r#"{"client_id":"https://chatgpt.com/oauth/BpZIpxL-aggt/client.json",
            "client_uri":"https://chatgpt.com/",
            "redirect_uris":["https://chatgpt.com/connector/oauth/BpZIpxL-aggt"],
            "token_endpoint_auth_method":"private_key_jwt",
            "token_endpoint_auth_methods_supported":["none","private_key_jwt"],
            "grant_types":["authorization_code","refresh_token"],
            "response_types":["code"],"client_name":"ChatGPT",
            "jwks_uri":"https://chatgpt.com/oauth/jwks.json"}"#;
        assert_eq!(
            document_redirects(&chatgpt, body).unwrap(),
            ["https://chatgpt.com/connector/oauth/BpZIpxL-aggt"]
        );

        // Grok's lists its hosts and its loopback ports.
        let grok = Url::parse("https://cursor.com/oauth/mcp-client.json").unwrap();
        let body = r#"{"client_id":"https://cursor.com/oauth/mcp-client.json",
            "redirect_uris":["https://www.cursor.com/agents/mcp/oauth/callback",
            "https://www.cursor.com/bot/mcp/oauth/callback",
            "https://grok.com/connectors-oauth-exchange-code/",
            "http://localhost:8787/callback","http://127.0.0.1:8787/callback"]}"#;
        assert_eq!(document_redirects(&grok, body).unwrap().len(), 5);

        let elsewhere = Url::parse("https://evil.example/client.json").unwrap();
        assert!(document_redirects(&elsewhere, body).is_err(), "another id");
        assert!(document_redirects(&grok, "<html>").is_err());
        assert!(
            document_redirects(
                &grok,
                r#"{"client_id":"https://cursor.com/oauth/mcp-client.json","redirect_uris":["cursor://x/cb"]}"#
            )
            .is_err(),
            "no redirect that is taken"
        );
        assert!(
            document_redirects(
                &grok,
                r#"{"client_id":"https://cursor.com/oauth/mcp-client.json",
                "redirect_uris":["https://grok.com/cb"],
                "token_endpoint_auth_method":"client_secret_basic"}"#
            )
            .is_err(),
            "a confidential client"
        );
    }

    #[test]
    fn a_token_is_for_the_servers_address_alone() {
        let public = Url::parse("https://snob.example.com/mcp").unwrap();
        assert_eq!(issuer_of(&public), "https://snob.example.com");
        assert_eq!(resource_of(&public), RESOURCE);
        let bare = Url::parse("https://snob.example.com:8443").unwrap();
        assert_eq!(resource_of(&bare), "https://snob.example.com:8443/mcp");
        for same in [
            "https://snob.example.com/mcp",
            "https://snob.example.com/mcp/",
            "https://snob.example.com",
            "https://snob.example.com/",
            "HTTPS://SNOB.example.com/mcp",
        ] {
            assert!(same_resource(same, RESOURCE), "{same}");
        }
        for other in [
            "https://other.example.com/mcp",
            "http://snob.example.com/mcp",
            "https://snob.example.com:8443/mcp",
            "https://snob.example.com/other",
            "https://snob.example.com/mcp?x=1",
            "snob.example.com",
            "",
        ] {
            assert!(!same_resource(other, RESOURCE), "{other}");
        }
    }

    #[test]
    fn only_the_verifier_a_challenge_was_made_from_passes() {
        assert!(pkce(VERIFIER, CHALLENGE));
        assert!(is_challenge(CHALLENGE));
        assert!(!pkce(&format!("{VERIFIER}x"), CHALLENGE));
        assert!(!pkce("short", CHALLENGE));
        assert!(!pkce(&"a".repeat(129), CHALLENGE));
        assert!(!pkce(&format!("{} ", &VERIFIER[1..]), CHALLENGE));
        // `plain` is not a method: the challenge itself is not its verifier.
        assert!(!pkce(CHALLENGE, CHALLENGE));
        assert!(!is_challenge("short"));
        assert!(!is_challenge(&"!".repeat(43)));
    }

    /// The whole of it: a client asks, nothing is handed over until the
    /// person allows it under the page's code, the code buys tokens once
    /// with the verifier, the access token is taken for this address alone,
    /// and no token is in the file.
    #[test]
    fn a_grant_is_given_only_on_the_persons_answer() {
        let (_tmp, oauth) = oauth();
        let now = at(1_000_000);
        let to = redirect("https://claude.ai/api/mcp/auth_callback");
        let asked = oauth
            .ask(
                &Ask {
                    client_id: "https://claude.ai/oauth/mcp-oauth-client-metadata",
                    document: None,
                    redirect: &to,
                    state: Some("xyz"),
                    challenge: CHALLENGE,
                },
                now,
            )
            .unwrap();
        assert_eq!(asked.told.agent, AgentKind::Claude);
        assert_eq!(asked.told.sends_to, "claude.ai");
        assert_eq!(asked.code.len(), CODE_LENGTH + 1);
        assert!(oauth.asking(&asked.code, now).unwrap().is_some());
        assert!(oauth.asking("ZZZZ-ZZZZ", now).unwrap().is_none());

        // Whoever holds the page is told to wait, however often they ask.
        for _ in 0..3 {
            assert!(matches!(
                oauth.page(asked.request.expose(), now).unwrap(),
                Page::Waiting { .. }
            ));
        }
        assert!(matches!(oauth.page("made-up", now).unwrap(), Page::Gone));
        assert!(oauth.told(now).unwrap().grants.is_empty());

        // The code as typed, in any case and without its dash.
        let typed_code = asked.code.replace('-', "").to_lowercase();
        assert!(oauth.answer("ZZZZ-ZZZZ", true, now).unwrap().is_none());
        let approved = oauth.answer(&typed_code, true, now).unwrap().unwrap();
        assert!(approved.approved);
        assert!(
            oauth.answer(&typed_code, false, now).unwrap().is_none(),
            "answered once"
        );

        let Page::Allowed {
            redirect: sent_to,
            state,
            code,
        } = oauth.page(asked.request.expose(), now).unwrap()
        else {
            panic!("allowed");
        };
        assert_eq!(sent_to, "https://claude.ai/api/mcp/auth_callback");
        assert_eq!(state.as_deref(), Some("xyz"));
        assert!(matches!(
            oauth.page(asked.request.expose(), now).unwrap(),
            Page::Handed
        ));

        let client = "https://claude.ai/oauth/mcp-oauth-client-metadata";
        let tokens = oauth
            .exchange(
                code.expose(),
                VERIFIER,
                client,
                Some(&sent_to),
                RESOURCE,
                now,
            )
            .ok()
            .unwrap();
        assert_eq!(tokens.agent, AgentKind::Claude);

        let who = oauth
            .authorized(tokens.access.expose(), RESOURCE, now)
            .expect("the access token is taken");
        assert_eq!(who.agent, AgentKind::Claude);
        assert!(
            oauth
                .authorized(tokens.access.expose(), "https://other.example.com/mcp", now)
                .is_none(),
            "another address"
        );
        assert!(
            oauth
                .authorized(tokens.refresh.expose(), RESOURCE, now)
                .is_none()
        );
        assert!(
            oauth
                .authorized(tokens.access.expose(), RESOURCE, at(after(now, ACCESS_FOR)))
                .is_none(),
            "run out"
        );

        let kept = std::fs::read_to_string(&oauth.file).unwrap();
        for secret in [&tokens.access, &tokens.refresh, &code, &asked.request] {
            assert!(!kept.contains(secret.expose()), "a secret is in the file");
        }
        let listed = serde_json::to_string(&oauth.told(now).unwrap()).unwrap();
        assert!(!listed.contains(&asked.code) && !listed.contains(&typed(&asked.code)));
        let told = oauth.told(now).unwrap();
        assert_eq!(told.grants.len(), 1);
        assert_eq!(told.grants[0].last_used_at, Some(now));
        assert!(told.asking.is_empty());
    }

    /// A code buys nothing without its verifier, for another client or
    /// another redirect, late, or twice; twice also ends the grant it made.
    #[test]
    fn a_code_is_good_once_with_what_it_was_asked_with() {
        let (_tmp, oauth) = oauth();
        let now = at(1_000_000);
        let to = "https://grok.com/connectors-oauth-exchange-code/";
        let wrong = "x".repeat(43);

        let code = allowed(&oauth, "c1", to, now);
        assert_eq!(
            oauth
                .exchange(code.expose(), &wrong, "c1", Some(to), RESOURCE, now)
                .err(),
            Some(Refused::InvalidGrant)
        );
        assert_eq!(
            oauth
                .exchange(code.expose(), VERIFIER, "c1", Some(to), RESOURCE, now)
                .err(),
            Some(Refused::InvalidGrant),
            "spent by the failed try"
        );

        let code = allowed(&oauth, "c1", to, now);
        assert!(
            oauth
                .exchange(code.expose(), VERIFIER, "c2", Some(to), RESOURCE, now)
                .is_err()
        );
        let code = allowed(&oauth, "c1", to, now);
        assert!(
            oauth
                .exchange(
                    code.expose(),
                    VERIFIER,
                    "c1",
                    Some("https://grok.com/other"),
                    RESOURCE,
                    now
                )
                .is_err()
        );
        let code = allowed(&oauth, "c1", to, now);
        assert!(
            oauth
                .exchange(code.expose(), VERIFIER, "c1", None, RESOURCE, now)
                .is_ok(),
            "the redirect need not be repeated"
        );
        let code = allowed(&oauth, "c1", to, now);
        let late = at(after(now, CODE_FOR));
        assert!(
            oauth
                .exchange(code.expose(), VERIFIER, "c1", Some(to), RESOURCE, late)
                .is_err()
        );

        let code = allowed(&oauth, "c1", to, now);
        let tokens = oauth
            .exchange(code.expose(), VERIFIER, "c1", Some(to), RESOURCE, now)
            .ok()
            .unwrap();
        assert!(
            oauth
                .authorized(tokens.access.expose(), RESOURCE, now)
                .is_some()
        );
        assert!(
            oauth
                .exchange(code.expose(), VERIFIER, "c1", Some(to), RESOURCE, now)
                .is_err()
        );
        assert!(
            oauth
                .authorized(tokens.access.expose(), RESOURCE, now)
                .is_none(),
            "a code presented twice ends its grant"
        );
    }

    /// A front that lists the requests names one by its id: it allows that
    /// one only with the code its own page shows, never with another's or
    /// none, and refuses it with no code at all. Neither the id nor anything
    /// listed is the code.
    #[test]
    fn a_request_named_by_its_id_is_allowed_with_its_own_code_alone() {
        let (_tmp, oauth) = oauth();
        let now = at(1_000_000);
        let ask = |to: &str| {
            oauth
                .ask(
                    &Ask {
                        client_id: "c1",
                        document: None,
                        redirect: &redirect(to),
                        state: None,
                        challenge: CHALLENGE,
                    },
                    now,
                )
                .unwrap()
        };
        let mine = ask("https://grok.com/connectors-oauth-exchange-code/");
        let theirs = ask("https://evil.example/cb");
        let listed = oauth.told(now).unwrap().asking;
        assert_eq!(listed.len(), 2);
        let id = &mine.told.id;
        assert_eq!(id.len(), ASKING_ID);
        assert_ne!(id, &theirs.told.id);
        for told in &listed {
            assert!(!told.id.contains(&typed(&mine.code)));
            assert!(!told.id.contains(&typed(&theirs.code)));
        }

        for wrong in [Some(theirs.code.as_str()), Some(""), None] {
            assert!(
                oauth.answer_asking(id, wrong, true, now).unwrap().is_none(),
                "{wrong:?}"
            );
        }
        assert!(
            oauth
                .answer_asking("000000000000", Some(&mine.code), true, now)
                .unwrap()
                .is_none()
        );
        let typed_code = mine.code.replace('-', "").to_lowercase();
        let allowed = oauth
            .answer_asking(&id.to_uppercase(), Some(&typed_code), true, now)
            .unwrap()
            .expect("its own code, however typed");
        assert!(allowed.approved);
        assert!(
            oauth
                .answer_asking(id, Some(&mine.code), false, now)
                .unwrap()
                .is_none(),
            "answered once"
        );

        let refused = oauth
            .answer_asking(&theirs.told.id, None, false, now)
            .unwrap()
            .expect("refused with no code");
        assert!(!refused.approved);
        assert!(matches!(
            oauth.page(theirs.request.expose(), now).unwrap(),
            Page::Refused { .. }
        ));
    }

    /// A refresh token is replaced when used; the one before is taken for a
    /// moment more, and once past it ends the grant, as does any older one.
    #[test]
    fn a_refresh_token_is_replaced_and_a_copy_ends_the_grant() {
        let (_tmp, oauth) = oauth();
        let now = at(1_000_000);
        let to = "https://chatgpt.com/connector_platform_oauth_redirect";
        let grant = |oauth: &Oauth| {
            let code = allowed(oauth, "c1", to, now);
            oauth
                .exchange(code.expose(), VERIFIER, "c1", Some(to), RESOURCE, now)
                .ok()
                .unwrap()
        };

        let first = grant(&oauth);
        let second = oauth
            .refresh(first.refresh.expose(), Some("c1"), RESOURCE, now)
            .ok()
            .unwrap();
        assert_ne!(second.refresh.expose(), first.refresh.expose());
        assert!(
            oauth
                .authorized(first.access.expose(), RESOURCE, now)
                .is_none()
        );
        assert!(
            oauth
                .authorized(second.access.expose(), RESOURCE, now)
                .is_some()
        );

        // The answer was lost: the client asks again with the one it has.
        let soon = at(now.get() + 5_000);
        let third = oauth
            .refresh(first.refresh.expose(), Some("c1"), RESOURCE, soon)
            .ok()
            .unwrap();
        assert!(
            oauth
                .refresh(second.refresh.expose(), None, RESOURCE, soon)
                .is_err(),
            "the one that never arrived is spent, and ends the grant"
        );
        assert!(
            oauth
                .authorized(third.access.expose(), RESOURCE, soon)
                .is_none()
        );

        let first = grant(&oauth);
        let second = oauth
            .refresh(first.refresh.expose(), None, RESOURCE, now)
            .ok()
            .unwrap();
        let later = at(after(now, REFRESH_GRACE));
        assert_eq!(
            oauth
                .refresh(first.refresh.expose(), None, RESOURCE, later)
                .err(),
            Some(Refused::InvalidGrant)
        );
        assert!(
            oauth
                .refresh(second.refresh.expose(), None, RESOURCE, later)
                .is_err(),
            "a copy ended the grant"
        );

        let first = grant(&oauth);
        assert_eq!(
            oauth
                .refresh(first.refresh.expose(), Some("c2"), RESOURCE, now)
                .err(),
            Some(Refused::InvalidGrant),
            "another client"
        );
        assert_eq!(
            oauth
                .refresh(
                    first.refresh.expose(),
                    None,
                    "https://other.example.com/mcp",
                    now
                )
                .err(),
            Some(Refused::InvalidTarget)
        );
        assert!(
            oauth
                .refresh("snob_rt_made-up", None, RESOURCE, now)
                .is_err()
        );
        let idle = at(after(now, REFRESH_IDLE));
        assert!(
            oauth
                .refresh(first.refresh.expose(), None, RESOURCE, idle)
                .is_err(),
            "left unused too long"
        );
    }

    /// A grant is ended by its id, by either of its tokens, or with every
    /// other; a client refused is sent back with nothing.
    #[test]
    fn a_grant_is_revoked_one_by_one() {
        let (_tmp, oauth) = oauth();
        let now = at(1_000_000);
        let to = "https://claude.ai/api/mcp/auth_callback";
        let grant = |client: &str| {
            let code = allowed(&oauth, client, to, now);
            oauth
                .exchange(code.expose(), VERIFIER, client, Some(to), RESOURCE, now)
                .ok()
                .unwrap()
        };
        let (a, b, c) = (grant("a"), grant("b"), grant("c"));
        let ids: Vec<String> = oauth
            .told(now)
            .unwrap()
            .grants
            .into_iter()
            .map(|grant| grant.id)
            .collect();
        assert_eq!(ids.len(), 3);

        assert!(oauth.revoke(Some("nobody"), now).unwrap().is_empty());
        let gone = oauth.revoke(Some(&ids[0]), now).unwrap();
        assert_eq!(gone.len(), 1);
        assert!(oauth.authorized(a.access.expose(), RESOURCE, now).is_none());
        assert!(
            oauth
                .refresh(a.refresh.expose(), None, RESOURCE, now)
                .is_err()
        );
        assert!(oauth.authorized(b.access.expose(), RESOURCE, now).is_some());

        oauth.revoke_token(b.refresh.expose(), now).unwrap();
        assert!(oauth.authorized(b.access.expose(), RESOURCE, now).is_none());
        oauth.revoke_token("nobody's", now).unwrap();
        assert!(oauth.authorized(c.access.expose(), RESOURCE, now).is_some());

        assert_eq!(oauth.revoke(None, now).unwrap().len(), 1);
        assert!(oauth.authorized(c.access.expose(), RESOURCE, now).is_none());

        let asked = oauth
            .ask(
                &Ask {
                    client_id: "d",
                    document: None,
                    redirect: &redirect(to),
                    state: None,
                    challenge: CHALLENGE,
                },
                now,
            )
            .unwrap();
        oauth.answer(&asked.code, false, now).unwrap().unwrap();
        assert!(matches!(
            oauth.page(asked.request.expose(), now).unwrap(),
            Page::Refused { state: None, .. }
        ));
        assert!(matches!(
            oauth.page(asked.request.expose(), now).unwrap(),
            Page::Gone
        ));
    }

    /// A stranger who keeps asking pushes out only requests nobody answered,
    /// and one left unanswered runs out.
    #[test]
    fn strangers_asking_never_push_out_a_client_already_allowed() {
        let (_tmp, oauth) = oauth();
        let now = at(1_000_000);
        let to = redirect("https://agent.example/callback");
        let ask = |oauth: &Oauth, now| {
            oauth
                .ask(
                    &Ask {
                        client_id: "c",
                        document: None,
                        redirect: &to,
                        state: None,
                        challenge: CHALLENGE,
                    },
                    now,
                )
                .unwrap()
        };
        let mine = ask(&oauth, now);
        oauth.answer(&mine.code, true, now).unwrap().unwrap();
        let first_stranger = ask(&oauth, now);
        for _ in 0..MOST_ASKING * 3 {
            ask(&oauth, now);
        }
        let told = oauth.told(now).unwrap();
        assert_eq!(told.asking.len(), MOST_ASKING);
        assert!(told.asking.iter().any(|asking| asking.approved));
        assert!(matches!(
            oauth.page(first_stranger.request.expose(), now).unwrap(),
            Page::Gone
        ));
        assert!(matches!(
            oauth.page(mine.request.expose(), now).unwrap(),
            Page::Allowed { .. }
        ));

        let late = at(after(now, ASKED_FOR));
        assert!(oauth.told(late).unwrap().asking.is_empty());
    }

    /// A registration keeps the redirects this server sends a code to and
    /// drops the others, as Grok's with its app's own scheme; one with none
    /// left is no registration, and strangers registering never push out a
    /// client that holds a grant.
    #[test]
    fn a_registration_keeps_the_redirects_that_are_taken() {
        let (_tmp, oauth) = oauth();
        let now = at(1_000_000);
        let grok = [
            "cursor://anysphere.cursor-mcp/oauth/callback".to_string(),
            "https://www.cursor.com/agents/mcp/oauth/callback".to_string(),
            "http://localhost:8787/callback".to_string(),
        ];
        let client = oauth.register(&grok, now).unwrap().unwrap();
        assert!(client.id.starts_with(CLIENT_PREFIX));
        assert_eq!(client.redirect_uris, grok[1..]);
        assert_eq!(oauth.registered(&client.id).unwrap(), Some(client.clone()));
        assert!(oauth.registered("snob_dc_unknown").unwrap().is_none());
        assert!(oauth.register(&grok[..1], now).unwrap().is_none());
        assert!(oauth.register(&[], now).unwrap().is_none());

        let to = &grok[1];
        let code = allowed(&oauth, &client.id, to, now);
        oauth
            .exchange(code.expose(), VERIFIER, &client.id, Some(to), RESOURCE, now)
            .ok()
            .unwrap();
        for _ in 0..MOST_CLIENTS * 2 {
            oauth.register(&grok, now).unwrap().unwrap();
        }
        assert!(oauth.registered(&client.id).unwrap().is_some());
    }

    #[test]
    fn a_page_code_is_read_however_it_is_typed() {
        let code = page_code().unwrap();
        assert_eq!(code.len(), CODE_LENGTH);
        assert!(code.bytes().all(|letter| CODE_LETTERS.contains(&letter)));
        assert_eq!(shown("KQ7M2XPD"), "KQ7M-2XPD");
        assert_eq!(typed(" kq7m-2xpd\n"), "KQ7M2XPD");
        assert_eq!(typed(&shown(&code)), code);
    }
}
