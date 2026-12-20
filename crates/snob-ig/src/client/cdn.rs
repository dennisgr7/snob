use std::sync::Arc;
use std::time::Instant;

use url::Url;

use crate::client_hints::ClientHints;
use crate::error::IgError;
use crate::observe::{Fetched, Observer};
use crate::pace::CancelToken;

use super::transport::{MAX_HOPS, build_cdn_client, read_capped_bytes, stream_capped};

pub(super) const MAX_ASSET_BYTES: usize = 8 * 1024 * 1024;

pub(super) fn serves_pictures(base: &Url, url: &Url) -> bool {
    crate::allowlist::refused_asset(base.as_str(), url.as_str()).is_none()
}

pub(super) fn check_downloadable(base: &Url, url: &Url) -> Result<(), IgError> {
    if serves_pictures(base, url) {
        return Ok(());
    }
    Err(IgError::Unexpected {
        status: 0,
        body: format!(
            "the picture URL points somewhere pictures do not come from: {}",
            url.host_str().unwrap_or("nowhere")
        ),
    })
}

pub(super) fn cdn_policy(base: Url) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_HOPS {
            attempt.error("too many redirects")
        } else if serves_pictures(&base, attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("a redirect tried to leave the CDN")
        }
    })
}

pub struct CdnClient {
    http: reqwest::Client,
    base: Url,
    accept_encoding: &'static str,
    cancel: CancelToken,
    observer: Option<Arc<dyn Observer>>,
}

impl CdnClient {
    pub fn new(user_agent: &str, base: Url, cancel: CancelToken) -> Result<Self, IgError> {
        Ok(Self {
            http: build_cdn_client(user_agent, cdn_policy(base.clone()))?,
            accept_encoding: ClientHints::from_user_agent(user_agent).accept_encoding,
            base,
            cancel,
            observer: None,
        })
    }

    #[must_use]
    pub fn observed_by(mut self, observer: Arc<dyn Observer>) -> Self {
        self.observer = Some(observer);
        self
    }

    pub async fn download(&self, url: &str) -> Result<Vec<u8>, IgError> {
        self.download_capped(url, MAX_ASSET_BYTES).await
    }

    pub async fn download_capped(&self, url: &str, cap: usize) -> Result<Vec<u8>, IgError> {
        let began = Instant::now();
        let response = self
            .fetch(url)
            .await
            .inspect_err(|error| self.tell_failed(began, error))?;
        let status = response.status().as_u16();
        let bytes = tokio::select! {
            biased;
            () = self.cancel.canceled() => Err(IgError::Canceled),
            bytes = read_capped_bytes(response, cap as u64) => bytes,
        };
        match &bytes {
            Ok(bytes) => self.tell(began, status, bytes.len() as u64, true),
            Err(error) => self.tell_ended(began, status, error),
        }
        bytes
    }

    fn tell(&self, began: Instant, status: u16, bytes: u64, ok: bool) {
        if let Some(observer) = &self.observer {
            observer.fetched(&Fetched {
                status,
                bytes,
                took: began.elapsed(),
                ok,
            });
        }
    }

    fn tell_ended(&self, began: Instant, status: u16, error: &IgError) {
        if !matches!(error, IgError::Canceled) {
            self.tell(began, status, 0, false);
        }
    }

    fn tell_failed(&self, began: Instant, error: &IgError) {
        match error {
            IgError::Unexpected { status, .. } if *status != 0 => {
                self.tell(began, *status, 0, false);
            }
            IgError::Network(_) => self.tell(began, 0, 0, false),
            _ => {}
        }
    }

    pub async fn download_to(
        &self,
        url: &str,
        cap: usize,
        sink: &mut (impl std::io::Write + Send),
    ) -> Result<Downloaded, IgError> {
        let mut head = Vec::new();
        let mut tee = Tee {
            head: &mut head,
            sink,
        };
        let began = Instant::now();
        let response = self
            .fetch(url)
            .await
            .inspect_err(|error| self.tell_failed(began, error))?;
        let status = response.status().as_u16();
        let len = tokio::select! {
            biased;
            () = self.cancel.canceled() => Err(IgError::Canceled),
            n = stream_capped(response, cap as u64, &mut tee) => n,
        };
        match &len {
            Ok(len) => self.tell(began, status, *len, true),
            Err(error) => self.tell_ended(began, status, error),
        }
        Ok(Downloaded { len: len?, head })
    }

    pub fn check_downloadable(&self, url: &Url) -> Result<(), IgError> {
        check_downloadable(&self.base, url)
    }

    async fn fetch(&self, url: &str) -> Result<reqwest::Response, IgError> {
        let url = Url::parse(url)?;
        self.check_downloadable(&url)?;
        tracing::debug!(%url, "GET asset");

        let request = self
            .http
            .get(url)
            .header("Accept-Encoding", self.accept_encoding);
        let response = tokio::select! {
            biased;
            () = self.cancel.canceled() => return Err(IgError::Canceled),
            response = request.send() => response?,
        };
        let status = response.status();

        if !status.is_success() {
            return Err(IgError::Unexpected {
                status: status.as_u16(),
                body: "the picture could not be downloaded".into(),
            });
        }
        Ok(response)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downloaded {
    pub len: u64,
    pub head: Vec<u8>,
}

pub const HEAD_BYTES: usize = 16;

struct Tee<'a, W: std::io::Write> {
    head: &'a mut Vec<u8>,
    sink: &'a mut W,
}

impl<W: std::io::Write> std::io::Write for Tee<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.sink.write(buf)?;
        let room = HEAD_BYTES.saturating_sub(self.head.len());
        if room > 0 {
            self.head.extend_from_slice(&buf[..written.min(room)]);
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.sink.flush()
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::client::harness::UA;

    fn standalone(server: &MockServer) -> CdnClient {
        CdnClient::new(
            UA,
            Url::parse(&server.uri()).unwrap(),
            CancelToken::default(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn a_cdn_client_downloads_with_no_account_at_all() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/pic.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0xFF, 0xD8, 0xFF]))
            .mount(&server)
            .await;

        let bytes = standalone(&server)
            .download(&format!("{}/pic.jpg", server.uri()))
            .await
            .unwrap();
        assert_eq!(bytes, vec![0xFF, 0xD8, 0xFF]);

        let requests = server.received_requests().await.unwrap();
        let headers = &requests[0].headers;
        assert!(headers.get("cookie").is_none());
        assert!(headers.get("x-ig-app-id").is_none());
        assert_eq!(headers.get("user-agent").unwrap().to_str().unwrap(), UA);
    }

    #[tokio::test]
    async fn a_download_after_ctrl_c_sends_nothing() {
        let server = MockServer::start().await;
        let cancel = CancelToken::default();
        cancel.cancel();
        let cdn = CdnClient::new(UA, Url::parse(&server.uri()).unwrap(), cancel).unwrap();

        let error = cdn
            .download(&format!("{}/pic.jpg", server.uri()))
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::Canceled), "{error:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_cdn_client_refuses_an_address_off_the_cdn() {
        let server = MockServer::start().await;
        let cdn = standalone(&server);
        for refused in [
            "https://evil.test/p.jpg",
            "http://scontent.cdninstagram.com/p.jpg",
            "https://evilcdninstagram.com/p.jpg",
        ] {
            let error = cdn.download(refused).await.unwrap_err();
            assert!(matches!(error, IgError::Unexpected { .. }), "{refused}");
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}
