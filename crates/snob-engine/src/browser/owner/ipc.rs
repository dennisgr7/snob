use serde::{Deserialize, Serialize};
use snob_core::Pk;
use snob_core::session::Session;
use snob_ig::client::page::{PageError, PushedBack};
use snob_ig::login::BrowserCookies;
use snob_ig::web::{Call, Told};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn build() -> String {
    static BUILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BUILD
        .get_or_init(|| {
            let file = crate::platform::system::exe::program()
                .and_then(std::fs::metadata)
                .ok()
                .map(|meta| {
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |since| since.as_nanos());
                    format!("{} {modified}", meta.len())
                })
                .unwrap_or_default();
            format!("{} {file}", env!("CARGO_PKG_VERSION"))
        })
        .clone()
}

pub(super) fn older(theirs: &str, ours: &str) -> bool {
    let modified = |build: &str| {
        build
            .rsplit(' ')
            .next()
            .and_then(|last| last.parse::<u128>().ok())
            .unwrap_or(0)
    };
    modified(theirs) < modified(ours)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum ToOwner {
    Hello {
        build: String,
    },
    Ask {
        id: u64,
        session: Box<Session>,
        call: Box<Call>,
    },
    GaveUp {
        id: u64,
    },
    Cookies {
        id: u64,
        pk: Pk,
        handed: String,
    },
    Leave {
        id: u64,
    },
    Release {
        id: u64,
        pk: Option<Pk>,
    },
    Retire,
    Attention {
        attended: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum FromOwner {
    Welcome {
        build: String,
        #[serde(default)]
        others: usize,
    },
    Told {
        id: u64,
        told: Result<Box<Told>, PageError>,
    },
    Cookies {
        id: u64,
        cookies: Option<BrowserCookies>,
    },
    Done {
        id: u64,
    },
    Heard {
        pk: Pk,
        cause: PushedBack,
    },
}

impl FromOwner {
    pub(super) fn id(&self) -> Option<u64> {
        match self {
            Self::Told { id, .. } | Self::Cookies { id, .. } | Self::Done { id } => Some(*id),
            Self::Welcome { .. } | Self::Heard { .. } => None,
        }
    }

    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Welcome { .. } => "welcome",
            Self::Told { .. } => "told",
            Self::Cookies { .. } => "cookies",
            Self::Done { .. } => "done",
            Self::Heard { .. } => "heard",
        }
    }
}

struct Measure(usize);

impl std::io::Write for Measure {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn frame(message: &impl Serialize) -> std::io::Result<Zeroizing<Vec<u8>>> {
    let mut measure = Measure(0);
    serde_json::to_writer(&mut measure, message)?;
    let length = measure.0;
    if length > MAX_MESSAGE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "a message too large to send",
        ));
    }
    let mut frame = Zeroizing::new(Vec::with_capacity(4 + length));
    frame.extend_from_slice(&(length as u32).to_be_bytes());
    serde_json::to_writer(&mut *frame, message)?;
    debug_assert_eq!(frame.len(), 4 + length, "the message wrote the same twice");
    Ok(frame)
}

pub(super) async fn write(to: &mut (impl AsyncWrite + Unpin), frame: &[u8]) -> std::io::Result<()> {
    to.write_all(frame).await?;
    to.flush().await
}

