use base64::Engine as _;
use url::Url;

use crate::error::IgError;
use crate::web::{Ask, Told};

use super::IgClient;
use super::cdn::MAX_ASSET_BYTES;
pub use super::cdn::{Downloaded, HEAD_BYTES};

pub(super) const PAGE_ASSET_BYTES: usize = 4 * 1024 * 1024;

fn is_video(url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    [".mp4", ".webm", ".m3u8"]
        .iter()
        .any(|video| path.ends_with(video))
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

impl IgClient {
    pub async fn download(&self, url: &str) -> Result<Vec<u8>, IgError> {
        self.download_capped(url, MAX_ASSET_BYTES).await
    }

    pub async fn download_capped(&self, url: &str, cap: usize) -> Result<Vec<u8>, IgError> {
        if let Some(bytes) = self.asset_from_the_page(url, cap).await? {
            return Ok(bytes);
        }
        self.cdn()?.download_capped(url, cap).await
    }

    pub async fn download_to(
        &self,
        url: &str,
        cap: usize,
        sink: &mut (impl std::io::Write + Send),
    ) -> Result<Downloaded, IgError> {
        if let Some(bytes) = self.asset_from_the_page(url, cap).await? {
            std::io::Write::write_all(sink, &bytes)
                .map_err(|e| IgError::Decode(format!("could not write the download: {e}")))?;
            let head = bytes[..bytes.len().min(HEAD_BYTES)].to_vec();
            return Ok(Downloaded {
                len: bytes.len() as u64,
                head,
            });
        }
        self.cdn()?.download_to(url, cap, sink).await
    }

    pub async fn download_track_to(
        &self,
        url: &str,
        cap: usize,
        sink: &mut (impl std::io::Write + Send),
    ) -> Result<Downloaded, IgError> {
        super::cdn::check_downloadable(&self.base, &Url::parse(url)?)?;
        self.cdn()?.download_to(url, cap, sink).await
    }

    async fn asset_from_the_page(&self, url: &str, cap: usize) -> Result<Option<Vec<u8>>, IgError> {
        let url = Url::parse(url)?;
        super::cdn::check_downloadable(&self.base, &url)?;
        if self.page.is_none() || is_video(&url) {
            return Ok(None);
        }
        let ask = Ask::Asset {
            url: url.to_string(),
        };
        let told = match self.ask_page(ask, "/").await {
            Ok(told) => told,
            Err(e) if e.stops_a_batch() => return Err(e),
            Err(e) => {
                tracing::debug!(error = %e, %url, "the tab could not fetch the asset; asked directly");
                return Ok(None);
            }
        };
        let Told::Asset(answer) = told else {
            return Err(super::ask::told_otherwise("an asset"));
        };
        tracing::debug!(%url, status = answer.status, "an asset fetched by the tab");
        if answer.too_large {
            return if cap <= PAGE_ASSET_BYTES {
                Err(IgError::TooLarge { limit: cap })
            } else {
                Ok(None)
            };
        }
        if answer.status == 0 {
            return Ok(None);
        }
        if !(200..300).contains(&answer.status) {
            return Err(IgError::Unexpected {
                status: answer.status,
                body: "the picture could not be downloaded".into(),
            });
        }
        let Some(bytes) = decode_base64(&answer.body) else {
            tracing::debug!(%url, "the tab's answer was not base64; asked directly");
            return Ok(None);
        };
        if bytes.len() > cap {
            return Err(IgError::TooLarge { limit: cap });
        }
        Ok(Some(bytes))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::super::cdn::serves_pictures;
    use super::*;
    use crate::BASE_URL;
    use crate::client::harness::{Scripted, UA, client, page_said, spending_client};
    use crate::client::page::{PageError, PageResponse, PushedBack};

    #[tokio::test]
    async fn a_download_carries_nothing_identifying() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/pic.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0xFF, 0xD8, 0xFF, 0xE0]))
            .mount(&server)
            .await;

        let bytes = client(&server)
            .await
            .download(&format!("{}/pic.jpg", server.uri()))
            .await
            .unwrap();
        assert_eq!(bytes, vec![0xFF, 0xD8, 0xFF, 0xE0]);

        let requests = server.received_requests().await.unwrap();
        let headers = &requests[0].headers;
        assert!(
            headers.get("cookie").is_none(),
            "the session reached the CDN"
        );
        assert!(headers.get("x-ig-app-id").is_none());
        assert_eq!(headers.get("user-agent").unwrap().to_str().unwrap(), UA);
    }

    fn encoded(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn base64_is_read_back_as_written() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encoded(bytes), text);
            assert_eq!(decode_base64(text).as_deref(), Some(bytes), "{text}");
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode_base64(&encoded(&all)), Some(all));
        for wrong in [
            "Zg", "Zg=", "Z===", "Zm9v====", "Zg==Zm9v", "Zm 9", "Zm9\n", "Zm9v!",
        ] {
            assert_eq!(decode_base64(wrong), None, "{wrong:?}");
        }
    }

    const PICTURE: &str = "https://scontent.cdninstagram.com/v/p.jpg?oh=1";

    fn page_serving(status: u16, bytes: &[u8]) -> Arc<Scripted> {
        let body = encoded(bytes);
        Scripted::telling(move |call| {
            assert!(matches!(call.ask, Ask::Asset { .. }), "{:?}", call.ask);
            Ok(Told::Asset(page_said(status, &body)))
        })
    }

    #[tokio::test]
    async fn a_picture_is_fetched_by_the_tab_when_there_is_one() {
        let bytes: Vec<u8> = (0..=255).chain(0..100).collect();
        let page = page_serving(200, &bytes);
        let (client, budget) = spending_client(page.clone());

        assert_eq!(client.download(PICTURE).await.unwrap(), bytes);
        let asks = page.asks();
        assert_eq!(asks.len(), 1);
        assert_eq!(
            asks[0].ask,
            Ask::Asset {
                url: PICTURE.into()
            }
        );
        assert_eq!(asks[0].cap, PAGE_ASSET_BYTES as u64);
        assert_eq!(budget.reserved(), (0, 0), "the CDN is not paced");

        let mut sink = Vec::new();
        let got = client.download_to(PICTURE, 4096, &mut sink).await.unwrap();
        assert_eq!(sink, bytes);
        assert_eq!(got.len, bytes.len() as u64);
        assert_eq!(got.head, bytes[..HEAD_BYTES].to_vec());

        for refused in [
            "http://scontent.cdninstagram.com/v/p.jpg",
            "https://evil.test/p.jpg",
            "https://evilcdninstagram.com/p.jpg",
        ] {
            let error = client.download(refused).await.unwrap_err();
            assert!(matches!(error, IgError::Unexpected { .. }), "{error:?}");
        }
        assert_eq!(page.asks().len(), 2, "no refused address reached the tab");
    }

    #[tokio::test]
    async fn the_tabs_answer_to_an_asset_is_final_when_it_is_a_status_a_size_or_a_push_back() {
        let (client, _) = spending_client(page_serving(403, b"expired"));
        let error = client.download(PICTURE).await.unwrap_err();
        assert!(
            matches!(error, IgError::Unexpected { status: 403, .. }),
            "{error:?}"
        );

        let (client, _) = spending_client(page_serving(200, &[0; 64]));
        let error = client.download_capped(PICTURE, 8).await.unwrap_err();
        assert!(matches!(error, IgError::TooLarge { limit: 8 }), "{error:?}");

        let big = Scripted::telling(|_| {
            Ok(Told::Asset(PageResponse {
                status: 200,
                too_large: true,
                ..Default::default()
            }))
        });
        let (client, _) = spending_client(big);
        let error = client.download_capped(PICTURE, 1024).await.unwrap_err();
        assert!(
            matches!(error, IgError::TooLarge { limit: 1024 }),
            "{error:?}"
        );

        let heard = Scripted::telling(|_| Err(PageError::PushedBack(PushedBack::RateLimited)));
        let (client, _) = spending_client(heard);
        let error = client.download(PICTURE).await.unwrap_err();
        assert!(matches!(error, IgError::RateLimited), "{error:?}");

        let page = page_serving(200, b"x");
        let (client, _) = spending_client(page.clone());
        client.pacer().cancel_token().cancel();
        let error = client.download(PICTURE).await.unwrap_err();
        assert!(matches!(error, IgError::Canceled), "{error:?}");
        assert!(page.asks().is_empty());
    }

    #[tokio::test]
    async fn what_the_tab_cannot_hand_back_is_fetched_the_other_way() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"direct".to_vec()))
            .mount(&server)
            .await;
        let received = || async { server.received_requests().await.unwrap().len() };

        let page = page_serving(200, b"tab");
        let client = client(&server).await.through(page.clone());
        let video = format!("{}/clip.mp4?bytestart=0", server.uri());
        assert_eq!(
            client.download_capped(&video, 1 << 20).await.unwrap(),
            b"direct"
        );
        assert!(page.asks().is_empty());
        assert_eq!(received().await, 1);

        let picture = format!("{}/p.jpg", server.uri());
        let too_large = Told::Asset(PageResponse {
            status: 200,
            too_large: true,
            ..Default::default()
        });
        let cases: [(Result<Told, PageError>, usize, &str); 4] = [
            (
                Err(PageError::Browser("gone".into())),
                1 << 20,
                "the browser failing",
            ),
            (
                Ok(Told::Asset(page_said(0, ""))),
                1 << 20,
                "a redirect the tab does not follow",
            ),
            (
                Ok(Told::Asset(page_said(200, "not base64!"))),
                1 << 20,
                "an answer that is not base64",
            ),
            (
                Ok(too_large),
                PAGE_ASSET_BYTES + 1,
                "a file past the tab's size under a higher ceiling",
            ),
        ];
        for (told, cap, why) in cases {
            let before = received().await;
            let page = Scripted::telling(move |_| told.clone());
            let client = self::client(&server).await.through(page.clone());
            assert_eq!(
                client.download_capped(&picture, cap).await.unwrap(),
                b"direct",
                "{why}"
            );
            assert_eq!(page.asks().len(), 1, "{why}");
            assert_eq!(received().await, before + 1, "{why}");
        }

        let before = received().await;
        let page = Scripted::telling(|_| Ok(Told::Tray(None)));
        let client = self::client(&server).await.through(page);
        assert!(client.download(&picture).await.is_err());
        assert_eq!(received().await, before);
    }

    #[tokio::test]
    async fn downloading_a_reel_spends_nothing_of_the_account() {
        let server = MockServer::start().await;
        let body: Vec<u8> = (0..200u8).collect();
        Mock::given(method("GET"))
            .and(path("/reel.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
            .mount(&server)
            .await;
        let url = format!("{}/reel.mp4?bytestart=0", server.uri());

        let (client, budget) = crate::client::harness::counting_client_of(&server);
        let page = Scripted::telling(|call| panic!("the tab was asked: {:?}", call.ask));
        let client = client.through(page.clone());
        let mut file = Vec::new();
        let got = client.download_to(&url, 4096, &mut file).await.unwrap();
        assert_eq!((file.as_slice(), got.len), (body.as_slice(), 200));
        assert_eq!(client.download_capped(&url, 4096).await.unwrap(), body);
        assert!(page.asks().is_empty());
        assert!(page.asked().is_empty());
        assert_eq!(budget.reserved(), (0, 0), "a reel was paid for");
        assert!(budget.order().is_empty(), "the budget was consulted");

        let (client, budget) = crate::client::harness::counting_client_of(&server);
        assert_eq!(client.download_capped(&url, 4096).await.unwrap(), body);
        assert_eq!(budget.reserved(), (0, 0));
        assert!(budget.order().is_empty());

        for request in server.received_requests().await.unwrap() {
            assert!(request.headers.get("cookie").is_none());
            assert!(request.headers.get("x-ig-app-id").is_none());
            assert!(request.headers.get("x-csrftoken").is_none());
        }
    }

    #[tokio::test]
    async fn a_track_is_never_fetched_by_the_tab() {
        let server = MockServer::start().await;
        let body: Vec<u8> = (0..100u8).collect();
        Mock::given(method("GET"))
            .and(path("/track"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
            .mount(&server)
            .await;
        let url = format!("{}/track?efg=x", server.uri());
        let (client, budget) = crate::client::harness::counting_client_of(&server);
        let page = Scripted::telling(|call| panic!("the tab was asked: {:?}", call.ask));
        let client = client.through(page.clone());
        let mut file = Vec::new();
        let got = client
            .download_track_to(&url, 4096, &mut file)
            .await
            .unwrap();
        assert_eq!((file.as_slice(), got.len), (body.as_slice(), 100));
        assert!(page.asks().is_empty());
        assert!(page.asked().is_empty());
        assert_eq!(budget.reserved(), (0, 0), "a track was paid for");
    }

    #[tokio::test]
    async fn without_a_tab_a_download_is_fetched_directly() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"direct".to_vec()))
            .mount(&server)
            .await;
        let client = client(&server).await;
        assert!(!client.has_page());
        let bytes = client
            .download(&format!("{}/p.jpg", server.uri()))
            .await
            .unwrap();
        assert_eq!(bytes, b"direct");
    }

    #[test]
    fn the_tab_and_the_client_hold_a_file_to_one_rule() {
        use crate::allowlist::refused_asset;

        let site = "https://www.instagram.com";
        for allowed in [
            "https://scontent.cdninstagram.com/v/a.jpg",
            "https://instagram.flpa4-1.fna.fbcdn.net/v/a.jpg",
            "https://cdninstagram.com/a.jpg",
        ] {
            assert_eq!(refused_asset(site, allowed), None, "{allowed}");
        }
        for refused in [
            "http://scontent.cdninstagram.com/a.jpg",
            "https://evilcdninstagram.com/a.jpg",
            "https://fbcdn.net.evil.test/a.jpg",
            "https://www.instagram.com/a.jpg",
            "https://www.instagram.com/api/v1/users/web_profile_info/?username=x",
            "https://i.instagram.com/api/v1/users/1/info/",
            "http://www.instagram.com/a.jpg",
            "https://www.instagram.com:8443/a.jpg",
            "file:///etc/passwd",
            "not an address",
        ] {
            assert!(refused_asset(site, refused).is_some(), "{refused}");
        }
        assert_eq!(
            refused_asset("http://127.0.0.1:8080", "http://127.0.0.1:8080/a.jpg"),
            None
        );
        assert!(refused_asset("http://127.0.0.1:8080", "http://127.0.0.1:9/a.jpg").is_some());
    }

    #[test]
    fn a_video_is_told_by_its_path() {
        for (url, video) in [
            ("https://s.cdninstagram.com/v/a.mp4?x=1", true),
            ("https://s.cdninstagram.com/v/a.MP4", true),
            ("https://s.cdninstagram.com/v/a.webm?x=1", true),
            ("https://s.cdninstagram.com/v/a.m3u8", true),
            ("https://s.cdninstagram.com/v/a.jpg?x=.mp4", false),
            ("https://s.cdninstagram.com/v/a.js", false),
        ] {
            assert_eq!(is_video(&Url::parse(url).unwrap()), video, "{url}");
        }
    }

    #[tokio::test]
    async fn a_refused_download_is_not_mistaken_for_a_dead_session() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(403).set_body_string("expired"))
            .mount(&server)
            .await;

        let error = client(&server)
            .await
            .download(&format!("{}/pic.jpg", server.uri()))
            .await
            .unwrap_err();

        assert!(matches!(error, IgError::Unexpected { status: 403, .. }));
    }

    #[tokio::test]
    async fn a_streamed_download_keeps_its_head_and_its_length() {
        let server = MockServer::start().await;
        let body: Vec<u8> = (0..40u8).collect();
        Mock::given(method("GET"))
            .and(path("/clip.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
            .mount(&server)
            .await;

        let url = format!("{}/clip.mp4", server.uri());
        let client = client(&server).await;
        let mut sink = Vec::new();
        let got = client.download_to(&url, 64, &mut sink).await.unwrap();

        assert_eq!(sink, body, "every byte reached the sink, in order");
        assert_eq!(got.len, 40);
        assert_eq!(got.head, body[..HEAD_BYTES].to_vec());

        Mock::given(method("GET"))
            .and(path("/tiny"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2, 3]))
            .mount(&server)
            .await;
        let mut sink = Vec::new();
        let got = client
            .download_to(&format!("{}/tiny", server.uri()), 64, &mut sink)
            .await
            .unwrap();
        assert_eq!(got.head, vec![1, 2, 3]);
        assert_eq!(got.len, 3);
    }

    #[tokio::test]
    async fn a_download_past_the_ceiling_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0u8; 64]))
            .mount(&server)
            .await;

        let url = format!("{}/pic.jpg", server.uri());
        let client = client(&server).await;

        let error = client.download_capped(&url, 8).await.unwrap_err();
        assert!(matches!(error, IgError::TooLarge { limit: 8 }));

        let mut sink = Vec::new();
        let error = client.download_to(&url, 8, &mut sink).await.unwrap_err();
        assert!(matches!(error, IgError::TooLarge { limit: 8 }));
        assert!(
            sink.len() < 64,
            "the whole body reached the sink: {}",
            sink.len()
        );

        assert_eq!(client.download_capped(&url, 64).await.unwrap().len(), 64);
    }

    #[test]
    fn the_test_server_exception_does_not_open_a_hole_in_production() {
        let production = Url::parse(BASE_URL).unwrap();
        for refused in [
            "https://www.instagram.com/pic.jpg",
            "https://www.instagram.com/api/v1/users/web_profile_info/?username=x",
            "http://www.instagram.com/pic.jpg",
            "http://www.instagram.com:8080/pic.jpg",
            "https://www.instagram.com:8443/pic.jpg",
        ] {
            assert!(
                !serves_pictures(&production, &Url::parse(refused).unwrap()),
                "{refused} should not be downloadable"
            );
        }
        assert!(serves_pictures(
            &production,
            &Url::parse("https://scontent-mad1-1.cdninstagram.com/v/pic.jpg").unwrap()
        ));
    }

    #[test]
    fn a_host_that_merely_ends_in_the_cdns_name_is_refused() {
        let production = Url::parse(BASE_URL).unwrap();
        for impostor in [
            "https://evilcdninstagram.com/pic.jpg",
            "https://fbcdn.net.evil.test/pic.jpg",
            "https://cdninstagram.com.evil.test/pic.jpg",
        ] {
            assert!(
                !serves_pictures(&production, &Url::parse(impostor).unwrap()),
                "{impostor} should not be downloadable"
            );
        }
    }

    #[tokio::test]
    async fn a_redirect_off_the_cdn_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/pic.jpg"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://evil.test/pic.jpg"),
            )
            .mount(&server)
            .await;

        let error = client(&server)
            .await
            .download(&format!("{}/pic.jpg", server.uri()))
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::Network(_)), "{error:?}");
    }
}
