use crate::store::config::{WebhookConfig, WebhookFormat};
use crate::store::secrets::Stored;
use anyhow::{Context, Result, bail};
use snob_core::secret::Secret;
use snob_core::watch::sign;
use snob_ig::http::{self, reqwest};
use url::Url;

const MAX_RESPONSE_BYTES: usize = 4 * 1024;

pub const EVENT_HEADER: &str = "X-Snob-Event";
pub const DELIVERY_HEADER: &str = "X-Snob-Delivery";
pub const ATTEMPT_HEADER: &str = "X-Snob-Attempt";

pub const JSON: &str = "application/json";

pub struct Webhook {
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub key: Option<Secret>,
    pub token: Option<Secret>,
}

pub struct WebhookClient {
    client: reqwest::Client,
    webhook: Webhook,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt {
    Delivered { status: u16 },
    Failed { status: Option<u16>, error: String },
    Refused { error: String },
}

impl Attempt {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Delivered { status } => Some(*status),
            Self::Failed { status, .. } => *status,
            Self::Refused { .. } => None,
        }
    }

    pub fn error(&self) -> &str {
        match self {
            Self::Delivered { .. } => "",
            Self::Failed { error, .. } | Self::Refused { error, .. } => error,
        }
    }
}

impl WebhookClient {
    pub fn new(webhook: Webhook) -> Result<Self> {
        let build = if is_private(&webhook.url) {
            http::plain_direct
        } else {
            http::plain
        };
        Ok(Self {
            client: build(
                &format!("snob/{}", env!("CARGO_PKG_VERSION")),
                reqwest::redirect::Policy::none(),
            )?,
            webhook,
        })
    }

    pub async fn post(
        &self,
        body: &str,
        content_type: &str,
        event: &str,
        delivery_id: &str,
        attempt: i64,
    ) -> Attempt {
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
                let error = describe(status, &without_address(&detail, &self.webhook.url));

                Attempt::Failed {
                    status: Some(status.as_u16()),
                    error,
                }
            }
            Err(e) => Attempt::Failed {
                status: None,
                error: unanswered(e, &self.webhook.url),
            },
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Given {
    pub webhook: Option<String>,
    pub header: Vec<String>,
    pub sign_with: Option<String>,
    pub heartbeat: bool,
    pub format: Option<WebhookFormat>,
}

pub struct Planned {
    pub webhook: Webhook,
    pub heartbeat: bool,
    pub format: WebhookFormat,
}

pub fn plan(
    args: &Given,
    from_file: Option<&WebhookConfig>,
    stored_token: Stored,
    stored_key: Stored,
) -> Result<(Option<Planned>, Vec<String>)> {
    let mut warnings: Vec<String> = Vec::new();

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

    let url = Url::parse(&url).with_context(|| {
        if args.webhook.is_some() {
            "the address given with --webhook is not an address"
        } else {
            "the webhook's url in watch.toml is not an address"
        }
    })?;

    let configured_origin = from_file
        .and_then(|w| Url::parse(&w.url).ok())
        .map(|configured| configured.origin());
    let same_destination = match &configured_origin {
        Some(origin) => *origin == url.origin(),
        None => args.webhook.is_none(),
    };

    let shown = shown(url.as_str());

    fn configured_for(origin: Option<&url::Origin>) -> String {
        origin.map_or_else(
            || "the configuration".to_string(),
            |o| o.ascii_serialization(),
        )
    }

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
        Some(given) if given.trim().is_empty() => bail!(
            "--sign-with was given an empty value. If that came from an environment variable \
             that is not set, leave the flag out: the key stored by \"snob watch setup\" is \
             used when it is absent."
        ),
        Some(given) => Some(Secret::from(given)),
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

fn unanswered(error: reqwest::Error, url: &Url) -> String {
    let error = error.without_url();
    let mut words = error.to_string();
    let mut cause = std::error::Error::source(&error);
    while let Some(next) = cause {
        let said = next.to_string();
        if !said.is_empty() && !words.ends_with(&said) {
            words.push_str(": ");
            words.push_str(&said);
        }
        cause = next.source();
    }
    snob_core::model::printable(&without_address(&words, url))
}

fn without_address(text: &str, url: &Url) -> String {
    let shown = shown_url(url);
    if shown == url.as_str() {
        return text.to_string();
    }
    let mut text = text.replace(url.as_str(), &shown);
    if let Ok(clean) = Url::parse(&shown)
        && clean.path() != url.path()
        && !url.path().trim_matches('/').is_empty()
    {
        text = text.replace(url.path(), clean.path());
    }
    if let Some(query) = url.query().filter(|query| !query.is_empty()) {
        text = text.replace(query, HIDDEN);
    }
    if let Some(host) = url.host_str()
        && let Some(keep) = secret_host(host)
    {
        text = text.replace(host, &format!("{HIDDEN}.{keep}"));
    }
    text
}

fn describe(status: reqwest::StatusCode, body: &str) -> String {
    let excerpt: String = body
        .split_whitespace()
        .take(64)
        .collect::<Vec<_>>()
        .join(" ");
    if excerpt.is_empty() {
        return status.to_string();
    }
    let mut excerpt: String = excerpt.chars().take(200).collect();
    excerpt = snob_core::model::printable(&excerpt);
    format!("{status}: {excerpt}")
}

const HIDDEN: &str = "...";

fn shown_url(url: &Url) -> String {
    if url.host_str().is_none() {
        return unparsed(url.as_str());
    }
    let mut clean = url.clone();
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
        Some(keep) => format!(
            "{}{HIDDEN}.{keep}{}",
            &clean[..url::Position::BeforeHost],
            &clean[url::Position::AfterHost..]
        ),
        None => clean.to_string(),
    }
}

fn secret_host(host: &str) -> Option<&'static str> {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    host.ends_with(".m.pipedream.net")
        .then_some("m.pipedream.net")
}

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

