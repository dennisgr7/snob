//! Sending a report to the address the user chose.
//!
//! Everything here is arranged around one rule: **this client cannot carry the
//! session.**

use crate::store::config::{WebhookConfig, WebhookFormat};
use crate::store::secrets::Stored;
use anyhow::{Context, Result, bail};
use snob_core::secret::Secret;
use snob_core::watch::sign;
use snob_ig::http::{self, reqwest};
use url::Url;

/// How much of an error response is read back to show the user.
const MAX_RESPONSE_BYTES: usize = 4 * 1024;

/// What the receiver is told, beyond the body.
pub const EVENT_HEADER: &str = "X-Snob-Event";
pub const DELIVERY_HEADER: &str = "X-Snob-Delivery";
pub const ATTEMPT_HEADER: &str = "X-Snob-Attempt";

/// The type of snob's own JSON body, and of every row queued before the
/// queue kept a type of its own (`017_delivery_form.sql`).
pub const JSON: &str = "application/json";

/// Where a report goes, and what to put on it.
pub struct Webhook {
    pub url: Url,
    /// Extra headers, as the user gave them.
    pub headers: Vec<(String, String)>,
    /// The shared secret, when there is one.
    pub key: Option<Secret>,
    /// The stored `Authorization`, when it is sent: a secret until it is the
    /// request's header, which is marked sensitive.
    pub token: Option<Secret>,
}

/// A client that can reach the user's server and nothing else of ours.
pub struct WebhookClient {
    client: reqwest::Client,
    webhook: Webhook,
}

/// How an attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt {
    Delivered {
        status: u16,
    },
    /// Worth trying again: the far end was busy, restarting, unreachable, or
    /// answered with a status it may not answer with next time.
    ///
    /// **Every HTTP answer lands here, 4xx included.**
    Failed {
        status: Option<u16>,
        error: String,
    },
    /// The request could not be sent at all, so there is nothing to try again.
    Refused {
        error: String,
    },
}

impl Attempt {
    /// The HTTP code the far end answered with, when it answered at all.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Delivered { status } => Some(*status),
            Self::Failed { status, .. } => *status,
            Self::Refused { .. } => None,
        }
    }

    /// What went wrong, in whatever words the far end or the client used.
    pub fn error(&self) -> &str {
        match self {
            Self::Delivered { .. } => "",
            Self::Failed { error, .. } | Self::Refused { error, .. } => error,
        }
    }
}

impl WebhookClient {
    /// Builds the client.
    pub fn new(webhook: Webhook) -> Result<Self> {
        // A private destination is one `check` allowed to be unencrypted
        // *because* it is private, so it must not leave the machine through a
        // proxy named by an inherited environment variable -- which is a
        // measured leak of the report, the `Authorization` header and the
        // signature, in the clear, to a third party.
        let build = if is_private(&webhook.url) {
            http::plain_direct
        } else {
            http::plain
        };
        Ok(Self {
            client: build(
                &format!("snob/{}", env!("CARGO_PKG_VERSION")),
                // Not `limited(0)`, which follows nothing but reports a 3xx as
                // an error the same way; `none()` hands the response back so
                // the status can be read and reported.
                reqwest::redirect::Policy::none(),
            )?,
            webhook,
        })
    }

