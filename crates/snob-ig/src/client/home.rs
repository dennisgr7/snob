//! The home page: its stories tray and its feed's first page, read off the
//! home document the home tab holds (`model::home`, `page::Tab::Home`),
//! which is loaded again when the tab is elsewhere or its home document is
//! older than [`HOME_FRESH`].
//! **From the browser only**: the REST reads that answer the same without
//! one were never recorded.
//!
//! What is paid is one document, as a person opening the home page loads
//! it; what is read off it costs nothing. **Nothing marks anything seen**
//! (`model::home`).
//!
//! **A next page of the feed is the app's scroll** ([`IgClient::home_feed_page`]):
//! its query, after the cursor the page before handed out, from the home
//! page the tab holds, one read paced and counted as a grid's page is. Sent
//! only while the tab is on the home page: every page of 2026-12-17 went
//! from the document whose chain of cursors it continued, and whether a
//! cursor holds on another document is not recorded.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::allowlist::Operation;
use crate::error::IgError;
use crate::model::home::{self, HomeFeed, TrayReel};
use crate::web::{Ask, Home, Told};

use super::IgClient;
use super::ask::{Sent, answered, told_otherwise};

/// How old a home document may be and still be read instead of loading
/// another: the tray and the feed a front shows together are read off one
/// load, as the app shows both from one. Chosen, not measured; a longer
/// one only sends less.
pub const HOME_FRESH: Duration = Duration::from_secs(60);

/// What the home document preloads; `None` where it preloads nothing that
/// reads, and where it was not asked.
#[derive(Debug, Clone, Default)]
pub struct HomePage {
    pub tray: Option<Vec<TrayReel>>,
    pub feed: Option<HomeFeed>,
}

/// Which of the home document's preloads a read hands back: **the tray's
/// read never carries the feed's**, up to a hundred times its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomePart {
    Tray,
    /// The feed's first page.
    Posts,
}

impl IgClient {
    /// The home page's `part` as the tab holds it, loading `/` first unless
    /// the tab is on a home document younger than [`HOME_FRESH`].
    pub async fn home(&self, part: HomePart) -> Result<HomePage, IgError> {
        if !self.has_page() {
            return Err(IgError::BrowserOnly {
                what: "the stories tray and the home feed",
            });
        }
        let held = self.held_home(Some(part)).await?;
        if fresh(&held, now_ms()) {
            return read(&held);
        }
        self.load_home().await?;
        let loaded = self.held_home(Some(part)).await?;
        if loaded.path != "/" {
            return Err(told_otherwise("the home page"));
        }
        read(&loaded)
    }

    /// The home feed's page after `after`, a cursor the feed handed out, as
    /// the app asks it on a scroll. `None`, with nothing sent, when the tab
    /// is not on the home page: the cursor's chain is its document's. A
    /// cursor not of the feed's shape is refused, with nothing sent.
    pub async fn home_feed_page(&self, after: &str) -> Result<Option<HomeFeed>, IgError> {
        if !self.has_page() {
            return Err(IgError::BrowserOnly {
                what: "the home feed's pages",
            });
        }
        if !home::cursor_has_its_shape(after) {
            return Err(IgError::NotAllowed(
                "a page of the home feed after a cursor Instagram never handed out".into(),
            ));
        }
        if self.held_home(None).await?.path != "/" {
            return Ok(None);
        }
        let operation = Operation::HomeFeedPage;
        let ask = Ask::Query {
            operation,
            variables: crate::web::home_page_variables(after, None),
        };
        let endpoint = Sent::of(&ask);
        let Told::Answer(answer) = self.ask_page(ask, "/").await? else {
            return Err(told_otherwise("the home feed's page"));
        };
        let answer = answered(&endpoint, answer);
        let root = operation.root_field();
        let decoded: serde_json::Value = self.decode_query(&answer, root)?;
        let page = decoded
            .get("data")
            .and_then(|data| data.get(root))
            .and_then(home::feed_page)
            .ok_or_else(|| IgError::Decode("the home feed's page held no posts".into()))?;
        self.count_in_the_sitting().await?;
        Ok(Some(page))
    }

    /// The tab's home page, with `part` of its preloads.
    async fn held_home(&self, part: Option<HomePart>) -> Result<Home, IgError> {
        let ask = Ask::Home {
            tray: part == Some(HomePart::Tray),
            feed: part == Some(HomePart::Posts),
        };
        match self.ask_page(ask, "/").await? {
            Told::Home(home) => Ok(home),
            _ => Err(told_otherwise("the home page")),
        }
    }

    /// The home document, loaded as a person opening it loads it: one paid
    /// read.
    async fn load_home(&self) -> Result<(), IgError> {
        let ask = Ask::Document { path: "/".into() };
        let endpoint = Sent::of(&ask);
        let Told::Document { answer, .. } = self.ask_page(ask, "").await? else {
            return Err(told_otherwise("a document"));
        };
        let answer = answered(&endpoint, answer);
        if !answer.is_success() {
            return Err(self.refuse(&answer));
        }
        Ok(())
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// Whether `home` is a home document loaded less than [`HOME_FRESH`] before
/// `now`; one whose load time is unknown, or ahead of `now`, is not.
fn fresh(home: &Home, now: u64) -> bool {
    home.path == "/"
        && home
            .loaded_ms
            .is_some_and(|at| at <= now && now - at < HOME_FRESH.as_millis() as u64)
}

fn read(home: &Home) -> Result<HomePage, IgError> {
    if home.too_large {
        return Err(IgError::Decode(
            "the home page's preload was longer than snob's browser hands back".into(),
        ));
    }
    Ok(HomePage {
        tray: home.tray.as_deref().and_then(home::stories_tray),
        feed: home.feed.as_deref().and_then(home::home_feed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(path: &str, loaded_ms: Option<u64>) -> Home {
        Home {
            path: path.into(),
            loaded_ms,
            ..Home::default()
        }
    }

    #[test]
    fn only_a_young_home_document_is_read_as_it_is() {
        let now = 1_800_000_000_000;
        assert!(fresh(&held("/", Some(now - 59_000)), now));
        assert!(!fresh(&held("/", Some(now - 60_000)), now));
        assert!(!fresh(&held("/someone/", Some(now - 1_000)), now));
        assert!(!fresh(&held("/", None), now));
        assert!(!fresh(&held("/", Some(now + 1)), now));
    }

    #[test]
    fn what_the_document_holds_is_read_and_nothing_else() {
        let home = Home {
            tray: Some(crate::model::home::tests::TRAY.into()),
            feed: Some(crate::model::home::tests::FEED.into()),
            ..held("/", Some(1))
        };
        let page = read(&home).unwrap();
        assert_eq!(page.tray.map(|t| t.len()), Some(3));
        assert_eq!(page.feed.map(|f| f.posts.len()), Some(2));
        let empty = read(&held("/", Some(1))).unwrap();
        assert!(empty.tray.is_none() && empty.feed.is_none());
        let past = Home {
            too_large: true,
            ..held("/", Some(1))
        };
        assert!(read(&past).is_err());
    }
}