pub fn shown(address: &str) -> String {
    Url::parse(address).map_or_else(|_| unparsed(address), |url| shown_url(&url))
}

fn unparsed(address: &str) -> String {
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
        match host.strip_prefix('[') {
            Some(inside) => inside
                .split_once(']')
                .map_or(HIDDEN, |(literal, _)| &host[..literal.len() + 2]),
            None => host.split_once(':').map_or(host, |(name, _)| name),
        }
    };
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

pub fn check(webhook: &Webhook) -> Result<()> {
    if !webhook.url.username().is_empty() || webhook.url.password().is_some() {
        bail!(
            "the address carries a username or password. Put the credential in a header \
             instead -- \"snob watch setup\" stores one in the keyring -- so it is not sitting \
             in a configuration file and in every log line that names the address."
        );
    }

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

fn a_value(name: &str, value: &str) -> Result<()> {
    if reqwest::header::HeaderValue::try_from(value).is_err() {
        bail!(
            "the value of \"{}\" is not one a header can carry (a line break, most likely)",
            snob_core::model::printable(name)
        );
    }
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

fn is_private(url: &Url) -> bool {
    if is_the_metadata_service(url) {
        return false;
    }
    match url.host() {
        Some(url::Host::Ipv4(v4)) => is_private_v4(v4),
        Some(url::Host::Ipv6(v6)) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_v4(v4);
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
        }
        Some(url::Host::Domain(host)) => {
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

const METADATA_HOSTS: [&str; 3] = ["metadata", "metadata.google.internal", "metadata.goog"];

const METADATA_V6: [std::net::Ipv6Addr; 2] = [
    std::net::Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254),
    std::net::Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0xa9fe, 0xa9fe),
];

fn is_private_v4(v4: std::net::Ipv4Addr) -> bool {
    v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
}

const METADATA_V4: std::net::Ipv4Addr = std::net::Ipv4Addr::new(169, 254, 169, 254);

#[cfg(test)]
mod tests;
