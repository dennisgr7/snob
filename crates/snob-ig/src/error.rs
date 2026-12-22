use serde::Deserialize;
use serde::de::IgnoredAny;
use snob_core::EpochMs;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IgError {
    #[error("the session has expired")]
    SessionExpired,

    #[error(
        "this session was signed out on this computer (a logout or a purge, or its data was \
         removed), so nothing more was sent as it"
    )]
    SignedOutHere,

    #[error(
        "Instagram rejected the session because the User-Agent does not match the browser that created it"
    )]
    UserAgentMismatch,

    #[error("Instagram is asking for a security check{}", url_suffix(.url))]
    Challenge { url: Option<String> },

    #[error("Instagram has flagged the account with a checkpoint{}", url_suffix(.url))]
    Checkpoint { url: Option<String> },

    #[error("Instagram is throttling requests; this needs a wait before retrying")]
    RateLimited,

    #[error("the account is in cooldown, so nothing may be spent until it lifts")]
    InCooldown { until_ms: EpochMs },

    #[error("Instagram has temporarily blocked this action")]
    FeedbackRequired,

    #[error("{}", missing_message(.what))]
    NotFound { what: Option<String> },

    #[error("Instagram answered {status}: {body}")]
    Unexpected { status: u16, body: String },

    #[error("Instagram refused the call and said repeating it would not help: {body}")]
    QueryRefused { body: String },

    #[error("a redirect tried to take an API call off instagram.com: {to}")]
    OffOrigin { to: String },

    #[error("too many redirects")]
    TooManyRedirects,

    #[error("the response exceeds {limit} bytes, which is more than this could be")]
    TooLarge { limit: usize },

    #[error("could not parse Instagram's response: {0}")]
    Decode(String),

    #[error("could not consult the request budget: {0}")]
    Budget(String),

    #[error("the browser snob sends its requests from failed: {0}")]
    Browser(String),

    #[error("network error in the browser: {0}")]
    Unreachable(String),

    #[error(
        "Instagram's page no longer carries the identifier for {name}, so this cannot be sent. \
         That is a change on their side, and nothing here can work around it."
    )]
    MutationNotFound { name: &'static str },

    #[error("this session has no CSRF token, so it can read but not follow, unfollow or like")]
    NoCsrfToken,

    #[error("snob refused to send {0}: it is not one of the calls it may make")]
    NotAllowed(String),

    #[error("Instagram's page has not shown {0} yet, so nothing was sent; try again in a moment")]
    PageNotReady(String),

    #[error("snob refused to send a request to Instagram without its browser; nothing was sent")]
    NoBrowser,

    #[error(
        "{what} are read only through snob's browser, and this run goes without one; nothing was sent"
    )]
    BrowserOnly { what: &'static str },

    #[error("canceled")]
    Canceled,

    #[error(
        "the request budget would wait {}, longer than the {} allowed, so nothing was sent",
        snob_core::duration::format(*.wait),
        snob_core::duration::format(*.limit)
    )]
    WaitTooLong {
        wait: std::time::Duration,
        limit: std::time::Duration,
    },

    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),

    #[error("invalid URL: {0}")]
    Url(#[from] url::ParseError),
}

fn url_suffix(url: &Option<String>) -> String {
    match url {
        Some(u) => format!(". Open it in a browser to clear it: {u}"),
        None => ". Open Instagram in a browser or the app to clear it".into(),
    }
}

fn missing_message(what: &Option<String>) -> String {
    match what {
        Some(name) => format!(
            "the account \"{}\" does not exist",
            snob_core::model::printable(name)
        ),
        None => "Instagram answered 404: what was asked for does not exist".into(),
    }
}

pub fn cooldown_for(error: &IgError) -> Option<(&'static str, std::time::Duration)> {
    use snob_core::budget::{ACTION_BLOCK_COOLDOWN, CHALLENGE_COOLDOWN, RATE_LIMIT_COOLDOWN};

    match error {
        IgError::FeedbackRequired => Some(("feedback_required", ACTION_BLOCK_COOLDOWN)),
        IgError::RateLimited => Some(("rate_limit", RATE_LIMIT_COOLDOWN)),
        IgError::Challenge { .. } | IgError::Checkpoint { .. } => {
            Some(("challenge", CHALLENGE_COOLDOWN))
        }
        _ => None,
    }
}

pub fn refused(status: u16, body: &str) -> bool {
    !(200..300).contains(&status) || declares_failure(body)
}

