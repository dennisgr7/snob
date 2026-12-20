use url::Url;

use crate::client_hints;
use crate::{BASE_URL, IG_APP_ID};

use super::IgClient;

#[derive(Debug, Clone, Copy)]
pub(super) enum Surface<'a> {
    App,
    Document,
    Relay {
        friendly_name: &'a str,
        lsd: &'a str,
    },
}

impl Surface<'_> {
    fn accept(self) -> &'static str {
        match self {
            Self::App | Self::Relay { .. } => "*/*",
            Self::Document => concat!(
                "text/html,application/xhtml+xml,application/xml;q=0.9,",
                "image/avif,image/webp,image/apng,*/*;q=0.8,",
                "application/signed-exchange;v=b3;q=0.7"
            ),
        }
    }

    fn fetch_mode(self) -> (&'static str, &'static str) {
        match self {
            Self::App | Self::Relay { .. } => ("cors", "empty"),
            Self::Document => ("navigate", "document"),
        }
    }

    fn announces_the_app(self) -> bool {
        !matches!(self, Self::Document)
    }

    fn priority(self) -> &'static str {
        match self {
            Self::Document => client_hints::NAVIGATION_PRIORITY,
            _ => client_hints::FETCH_PRIORITY,
        }
    }
}

pub(super) fn new_web_session() -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let segment = || -> String {
        (0..6)
            .map(|_| char::from(DIGITS[fastrand::usize(..DIGITS.len())]))
            .collect()
    };
    format!("{}:{}:{}", segment(), segment(), segment())
}

fn credential(
    request: reqwest::RequestBuilder,
    name: &'static str,
    value: &str,
) -> reqwest::RequestBuilder {
    match reqwest::header::HeaderValue::try_from(value) {
        Ok(mut value) => {
            value.set_sensitive(true);
            request.header(name, value)
        }
        Err(_) => request.header(name, value),
    }
}