    /// Posts one report.
    pub async fn post(
        &self,
        body: &str,
        content_type: &str,
        event: &str,
        delivery_id: &str,
        attempt: i64,
    ) -> Attempt {
        // One map for the whole request: snob's headers first, then the user's
        // inserted over them, and the map handed over in one go.
        let mut headers = reqwest::header::HeaderMap::new();
        let mut own = vec![
            ("Content-Type".to_string(), content_type.to_string()),
            (EVENT_HEADER.to_string(), event.to_string()),
            (DELIVERY_HEADER.to_string(), delivery_id.to_string()),
            (ATTEMPT_HEADER.to_string(), attempt.to_string()),
        ];
        if let Some(key) = &self.webhook.key {
            own.push((sign::HEADER.to_string(), sign::sign(body, key)));
        }
        for (name, value) in own.iter().chain(&self.webhook.headers) {
            // Both were validated by `check` before this client was built, so a
            // failure here is a configuration that never went through it.
            match (
                reqwest::header::HeaderName::try_from(name.as_str()),
                reqwest::header::HeaderValue::try_from(value.as_str()),
            ) {
                (Ok(name), Ok(value)) => {
                    headers.insert(name, value);
                }
                _ => {
                    return Attempt::Refused {
                        error: format!(
                            "\"{}\" is not a header this can send",
                            snob_core::model::printable(name)
                        ),
                    };
                }
            }
        }
        if let Some(token) = &self.webhook.token {
            let Ok(mut value) = reqwest::header::HeaderValue::try_from(token.expose()) else {
                return Attempt::Refused {
                    error: "the stored token is not a header this can send".to_string(),
                };
            };
            value.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
        let request = self.client.post(self.webhook.url.clone()).headers(headers);

        match request.body(body.to_string()).send().await {
            Ok(response) => {
                let status = response.status();
                if status.is_success() {
                    return Attempt::Delivered {
                        status: status.as_u16(),
                    };
                }

                let detail = http::read_capped(response, MAX_RESPONSE_BYTES)
                    .await
                    .unwrap_or_default();
                // Scrubbed before `describe` cuts it short, so a cut cannot
                // leave half an address that no longer matches.
                let error = describe(status, &without_address(&detail, &self.webhook.url));

                // Every answer is worth another try, including a 4xx, for the
                // reason `Attempt::Failed` gives.
                Attempt::Failed {
                    status: Some(status.as_u16()),
                    error,
                }
            }
            // No response at all: a refused connection, a name that does not
            // resolve, a timeout. All of those are things that come back.
            Err(e) => Attempt::Failed {
                status: None,
                error: unanswered(e, &self.webhook.url),
            },
        }
    }
}

/// What a run was given for its webhook besides the file: the flags.
#[derive(Debug, Clone, Default)]
pub struct Given {
    pub webhook: Option<String>,
    pub header: Vec<String>,
    pub sign_with: Option<String>,
    pub heartbeat: bool,
    pub format: Option<WebhookFormat>,
}

/// What this run would send, worked out without touching the keyring or the
/// network.
pub struct Planned {
    /// With the stored `Authorization` as its `token`, when this run sends
    /// it: never among the plain headers.
    pub webhook: Webhook,
    pub heartbeat: bool,
    pub format: WebhookFormat,
}

/// Decides what to send, and what to say about it: the headers of the file
/// and the flags merged, and the keyring's token and signing key sent only to
/// the address they were set up for.
///
/// **The warnings come back rather than being printed**, because a decision that
/// prints is a decision that cannot be checked.
pub fn plan(
    args: &Given,
    from_file: Option<&WebhookConfig>,
    stored_token: Stored,
    stored_key: Stored,
) -> Result<(Option<Planned>, Vec<String>)> {
    let mut warnings: Vec<String> = Vec::new();

    // Whether the credential store could be consulted at all, asked before the
    // secrets are unwrapped.
    let store_unreadable = stored_token.is_unreachable() || stored_key.is_unreachable();
    let (stored_token, stored_key) = (stored_token.found(), stored_key.found());

    let Some(url) = args
        .webhook
        .clone()
        .or_else(|| from_file.map(|w| w.url.clone()))
    else {
        if !args.header.is_empty()
            || args.sign_with.is_some()
            || args.heartbeat
            || args.format.is_some()
        {
            warnings.push(
                "there is no webhook, so nothing is sent and those options do nothing".to_string(),
            );
        }
        return Ok((None, warnings));
    };

    // Never the address itself: the likeliest one that does not parse is one
    // hand-edited without its scheme, where `shown` cannot take a Slack or
    // Discord secret out of the path, and this is the error every scheduled run
    // fails with into the log of an unattended service.
    let url = Url::parse(&url).with_context(|| {
        if args.webhook.is_some() {
            "the address given with --webhook is not an address"
        } else {
            "the webhook's url in watch.toml is not an address"
        }
    })?;

    // Whether this run is posting to the address the configuration was written
    // for.
    //
    // `snob watch once --webhook https://webhook.site/<id>` is precisely what
    // somebody does to see what the payload looks like, and the file's headers
    // and the keyring token must not follow it to a host nobody configured.
    //
    // **An origin there is nothing to compare against is not a match.**
    let configured_origin = from_file
        .and_then(|w| Url::parse(&w.url).ok())
        .map(|configured| configured.origin());
    let same_destination = match &configured_origin {
        Some(origin) => *origin == url.origin(),
        None => args.webhook.is_none(),
    };

    // Every message below names the address, and the address may carry a
    // password: `check` refuses one, but these are built before it runs, and a
    // refusal that printed the secret first is not a refusal.
    let shown = shown(url.as_str());

    /// Names the origin a stored credential belongs to, for a warning about not
    /// sending it.
    fn configured_for(origin: Option<&url::Origin>) -> String {
        origin.map_or_else(
            || "the configuration".to_string(),
            |o| o.ascii_serialization(),
        )
    }

    // Headers from the file first, then the ones typed, so a flag can override
    // a configured one of the same name -- the last one wins at the request.
    let mut headers: Vec<(String, String)> = from_file
        .filter(|_| same_destination)
        .map(|w| {
            w.headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();
    if !same_destination && from_file.is_some_and(|w| !w.headers.is_empty()) {
        warnings.push(format!(
            "{shown} is not the address in the configuration, so the headers configured there are \
             not sent with it. Pass what this one needs with --header."
        ));
    }

    for raw in &args.header {
        let (name, value) = raw.split_once(':').ok_or_else(|| {
            anyhow::anyhow!("\"{raw}\" is not a header; write it as \"Name: value\"")
        })?;
        headers.push((name.trim().to_string(), value.trim().to_string()));
    }

    // Stored secrets fill in what was not passed.
    //
    // The guard looks at the **merged** list, not only at the flags, or a
    // configured `Authorization` and a stored token would both go out.
    let authorization_given = headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("authorization"));
    let token = match stored_token.filter(|_| !authorization_given) {
        Some(token) if same_destination => Some(token),
        Some(_) => {
            warnings.push(format!(
                "the stored token was set up for {}, so it is not sent to {shown}. Pass one with \
                 --header \"Authorization: ...\" if this address needs it.",
                configured_for(configured_origin.as_ref()),
            ));
            None
        }
        None => None,
    };

    let key = match args.sign_with.clone() {
        // An empty `--sign-with` is not a request to sign with nothing: it is
        // `--sign-with ${SNOB_KEY}` in a unit file where the variable is unset.
        Some(given) if given.trim().is_empty() => bail!(
            "--sign-with was given an empty value. If that came from an environment variable \
             that is not set, leave the flag out: the key stored by \"snob watch setup\" is \
             used when it is absent."
        ),
        Some(given) => Some(Secret::from(given)),
        // The same gate as the token.
        None if same_destination => stored_key,
        None => {
            if stored_key.is_some() {
                warnings.push(format!(
                    "the stored signing key was set up for {}, so the report sent to {shown} is \
                     not signed. Pass one with --sign-with if this address checks the signature.",
                    configured_for(configured_origin.as_ref()),
                ));
            }
            None
        }
    };

    // Said whatever the file asks for, because the file is what says a
    // credential was ever meant to travel. **It names only what is really
    // missing**: a key from `--sign-with` or `SNOB_SIGNING_KEY` still signs,
    // and a header still authenticates, and a warning that said otherwise sent
    // somebody looking for a fault there was not.
    let authenticated = authorization_given || token.is_some();
    if store_unreadable && from_file.is_some() {
        let (stored, goes_out, pass) = match (authenticated, key.is_some()) {
            (true, true) => (None, "", ""),
            (true, false) => (Some("signing key"), "unsigned", "it with --sign-with"),
            (false, true) => (Some("token"), "unauthenticated", "it with --header"),
            (false, false) => (
                Some("token or signing key"),
                "unauthenticated and unsigned",
                "them with --header and --sign-with",
            ),
        };
        if let Some(stored) = stored {
            warnings.push(format!(
                "the system keyring could not be read, so any {stored} stored by \
                 \"snob watch setup\" is not being used: this report goes out {goes_out}. \
                 Pass {pass}, or run where the keyring is reachable."
            ));
        }
    }

    Ok((
        Some(Planned {
            webhook: Webhook {
                url,
                headers,
                key,
                token,
            },
            heartbeat: args.heartbeat || from_file.is_some_and(|w| w.heartbeat),
            // The file's format is the file's address's: Slack's shape posted
            // to another address given with --webhook would be refused there.
            format: args
                .format
                .or_else(|| {
                    from_file
                        .filter(|w| args.webhook.as_deref().is_none_or(|given| given == w.url))
                        .map(|w| w.format)
                })
                .unwrap_or_default(),
        }),
        warnings,
    ))
}

/// Why a request got no answer, in words that never carry the address.
///
/// **Not `reqwest::Error`'s own `Display`**, which ends in ` for url (<the
/// whole address>)`: that string is written to `watch_deliveries`, warned on
/// every retry, handed to `snob watch check` and its `--json`, and so into the
/// log of an unattended service, and on a Slack or Discord webhook the address
/// is the credential [`shown`] exists to keep out of all four.
fn unanswered(error: reqwest::Error, url: &Url) -> String {
    let error = error.without_url();
    let mut words = error.to_string();
    let mut cause = std::error::Error::source(&error);
    while let Some(next) = cause {
        let said = next.to_string();
        // Some layers repeat their cause in their own sentence.
        if !said.is_empty() && !words.ends_with(&said) {
            words.push_str(": ");
            words.push_str(&said);
        }
        cause = next.source();
    }
    snob_core::model::printable(&without_address(&words, url))
}

/// `text` with the address replaced by [`shown`]'s, and where the path or the
/// query is the credential, each of those on its own too.
fn without_address(text: &str, url: &Url) -> String {
    let shown = shown_url(url);
    if shown == url.as_str() {
        return text.to_string();
    }
    let mut text = text.replace(url.as_str(), &shown);
    // **Not a path that is only `/`**: a host that is itself the secret
    // (`<secret>.m.pipedream.net`) is shown with `/...` for its root, and
    // replacing every `/` in the text would garble all of it, the address
    // just scrubbed and the receiver's `HTTP/1.1` included, while hiding
    // nothing.
    if let Ok(clean) = Url::parse(&shown)
        && clean.path() != url.path()
        && !url.path().trim_matches('/').is_empty()
    {
        text = text.replace(url.path(), clean.path());
    }
    // A receiver may echo the parameters it was given without the rest.
    if let Some(query) = url.query().filter(|query| !query.is_empty()) {
        text = text.replace(query, HIDDEN);
    }
    // And a host that is itself the secret may be named on its own, by a
    // certificate refused for it or a receiver echoing its `Host`.
    if let Some(host) = url.host_str()
        && let Some(keep) = secret_host(host)
    {
        text = text.replace(host, &format!("{HIDDEN}.{keep}"));
    }
    text
}

/// What the far end said, in one line.
fn describe(status: reqwest::StatusCode, body: &str) -> String {
    // Two hundred characters are kept, so sixty-four words is more than the
    // excerpt can ever show; the body is the receiver's, up to four kilobytes,
    // and this is the path a receiver that is down sends every retry through.
    let excerpt: String = body
        .split_whitespace()
        .take(64)
        .collect::<Vec<_>>()
        .join(" ");
    if excerpt.is_empty() {
        return status.to_string();
    }
    let mut excerpt: String = excerpt.chars().take(200).collect();
    // The body came off a server this tool does not control, so it is filtered
    // like any other text before it reaches a terminal.
    excerpt = snob_core::model::printable(&excerpt);
    format!("{status}: {excerpt}")
}

/// What [`shown`] puts where a part of the address was.
const HIDDEN: &str = "...";

/// The address as it may be shown to a person or written to a log.
///
/// **The query is not, nor the fragment.**
///
/// **Nor is the path, where the path is the credential.**
///
/// **An address with no host is shown as one that does not parse**
/// ([`unparsed`]).
fn shown_url(url: &Url) -> String {
    if url.host_str().is_none() {
        return unparsed(url.as_str());
    }
    let mut clean = url.clone();
    // Both calls fail only on a URL that cannot have a host, which is shown
    // above as one that does not parse.
    let _ = clean.set_username("");
    let _ = clean.set_password(None);
    if clean.query().is_some_and(|query| !query.is_empty()) {
        clean.set_query(Some(HIDDEN));
    } else {
        clean.set_query(None);
    }
    clean.set_fragment(None);

    if let Some(marker) = clean.host_str().and_then(secret_path) {
        let segments: Vec<&str> = clean.path().split('/').filter(|s| !s.is_empty()).collect();
        let kept = marker
            .and_then(|marker| segments.iter().position(|s| *s == marker))
            .map_or_else(String::new, |at| format!("/{}", segments[..=at].join("/")));
        clean.set_path(&format!("{kept}/{HIDDEN}"));
    }
    match clean.host_str().and_then(secret_host) {
        // Spliced at the host's own place: a scheme may hold dots, and so
        // the host's very text, which a search would find first.
        Some(keep) => format!(
            "{}{HIDDEN}.{keep}{}",
            &clean[..url::Position::BeforeHost],
            &clean[url::Position::AfterHost..]
        ),
        None => clean.to_string(),
    }
}

/// Whether `host` is itself a receiver's credential, and if so, the part of
/// it that may be shown: Pipedream's `<secret>.m.pipedream.net` names the
/// endpoint by its first label alone.
fn secret_host(host: &str) -> Option<&'static str> {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    host.ends_with(".m.pipedream.net")
        .then_some("m.pipedream.net")
}

/// Whether `host` is a receiver whose path is its credential, and if so, the
/// segment of the path up to which it may be shown (none: no part of it).
///
/// **In any case**: the `url` crate lowercases the host of an `https` address,
/// but not of one under a mistyped scheme (`htps://Hooks.Slack.com`), which a
/// hand-edited file can hold and `watch status` still shows.
fn secret_path(host: &str) -> Option<Option<&'static str>> {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    let host = host.as_str();
    let on = |domain: &str| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|sub| sub.ends_with('.'))
    };
    match host {
        "hooks.slack.com" | "hooks.slack-gov.com" => Some(Some("services")),
        _ if on("discord.com") || on("discordapp.com") => Some(Some("webhooks")),
        "hooks.zapier.com" => Some(Some("catch")),
        "maker.ifttt.com" => Some(Some("trigger")),
        "outlook.office.com" | "outlook.office365.com" => Some(Some("webhook")),
        "webexapis.com" => Some(Some("incoming")),
        "media.guilded.gg" => Some(Some("webhooks")),
        _ if host.ends_with(".cloud.mattermost.com") => Some(Some("hooks")),
        _ if host.ends_with(".webhook.office.com") => Some(Some("webhookb2")),
        _ if host.starts_with("hook.")
            && (host.ends_with(".make.com") || host.ends_with(".integromat.com")) =>
        {
            Some(None)
        }
        _ if secret_host(host).is_some() => Some(None),
        _ => None,
    }
}