pub fn push_back(status: u16, body: &str) -> Option<IgError> {
    if !refused(status, body) {
        return None;
    }
    let error = classify(status, body);
    cooldown_for(&error).is_some().then_some(error)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    Retry,
    Cooldown,
    Abort,
}

impl IgError {
    pub fn challenge_url(&self) -> Option<&str> {
        match self {
            Self::Challenge { url } | Self::Checkpoint { url } => url.as_deref(),
            _ => None,
        }
    }

    pub fn class(&self) -> snob_core::telemetry::ErrorClass {
        use snob_core::telemetry::ErrorClass;
        match self {
            Self::SessionExpired => ErrorClass::SessionExpired,
            Self::SignedOutHere => ErrorClass::SignedOutHere,
            Self::UserAgentMismatch => ErrorClass::UserAgentMismatch,
            Self::Challenge { .. } => ErrorClass::Challenge,
            Self::Checkpoint { .. } => ErrorClass::Checkpoint,
            Self::RateLimited => ErrorClass::RateLimited,
            Self::InCooldown { .. } => ErrorClass::InCooldown,
            Self::FeedbackRequired => ErrorClass::FeedbackRequired,
            Self::NotFound { .. } => ErrorClass::NotFound,
            Self::Unexpected { .. } => ErrorClass::Unexpected,
            Self::QueryRefused { .. } => ErrorClass::QueryRefused,
            Self::OffOrigin { .. } => ErrorClass::OffOrigin,
            Self::TooManyRedirects => ErrorClass::TooManyRedirects,
            Self::TooLarge { .. } => ErrorClass::TooLarge,
            Self::Decode(_) => ErrorClass::Decode,
            Self::Budget(_) => ErrorClass::Budget,
            Self::Browser(_) => ErrorClass::Browser,
            Self::Unreachable(_) => ErrorClass::Unreachable,
            Self::MutationNotFound { .. } => ErrorClass::MutationNotFound,
            Self::NoCsrfToken => ErrorClass::NoCsrfToken,
            Self::NotAllowed(_) => ErrorClass::NotAllowed,
            Self::PageNotReady(_) => ErrorClass::PageNotReady,
            Self::NoBrowser => ErrorClass::NoBrowser,
            Self::BrowserOnly { .. } => ErrorClass::BrowserOnly,
            Self::Canceled => ErrorClass::Canceled,
            Self::WaitTooLong { .. } => ErrorClass::WaitTooLong,
            Self::Network(_) => ErrorClass::Network,
            Self::Url(_) => ErrorClass::InvalidUrl,
        }
    }

    pub fn reaction(&self) -> Reaction {
        match self {
            Self::Network(e) if e.is_redirect() || e.is_builder() => Reaction::Abort,
            Self::Network(_) | Self::Unreachable(_) => Reaction::Retry,
            Self::Unexpected { status, .. } if *status >= 500 => Reaction::Retry,
            Self::RateLimited | Self::FeedbackRequired => Reaction::Cooldown,
            _ => Reaction::Abort,
        }
    }

    pub fn is_login_tolerable(&self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::Network(_) | Self::Unreachable(_)
        )
    }

    pub fn worth_a_second_route(&self) -> bool {
        matches!(self, Self::Unexpected { status, .. } if (400..500).contains(status))
    }

    pub fn query_not_served(&self) -> bool {
        match self {
            Self::QueryRefused { .. } => true,
            Self::Unexpected { status, .. } => {
                (200..300).contains(status) || (400..500).contains(status)
            }
            _ => false,
        }
    }

    pub(crate) fn is_push_back(&self) -> bool {
        matches!(
            self,
            Self::RateLimited
                | Self::FeedbackRequired
                | Self::Challenge { .. }
                | Self::Checkpoint { .. }
                | Self::InCooldown { .. }
        )
    }

    pub fn invalidates_session(&self) -> bool {
        matches!(
            self,
            Self::SessionExpired
                | Self::SignedOutHere
                | Self::UserAgentMismatch
                | Self::Challenge { .. }
                | Self::Checkpoint { .. }
        )
    }

    pub fn stops_a_batch(&self) -> bool {
        matches!(self, Self::Canceled | Self::WaitTooLong { .. })
            || self.is_push_back()
            || self.invalidates_session()
    }
}

