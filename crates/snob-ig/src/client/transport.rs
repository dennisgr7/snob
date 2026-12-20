use serde::de::DeserializeOwned;
use url::Url;

use snob_core::budget::Via;
use snob_core::telemetry::Op;

use crate::error::IgError;
use crate::http::Deadline;
use crate::observe::Asked;

use super::IgClient;
use super::headers::Surface;

pub(super) const MAX_BODY_BYTES: u64 = 16 * 1024 * 1024;

pub(super) const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

pub(super) const MAX_HOPS: usize = 3;

pub(super) fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

pub(super) fn api_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::none()
}

fn client_with(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
    deadline: Deadline,
) -> Result<reqwest::Client, IgError> {
    Ok(crate::http::builder(
        user_agent,
        redirect,
        CONNECT_TIMEOUT,
        deadline,
        &crate::http::chosen_trust(),
    )?
    .build()?)
}

pub(super) fn build_client(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
) -> Result<reqwest::Client, IgError> {
    client_with(user_agent, redirect, Deadline::Whole(REQUEST_TIMEOUT))
}

pub(super) fn build_cdn_client(
    user_agent: &str,
    redirect: reqwest::redirect::Policy,
) -> Result<reqwest::Client, IgError> {
    client_with(
        user_agent,
        redirect,
        Deadline::BetweenReads(REQUEST_TIMEOUT),
    )
}

pub(super) async fn read_capped(response: reqwest::Response, cap: u64) -> Result<String, IgError> {
    Ok(utf8_or_lossy(read_capped_bytes(response, cap).await?))
}

pub(super) async fn read_capped_bytes(
    response: reqwest::Response,
    cap: u64,
) -> Result<Vec<u8>, IgError> {
    let mut bytes: Vec<u8> = Vec::with_capacity(
        response
            .content_length()
            .map_or(0, |declared| declared.min(cap) as usize),
    );
    stream_capped(response, cap, &mut bytes).await?;
    Ok(bytes)
}

pub(super) async fn stream_capped(
    mut response: reqwest::Response,
    cap: u64,
    sink: &mut (impl std::io::Write + Send),
) -> Result<u64, IgError> {
    let too_large = || IgError::TooLarge {
        limit: cap as usize,
    };

    if let Some(declared) = response.content_length()
        && declared > cap
    {
        return Err(too_large());
    }

    let mut written: u64 = 0;
    while let Some(chunk) = response.chunk().await? {
        if written + chunk.len() as u64 > cap {
            return Err(too_large());
        }
        sink.write_all(&chunk)
            .map_err(|e| IgError::Decode(format!("could not write the download: {e}")))?;
        written += chunk.len() as u64;
    }
    Ok(written)
}

fn utf8_or_lossy(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

pub(super) fn load_of(response: &reqwest::Response) -> Option<String> {
    let headers = response.headers();
    load_from(|name| headers.get(name).and_then(|value| value.to_str().ok()))
}

const LOAD_HEADERS: [&str; 2] = ["x-ig-capacity-level", "x-ig-peak-time"];

const SERVED_HEADERS: [&str; 2] = ["x-stack", "content-type"];

pub(super) fn load_from<'a>(lookup: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    joined(&LOAD_HEADERS, lookup)
}

pub(super) fn served_from<'a>(lookup: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    joined(&SERVED_HEADERS, lookup)
}

pub(super) fn served_of(response: &reqwest::Response) -> Option<String> {
    let headers = response.headers();
    served_from(|name| headers.get(name).and_then(|value| value.to_str().ok()))
}

fn joined<'a>(names: &[&str], lookup: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    let found: Vec<String> = names
        .iter()
        .filter_map(|name| lookup(name).map(|value| format!("{name}={value}")))
        .collect();
    (!found.is_empty()).then(|| found.join(" "))
}