/// The address as it may be shown to a person or written to a log
/// ([`shown_url`]'s rules), from the string it is held as (the outbox's, the
/// file's, a flag's).
///
/// **An address that does not parse is never shown as it came**: `shown`'s
/// rules cannot be applied to what has no parts, and the likeliest such
/// address, one hand-edited without its scheme, is a Slack or Discord one whose
/// path is the secret.
///
/// **An `@` past that first `/`, `?`, `#` or backslash hides the host too.** A
/// password holding one of those characters unencoded is what makes such an
/// address fail to parse (`https://alice:hunter/2@n8n.local/hook`), and cut
/// there the "host" would be the user and the start of the password; the `@`
/// might as well be a path's, and what follows it the end of a secret path, so
/// nothing around it is shown.
pub fn shown(address: &str) -> String {
    Url::parse(address).map_or_else(|_| unparsed(address), |url| shown_url(&url))
}

/// The host of an address that does not parse, as [`shown`] says.
fn unparsed(address: &str) -> String {
    // A scheme only where what precedes `://` could be one, so that a `://`
    // later in a path does not make the path a scheme.
    let (scheme, rest) = match address.split_once("://") {
        Some((scheme, rest))
            if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) =>
        {
            (format!("{scheme}://"), rest)
        }
        _ => (String::new(), address),
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    let host = if after.contains('@') {
        HIDDEN
    } else {
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        // A port is no part of which address was meant, and in an address
        // that lost its scheme what follows a colon may be a password.
        match host.strip_prefix('[') {
            Some(inside) => inside
                .split_once(']')
                .map_or(HIDDEN, |(literal, _)| &host[..literal.len() + 2]),
            None => host.split_once(':').map_or(host, |(name, _)| name),
        }
    };
    // Unless the host is itself the secret (`secret_host`).
    let hidden;
    let host = match secret_host(host) {
        Some(keep) => {
            hidden = format!("{HIDDEN}.{keep}");
            hidden.as_str()
        }
        None => host,
    };
    let tail = if end < rest.len() {
        format!("/{HIDDEN}")
    } else {
        String::new()
    };
    format!("{scheme}{host}{tail}")
}