#[derive(Debug, Default, Deserialize)]
struct ErrorBody {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    error_type: Option<String>,
    #[serde(default)]
    checkpoint_url: Option<String>,
    #[serde(default)]
    challenge: Option<ChallengeBody>,
    #[serde(default)]
    spam: Option<bool>,
    #[serde(default)]
    require_login: Option<bool>,
    #[serde(default)]
    errors: Option<Vec<GraphqlError>>,
}

impl ErrorBody {
    fn searchable(&self) -> String {
        let mut text = self.message.clone().unwrap_or_default();
        for error in self.errors.iter().flatten() {
            for part in [&error.message, &error.summary, &error.description]
                .into_iter()
                .flatten()
            {
                text.push(' ');
                text.push_str(part);
            }
        }
        text.to_ascii_lowercase()
    }
}

#[derive(Debug, Deserialize)]
struct GraphqlError {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    allow_user_retry: Option<bool>,
}

impl GraphqlError {
    fn not_worth_repeating(&self) -> bool {
        self.allow_user_retry == Some(false)
            || [&self.message, &self.summary, &self.description]
                .into_iter()
                .flatten()
                .any(|text| text.contains("invalid_variable_type"))
    }
}

#[derive(Debug, Deserialize)]
struct ChallengeBody {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    api_path: Option<String>,
}

pub fn declares_failure(body: &str) -> bool {
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        spam: Option<bool>,
        #[serde(default)]
        require_login: Option<bool>,
        #[serde(default)]
        errors: Option<Vec<IgnoredAny>>,
        #[serde(default)]
        data: Option<IgnoredAny>,
    }

    let Ok(envelope) = serde_json::from_str::<Envelope>(body) else {
        return false;
    };
    envelope.status.as_deref() == Some("fail")
        || envelope.spam == Some(true)
        || envelope.require_login == Some(true)
        || (envelope.errors.is_some_and(|errors| !errors.is_empty()) && envelope.data.is_none())
}

pub fn landed_on(target: &str) -> Option<IgError> {
    let path = target.split(['?', '#']).next().unwrap_or_default();
    if path == "/challenge" || path.starts_with("/challenge/") {
        return Some(IgError::Challenge {
            url: checked_url(target.to_string()),
        });
    }
    if path == "/accounts/login" || path.starts_with("/accounts/login/") {
        return Some(IgError::SessionExpired);
    }
    None
}

pub fn classify(status: u16, body: &str) -> IgError {
    let parsed: ErrorBody = serde_json::from_str(body).unwrap_or_default();
    let message = parsed.searchable();

    if parsed.require_login == Some(true) {
        return IgError::SessionExpired;
    }

    if parsed.spam == Some(true) {
        return IgError::RateLimited;
    }

    if message.contains("useragent mismatch") {
        return IgError::UserAgentMismatch;
    }
    if message.contains("login_required") {
        return IgError::SessionExpired;
    }
    if message.contains("checkpoint_required") {
        return IgError::Checkpoint {
            url: parsed.checkpoint_url.and_then(checked_url),
        };
    }
    if message.contains("challenge_required")
        || parsed.error_type.as_deref() == Some("checkpoint_challenge_required")
    {
        let url = parsed.challenge.as_ref().and_then(|c| {
            c.url
                .clone()
                .and_then(checked_url)
                .or_else(|| c.api_path.clone().and_then(checked_url))
        });
        return IgError::Challenge { url };
    }
    if message.contains("feedback_required") {
        return IgError::FeedbackRequired;
    }
    if message.contains("please wait a few minutes") || message.contains("wait a few minutes") {
        return IgError::RateLimited;
    }
    if (200..300).contains(&status)
        && parsed
            .errors
            .iter()
            .flatten()
            .any(GraphqlError::not_worth_repeating)
    {
        return IgError::QueryRefused {
            body: body_excerpt(body),
        };
    }

    match status {
        429 => IgError::RateLimited,
        401 | 403 => IgError::SessionExpired,
        404 => IgError::NotFound { what: None },
        _ => IgError::Unexpected {
            status,
            body: body_excerpt(body),
        },
    }
}

pub fn body_excerpt(body: &str) -> String {
    if body.trim_start().starts_with('<') {
        return "(an HTML page, not the API's JSON)".into();
    }
    snob_core::model::printable(&body.chars().take(300).collect::<String>())
}

const CHALLENGE_HOSTS: [&str; 3] = ["instagram.com", "www.instagram.com", "i.instagram.com"];