impl IgClient {
    fn claim(&self) -> String {
        self.claim.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn remember_claim(&self, response: &reqwest::Response) {
        let Some(fresh) = response
            .headers()
            .get("x-ig-set-www-claim")
            .and_then(|v| v.to_str().ok())
        else {
            return;
        };
        *self.claim.lock().unwrap_or_else(|e| e.into_inner()) = fresh.to_string();
    }

    pub(super) fn api_request(
        &self,
        url: &Url,
        query: Option<&[(&str, &str)]>,
        referer: &str,
        style: Surface<'_>,
    ) -> reqwest::RequestBuilder {
        let request = self.api.get(url.clone());
        let request = match query {
            Some(q) => request.query(q),
            None => request,
        };
        self.dressed(request, referer, style)
    }

    pub(super) fn dressed(
        &self,
        request: reqwest::RequestBuilder,
        referer: &str,
        style: Surface<'_>,
    ) -> reqwest::RequestBuilder {
        let mut request = request;
        if style.announces_the_app() {
            request = request
                .header("X-IG-App-ID", IG_APP_ID)
                .header("X-ASBD-ID", client_hints::ASBD_ID);
        }
        if matches!(style, Surface::App) {
            request = request
                .header("X-IG-WWW-Claim", self.claim())
                .header("X-Requested-With", "XMLHttpRequest")
                .header("X-Web-Session-ID", self.web_session.as_str());
        }
        if let Surface::Relay { friendly_name, lsd } = style {
            request = credential(
                request.header("X-FB-Friendly-Name", friendly_name),
                "X-FB-LSD",
                lsd,
            );
        }
        let mut request = request
            .header("Accept", style.accept())
            .header("Accept-Encoding", self.hints.accept_encoding)
            .header("Accept-Language", client_hints::accept_language())
            .header("Sec-Fetch-Site", "same-origin")
            .header("Sec-Fetch-Mode", style.fetch_mode().0)
            .header("Sec-Fetch-Dest", style.fetch_mode().1)
            .header(
                "Referer",
                reqwest::header::HeaderValue::try_from(format!("{BASE_URL}/{referer}"))
                    .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static(BASE_URL)),
            );
        request = credential(request, "Cookie", self.session.cookie_header().as_str());

        if let Some(csrf) = &self.session.csrftoken
            && style.announces_the_app()
        {
            request = credential(request, "X-CSRFToken", csrf.expose());
        }

        if let Some(brands) = &self.hints.ua_brands {
            request = request
                .header("Sec-CH-UA", brands)
                .header("Sec-CH-UA-Mobile", self.hints.mobile)
                .header("Sec-CH-UA-Platform", self.hints.platform);
        }

        if self.hints.priority.is_some() {
            request = request.header("Priority", style.priority());
        }

        request
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use snob_core::Pk;

    use super::*;
    use crate::client::harness::{
        FOLLOWED, Known, UA, client, instagram_that_takes_a_write, writer,
    };

    #[tokio::test]
    async fn it_sends_the_headers_instagram_requires() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/following/"))
            .and(query_param("count", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
            .mount(&server)
            .await;

        client(&server).await.validate().await.unwrap();

        let requests = server.received_requests().await.unwrap();
        let headers = &requests[0].headers;
        let read = |name: &str| {
            headers
                .get(name)
                .unwrap_or_else(|| panic!("missing header {name}"))
                .to_str()
                .unwrap()
                .to_string()
        };

        assert_eq!(read("x-ig-app-id"), IG_APP_ID);
        assert_eq!(read("user-agent"), UA);
        assert_eq!(
            read("cookie"),
            "sessionid=42%3AAbCdEfGh%3A20; ds_user_id=42"
        );
        assert_eq!(read("x-requested-with"), "XMLHttpRequest");
        assert!(headers.get("x-ig-max-touch-points").is_none());
        let session = read("x-web-session-id");
        assert_eq!(
            crate::page_values::web_session_id(&session),
            Some(session.as_str())
        );

        assert_eq!(read("sec-fetch-site"), "same-origin");
        assert_eq!(read("sec-fetch-mode"), "cors");
        assert_eq!(read("sec-fetch-dest"), "empty");

        assert_eq!(read("accept"), "*/*");

        assert_eq!(read("accept-encoding"), "gzip, deflate, br, zstd");

        let language = read("accept-language");
        assert!(!language.is_empty());
        assert!(!language.contains('_'), "{language}");

        assert_eq!(read("priority"), client_hints::FETCH_PRIORITY);

        assert!(read("sec-ch-ua").contains(r#""Google Chrome";v="138""#));
        assert_eq!(read("sec-ch-ua-platform"), "\"Windows\"");
        assert_eq!(read("sec-ch-ua-mobile"), "?0");

        assert!(
            headers.get("origin").is_none(),
            "Origin must not travel on a same-origin GET"
        );
    }

    #[test]
    fn a_made_up_web_session_id_has_the_apps_shape() {
        for _ in 0..50 {
            let id = new_web_session();
            assert_eq!(
                crate::page_values::web_session_id(&id),
                Some(id.as_str()),
                "{id}"
            );
            assert_eq!(id.len(), 20);
            assert!(!id.bytes().any(|b| b.is_ascii_uppercase()), "{id}");
        }
    }

    #[tokio::test]
    async fn the_www_claim_is_echoed_back_after_the_first_answer() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"users":[]}"#)
                    .insert_header("x-ig-set-www-claim", "hmac.AR2nhXYZ"),
            )
            .mount(&server)
            .await;

        let client = client(&server).await;
        client.validate().await.unwrap();
        client.validate().await.unwrap();

        let requests = server.received_requests().await.unwrap();
        let claim = |i: usize| {
            requests[i]
                .headers
                .get("x-ig-www-claim")
                .unwrap()
                .to_str()
                .unwrap()
        };
        assert_eq!(claim(0), "0", "the first one has nothing to echo yet");
        assert_eq!(claim(1), "hmac.AR2nhXYZ");
    }

    #[tokio::test]
    async fn a_referer_that_will_not_build_falls_back_to_the_site() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;

        let _: serde_json::Value = client(&server)
            .await
            .get("/api/v1/users/web_profile_info/", &[], "gh\u{1b}[2K/")
            .await
            .expect("a referer is not worth failing a request over");

        let requests = server.received_requests().await.unwrap();
        assert_eq!(
            requests[0]
                .headers
                .get("referer")
                .unwrap()
                .to_str()
                .unwrap(),
            BASE_URL,
            "less specific, and still true"
        );
    }