/// The same refusals, asked of a configuration file rather than of a built
/// client, and without touching the keyring.
pub fn problem_with_config(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    let url = match Url::parse(url) {
        Ok(url) => url,
        Err(e) => return Some(format!("the configured address cannot be used: {e}")),
    };
    let webhook = Webhook {
        url,
        headers: headers
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        key: None,
        token: None,
    };
    check(&webhook).err().map(|e| e.to_string())
}

/// Refuses a destination that should not be posted to before anything is.
pub fn check(webhook: &Webhook) -> Result<()> {
    // A password in the address is a credential in a plain-text file, which is
    // the one thing `watch.toml` promises not to hold — and `reqwest` turns it
    // into a second `Authorization` header, so it also collides with the one
    // the user configured.
    if !webhook.url.username().is_empty() || webhook.url.password().is_some() {
        bail!(
            "the address carries a username or password. Put the credential in a header \
             instead -- \"snob watch setup\" stores one in the keyring -- so it is not sitting \
             in a configuration file and in every log line that names the address."
        );
    }

    // Before the scheme, because it is a property of the destination and not of
    // the transport: `https://169.254.169.254/` is refused as surely as the
    // `http://` spelling.
    if is_the_metadata_service(&webhook.url) {
        bail!(
            "{} is the cloud instance metadata service, which answers to anything that can \
             reach it and hands back the machine's own credentials. snob will not post \
             to it over any scheme.",
            shown_url(&webhook.url)
        );
    }

    match webhook.url.scheme() {
        "https" => {}
        "http" if is_private(&webhook.url) => {}
        "http" => bail!(
            "{} is not encrypted, and it is not on a private network.\n\
             The report carries account names, and any header you configured -- a token, \
             usually -- travels with it in the clear. Use https, or an address on your own \
             network.",
            shown_url(&webhook.url)
        ),
        other => bail!("\"{other}\" is not an address this can post to; use https"),
    }

    // Headers the user does not get to set.
    //
    // The rest frame the message, and `Content-Length` is the one that matters:
    // hyper honors a caller-supplied one in preference to measuring the body, so
    // `Content-Length = "0"` would send the POST with no body at all while
    // `X-Snob-Signature` still claimed the whole document.
    //
    // `Content-Type` is deliberately **not** here. Asking for `application/json;
    // charset=utf-8` is an ordinary thing to want, and `post` builds one map so
    // the user's value replaces snob's rather than traveling beside it.
    const FRAMING: [&str; 5] = [
        "content-length",
        "transfer-encoding",
        "connection",
        "host",
        "expect",
    ];
    for (name, _) in &webhook.headers {
        let lower = name.to_ascii_lowercase();
        if lower.starts_with("x-snob-") {
            bail!(
                "{} is part of what snob sends and cannot be configured",
                snob_core::model::printable(name)
            );
        }
        if FRAMING.contains(&lower.as_str()) {
            bail!(
                "{} is set by the transport and cannot be configured: a wrong one truncates or \
                 empties the report while the signature still covers all of it.",
                snob_core::model::printable(name)
            );
        }
    }

    // Every header actually has to be one, built here and not first at the
    // POST: `--header "X Token: abc"`, an empty name, or a value with a newline
    // in it would otherwise pass, and then every POST would die inside
    // reqwest's builder before a socket opened.
    for (name, value) in &webhook.headers {
        if reqwest::header::HeaderName::try_from(name.as_str()).is_err() {
            bail!(
                "\"{}\" is not a header name (they may not contain spaces or punctuation \
                 beyond \"-\")",
                snob_core::model::printable(name)
            );
        }
        a_value(name, value)?;
    }
    if let Some(token) = &webhook.token {
        a_value("Authorization", token.expose())?;
    }
    Ok(())
}