fn checked_url(value: String) -> Option<String> {
    let absolute = if value.starts_with("http") {
        value
    } else if value.starts_with('/') {
        format!("https://www.instagram.com{value}")
    } else {
        return None;
    };

    let parsed = url::Url::parse(&absolute).ok()?;
    let host = parsed.host_str()?;
    (parsed.scheme() == "https" && CHALLENGE_HOSTS.contains(&host)).then(|| parsed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_has_its_class() {
        use snob_core::telemetry::ErrorClass;
        let network = reqwest::Client::new()
            .get("http://[::1")
            .build()
            .expect_err("an address that does not parse");
        let every = [
            IgError::SessionExpired,
            IgError::SignedOutHere,
            IgError::UserAgentMismatch,
            IgError::Challenge { url: None },
            IgError::Checkpoint { url: None },
            IgError::RateLimited,
            IgError::InCooldown {
                until_ms: EpochMs::new(0),
            },
            IgError::FeedbackRequired,
            IgError::NotFound { what: None },
            IgError::Unexpected {
                status: 500,
                body: String::new(),
            },
            IgError::QueryRefused {
                body: String::new(),
            },
            IgError::OffOrigin { to: String::new() },
            IgError::TooManyRedirects,
            IgError::TooLarge { limit: 1 },
            IgError::Decode(String::new()),
            IgError::Budget(String::new()),
            IgError::Browser(String::new()),
            IgError::Unreachable(String::new()),
            IgError::MutationNotFound { name: "x" },
            IgError::NoCsrfToken,
            IgError::NotAllowed(String::new()),
            IgError::PageNotReady(String::new()),
            IgError::NoBrowser,
            IgError::BrowserOnly { what: "x" },
            IgError::Canceled,
            IgError::WaitTooLong {
                wait: std::time::Duration::ZERO,
                limit: std::time::Duration::ZERO,
            },
            IgError::Network(network),
            IgError::Url(url::Url::parse("no address").expect_err("not an address")),
        ];
        let mut classes: Vec<ErrorClass> = every.iter().map(IgError::class).collect();
        classes.extend([ErrorClass::Login, ErrorClass::Other]);
        classes.sort_by_key(|class| class.as_str());
        let mut all = ErrorClass::ALL.to_vec();
        all.sort_by_key(|class| class.as_str());
        assert_eq!(classes, all, "one class per error, and every class used");
    }

    #[test]
    fn a_challenge_hands_over_its_address() {
        let url = "https://www.instagram.com/challenge/123/abc/";
        for e in [
            IgError::Challenge {
                url: Some(url.into()),
            },
            IgError::Checkpoint {
                url: Some(url.into()),
            },
        ] {
            assert_eq!(e.challenge_url(), Some(url));
        }

        assert_eq!(IgError::SessionExpired.challenge_url(), None);
        assert_eq!(IgError::Challenge { url: None }.challenge_url(), None);
    }

    #[test]
    fn a_query_not_served_is_never_a_push_back_or_a_dead_session() {
        let gone = r#"{"errors":[{"message":"x","severity":"CRITICAL"}],"data":null}"#;
        assert!(classify(200, gone).query_not_served());
        assert!(classify(400, "bad").query_not_served());
        assert!(classify(200, REFUSED_QUERY).query_not_served());
        for (status, body) in [
            (429, ""),
            (401, ""),
            (404, ""),
            (500, ""),
            (200, r#"{"message":"feedback_required","status":"fail"}"#),
            (200, r#"{"message":"challenge_required","status":"fail"}"#),
            (200, r#"{"message":"login_required","status":"fail"}"#),
            (200, r#"{"status":"fail","spam":true}"#),
        ] {
            let error = classify(status, body);
            assert!(!error.query_not_served(), "{status} {body}: {error:?}");
        }
        assert!(!IgError::Unreachable("x".into()).query_not_served());
        assert!(!IgError::Decode("x".into()).query_not_served());
    }

    #[test]
    fn a_push_back_is_exactly_what_earns_a_cooldown() {
        assert!(matches!(push_back(429, ""), Some(IgError::RateLimited)));
        assert!(matches!(
            push_back(200, r#"{"status":"fail","spam":true}"#),
            Some(IgError::RateLimited)
        ));
        assert!(matches!(
            push_back(400, r#"{"message":"feedback_required"}"#),
            Some(IgError::FeedbackRequired)
        ));
        assert!(matches!(
            push_back(400, r#"{"message":"challenge_required"}"#),
            Some(IgError::Challenge { .. })
        ));
        assert!(push_back(200, r#"{"status":"ok"}"#).is_none());
        assert!(push_back(200, "<html>a page</html>").is_none());
        assert!(push_back(401, "").is_none());
        assert!(push_back(404, "").is_none());
        assert!(push_back(500, "").is_none());
        assert!(push_back(200, r#"{"require_login":true}"#).is_none());
    }

    #[test]
    fn a_text_server_error_from_the_proxy_is_not_a_push_back() {
        for body in ["", "<html>server error</html>"] {
            assert!(push_back(500, body).is_none(), "{body:?}");
            let e = classify(500, body);
            assert!(
                matches!(e, IgError::Unexpected { status: 500, .. }),
                "{e:?}"
            );
            assert!(cooldown_for(&e).is_none());
            assert!(!e.is_push_back());
        }
    }

    const REFUSED_QUERY: &str = r#"{"errors":[{"message":"invalid_variable_type: a variable has the wrong type",
        "severity":"CRITICAL","code":1000001,"is_silent":false,"is_transient":false,
        "is_not_critical":false,"requires_reauth":false,"allow_user_retry":false}],
        "extensions":{"is_final":true}}"#;

    #[test]
    fn a_graphql_error_that_says_not_to_retry_is_refused_and_not_repeated() {
        assert!(push_back(200, REFUSED_QUERY).is_none());
        let e = classify(200, REFUSED_QUERY);
        assert!(matches!(e, IgError::QueryRefused { .. }), "{e:?}");
        assert_eq!(e.reaction(), Reaction::Abort);
        assert!(!e.worth_a_second_route());

        let flag_only = r#"{"errors":[{"message":"x","allow_user_retry":false}]}"#;
        let class_only = r#"{"errors":[{"summary":"invalid_variable_type"}]}"#;
        for body in [flag_only, class_only] {
            assert!(
                matches!(classify(200, body), IgError::QueryRefused { .. }),
                "{body}"
            );
        }
        let blocked = r#"{"errors":[{"message":"feedback_required","allow_user_retry":false}]}"#;
        assert!(matches!(classify(200, blocked), IgError::FeedbackRequired));
        assert!(matches!(
            classify(200, r#"{"errors":[{"message":"x"}]}"#),
            IgError::Unexpected { status: 200, .. }
        ));
    }

    #[test]
    fn where_a_navigation_lands_is_an_answer() {
        assert!(matches!(
            landed_on("/challenge/action/AbC/"),
            Some(IgError::Challenge { url: Some(_) })
        ));
        assert!(cooldown_for(&landed_on("/challenge/").unwrap()).is_some());
        assert!(matches!(
            landed_on("/accounts/login/"),
            Some(IgError::SessionExpired)
        ));
        assert!(landed_on("/someone/").is_none());
        assert!(landed_on("/challenger/").is_none());
        assert!(landed_on("/challenges_x/?next=/").is_none());
        let Some(IgError::Challenge { url: Some(url) }) = landed_on("/challenge/x/?next=%2F")
        else {
            panic!("a challenge keeps its query");
        };
        assert!(url.ends_with("/challenge/x/?next=%2F"), "{url}");
    }

    #[test]
    fn an_expired_session() {
        let e = classify(403, r#"{"message":"login_required","status":"fail"}"#);
        assert!(matches!(e, IgError::SessionExpired));
        assert!(e.invalidates_session());
        assert!(!e.is_login_tolerable());
    }

    #[test]
    fn an_expired_session_with_the_extended_body() {
        let body = r#"{"message":"login_required","error_title":"You've Been Logged Out","error_body":"Please log back in.","logout_reason":8,"status":"fail"}"#;
        assert!(matches!(classify(403, body), IgError::SessionExpired));
    }

    #[test]
    fn a_mismatched_user_agent() {
        let e = classify(401, r#"{"message":"useragent mismatch","status":"fail"}"#);
        assert!(matches!(e, IgError::UserAgentMismatch));
        assert_eq!(e.reaction(), Reaction::Abort);
    }

    #[test]
    fn throttling_is_never_retried() {
        assert_eq!(IgError::RateLimited.reaction(), Reaction::Cooldown);
        assert!(IgError::RateLimited.is_login_tolerable());
    }

    #[test]
    fn server_errors_are_retried() {
        let e = IgError::Unexpected {
            status: 503,
            body: String::new(),
        };
        assert_eq!(e.reaction(), Reaction::Retry);
    }

    #[test]
    fn an_unreadable_response_is_not_retried() {
        assert_eq!(IgError::Decode("oops".into()).reaction(), Reaction::Abort);
    }

    #[test]
    fn a_dead_session_is_not_retried() {
        assert_eq!(IgError::SessionExpired.reaction(), Reaction::Abort);
        assert_eq!(IgError::Challenge { url: None }.reaction(), Reaction::Abort);
    }

    #[test]
    fn a_challenge_with_a_url() {
        let body = r#"{"message":"challenge_required","error_type":"checkpoint_challenge_required","challenge":{"api_path":"/challenge/424242/Ch4LLeNGe1/","url":"https://i.instagram.com/challenge/424242/Ch4LLeNGe1/","native_flow":true,"lock":true,"logout":false},"status":"fail"}"#;
        match classify(400, body) {
            IgError::Challenge { url } => {
                assert_eq!(
                    url.as_deref(),
                    Some("https://i.instagram.com/challenge/424242/Ch4LLeNGe1/")
                );
            }
            other => panic!("expected a challenge, got {other:?}"),
        }
    }

    #[test]
    fn a_checkpoint_with_a_relative_path_is_made_absolute() {
        let body = r#"{"message":"checkpoint_required","checkpoint_url":"/challenge/424242/Ch4LLeNGe2/","lock":false,"status":"fail"}"#;
        match classify(400, body) {
            IgError::Checkpoint { url } => {
                assert_eq!(
                    url.as_deref(),
                    Some("https://www.instagram.com/challenge/424242/Ch4LLeNGe2/")
                );
            }
            other => panic!("expected a checkpoint, got {other:?}"),
        }
    }

    #[test]
    fn an_invalid_cookie_is_not_mistaken_for_throttling() {
        let body = r#"{"message":"Please wait a few minutes before you try again.","require_login":true,"igweb_rollout":true,"status":"fail"}"#;
        let e = classify(401, body);
        assert!(
            matches!(e, IgError::SessionExpired),
            "it was classified as {e:?}"
        );
        assert!(e.invalidates_session());
    }

    #[test]
    fn an_account_named_fail_does_not_look_like_one() {
        let page = r#"{"users":[{"pk":1,"username":"fail","full_name":"fail"}],"status":"ok"}"#;
        assert!(!declares_failure(page));

        let quoted =
            r#"{"users":[{"pk":1,"username":"a","full_name":"say \"fail\" again"}],"status":"ok"}"#;
        assert!(!declares_failure(quoted));
    }

    #[test]
    fn a_declared_failure_is_recognized() {
        assert!(declares_failure(
            r#"{"message":"","spam":true,"status":"fail"}"#
        ));
        assert!(declares_failure(r#"{"status":"fail","message":"x"}"#));
    }

    #[test]
    fn throttling_without_the_status_field_is_still_a_failure() {
        assert!(declares_failure(r#"{"spam":true}"#));
        assert!(declares_failure(r#"{"require_login":true,"message":"x"}"#));

        assert!(!declares_failure(r#"{"spam":false,"status":"ok"}"#));
    }

    #[test]
    fn a_body_without_a_status_is_not_a_failure() {
        assert!(!declares_failure(r#"{"users":[]}"#));
        assert!(!declares_failure("<html>a firewall page</html>"));
        assert!(!declares_failure(""));
    }

    #[test]
    fn the_spam_flag_means_throttling() {
        let e = classify(400, r#"{"message":"","spam":true,"status":"fail"}"#);
        assert!(matches!(e, IgError::RateLimited));
    }

    #[test]
    fn wait_a_few_minutes_means_throttling() {
        let body =
            r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#;
        let e = classify(401, body);
        assert!(matches!(e, IgError::RateLimited));
        assert!(e.is_login_tolerable());
        assert!(!e.invalidates_session());
    }

    #[test]
    fn every_pushback_records_a_cooldown_of_its_own_size() {
        let length = |e: &IgError| cooldown_for(e).map(|(_, d)| d);

        let throttle = length(&IgError::RateLimited).unwrap();
        let block = length(&IgError::FeedbackRequired).unwrap();
        let challenge = length(&IgError::Challenge { url: None }).unwrap();
        let checkpoint = length(&IgError::Checkpoint { url: None }).unwrap();

        assert_eq!(challenge, checkpoint, "both mean the same thing");
        assert!(
            challenge < throttle,
            "waiting is not what clears a challenge"
        );
        assert!(throttle < block);

        assert_eq!(length(&IgError::SessionExpired), None);
        assert_eq!(length(&IgError::Decode("x".into())), None);
    }

    #[test]
    fn feedback_required_stops_the_run() {
        let e = classify(400, r#"{"message":"feedback_required","status":"fail"}"#);
        assert!(matches!(e, IgError::FeedbackRequired));
        assert_eq!(e.reaction(), Reaction::Cooldown);
    }

    #[test]
    fn a_429_means_throttling_even_with_no_body() {
        assert!(matches!(classify(429, ""), IgError::RateLimited));
    }

    #[test]
    fn a_body_that_is_not_json_does_not_blow_up() {
        let e = classify(500, "<html>internal error</html>");
        assert!(matches!(e, IgError::Unexpected { status: 500, .. }));
    }

    #[test]
    fn an_unexpected_body_is_truncated() {
        let long = "x".repeat(5000);
        match classify(500, &long) {
            IgError::Unexpected { body, .. } => assert!(body.chars().count() <= 300),
            other => panic!("expected Unexpected, got {other:?}"),
        }
    }

    #[test]
    fn a_404_means_the_thing_does_not_exist() {
        let e = classify(
            404,
            "<!DOCTYPE html><html><body>Page Not Found</body></html>",
        );
        assert!(matches!(e, IgError::NotFound { what: None }), "{e:?}");
        assert_eq!(e.reaction(), Reaction::Abort);
        let message = e.to_string();
        assert!(!message.contains("<html"), "{message}");
        assert!(message.contains("does not exist"), "{message}");
    }

    #[test]
    fn an_unexpected_html_body_is_named_rather_than_dumped() {
        match classify(500, "<!DOCTYPE html><html>a firewall page</html>") {
            IgError::Unexpected { body, .. } => {
                assert!(!body.contains('<'), "{body}");
                assert!(body.contains("HTML"), "{body}");
            }
            other => panic!("expected Unexpected, got {other:?}"),
        }
    }

    #[test]
    fn an_offered_challenge_url_cannot_carry_control_characters() {
        for hostile in [
            "/challenge/424242/Ch4LLeNGe1/\\u001b[2K\\u001b[A",
            "https://www.instagram.com\\u000a/challenge/x",
            "https://www.\\u0009instagram.com/challenge/x",
        ] {
            let body = format!(
                r#"{{"message":"challenge_required","challenge":{{"url":"{hostile}"}},"status":"fail"}}"#
            );
            let IgError::Challenge { url } = classify(400, &body) else {
                panic!("expected a challenge for {hostile:?}");
            };
            let Some(url) = url else { continue };
            assert!(
                !url.chars().any(|c| c.is_control()),
                "{url:?} was offered with control characters in it"
            );
            let message = IgError::Challenge { url: Some(url) }.to_string();
            assert!(
                !message.chars().any(|c| c.is_control()),
                "{message:?} reaches a terminal"
            );
        }
    }

    #[test]
    fn a_challenge_url_that_is_not_instagram_is_not_offered() {
        for elsewhere in [
            "https://evil.test/challenge/",
            "http://www.instagram.com/challenge/",
            "https://www.instagram.com.evil.test/challenge/",
            "https://evil.test/#www.instagram.com",
            "javascript:alert(1)",
        ] {
            let body = format!(
                r#"{{"message":"challenge_required","challenge":{{"url":"{elsewhere}"}},"status":"fail"}}"#
            );
            match classify(400, &body) {
                IgError::Challenge { url } => {
                    assert_eq!(url, None, "{elsewhere} should not have been offered")
                }
                other => panic!("expected a challenge, got {other:?}"),
            }
        }

        let message = IgError::Challenge { url: None }.to_string();
        assert!(message.contains("Open Instagram in a browser"), "{message}");
    }

    #[test]
    fn an_unexpected_body_cannot_drive_the_terminal() {
        let hostile = format!("{esc}[2K{esc}[A gone", esc = '\x1b');
        match classify(500, &hostile) {
            IgError::Unexpected { body, .. } => assert!(!body.contains('\x1b'), "{body:?}"),
            other => panic!("expected Unexpected, got {other:?}"),
        }
    }

    #[test]
    fn a_404_names_the_account_when_the_caller_knows_it() {
        let e = IgError::NotFound {
            what: Some("someone".into()),
        };
        assert_eq!(e.to_string(), "the account \"someone\" does not exist");
    }

    #[test]
    fn a_request_that_does_not_build_is_not_retried() {
        let unbuilt = reqwest::Client::new()
            .get("http://127.0.0.1:9/")
            .header("X-FB-LSD", "a token\nwith a line break")
            .build()
            .expect_err("a header value with a line break does not build");
        assert!(unbuilt.is_builder());
        assert_eq!(IgError::Network(unbuilt).reaction(), Reaction::Abort);
    }

    #[test]
    fn every_status_alone_is_classified_as_documented() {
        use snob_core::budget::RATE_LIMIT_COOLDOWN;
        use snob_core::telemetry::ErrorClass;

        let html = "<html><body>Forbidden</body></html>";
        for (status, body, class, reaction, cooldown, dead) in [
            (
                400,
                "",
                ErrorClass::Unexpected,
                Reaction::Abort,
                None,
                false,
            ),
            (
                401,
                "",
                ErrorClass::SessionExpired,
                Reaction::Abort,
                None,
                true,
            ),
            (
                403,
                "",
                ErrorClass::SessionExpired,
                Reaction::Abort,
                None,
                true,
            ),
            (
                403,
                html,
                ErrorClass::SessionExpired,
                Reaction::Abort,
                None,
                true,
            ),
            (404, "", ErrorClass::NotFound, Reaction::Abort, None, false),
            (
                429,
                "",
                ErrorClass::RateLimited,
                Reaction::Cooldown,
                Some(RATE_LIMIT_COOLDOWN),
                false,
            ),
            (
                500,
                "",
                ErrorClass::Unexpected,
                Reaction::Retry,
                None,
                false,
            ),
            (
                502,
                html,
                ErrorClass::Unexpected,
                Reaction::Retry,
                None,
                false,
            ),
            (
                503,
                "",
                ErrorClass::Unexpected,
                Reaction::Retry,
                None,
                false,
            ),
            (
                504,
                "",
                ErrorClass::Unexpected,
                Reaction::Retry,
                None,
                false,
            ),
        ] {
            let error = classify(status, body);
            assert_eq!(error.class(), class, "{status} {body}: {error:?}");
            assert_eq!(error.reaction(), reaction, "{status} {body}: {error:?}");
            assert_eq!(
                cooldown_for(&error).map(|(_, length)| length),
                cooldown,
                "{status} {body}: {error:?}"
            );
            assert_eq!(
                error.invalidates_session(),
                dead,
                "{status} {body}: {error:?}"
            );
        }
    }

    #[test]
    fn a_body_that_names_a_push_back_outranks_a_403() {
        use snob_core::telemetry::ErrorClass;

        for (body, class) in [
            (r#"{"status":"fail","spam":true}"#, ErrorClass::RateLimited),
            (
                r#"{"message":"feedback_required","status":"fail"}"#,
                ErrorClass::FeedbackRequired,
            ),
            (
                r#"{"message":"checkpoint_required","status":"fail"}"#,
                ErrorClass::Checkpoint,
            ),
            (
                r#"{"message":"challenge_required","status":"fail"}"#,
                ErrorClass::Challenge,
            ),
            (
                r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
                ErrorClass::RateLimited,
            ),
        ] {
            let error = classify(403, body);
            assert_eq!(error.class(), class, "403 {body}: {error:?}");
            assert!(cooldown_for(&error).is_some(), "403 {body}: {error:?}");
            assert!(push_back(403, body).is_some(), "403 {body}: {error:?}");
            assert_ne!(error.reaction(), Reaction::Retry, "403 {body}: {error:?}");
        }
    }

    #[test]
    fn no_status_alone_earns_a_retry_below_500_or_a_cooldown_but_429() {
        for status in 100..600 {
            let error = classify(status, "");
            assert_eq!(
                cooldown_for(&error).is_some(),
                status == 429,
                "{status}: {error:?}"
            );
            assert_eq!(
                error.reaction() == Reaction::Retry,
                status >= 500,
                "{status}: {error:?}"
            );
            assert_eq!(
                error.invalidates_session(),
                status == 401 || status == 403,
                "{status}: {error:?}"
            );
        }
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        #[test]
        fn classifying_any_status_and_body_never_panics(
            status in any::<u16>(),
            body in prop_oneof![
                any::<String>(),
                (any::<String>(), any::<String>(), any::<String>()).prop_map(
                    |(msg, url, title)| {
                        serde_json::json!({
                            "message": msg,
                            "status": "fail",
                            "challenge": { "url": url },
                            "feedback_title": title,
                        })
                        .to_string()
                    }
                ),
            ],
        ) {
            let _ = classify(status, &body);
        }
    }
}
