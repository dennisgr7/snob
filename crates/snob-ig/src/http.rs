use std::time::Duration;

pub use reqwest;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Trust {
    #[default]
    Platform,
    Narrow {
        extra: Vec<Vec<u8>>,
    },
}

pub const CAN_NARROW: bool = !cfg!(all(windows, target_arch = "aarch64"));

static TRUST: std::sync::OnceLock<Trust> = std::sync::OnceLock::new();

pub fn use_trust(trust: Trust) -> Result<(), Trust> {
    TRUST.set(trust).map_err(|_| chosen_trust())
}

pub(crate) fn chosen_trust() -> Trust {
    TRUST.get().cloned().unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Deadline {
    Whole(Duration),
    BetweenReads(Duration),
}

pub(crate) fn builder(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
    connect_timeout: Duration,
    deadline: Deadline,
    trust: &Trust,
) -> reqwest::Result<reqwest::ClientBuilder> {
    let built = reqwest::Client::builder()
        .user_agent(user_agent.to_string())
        .redirect(redirect)
        .connect_timeout(connect_timeout);
    let built = match deadline {
        Deadline::Whole(limit) => built.timeout(limit),
        Deadline::BetweenReads(limit) => built.read_timeout(limit),
    };
    let built = built
        .pool_idle_timeout(Duration::from_secs(300))
        .tcp_keepalive(Duration::from_secs(60))
        .tcp_keepalive_interval(Duration::from_secs(10))
        .tcp_keepalive_retries(3);

    let Trust::Narrow { extra } = trust else {
        return Ok(built);
    };

    #[cfg(all(windows, target_arch = "aarch64"))]
    {
        let _ = extra;
        Ok(built)
    }

    #[cfg(not(all(windows, target_arch = "aarch64")))]
    {
        let mut roots: Vec<reqwest::Certificate> = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| reqwest::Certificate::from_der(der))
            .collect::<reqwest::Result<_>>()?;
        for bundle in extra {
            roots.extend(reqwest::Certificate::from_pem_bundle(bundle)?);
        }
        Ok(built.tls_certs_only(roots))
    }
}

fn unnarrowed(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
    deadline: Deadline,
) -> reqwest::Result<reqwest::ClientBuilder> {
    builder(
        user_agent,
        redirect,
        CONNECT_TIMEOUT,
        deadline,
        &Trust::Platform,
    )
}

pub fn plain(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
) -> reqwest::Result<reqwest::Client> {
    unnarrowed(user_agent, redirect, Deadline::Whole(REQUEST_TIMEOUT))?.build()
}

pub fn plain_download(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
) -> reqwest::Result<reqwest::Client> {
    unnarrowed(
        user_agent,
        redirect,
        Deadline::BetweenReads(REQUEST_TIMEOUT),
    )?
    .build()
}

pub fn plain_direct(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
) -> reqwest::Result<reqwest::Client> {
    unnarrowed(user_agent, redirect, Deadline::Whole(REQUEST_TIMEOUT))?
        .no_proxy()
        .build()
}

pub fn plain_pinned(
    user_agent: &str,
    host: &str,
    addresses: &[std::net::SocketAddr],
    within: Duration,
) -> reqwest::Result<reqwest::Client> {
    builder(
        user_agent,
        reqwest::redirect::Policy::none(),
        within,
        Deadline::Whole(within),
        &Trust::Platform,
    )?
    .no_proxy()
    .https_only(true)
    .resolve_to_addrs(host, addresses)
    .build()
}

pub async fn read_capped(
    mut response: reqwest::Response,
    cap: usize,
) -> Result<String, reqwest::Error> {
    if let Some(declared) = response.content_length()
        && declared > cap as u64
    {
        return Ok(format!("<{declared} bytes, more than the {cap} shown>"));
    }

    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > cap {
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn a_plain_client_sends_no_cookie_and_its_own_user_agent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;

        let client = plain("snob/test", reqwest::redirect::Policy::none()).unwrap();
        client.get(server.uri()).send().await.unwrap();

        let received = &server.received_requests().await.unwrap()[0];
        assert!(
            received.headers.get("cookie").is_none(),
            "a client built here must not be able to carry a session"
        );
        assert_eq!(received.headers.get("user-agent").unwrap(), "snob/test");
    }

    #[tokio::test]
    async fn a_body_past_the_cap_is_cut_rather_than_buffered() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("x".repeat(10_000)))
            .mount(&server)
            .await;

        let client = plain("snob/test", reqwest::redirect::Policy::none()).unwrap();
        let response = client.get(server.uri()).send().await.unwrap();
        assert!(read_capped(response, 100).await.unwrap().len() <= 100);
    }

    #[test]
    fn the_platform_store_is_what_is_trusted_unless_asked() {
        assert!(matches!(Trust::default(), Trust::Platform));
    }

    #[test]
    fn the_webhook_client_cannot_be_narrowed() {
        let source = include_str!("http.rs");
        for name in ["pub fn plain(", "pub fn plain_direct("] {
            let at = source.find(name).expect(name);
            let signature = &source[at..source[at..].find(')').unwrap() + at];
            assert!(
                !signature.contains("Trust"),
                "{name} has grown a way to be told what to trust: {signature}"
            );
        }
    }

    #[test]
    fn narrowing_uses_only_the_roots_it_was_given() {
        let source = include_str!("http.rs");
        let code = &source[..source.find("#[cfg(test)]").expect("a test module")];
        assert!(
            code.contains("tls_certs_only("),
            "the roots are not replaced"
        );
        assert!(
            !code.contains("tls_certs_merge("),
            "merging leaves the platform's roots in place, which is the exposure"
        );
    }

    #[cfg(not(all(windows, target_arch = "aarch64")))]
    #[test]
    fn the_bundled_roots_are_certificates() {
        let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS;
        assert!(roots.len() > 50, "only {} roots", roots.len());
        for der in roots {
            reqwest::Certificate::from_der(der).expect("a root that is not a certificate");
        }
    }

    #[cfg(all(windows, target_arch = "aarch64"))]
    #[test]
    fn the_schannel_build_does_not_pretend_it_can_narrow() {
        const { assert!(!CAN_NARROW) };
    }

    #[test]
    fn what_is_trusted_is_settled_once() {
        let first = use_trust(Trust::Platform);
        let second = use_trust(Trust::Narrow { extra: Vec::new() });
        assert!(
            first.is_err() || second.is_err(),
            "two different answers were both accepted"
        );
    }
}