/// Refuses a header's value that no header can carry, or an empty one.
fn a_value(name: &str, value: &str) -> Result<()> {
    if reqwest::header::HeaderValue::try_from(value).is_err() {
        bail!(
            "the value of \"{}\" is not one a header can carry (a line break, most likely)",
            snob_core::model::printable(name)
        );
    }
    // An empty value, for the same reason `--sign-with ""` is refused: it is
    // `--header "Authorization: ${SNOB_TOKEN}"` in a unit file whose
    // variable is not set.
    if value.trim().is_empty() {
        bail!(
            "\"{}\" was given an empty value. If that came from an environment variable that \
             is not set, leave the header out: a header with nothing in it replaces whatever \
             \"snob watch setup\" stored under the same name.",
            snob_core::model::printable(name)
        );
    }
    Ok(())
}

/// Whether an address is somewhere plain HTTP is a reasonable thing to speak.
fn is_private(url: &Url) -> bool {
    if is_the_metadata_service(url) {
        return false;
    }
    // `url.host()` rather than `host_str()`.
    match url.host() {
        Some(url::Host::Ipv4(v4)) => is_private_v4(v4),
        Some(url::Host::Ipv6(v6)) => {
            // An IPv4-mapped address is an IPv4 address written the long way,
            // so `[::ffff:127.0.0.1]` is loopback.
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_v4(v4);
            }
            // `is_unique_local` and `is_unicast_link_local` are still unstable,
            // so the prefixes are matched directly: fc00::/7 and fe80::/10.
            let first = v6.segments()[0];
            // `[::]` is what `0.0.0.0` is, for the reason `is_private_v4`
            // gives.
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
        }
        Some(url::Host::Domain(host)) => {
            // One trailing dot is the fully-qualified form of the same name,
            // and `n8n.local.` resolves exactly where `n8n.local` does.
            let host = host.to_ascii_lowercase();
            let host = host.strip_suffix('.').unwrap_or(&host);
            host == "localhost"
                || host.ends_with(".localhost")
                || host.ends_with(".local")
                || host.ends_with(".internal")
                || host.ends_with(".home.arpa")
        }
        None => false,
    }
}

