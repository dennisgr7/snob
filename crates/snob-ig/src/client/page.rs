use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use snob_core::session::Session;

use crate::web::{Call, Told, Unbuilt};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Tab {
    #[default]
    Account,
    Reels,
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Method {
    #[serde(rename = "GET")]
    Get,
    #[serde(rename = "POST")]
    Post,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PageRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub referrer: String,
    pub body: Option<String>,
    pub navigate: bool,
    pub cap: u64,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PageResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub url: String,
    pub redirected: bool,
    pub hops: u32,
    pub too_large: bool,
    #[serde(default)]
    pub waited_ms: Option<u32>,
}

impl PageResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn waited(&self) -> Option<std::time::Duration> {
        self.waited_ms
            .map(|ms| std::time::Duration::from_millis(u64::from(ms)))
    }

    pub fn load(&self) -> Option<String> {
        super::transport::load_from(|name| self.header(name))
    }

    pub fn served(&self) -> Option<String> {
        super::transport::served_from(|name| self.header(name))
    }
}

#[derive(Debug, Clone, thiserror::Error, serde::Serialize, serde::Deserialize)]
pub enum PageError {
    #[error("{0}")]
    Unreachable(String),
    #[error("the browser holds no CSRF token to write with")]
    NoCsrfToken,
    #[error("{0}")]
    Browser(String),
    #[error("{}", crate::error::IgError::from(.0.clone()))]
    PushedBack(PushedBack),
    #[error("{}", crate::error::IgError::NotAllowed(.0.clone()))]
    NotAllowed(String),
    #[error("{}", crate::error::IgError::PageNotReady(.0.clone()))]
    NotReady(String),
    #[error("{}", crate::error::IgError::SessionExpired)]
    LoggedOut,
    #[error("{}", crate::error::IgError::SignedOutHere)]
    SignedOutHere,
}

impl From<PageError> for crate::error::IgError {
    fn from(error: PageError) -> Self {
        match error {
            PageError::Unreachable(why) => Self::Unreachable(why),
            PageError::NoCsrfToken => Self::NoCsrfToken,
            PageError::Browser(why) => Self::Browser(why),
            PageError::PushedBack(cause) => cause.into(),
            PageError::NotAllowed(what) => Self::NotAllowed(what),
            PageError::NotReady(what) => Self::PageNotReady(what),
            PageError::LoggedOut => Self::SessionExpired,
            PageError::SignedOutHere => Self::SignedOutHere,
        }
    }
}