    #[tokio::test]
    async fn a_navigation_does_not_claim_to_be_the_app() {
        const APP_ONLY: [&str; 5] = [
            "x-ig-app-id",
            "x-asbd-id",
            "x-ig-www-claim",
            "x-requested-with",
            "x-csrftoken",
        ];

        let server = instagram_that_takes_a_write(FOLLOWED).await;
        writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap();

        let requests = server.received_requests().await.unwrap();
        let page = requests
            .iter()
            .find(|r| r.method == wiremock::http::Method::GET)
            .expect("the page");
        for header in APP_ONLY {
            assert!(
                !page.headers.contains_key(header),
                "a navigation carried {header}"
            );
        }
        assert_eq!(page.headers.get("sec-fetch-mode").unwrap(), "navigate");
        assert_eq!(page.headers.get("sec-fetch-dest").unwrap(), "document");
        assert_eq!(
            page.headers.get("accept").unwrap(),
            concat!(
                "text/html,application/xhtml+xml,application/xml;q=0.9,",
                "image/avif,image/webp,image/apng,*/*;q=0.8,",
                "application/signed-exchange;v=b3;q=0.7"
            ),
            "a navigation asks for what Chrome asks for"
        );
        assert_eq!(
            page.headers.get("priority").unwrap(),
            client_hints::NAVIGATION_PRIORITY,
            "a document is the most urgent thing on the page, not a default fetch"
        );

        let write = requests
            .iter()
            .find(|r| r.method == wiremock::http::Method::POST)
            .expect("the mutation");
        assert_eq!(
            write.headers.get("x-fb-friendly-name").unwrap(),
            "usePolarisFollowMutation",
            "a Relay request names its operation in the headers as well as the body"
        );
        assert!(
            write.headers.contains_key("x-fb-lsd"),
            "a Relay request carries the page token it was given"
        );
        assert!(
            write.headers.contains_key("x-csrftoken"),
            "a write still carries the token the write rule requires"
        );
        for xhr_only in ["x-requested-with", "x-ig-www-claim", "x-web-session-id"] {
            assert!(
                !write.headers.contains_key(xhr_only),
                "a Relay request carried {xhr_only}, which Relay never sends"
            );
        }
        assert!(
            write.headers.contains_key("x-ig-app-id"),
            "the app id is on every surface that has an app behind it"
        );
        for request in [write, page] {
            assert!(!request.headers.contains_key("x-ig-max-touch-points"));
        }
        assert_eq!(
            write.headers.get("priority").unwrap(),
            client_hints::FETCH_PRIORITY
        );
    }

    #[tokio::test]
    async fn a_debug_of_the_built_headers_holds_no_credential() {
        let server = MockServer::start().await;
        let client = writer(&server).await;
        let request = client
            .dressed(
                client.api.post(Url::parse(&server.uri()).unwrap()),
                "someone/",
                Surface::Relay {
                    friendly_name: "usePolarisFollowMutation",
                    lsd: "LSD-VALUE",
                },
            )
            .build()
            .unwrap();

        let printed = format!("{request:?} {:?}", request.headers());
        for secret in ["AbCdEfGh", "TOKEN", "LSD-VALUE"] {
            assert!(!printed.contains(secret), "{secret} in {printed}");
        }
        for name in ["cookie", "x-csrftoken", "x-fb-lsd"] {
            assert!(request.headers()[name].is_sensitive(), "{name}");
        }
        let sent = |name: &str| request.headers()[name].to_str().unwrap().to_string();
        assert!(sent("cookie").starts_with("sessionid=42%3AAbCdEfGh%3A20; ds_user_id=42"));
        assert_eq!(sent("x-csrftoken"), "TOKEN");
        assert_eq!(sent("x-fb-lsd"), "LSD-VALUE");
        assert!(printed.contains("usePolarisFollowMutation"), "{printed}");
    }
}