/// Whether an address is the cloud instance metadata service, however spelled.
fn is_the_metadata_service(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(v4)) => v4 == METADATA_V4,
        Some(url::Host::Ipv6(v6)) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4 == METADATA_V4;
            }
            METADATA_V6.contains(&v6)
        }
        Some(url::Host::Domain(host)) => {
            let host = host.to_ascii_lowercase();
            let host = host.strip_suffix('.').unwrap_or(&host);
            METADATA_HOSTS.contains(&host)
        }
        None => false,
    }
}

/// The cloud metadata service, by name. `metadata.google.internal` resolves to
/// 169.254.169.254: a denylist of one spelling is not a denylist.
const METADATA_HOSTS: [&str; 3] = ["metadata", "metadata.google.internal", "metadata.goog"];

/// The cloud metadata service, over IPv6.
const METADATA_V6: [std::net::Ipv6Addr; 2] = [
    // AWS's documented IMDS over IPv6.
    std::net::Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254),
    // The link-local form of 169.254.169.254.
    std::net::Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0xa9fe, 0xa9fe),
];

/// Whether an IPv4 address is somewhere plain HTTP is reasonable.
fn is_private_v4(v4: std::net::Ipv4Addr) -> bool {
    v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
}

/// The cloud instance metadata endpoint, on every provider that has one.
const METADATA_V4: std::net::Ipv4Addr = std::net::Ipv4Addr::new(169, 254, 169, 254);

#[cfg(test)]
mod tests;