impl From<Unbuilt> for PageError {
    fn from(unbuilt: Unbuilt) -> Self {
        match unbuilt {
            Unbuilt::Missing(missing) => Self::NotReady(missing.0.into()),
            Unbuilt::LoggedOut => Self::LoggedOut,
            Unbuilt::NotAllowed(what) => Self::NotAllowed(what),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PushedBack {
    RateLimited,
    FeedbackRequired,
    Challenge { url: Option<String> },
    Checkpoint { url: Option<String> },
}

impl PushedBack {
    pub fn of(error: &crate::error::IgError) -> Option<Self> {
        use crate::error::IgError;
        match error {
            IgError::RateLimited => Some(Self::RateLimited),
            IgError::FeedbackRequired => Some(Self::FeedbackRequired),
            IgError::Challenge { url } => Some(Self::Challenge { url: url.clone() }),
            IgError::Checkpoint { url } => Some(Self::Checkpoint { url: url.clone() }),
            _ => None,
        }
    }
}

impl From<PushedBack> for crate::error::IgError {
    fn from(cause: PushedBack) -> Self {
        match cause {
            PushedBack::RateLimited => Self::RateLimited,
            PushedBack::FeedbackRequired => Self::FeedbackRequired,
            PushedBack::Challenge { url } => Self::Challenge { url },
            PushedBack::Checkpoint { url } => Self::Checkpoint { url },
        }
    }
}

pub type AskFuture<'a> = Pin<Box<dyn Future<Output = Result<Told, PageError>> + Send + 'a>>;

pub trait Page: Send + Sync {
    fn ask(&self, call: Call) -> AskFuture<'_>;

    fn heard(&self) -> Option<PushedBack> {
        None
    }
}

pub type PageFactory = Arc<dyn Fn(&Session) -> Arc<dyn Page> + Send + Sync>;

static FACTORY: OnceLock<PageFactory> = OnceLock::new();

pub fn send_every_request_from(factory: PageFactory) -> Result<(), PageFactory> {
    FACTORY.set(factory)
}

pub fn a_page_factory_is_set() -> bool {
    FACTORY.get().is_some()
}

static PLAIN_HTTP: OnceLock<bool> = OnceLock::new();

pub fn choose_plain_http(chosen: bool) -> Result<(), bool> {
    PLAIN_HTTP.set(chosen).map_err(|_| plain_http_chosen())
}

pub(crate) fn plain_http_chosen() -> bool {
    chosen_over(PLAIN_HTTP.get().copied(), || {
        std::env::var_os("SNOB_NO_BROWSER")
    })
}

fn chosen_over(
    engine: Option<bool>,
    environment: impl FnOnce() -> Option<std::ffi::OsString>,
) -> bool {
    match engine {
        Some(chosen) => chosen,
        None => environment().is_some_and(|value| !value.is_empty() && value != "0"),
    }
}

pub fn a_client_would_use_a_page() -> bool {
    FACTORY.get().is_some() && (super::is_instagram(&super::site()) || used_off_instagram())
}

pub(crate) fn page_for(session: &Session) -> Option<Arc<dyn Page>> {
    FACTORY.get().map(|factory| allowlisted(factory(session)))
}

pub(crate) fn allowlisted(page: Arc<dyn Page>) -> Arc<dyn Page> {
    Arc::new(Allowlisted(page))
}

struct Allowlisted(Arc<dyn Page>);

impl Page for Allowlisted {
    fn ask(&self, call: Call) -> AskFuture<'_> {
        if let Some(what) = crate::allowlist::refused_ask(&call.ask) {
            tracing::error!(request = %what, "refused a call snob may not send");
            return Box::pin(std::future::ready(Err(PageError::NotAllowed(what))));
        }
        self.0.ask(call)
    }

    fn heard(&self) -> Option<PushedBack> {
        self.0.heard()
    }
}

#[cfg(feature = "testing")]
static OFF_INSTAGRAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "testing")]
pub fn use_the_page_off_instagram() {
    OFF_INSTAGRAM.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn used_off_instagram() -> bool {
    #[cfg(feature = "testing")]
    {
        OFF_INSTAGRAM.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(feature = "testing"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use snob_core::Pk;

    use super::super::harness::{Scripted, page_said};
    use super::*;
    use crate::allowlist::{Operation, Rest};
    use crate::web::Ask;

    fn call(ask: Ask) -> Call {
        Call {
            ask,
            origin: "https://www.instagram.com".into(),
            referrer: "/".into(),
            claim: "0".into(),
            cap: 1 << 20,
            timeout_ms: 30_000,
        }
    }

    #[test]
    fn an_answer_says_which_backend_served_it() {
        let mut answer = page_said(500, "");
        answer.headers = vec![
            ("x-stack".into(), "www".into()),
            ("content-type".into(), "text/html; charset=utf-8".into()),
        ];
        assert_eq!(answer.load(), None);
        assert_eq!(
            answer.served().as_deref(),
            Some("x-stack=www content-type=text/html; charset=utf-8")
        );
        assert_eq!(page_said(200, "").served(), None);
    }

    #[tokio::test]
    async fn a_call_snob_may_not_send_never_reaches_the_browser() {
        let browser = Scripted::telling(|_| Ok(Told::Answer(page_said(200, "{}"))));
        let page = allowlisted(browser.clone());

        let error = page
            .ask(call(Ask::Query {
                operation: Operation::Follow,
                variables: r#"{"secret":"relay:token"}"#.into(),
            }))
            .await
            .unwrap_err();
        assert!(matches!(&error, PageError::NotAllowed(_)), "{error:?}");
        assert!(browser.asks().is_empty());
        let said = crate::error::IgError::from(error).to_string();
        assert!(!said.contains("relay:token"), "{said}");

        let error = page
            .ask(call(Ask::Rest {
                read: Rest::Following(Pk::new(2345678901)),
                query: vec![("search_surface".into(), "follow_list_page".into())],
            }))
            .await
            .unwrap_err();
        assert!(matches!(&error, PageError::NotAllowed(_)), "{error:?}");
        assert!(browser.asks().is_empty());

        let Told::Answer(answer) = page
            .ask(call(Ask::Rest {
                read: Rest::Following(Pk::new(2345678901)),
                query: Vec::new(),
            }))
            .await
            .unwrap()
        else {
            panic!("expected an Answer");
        };
        assert_eq!(answer.status, 200);
        assert_eq!(browser.asks().len(), 1);
    }

    #[test]
    fn the_engines_choice_of_plain_http_wins_over_the_environment() {
        let set = || Some(std::ffi::OsString::from("1"));
        let unread = || -> Option<std::ffi::OsString> { panic!("the environment was read") };
        assert!(chosen_over(Some(true), unread));
        assert!(!chosen_over(Some(false), unread));
        assert!(
            chosen_over(None, set),
            "with no engine, SNOB_NO_BROWSER decides"
        );
        assert!(!chosen_over(None, || Some("0".into())));
        assert!(!chosen_over(None, || Some("".into())));
        assert!(!chosen_over(None, || None));
    }
}