pub(super) async fn read<T: serde::de::DeserializeOwned>(
    from: &mut (impl AsyncRead + Unpin),
) -> std::io::Result<Option<T>> {
    let Some(body) = read_body(from).await? else {
        return Ok(None);
    };
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

pub(super) async fn read_body(
    from: &mut (impl AsyncRead + Unpin),
) -> std::io::Result<Option<Zeroizing<Vec<u8>>>> {
    let mut length = [0u8; 4];
    match from.read_exact(&mut length).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let length = u32::from_be_bytes(length) as usize;
    if length > MAX_MESSAGE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("a message of {length} bytes, past the ceiling"),
        ));
    }
    let mut body = Zeroizing::new(vec![0u8; length]);
    from.read_exact(&mut body).await?;
    Ok(Some(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::session::SessionOrigin;
    use snob_ig::client::page::PageResponse;

    fn session() -> Session {
        Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/141.0.0.0 Safari/537.36",
            SessionOrigin::Paste,
        )
        .expect("a valid session")
    }

    #[tokio::test]
    async fn a_request_given_up_is_named_by_its_id() {
        let bytes = frame(&ToOwner::GaveUp { id: 7 }).unwrap();
        let mut reader = &bytes[..];
        assert!(matches!(
            read::<ToOwner>(&mut reader).await.unwrap(),
            Some(ToOwner::GaveUp { id: 7 })
        ));
    }

    #[tokio::test]
    async fn attention_arrives_as_it_was_said() {
        for said in [true, false] {
            let bytes = frame(&ToOwner::Attention { attended: said }).unwrap();
            let mut reader = &bytes[..];
            let Some(ToOwner::Attention { attended }) = read::<ToOwner>(&mut reader).await.unwrap()
            else {
                panic!("not attention");
            };
            assert_eq!(attended, said);
        }
    }

    #[tokio::test]
    async fn every_answer_comes_back_as_itself() {
        let answers: Vec<Result<Box<Told>, PageError>> = vec![
            Ok(Box::new(Told::Answer(PageResponse {
                status: 200,
                headers: vec![("content-type".to_string(), "application/json".to_string())],
                body: "{\"ok\":\"\u{e9}\u{1f600}\\u0000\"}".to_string(),
                url: "https://www.instagram.com/x".to_string(),
                redirected: true,
                hops: 2,
                too_large: false,
                waited_ms: Some(840),
            }))),
            Err(PageError::Unreachable("dns".to_string())),
            Err(PageError::NoCsrfToken),
            Err(PageError::Browser("gone".to_string())),
            Err(PageError::PushedBack(PushedBack::Challenge {
                url: Some("https://www.instagram.com/challenge/".to_string()),
            })),
        ];
        for told in answers {
            let wanted = format!("{told:?}");
            let bytes = frame(&FromOwner::Told { id: 1, told }).unwrap();
            let Some(FromOwner::Told { told, .. }) =
                read::<FromOwner>(&mut &bytes[..]).await.unwrap()
            else {
                panic!("not an answer");
            };
            assert_eq!(format!("{told:?}"), wanted);
        }
    }

    #[tokio::test]
    async fn an_intent_and_its_answer_arrive_as_they_were_sent() {
        use snob_ig::allowlist::Operation;
        use snob_ig::model::web::RouteAnswer;
        use snob_ig::web::Ask;

        let call = Call {
            ask: Ask::Query {
                operation: Operation::HoverCard,
                variables: r#"{"userID":"9001"}"#.to_string(),
            },
            origin: "https://www.instagram.com".to_string(),
            referrer: "/someone/".to_string(),
            claim: "0".to_string(),
            cap: 1024,
            timeout_ms: 30_000,
        };
        let sent = ToOwner::Ask {
            id: 9,
            session: Box::new(session()),
            call: Box::new(call.clone()),
        };
        let bytes = frame(&sent).unwrap();
        assert_eq!(
            bytes.len(),
            bytes.capacity(),
            "one allocation, the size of the frame"
        );
        let mut reader = &bytes[..];
        let Some(ToOwner::Ask {
            id,
            session: got,
            call: asked,
        }) = read::<ToOwner>(&mut reader).await.unwrap()
        else {
            panic!("not an intent");
        };
        assert_eq!(id, 9);
        assert_eq!(got.sessionid.expose(), "42%3Aabc%3A1");
        assert_eq!(got.fingerprint(), session().fingerprint());
        assert_eq!(*asked, call);
        assert!(read::<ToOwner>(&mut reader).await.unwrap().is_none());

        let answer = PageResponse {
            status: 200,
            body: "{}".to_string(),
            ..PageResponse::default()
        };
        let told: Vec<Result<Box<Told>, PageError>> = vec![
            Ok(Box::new(Told::Answer(answer.clone()))),
            Ok(Box::new(Told::Viewer(snob_ig::page_values::Viewer {
                pk: Pk::new(42),
                username: "me".to_string(),
                fbid: "17841400000000042".to_string(),
                face: snob_ig::page_values::Face {
                    full_name: Some("Me".to_string()),
                    ..Default::default()
                },
            }))),
            Ok(Box::new(Told::Tray(Some(vec!["9001".to_string()])))),
            Ok(Box::new(Told::Pk {
                answer: answer.clone(),
                pk: RouteAnswer::NoProfile,
            })),
            Ok(Box::new(Told::Document {
                answer,
                bundles: Vec::new(),
            })),
            Err(PageError::NotReady("the web session id".to_string())),
            Err(PageError::LoggedOut),
            Err(PageError::SignedOutHere),
            Err(PageError::NotAllowed("POST /api/graphql".to_string())),
        ];
        for told in told {
            let wanted = format!("{told:?}");
            let bytes = frame(&FromOwner::Told { id: 3, told }).unwrap();
            let Some(FromOwner::Told { id, told }) =
                read::<FromOwner>(&mut &bytes[..]).await.unwrap()
            else {
                panic!("not an answer to an intent");
            };
            assert_eq!(id, 3);
            assert_eq!(format!("{told:?}"), wanted);
        }
    }

    #[tokio::test]
    async fn a_length_past_the_ceiling_is_refused_unread() {
        let mut claim = ((MAX_MESSAGE_BYTES + 1) as u32).to_be_bytes().to_vec();
        claim.extend_from_slice(b"{}");
        let refused = read::<FromOwner>(&mut &claim[..]).await.unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn a_message_cut_short_is_an_error_and_a_clean_close_is_not() {
        let bytes = frame(&ToOwner::Retire).unwrap();
        let cut = &bytes[..bytes.len() - 1];
        assert!(read::<ToOwner>(&mut &cut[..]).await.is_err());
        assert!(read::<ToOwner>(&mut &b""[..]).await.unwrap().is_none());
    }

    fn framed(json: &str) -> Vec<u8> {
        let mut bytes = (json.len() as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(json.as_bytes());
        bytes
    }

    #[tokio::test]
    async fn the_handshake_reads_across_builds() {
        let hello = framed(r#"{"kind":"hello","build":"0.6.0 1 2","later":true}"#);
        let Some(ToOwner::Hello { build }) = read::<ToOwner>(&mut &hello[..]).await.unwrap() else {
            panic!("not a hello");
        };
        assert_eq!(build, "0.6.0 1 2");
        let welcome = framed(r#"{"kind":"welcome","build":"0.5.0 1 2"}"#);
        let Some(FromOwner::Welcome { others, .. }) =
            read::<FromOwner>(&mut &welcome[..]).await.unwrap()
        else {
            panic!("not a welcome");
        };
        assert_eq!(others, 0);
        let retire = framed(r#"{"kind":"retire"}"#);
        assert!(matches!(
            read::<ToOwner>(&mut &retire[..]).await.unwrap(),
            Some(ToOwner::Retire)
        ));
        let release = framed(r#"{"kind":"release","id":3,"pk":null}"#);
        assert!(matches!(
            read::<ToOwner>(&mut &release[..]).await.unwrap(),
            Some(ToOwner::Release { id: 3, pk: None })
        ));
        let done = framed(r#"{"kind":"done","id":3}"#);
        assert!(matches!(
            read::<FromOwner>(&mut &done[..]).await.unwrap(),
            Some(FromOwner::Done { id: 3 })
        ));
    }

    #[tokio::test]
    async fn a_message_this_build_cannot_read_is_read_past() {
        let mut bytes = framed(r#"{"kind":"heard_more","pk":42}"#);
        bytes.extend_from_slice(&frame(&FromOwner::Done { id: 3 }).unwrap());
        let mut from = &bytes[..];
        let unknown = read_body(&mut from).await.unwrap().unwrap();
        assert!(serde_json::from_slice::<FromOwner>(&unknown).is_err());
        assert!(matches!(
            read::<FromOwner>(&mut from).await.unwrap(),
            Some(FromOwner::Done { id: 3 })
        ));
    }

    #[test]
    fn only_an_older_build_is_retired() {
        assert!(older("0.6.0 100 1000", "0.6.0 100 2000"));
        assert!(
            !older("0.6.0 100 2000", "0.6.0 100 1000"),
            "a monitor of the old build leaves the new one's owner alone"
        );
        assert!(!older("0.6.0 100 1000", "0.6.0 200 1000"), "nor a twin");
        assert!(older("0.6.0 ", "0.6.0 100 1000"), "no time is the oldest");
        assert!(!older("0.6.0 100 1000", "0.6.0 "));
    }
}