pub(super) fn retry_after(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

pub(super) struct Answer {
    pub(super) endpoint: String,
    pub(super) op: Op,
    pub(super) status: u16,
    pub(super) body: String,
    pub(super) retry_after: Option<String>,
    pub(super) load: Option<String>,
    pub(super) served: Option<String>,
}

pub(super) fn named(path: &str, style: &Surface<'_>) -> Option<String> {
    match style {
        Surface::Document => return None,
        Surface::Relay { friendly_name, .. } => return Some((*friendly_name).to_string()),
        Surface::App => {}
    }
    let name = match path {
        crate::web::BULK_ROUTE_DEFINITIONS => "pk",
        crate::web::NAVIGATION => "navigation",
        crate::web::SHOW_MANY => "show_many",
        "/api/graphql" | "/graphql/query" => "graphql",
        _ => {
            let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
            let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            match segments.as_slice() {
                ["api", "v1", "friendships", pk, read] if numeric(pk) => match *read {
                    "followers" => "followers",
                    "following" => "following",
                    "mutual_followers" => "mutual_followers",
                    _ => "other",
                },
                ["api", "v1", "media", pk, "info"] if numeric(pk) => "media_info",
                ["api", "v1", "media", pk, "comments"] if numeric(pk) => "comments",
                _ => "other",
            }
        }
    };
    Some(name.to_string())
}

impl Answer {
    pub(super) fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

impl IgClient {
    pub(super) async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        referer: &str,
    ) -> Result<T, IgError> {
        let answer = self.get_body(path, query, referer, Surface::App).await?;
        self.decode(&answer)
    }

    pub(super) async fn get_body(
        &self,
        path: &str,
        query: &[(&str, &str)],
        referer: &str,
        style: Surface<'_>,
    ) -> Result<Answer, IgError> {
        if self.page.is_some() {
            tracing::error!(
                path,
                "refused a read past the browser this client sends from"
            );
            return Err(IgError::NotAllowed(
                "a read past the browser this client sends from".into(),
            ));
        }

        if let Some(what) =
            crate::allowlist::refused_direct(path, matches!(style, Surface::Document))
        {
            tracing::error!(path, "refused a read the allowlist does not hold");
            return Err(IgError::NotAllowed(what));
        }

        let mut url = self.base.join(path)?;
        let mut query: Option<&[(&str, &str)]> = Some(query);
        let mut hops: usize = 0;

        loop {
            tracing::debug!(%url, "GET");

            self.pacer.clear_to_send().await?;

            let name = named(url.path(), &style);
            let op = crate::observe::op_named(name.as_deref());
            let sent = std::time::Instant::now();
            let response = self
                .send_or_cancel(self.api_request(&url, query, referer, style))
                .await
                .inspect_err(|error| self.tell_unanswered(op, Via::Direct, error))?;
            let waited = sent.elapsed();
            self.remember_claim(&response);
            let status = response.status();
            let heard = Asked {
                waited: Some(waited),
                ..Asked::of(op, Via::Direct, status.as_u16())
            };

            if status.is_redirection() {
                self.tell(heard);
                let next = self.next_hop(&url, &response)?;
                if let Some(refused) = crate::error::landed_on(
                    &next[url::Position::BeforePath..url::Position::AfterQuery],
                ) {
                    return Err(self.record(refused));
                }
                if hops >= MAX_HOPS {
                    return Err(IgError::TooManyRedirects);
                }
                hops += 1;
                url = next;
                query = None;
                continue;
            }

            let retry_after = retry_after(&response);
            let load = load_of(&response);
            let served = served_of(&response);
            if let Some(operation) = name {
                self.timed(
                    operation,
                    status.as_u16(),
                    Some(waited),
                    load.clone(),
                    Via::Direct,
                )
                .await;
            }

            let body = match self.read_or_cancel(response, MAX_BODY_BYTES).await {
                Ok(body) => body,
                Err(IgError::Canceled) => return Err(IgError::Canceled),
                Err(_) if !status.is_success() => {
                    let answer = Answer {
                        endpoint: url.path().to_string(),
                        op,
                        status: status.as_u16(),
                        body: String::new(),
                        retry_after,
                        load,
                        served,
                    };
                    let error = self.refuse(&answer);
                    self.tell(Asked {
                        error: Some(&error),
                        ..heard
                    });
                    return Err(error);
                }
                Err(e) => {
                    self.tell(Asked {
                        error: Some(&e),
                        ..heard
                    });
                    return Err(e);
                }
            };
            self.tell(Asked {
                bytes: body.len() as u64,
                body: Some(&body),
                ..heard
            });
            return Ok(Answer {
                endpoint: url.path().to_string(),
                op,
                status: status.as_u16(),
                body,
                retry_after,
                load,
                served,
            });
        }
    }

    pub(super) async fn answer_from_page(
        &self,
        asked: &Url,
        response: super::page::PageResponse,
    ) -> Result<Answer, IgError> {
        let mut landing = None;
        if response.redirected {
            let landed = Url::parse(&response.url).map_err(|_| IgError::OffOrigin {
                to: crate::error::body_excerpt(&response.url),
            })?;
            if !same_origin(asked, &landed) {
                return Err(IgError::OffOrigin {
                    to: crate::error::body_excerpt(landed.as_str()),
                });
            }
            landing = crate::error::landed_on(
                &landed[url::Position::BeforePath..url::Position::AfterQuery],
            );
        }
        if let Some(fresh) = response.header("x-ig-set-www-claim") {
            *self.claim.lock().unwrap_or_else(|e| e.into_inner()) = fresh.to_string();
        }
        let hops = if response.redirected {
            response.hops.max(1)
        } else {
            0
        };
        if let Some(refused) = landing {
            let _ = self.pay_for_hops(hops).await;
            return Err(self.record(refused));
        }
        let too_large = response.too_large;
        let retry_after = response.header("retry-after").map(str::to_string);
        let load = response.load();
        let served = response.served();
        let answer = Answer {
            endpoint: asked.path().to_string(),
            op: Op::Other,
            status: response.status,
            retry_after,
            load,
            served,
            body: if too_large {
                String::new()
            } else {
                response.body
            },
        };
        let paid = self.pay_for_hops(hops).await.and_then(|()| {
            if hops as usize > MAX_HOPS {
                Err(IgError::TooManyRedirects)
            } else {
                Ok(())
            }
        });
        if let Err(refused) = paid {
            if !answer.is_success() {
                let _ = self.refuse(&answer);
            }
            return Err(refused);
        }
        if too_large {
            if !answer.is_success() {
                return Err(self.refuse(&answer));
            }
            return Err(IgError::TooLarge {
                limit: MAX_BODY_BYTES as usize,
            });
        }
        Ok(answer)
    }

    pub(super) async fn pay_for_hops(&self, hops: u32) -> Result<(), IgError> {
        for _ in 0..hops {
            self.pacer.pay_for_sent().await?;
        }
        Ok(())
    }

    pub(super) async fn send_or_cancel(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, IgError> {
        self.plain_http_allowed()?;
        tokio::select! {
            biased;
            () = self.pacer.cancel_token().canceled() => Err(IgError::Canceled),
            response = request.send() => Ok(response?),
        }
    }

    pub(super) fn plain_http_allowed(&self) -> Result<(), IgError> {
        if self.page.is_none() && self.is_live() && !super::page::plain_http_chosen() {
            return Err(IgError::NoBrowser);
        }
        Ok(())
    }

    async fn read_or_cancel(
        &self,
        response: reqwest::Response,
        cap: u64,
    ) -> Result<String, IgError> {
        tokio::select! {
            biased;
            () = self.pacer.cancel_token().canceled() => Err(IgError::Canceled),
            body = read_capped(response, cap) => body,
        }
    }

    fn next_hop(&self, from: &Url, response: &reqwest::Response) -> Result<Url, IgError> {
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| IgError::Unexpected {
                status: response.status().as_u16(),
                body: "a redirect arrived with nowhere to go".into(),
            })?;

        let next = from.join(location).map_err(|_| IgError::OffOrigin {
            to: crate::error::body_excerpt(location),
        })?;

        if !same_origin(&self.base, &next) {
            return Err(IgError::OffOrigin {
                to: crate::error::body_excerpt(next.as_str()),
            });
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use snob_core::Pk;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::client::Direction;
    use crate::client::harness::{Scripted, client, page_said, watching};

    #[tokio::test]
    async fn an_answer_is_timed_under_its_name_and_never_its_path() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(300))
                    .insert_header("x-ig-capacity-level", "3")
                    .set_body_string("{}"),
            )
            .mount(&server)
            .await;
        let client = client(&server).await;

        client
            .get_body("/api/v1/friendships/4242/following/", &[], "", Surface::App)
            .await
            .unwrap();

        let answers = client.pacer().latest_answers();
        assert_eq!(answers.len(), 1, "{answers:?}");
        let answer = &answers[0];
        assert_eq!(answer.operation, "following");
        assert_eq!(answer.status, 200);
        assert_eq!(answer.via, Via::Direct);
        assert!(
            answer.waited >= std::time::Duration::from_millis(300),
            "{answer:?}"
        );
        assert_eq!(answer.load.as_deref(), Some("x-ig-capacity-level=3"));
    }

    #[tokio::test]
    async fn a_document_is_not_timed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
            .mount(&server)
            .await;
        let client = client(&server).await;

        client
            .get_body("/someone/", &[], "", Surface::Document)
            .await
            .unwrap();

        assert!(client.pacer().latest_answers().is_empty());
    }

    #[tokio::test]
    async fn a_read_the_allowlist_does_not_hold_is_refused_before_it_is_sent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let (client, budget) = crate::client::harness::counting_client_of(&server);

        for (path, style) in [
            ("/api/v1/direct_v2/inbox/", Surface::App),
            ("/api/v1/friendships/someone/followers/", Surface::App),
            ("/direct/inbox/", Surface::Document),
            ("/api/v1/friendships/42/followers/", Surface::Document),
        ] {
            let Err(error) = client.get_body(path, &[], "", style).await else {
                panic!("{path} was sent");
            };
            assert!(matches!(error, IgError::NotAllowed(_)), "{path}: {error:?}");
        }
        assert!(client.page("/direct/inbox/").await.is_err());

        assert!(server.received_requests().await.unwrap().is_empty());
        assert_eq!(budget.reserved(), (0, 0), "nothing paid");
    }

    #[tokio::test]
    async fn a_client_with_a_page_sends_nothing_past_it() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let (client, budget) = crate::client::harness::counting_client_of(&server);
        let page = Scripted::telling(|_| Ok(crate::web::Told::Answer(page_said(200, "{}"))));
        let client = client.through(page.clone());

        let refused = |error: IgError| {
            assert!(matches!(error, IgError::NotAllowed(_)), "{error:?}");
        };
        refused(client.user_info(Pk::new(42)).await.unwrap_err());
        refused(client.page("/someone/").await.unwrap_err());
        let Err(error) = client
            .get_body("/api/v1/friendships/42/following/", &[], "", Surface::App)
            .await
        else {
            panic!("a read past the page was sent");
        };
        refused(error);

        assert!(server.received_requests().await.unwrap().is_empty());
        assert_eq!(budget.reserved(), (0, 0), "nothing paid");
        assert!(page.asks().is_empty(), "nor handed to the page");
    }

    #[test]
    fn a_name_is_never_copied_out_of_a_path() {
        let app = Surface::App;
        let named = |path: &str| named(path, &app).unwrap();
        assert_eq!(named("/api/v1/friendships/42/followers/"), "followers");
        assert_eq!(
            named("/api/v1/friendships/42/mutual_followers/"),
            "mutual_followers"
        );
        assert_eq!(named("/api/v1/media/3141/comments/"), "comments");
        assert_eq!(named(crate::web::SHOW_MANY), "show_many");
        assert_eq!(named("/api/v1/friendships/someone/followers/"), "other");
        assert_eq!(named("/api/v1/users/web_profile_info/"), "other");
        assert_eq!(named("/someone/"), "other");
        assert_eq!(super::named("/someone/", &Surface::Document), None);
    }

    #[tokio::test]
    async fn a_throttled_answer_with_a_body_that_dies_is_still_throttled() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());

        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();

            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
                if request.ends_with(b"\r\n\r\n") {
                    break;
                }
            }

            let _ =
                socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 4096\r\n\r\n");
            let _ = socket.flush();
            std::thread::sleep(std::time::Duration::from_millis(150));
        });

        let (client, budget) = watching(&base);
        let error = client.validate().await.unwrap_err();
        server.join().unwrap();

        assert!(
            matches!(error, IgError::RateLimited),
            "a body that would not read must not turn a 429 into a network error: {error:?}"
        );
        assert_eq!(error.reaction(), crate::error::Reaction::Cooldown);
        assert_eq!(
            budget.calls(),
            vec![(
                "rate_limit".to_string(),
                snob_core::budget::RATE_LIMIT_COOLDOWN
            )]
        );
    }

    #[tokio::test]
    async fn an_api_redirect_off_the_origin_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://evil.test/collected"),
            )
            .mount(&server)
            .await;

        let error = client(&server).await.validate().await.unwrap_err();
        assert!(matches!(error, IgError::OffOrigin { .. }), "{error:?}");

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
    }

    #[tokio::test]
    async fn every_redirect_hop_is_charged() {
        let server = MockServer::start().await;
        let body = r#"{"users":[],"next_max_id":null}"#;

        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/1/followers/"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/v1/hop-one/"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/hop-one/"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", "/api/v1/hop-two/"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/hop-two/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;

        let client = client(&server).await;
        let page = client
            .friendships_page(Pk::new(1), "someone", Direction::Followers, 50, None)
            .await
            .expect("the chain ends in an answer");
        assert!(page.users.is_empty());

        assert_eq!(
            client.pacer().spent(),
            3,
            "one request and two hops is three requests, and the budget has to know"
        );
    }

    #[tokio::test]
    async fn a_hop_off_the_origin_is_refused_and_not_retried() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/1/followers/"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "https://example.invalid/collect"),
            )
            .mount(&server)
            .await;

        let client = client(&server).await;
        let error = client
            .friendships_page(Pk::new(1), "someone", Direction::Followers, 50, None)
            .await
            .expect_err("it must not follow that");

        assert!(
            matches!(&error, IgError::OffOrigin { to } if to.contains("example.invalid")),
            "{error:?}"
        );
        assert_eq!(
            error.reaction(),
            crate::error::Reaction::Abort,
            "retrying a redirect that will be refused again is what cost 13 requests"
        );
        assert_eq!(
            client.pacer().spent(),
            1,
            "the hop was never sent, so it is never charged"
        );
    }

    #[tokio::test]
    async fn a_redirect_loop_stops_and_is_not_retried() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/1/followers/"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", "/api/v1/friendships/1/followers/"),
            )
            .mount(&server)
            .await;

        let client = client(&server).await;
        let error = client
            .friendships_page(Pk::new(1), "someone", Direction::Followers, 50, None)
            .await
            .expect_err("a loop is not an answer");

        assert!(matches!(error, IgError::TooManyRedirects), "{error:?}");
        assert_eq!(error.reaction(), crate::error::Reaction::Abort);
        assert_eq!(
            client.pacer().spent(),
            (MAX_HOPS + 1) as u32,
            "the first request and every hop it was allowed"
        );
    }

    #[tokio::test]
    async fn the_query_is_not_reattached_to_a_hop() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/1/followers/"))
            .and(query_param("count", "50"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("Location", "/api/v1/landed/?count=7"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/landed/"))
            .and(query_param("count", "7"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"{"users":[],"next_max_id":null}"#),
            )
            .mount(&server)
            .await;

        let client = client(&server).await;
        client
            .friendships_page(Pk::new(1), "someone", Direction::Followers, 50, None)
            .await
            .expect("the hop's own query is the one that travels");
    }

    #[tokio::test]
    async fn a_redirect_with_nowhere_to_go_is_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/1/followers/"))
            .respond_with(ResponseTemplate::new(302))
            .mount(&server)
            .await;

        let client = client(&server).await;
        let error = client
            .friendships_page(Pk::new(1), "someone", Direction::Followers, 50, None)
            .await
            .expect_err("there is nowhere to go");
        assert!(
            matches!(error, IgError::Unexpected { status: 302, .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn canceling_does_not_wait_for_the_server() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_secs(30))
                    .set_body_string(r#"{"users":[],"next_max_id":null}"#),
            )
            .mount(&server)
            .await;

        let client = client(&server).await;
        let token = client.pacer().cancel_token().clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            token.cancel();
        });

        let started = std::time::Instant::now();
        let error = client
            .friendships_page(Pk::new(1), "someone", Direction::Followers, 50, None)
            .await
            .expect_err("the run was canceled");

        assert!(matches!(error, IgError::Canceled), "{error:?}");
        assert_eq!(error.reaction(), crate::error::Reaction::Abort);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "it waited {:?}, which is the server's patience rather than the user's",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn canceling_records_no_cooldown() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(429)
                    .set_delay(std::time::Duration::from_secs(30))
                    .set_body_string(r#"{"message":"feedback_required"}"#),
            )
            .mount(&server)
            .await;

        let (client, budget) = watching(&server.uri());

        let token = client.pacer().cancel_token().clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            token.cancel();
        });

        let error = client.validate().await.expect_err("the run was canceled");
        assert!(matches!(error, IgError::Canceled), "{error:?}");
        assert!(
            budget.calls().is_empty(),
            "a canceled request was recorded as a push-back: {:?}",
            budget.calls()
        );
    }

    struct Pushed {
        heard: Option<crate::client::page::PushedBack>,
        sent: std::sync::atomic::AtomicUsize,
    }

    impl crate::client::page::Page for Pushed {
        fn ask(&self, _: crate::web::Call) -> crate::client::page::AskFuture<'_> {
            self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async {
                Err(crate::client::page::PageError::PushedBack(
                    crate::client::page::PushedBack::RateLimited,
                ))
            })
        }
        fn heard(&self) -> Option<crate::client::page::PushedBack> {
            self.heard.clone()
        }
    }

    #[tokio::test]
    async fn a_push_back_the_page_heard_stops_before_anything_is_paid() {
        let (client, budget) = crate::client::harness::watching("http://127.0.0.1:9/");
        let page = Arc::new(Pushed {
            heard: Some(crate::client::page::PushedBack::Challenge {
                url: Some("https://www.instagram.com/challenge/x/".into()),
            }),
            sent: std::sync::atomic::AtomicUsize::new(0),
        });
        let client = client.through(page.clone());

        let error = client
            .rest_read::<serde_json::Value>(
                crate::allowlist::Rest::Following(snob_core::Pk::new(42)),
                &[],
                "/",
            )
            .await
            .expect_err("it was refused");
        assert!(
            matches!(error, IgError::Challenge { url: Some(_) }),
            "{error:?}"
        );
        assert_eq!(page.sent.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(client.pacer().spent(), 0, "nothing was paid for");
        assert!(
            budget.calls().is_empty(),
            "recorded again: {:?}",
            budget.calls()
        );
    }

    #[tokio::test]
    async fn a_push_back_the_page_reports_is_never_recorded_again() {
        let (client, budget) = crate::client::harness::watching("http://127.0.0.1:9/");
        let page = Arc::new(Pushed {
            heard: None,
            sent: std::sync::atomic::AtomicUsize::new(0),
        });
        let client = client.through(page.clone());

        let error = client
            .rest_read::<serde_json::Value>(
                crate::allowlist::Rest::Following(snob_core::Pk::new(42)),
                &[],
                "/",
            )
            .await
            .expect_err("it was refused");
        assert!(matches!(error, IgError::RateLimited), "{error:?}");
        assert_eq!(page.sent.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            budget.calls().is_empty(),
            "recorded again: {:?}",
            budget.calls()
        );
    }

    #[tokio::test]
    async fn a_push_back_says_what_retry_after_it_carried() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("Retry-After", "30")
                    .insert_header("x-ig-capacity-level", "2")
                    .insert_header("x-ig-peak-time", "1")
                    .insert_header("x-stack", "distillery")
                    .set_body_raw(
                        r#"{"message":"Please wait a few minutes"}"#,
                        "application/json",
                    ),
            )
            .mount(&server)
            .await;

        let (client, budget) = watching(&server.uri());

        let answer = client
            .get_body(
                &format!(
                    "/api/v1/friendships/{}/following/",
                    client.session.ds_user_id
                ),
                &[("count", "1")],
                "",
                Surface::App,
            )
            .await
            .expect("a 429 is an answer, not a transport failure");
        assert_eq!(answer.status, 429);
        assert_eq!(answer.retry_after.as_deref(), Some("30"));
        assert_eq!(
            answer.load.as_deref(),
            Some("x-ig-capacity-level=2 x-ig-peak-time=1"),
            "nobody has ever recorded the load Instagram announced while refusing"
        );
        assert_eq!(
            answer.served.as_deref(),
            Some("x-stack=distillery content-type=application/json")
        );

        let error = client.validate().await.unwrap_err();
        assert!(matches!(error, IgError::RateLimited), "{error:?}");
        let recorded = budget.calls();
        assert_eq!(recorded.len(), 1, "{recorded:?}");
        assert_eq!(recorded[0].0, "rate_limit");
        assert_eq!(
            recorded[0].1,
            snob_core::budget::RATE_LIMIT_COOLDOWN,
            "the server's number reached the cooldown, and it must not"
        );
    }

    #[tokio::test]
    async fn a_push_back_without_the_header_is_recorded_as_absent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"{"status":"fail","spam":true}"#),
            )
            .mount(&server)
            .await;

        let client = client(&server).await;
        let answer = client
            .get_body("/api/v1/friendships/42/following/", &[], "", Surface::App)
            .await
            .expect("a 200 is an answer");
        assert_eq!(answer.status, 200);
        assert!(
            answer.retry_after.is_none(),
            "nothing sent one, so nothing may be invented"
        );

        let error = client.validate().await.unwrap_err();
        assert!(matches!(error, IgError::RateLimited), "{error:?}");
    }

    #[tokio::test]
    async fn a_redirect_to_the_challenge_is_a_challenge_and_is_not_followed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "/challenge/x/?next=%2F"),
            )
            .mount(&server)
            .await;

        let (client, budget) = watching(&server.uri());
        let error = client.validate().await.unwrap_err();
        assert!(matches!(error, IgError::Challenge { .. }), "{error:?}");
        assert_eq!(
            budget.calls(),
            vec![(
                "challenge".to_string(),
                snob_core::budget::CHALLENGE_COOLDOWN
            )]
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert_eq!(client.pacer().spent(), 1);
    }

    fn from_the_page(status: u16, too_large: bool) -> super::super::page::PageResponse {
        super::super::page::PageResponse {
            status,
            url: "http://127.0.0.1:9/api/v1/x/".into(),
            too_large,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_refusal_too_large_to_read_from_the_page_is_still_a_refusal() {
        let (client, budget) = watching("http://127.0.0.1:9");
        let asked = Url::parse("http://127.0.0.1:9/api/v1/x/").unwrap();

        let refused = client
            .answer_from_page(&asked, from_the_page(429, true))
            .await;
        assert!(matches!(refused, Err(IgError::RateLimited)));
        assert_eq!(budget.calls().len(), 1);

        let too_large = client
            .answer_from_page(&asked, from_the_page(200, true))
            .await;
        assert!(matches!(too_large, Err(IgError::TooLarge { .. })));
        assert_eq!(budget.calls().len(), 1, "a success records nothing");
    }

    #[tokio::test]
    async fn a_profile_named_like_the_challenge_is_a_profile() {
        let (client, budget) = watching("http://127.0.0.1:9");
        let asked = Url::parse("http://127.0.0.1:9/challenger/").unwrap();
        let mut response = from_the_page(200, false);
        response.url = "http://127.0.0.1:9/challenger/?hl=en".into();
        response.redirected = true;

        let answer = client.answer_from_page(&asked, response).await;
        assert!(matches!(answer, Ok(Answer { status: 200, .. })));
        assert!(budget.calls().is_empty());
    }

    const PAGE_BASE: &str = "http://127.0.0.1:9";

    fn landed(url: &str, hops: u32, status: u16) -> super::super::page::PageResponse {
        super::super::page::PageResponse {
            status,
            body: "{}".into(),
            url: url.into(),
            redirected: true,
            hops,
            ..Default::default()
        }
    }

    async fn ask_from(client: &IgClient) -> Result<crate::web::Told, IgError> {
        client
            .ask_page(
                crate::web::Ask::Rest {
                    read: crate::allowlist::Rest::Following(snob_core::Pk::new(2345678901)),
                    query: Vec::new(),
                },
                "/",
            )
            .await
    }

    #[tokio::test]
    async fn an_opaque_redirect_from_the_page_is_refused_with_nothing_more_sent() {
        let (client, budget) = watching(PAGE_BASE);
        let page = Scripted::telling(|_| Ok(crate::web::Told::Answer(page_said(0, ""))));
        let client = client.through(page.clone());

        let Err(error) = ask_from(&client).await else {
            panic!("an opaque redirect is not an answer");
        };
        assert!(
            matches!(error, IgError::Unexpected { status: 0, .. }),
            "{error:?}"
        );
        assert_eq!(error.reaction(), crate::error::Reaction::Abort);
        assert_eq!(page.asks().len(), 1);
        assert_eq!(client.pacer().spent(), 1);
        assert!(budget.calls().is_empty(), "{:?}", budget.calls());
    }

    #[tokio::test]
    async fn a_page_answer_off_the_origin_is_refused() {
        let (client, _) = watching(PAGE_BASE);
        let page = Scripted::telling(|_| {
            Ok(crate::web::Told::Answer(landed(
                "https://example.invalid/collect",
                1,
                200,
            )))
        });
        let client = client.through(page);

        let Err(error) = ask_from(&client).await else {
            panic!("another origin is not an answer");
        };
        assert!(
            matches!(&error, IgError::OffOrigin { to } if to.contains("example.invalid")),
            "{error:?}"
        );
        assert_eq!(error.reaction(), crate::error::Reaction::Abort);
    }

    #[tokio::test]
    async fn a_page_that_landed_on_the_challenge_is_a_challenge() {
        let (client, budget) = watching(PAGE_BASE);
        let page = Scripted::telling(|_| {
            Ok(crate::web::Told::Answer(landed(
                "http://127.0.0.1:9/challenge/abc/",
                1,
                200,
            )))
        });
        let client = client.through(page);

        let Err(error) = ask_from(&client).await else {
            panic!("the challenge is not an answer");
        };
        assert!(matches!(error, IgError::Challenge { .. }), "{error:?}");
        assert_eq!(
            budget.calls(),
            vec![(
                "challenge".to_string(),
                snob_core::budget::CHALLENGE_COOLDOWN
            )]
        );
        assert_eq!(client.pacer().spent(), 2, "the request and its hop");
    }

    #[tokio::test]
    async fn every_hop_the_page_followed_is_paid_for() {
        let (client, _) = watching(PAGE_BASE);
        let page = Scripted::telling(|_| {
            Ok(crate::web::Told::Answer(landed(
                "http://127.0.0.1:9/api/v1/y/",
                2,
                200,
            )))
        });
        let client = client.through(page);
        assert!(ask_from(&client).await.is_ok());
        assert_eq!(client.pacer().spent(), 3, "the request and its two hops");

        let (client, _) = watching(PAGE_BASE);
        let too_many = MAX_HOPS as u32 + 1;
        let page = Scripted::telling(move |_| {
            Ok(crate::web::Told::Answer(landed(
                "http://127.0.0.1:9/api/v1/y/",
                too_many,
                200,
            )))
        });
        let client = client.through(page);
        let Err(error) = ask_from(&client).await else {
            panic!("a chain that long is a loop");
        };
        assert!(matches!(error, IgError::TooManyRedirects), "{error:?}");
        assert_eq!(error.reaction(), crate::error::Reaction::Abort);
        assert_eq!(client.pacer().spent(), 1 + too_many);
    }

    #[tokio::test]
    async fn a_refusal_the_page_holds_is_recorded_when_its_hop_cannot_be_paid() {
        let (client, budget) = watching(PAGE_BASE);
        client.pacer().cancel_token().cancel();
        let asked = Url::parse("http://127.0.0.1:9/api/v1/x/").unwrap();

        let answer = client
            .answer_from_page(&asked, landed("http://127.0.0.1:9/api/v1/y/", 1, 429))
            .await;
        assert!(matches!(answer, Err(IgError::Canceled)));
        assert_eq!(
            budget.calls(),
            vec![(
                "rate_limit".to_string(),
                snob_core::budget::RATE_LIMIT_COOLDOWN
            )]
        );
    }

    #[tokio::test]
    async fn the_claim_a_page_answer_sets_is_sent_next() {
        let (client, _) = watching(PAGE_BASE);
        let page = Scripted::telling(|_| {
            let mut answer = page_said(200, "{}");
            answer.headers = vec![("x-ig-set-www-claim".into(), "hmac.fresh".into())];
            Ok(crate::web::Told::Answer(answer))
        });
        let client = client.through(page.clone());
        assert!(ask_from(&client).await.is_ok());
        assert!(ask_from(&client).await.is_ok());

        let asks = page.asks();
        assert_eq!(asks[0].claim, "0");
        assert_eq!(asks[1].claim, "hmac.fresh");
    }
}
