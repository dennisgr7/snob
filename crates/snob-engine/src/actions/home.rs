//! The home page, one read for every front: the stories tray of the
//! accounts the viewer follows (`api::media::StoriesTray`) and the home
//! feed's first page (`api::content::HomeFeed`), both read off the home
//! document (`snob_ig::client::IgClient::home`), loaded once a minute at
//! most whichever of the two asks; and the feed's next pages, each after
//! the cursor the page before handed out
//! (`snob_ig::client::IgClient::home_feed_page`), as the home page asks
//! them while it is scrolled.
//!
//! **Reading the tray marks nothing as seen**
//! (`crates/snob-core/tests/no_seen.rs`). **Neither asks consent**
//! (docs/instagram.md, "Consent"): what the viewer's own home page shows
//! is no one else's list.
//!
//! **A next page is read from the home page snob's browser is on**: one it
//! has left since gives none, and the read is refused, saying to start again
//! from the first page. Whether a cursor holds on another home document is
//! not known (docs/instagram.md, "Open questions").

use anyhow::Result;
use snob_core::Epoch;
use snob_core::doc::home as doc;
use snob_core::model::{User, printable};
use snob_core::outcome::Outcome;
use snob_ig::client::HomePart;
use snob_ig::error::IgError;
use snob_ig::model::home::{FeedPost, HomeFeed, TrayReel};

use crate::actions::lists::rest_before_a_page_telling;
use crate::actions::posts::{Post, post_document};
use crate::foundations::exit::ExitError;
use crate::foundations::host::Wait;
use crate::session::app::Acting;
use crate::store::db::users;

/// The stories tray, as the home page shows it.
pub async fn tray(app: &Acting) -> Result<doc::StoriesTray> {
    let page = app.client().home(HomePart::Tray).await?;
    let tray = page
        .tray
        .ok_or_else(|| IgError::Decode("the home page held no stories tray".into()))?;
    let document = tray_document(&tray);
    // The names it holds, so reading one's stories next finds its pk here
    // instead of asking Instagram for it.
    for (reel, entry) in tray.iter().zip(&document.reels) {
        if let Some(name) = &entry.username
            && let Err(error) = users::upsert(app.db().conn(), &User::named(reel.id, name.as_str()))
        {
            tracing::debug!(%error, "a name of the tray was not stored");
        }
    }
    Ok(document)
}

/// The most pages of the feed one read reads: the first and nine after
/// it, as far as its owner scrolled in one go on the recording of
/// 2026-12-17 (nine pages, 4 to 51 seconds apart, before a reload).
pub const MOST_FEED_PAGES: u32 = 10;

/// The home feed as the home page shows it scrolled: `pages` pages from the
/// first, or from the one after `after`, up to [`MOST_FEED_PAGES`], fewer
/// when Instagram says nothing follows. Each next page is paced as every
/// page is, and counts toward the sitting.
pub async fn feed(app: &Acting, after: Option<&str>, pages: u32) -> Result<doc::HomeFeed> {
    let pages = checked_pages(pages)?;
    if let Some(after) = after
        && !snob_ig::model::home::cursor_has_its_shape(after)
    {
        return Err(ExitError::new(
            Outcome::Error,
            "that is not a cursor the feed hands out: give the next of a read before; \
             nothing was sent",
        )
        .into());
    }
    let client = app.client();
    let mut feed = match after {
        None => client
            .home(HomePart::Posts)
            .await?
            .feed
            .ok_or_else(|| IgError::Decode("the home page held no feed".into()))?,
        Some(after) => next_page(app, after).await?,
    };
    let mut read = 1;
    while read < pages {
        let Some(after) = feed.next.clone() else {
            break;
        };
        if app.cancel().is_canceled() {
            break;
        }
        let page = next_page(app, &after).await?;
        feed.posts.extend(page.posts);
        feed.ads += page.ads;
        feed.unread += page.unread;
        feed.next = page.next;
        read += 1;
    }
    Ok(doc::HomeFeed {
        pages: read as usize,
        ..feed_document(&feed)
    })
}

/// The page after `after`, once the rest the sitting owes is paid, told to
/// the front as a wait ([`Wait::Budget`]).
async fn next_page(app: &Acting, after: &str) -> Result<HomeFeed> {
    let progress = app.progress().clone();
    let stopped = rest_before_a_page_telling(app, "the home feed", |left| {
        progress.waiting(Wait::Budget, left);
    })
    .await?;
    if stopped {
        return Err(IgError::Canceled.into());
    }
    app.client().home_feed_page(after).await?.ok_or_else(|| {
        ExitError::new(
            Outcome::Error,
            "snob's browser has left the home page that cursor came from, and a next page \
             is read from it: read the feed again from its first page; nothing was sent",
        )
        .into()
    })
}

/// `pages`, or the refusal of a count a read does not take.
fn checked_pages(pages: u32) -> Result<u32> {
    if (1..=MOST_FEED_PAGES).contains(&pages) {
        return Ok(pages);
    }
    Err(ExitError::new(
        Outcome::Error,
        format!(
            "{pages} pages of the feed were asked for, and one read reads from 1 to \
             {MOST_FEED_PAGES}; nothing was sent"
        ),
    )
    .into())
}

pub fn tray_document(tray: &[TrayReel]) -> doc::StoriesTray {
    doc::StoriesTray {
        total: tray.len(),
        reels: tray
            .iter()
            .enumerate()
            .map(|(index, reel)| {
                let user = reel.user.as_ref();
                doc::TrayReel {
                    number: index + 1,
                    pk: reel.id.to_string(),
                    username: user
                        .and_then(|u| u.username.as_deref())
                        .map(printable)
                        .filter(|name| !name.trim().is_empty()),
                    all_seen: reel.all_seen(),
                    state: doc::SeenState::of(reel.all_seen()),
                    seen_at: reel.seen.filter(|at| *at > 0).map(Epoch::new),
                    latest_at: reel.latest_reel_media.map(Epoch::new),
                    expiring_at: reel.expiring_at.map(Epoch::new),
                    picture: user.and_then(|u| u.profile_pic_url.clone()),
                    close_friends: reel.has_besties_media,
                    muted: reel.muted,
                }
            })
            .collect(),
    }
}

/// The rings of `tray` in `state` whose username holds `name`, any case,
/// at most `limit` of them; each keeps its place in the tray (`number`).
pub fn kept(
    mut tray: doc::StoriesTray,
    state: Option<doc::SeenState>,
    name: Option<&str>,
    limit: Option<usize>,
) -> doc::StoriesTray {
    let name = name
        .map(|name| name.trim().trim_start_matches('@').to_lowercase())
        .filter(|name| !name.is_empty());
    tray.reels.retain(|reel| {
        state.is_none_or(|state| reel.state == state)
            && name.as_deref().is_none_or(|name| {
                reel.username
                    .as_deref()
                    .is_some_and(|username| username.to_lowercase().contains(name))
            })
    });
    if let Some(limit) = limit {
        tray.reels.truncate(limit);
    }
    tray
}

/// `feed` without Instagram's suggestions, counted; each post keeps its
/// place in the pages read (`number`).
pub fn without_suggestions(feed: &mut doc::HomeFeed) {
    let before = feed.posts.len();
    feed.posts.retain(|entry| !entry.suggested);
    feed.suggested_left_out += before - feed.posts.len();
}

pub fn feed_document(feed: &HomeFeed) -> doc::HomeFeed {
    doc::HomeFeed {
        posts: feed
            .posts
            .iter()
            .enumerate()
            .map(|(index, entry)| feed_post(entry, index + 1))
            .collect(),
        ads: feed.ads,
        unread: feed.unread,
        suggested_left_out: 0,
        more: feed.next.is_some(),
        pages: 1,
        next: feed.next.clone(),
    }
}

fn feed_post(entry: &FeedPost, number: usize) -> doc::FeedPost {
    let owner = entry.media.owner().unwrap_or_default();
    let post = Post::from_media(&entry.media, owner);
    doc::FeedPost {
        post: post_document(&post, Some(number)),
        suggested: entry.suggested,
        following: entry.following,
        liked: entry.has_liked,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn tray_of(json: &str) -> Vec<TrayReel> {
        snob_ig::model::home::stories_tray(&format!(
            r#""xdt_api__v1__feed__reels_tray":{{"tray":{json}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn the_tray_is_numbered_in_its_order() {
        let tray = tray_of(
            r#"[{"id":"7","seen":0,"latest_reel_media":9,"expiring_at":99,"has_besties_media":true,
                 "muted":false,"user":{"username":"a","profile_pic_url":"https://cdn.test/a.jpg"}},
                {"id":"8","seen":9,"latest_reel_media":9},
                {"id":"9","seen":0,"latest_reel_media":9,"user":{"username":" \u200b"}},
                {"id":"10","seen":0,"latest_reel_media":9,"user":{"username":"b\u001b[2Jc"}}]"#,
        );
        let document = tray_document(&tray);
        assert_eq!(document.reels.len(), 4);
        assert_eq!(
            document.reels[2].username, None,
            "a name with nothing to print"
        );
        assert_eq!(document.reels[3].username.as_deref(), Some("b[2Jc"));
        let first = &document.reels[0];
        assert_eq!((first.number, first.pk.as_str()), (1, "7"));
        assert_eq!(first.username.as_deref(), Some("a"));
        assert!(!first.all_seen);
        assert_eq!((first.state, first.seen_at), (doc::SeenState::Unseen, None));
        assert_eq!(first.latest_at, Some(Epoch::new(9)));
        assert_eq!(first.expiring_at, Some(Epoch::new(99)));
        assert_eq!(first.picture.as_deref(), Some("https://cdn.test/a.jpg"));
        assert_eq!(first.close_friends, Some(true));
        let second = &document.reels[1];
        assert!(second.all_seen);
        assert_eq!(
            (second.state, second.seen_at),
            (doc::SeenState::Seen, Some(Epoch::new(9)))
        );
        assert_eq!(second.username, None);
    }

    #[test]
    fn a_tray_is_kept_to_a_state_a_name_and_a_limit_each_ring_in_its_place() {
        let tray = tray_document(&tray_of(
            r#"[{"id":"1","seen":0,"latest_reel_media":9,"user":{"username":"Alice"}},
                {"id":"2","seen":9,"latest_reel_media":9,"user":{"username":"malik"}},
                {"id":"3","seen":0,"latest_reel_media":9},
                {"id":"4","seen":3,"latest_reel_media":9,"user":{"username":"bob"}}]"#,
        ));
        let numbers = |kept: doc::StoriesTray| -> Vec<usize> {
            assert_eq!(kept.total, 4);
            kept.reels.iter().map(|reel| reel.number).collect()
        };
        let unseen = Some(doc::SeenState::Unseen);
        assert_eq!(numbers(kept(tray.clone(), None, None, None)), [1, 2, 3, 4]);
        assert_eq!(numbers(kept(tray.clone(), unseen, None, None)), [1, 3, 4]);
        let seen = Some(doc::SeenState::Seen);
        assert_eq!(numbers(kept(tray.clone(), seen, None, None)), [2]);
        assert_eq!(
            numbers(kept(tray.clone(), None, Some(" @ALI"), None)),
            [1, 2]
        );
        assert_eq!(numbers(kept(tray.clone(), unseen, Some("ali"), None)), [1]);
        assert_eq!(numbers(kept(tray.clone(), unseen, None, Some(2))), [1, 3]);
        assert_eq!(numbers(kept(tray.clone(), None, Some(" "), Some(1))), [1]);
        assert!(numbers(kept(tray, None, Some("nobody"), None)).is_empty());
    }

    #[test]
    fn a_feed_without_suggestions_counts_them_each_post_in_its_place() {
        let mut feed = doc::home_feed();
        without_suggestions(&mut feed);
        assert_eq!(feed.suggested_left_out, 1);
        let numbers: Vec<_> = feed.posts.iter().map(|p| p.post.number).collect();
        assert_eq!(numbers, [Some(1)]);
    }

    #[test]
    fn a_feed_post_is_written_as_every_post_is() {
        let feed = snob_ig::model::home::home_feed(
            r#""xdt_api__v1__feed__timeline__connection":{"edges":[
                {"node":{"media":{"pk":"3800000000000000001","code":"DAAAAAAAAA1","media_type":1,
                  "taken_at":1795290000,"like_count":12,"caption":{"text":"hi"},
                  "user":{"pk":"1000000001","username":"someone","friendship_status":{"following":true}}}}},
                {"node":{"ad":{"ad_id":"1"}}}],
               "page_info":{"has_next_page":true,"end_cursor":"KCEA"}}"#,
        )
        .unwrap();
        let document = feed_document(&feed);
        assert_eq!((document.ads, document.unread, document.more), (1, 0, true));
        assert_eq!(document.next.as_deref(), Some("KCEA"));
        let first = &document.posts[0];
        assert_eq!(first.post.owner, "someone");
        assert_eq!(first.post.number, Some(1));
        assert_eq!(first.post.likes, Some(12));
        assert_eq!(first.post.url, "https://www.instagram.com/p/DAAAAAAAAA1/");
        assert_eq!(first.following, Some(true));
        assert!(!first.suggested);
    }

    /// A viewer signed in to `world`, its requests from a tab of the fake.
    #[cfg(feature = "testing")]
    pub(crate) async fn on_the_fake(
        world: &snob_fake_ig::world::World,
    ) -> (
        Acting,
        std::sync::Arc<snob_fake_ig::tab::TestTab>,
        wiremock::MockServer,
    ) {
        on_the_fake_paid(world, snob_ig::pace::Pacer::unlimited()).await
    }

    /// As [`on_the_fake`], paid with `pacer`.
    #[cfg(feature = "testing")]
    pub(crate) async fn on_the_fake_paid(
        world: &snob_fake_ig::world::World,
        pacer: snob_ig::pace::Pacer,
    ) -> (
        Acting,
        std::sync::Arc<snob_fake_ig::tab::TestTab>,
        wiremock::MockServer,
    ) {
        use snob_core::session::{Session, SessionOrigin};
        use snob_fake_ig::world::ME;
        use std::sync::Arc;

        let server = world.serve_web().await;
        let session = Session::from_sessionid(
            &format!("{ME}%3Afeed%3A20"),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/138.0.0.0 Safari/537.36",
            SessionOrigin::Paste,
        )
        .unwrap();
        let tab = Arc::new(snob_fake_ig::tab::TestTab::new(world, &session));
        let client = snob_ig::client::IgClient::new(session, pacer)
            .unwrap()
            .with_base_url(server.uri().parse().unwrap())
            .with_page(tab.clone());
        let app = Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            crate::session::app::Viewer {
                pk: snob_core::Pk::new(ME),
                username: Some("me".into()),
            },
        );
        (app, tab, server)
    }

    /// Against the fake: the tray's names are kept, so a read of one's
    /// stories by name finds its pk without asking for it.
    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn the_trays_names_are_kept_with_their_pks() {
        let world = snob_fake_ig::world::World::new();
        let (app, _, _server) = on_the_fake(&world).await;
        let read = tray(&app).await.unwrap();
        let named: Vec<_> = read
            .reels
            .iter()
            .filter_map(|reel| Some((reel.username.as_deref()?, reel.pk.parse().ok()?)))
            .collect();
        assert!(!named.is_empty(), "{read:?}");
        for (name, pk) in named {
            let kept = users::pk_named(app.db().conn(), name).unwrap();
            assert_eq!(kept, Some(snob_core::Pk::new(pk)), "{name}");
        }
    }

    /// Against the fake: pages read on from the first, then from a cursor
    /// handed out, to the feed's end; and on from the same home document
    /// after a profile was loaded, which the account's tab loads, not the
    /// home tab.
    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn the_feed_reads_on_page_by_page_from_where_it_came() {
        use snob_fake_ig::world::{self as ig, FEED_PAGES, World};
        use snob_ig::client::page::Page;
        use snob_ig::web::{Ask, Call};

        let world = World::new();
        world.person(ig::FIRST_USER + 1, |p| p.posts = 12);
        let (app, tab, server) = on_the_fake(&world).await;

        let two = feed(&app, None, 2).await.unwrap();
        assert_eq!((two.pages, two.posts.len(), two.ads), (2, 6, 2));
        let numbers: Vec<_> = two.posts.iter().filter_map(|p| p.post.number).collect();
        assert_eq!(numbers, (1..=6).collect::<Vec<_>>());
        assert!(two.more);
        let after = two.next.clone().unwrap();

        let rest = feed(&app, Some(&after), MOST_FEED_PAGES).await.unwrap();
        assert_eq!(rest.pages + 2, FEED_PAGES, "the pages after the two read");
        assert!(!rest.more && rest.next.is_none());
        let first_of_rest = &rest.posts[0].post.code;
        assert!(two.posts.iter().all(|p| &p.post.code != first_of_rest));

        let wrong = feed(&app, Some("not a cursor"), 1).await.unwrap_err();
        assert!(wrong.to_string().contains("nothing was sent"), "{wrong:#}");

        let away = Call {
            ask: Ask::Document {
                path: "/someone/".into(),
            },
            origin: server.uri(),
            referrer: "/".into(),
            claim: "0".into(),
            cap: 4 << 20,
            timeout_ms: 20_000,
        };
        // A profile loaded on the account's tab leaves the home tab where
        // it was: the feed reads on from the same document, loading none.
        tab.ask(away).await.unwrap();
        let loads = tab.loads();
        let on = feed(&app, Some(&after), 1).await.unwrap();
        assert_eq!(on.pages, 1);
        assert_eq!(tab.loads(), loads, "no document loaded for the page");
        assert_eq!(
            tab.path_of(snob_ig::client::page::Tab::Account).as_deref(),
            Some("/someone/")
        );
        let audit = world.audit(&server, &[]).await;
        assert!(audit.is_empty(), "{audit:?}");
    }

    #[test]
    fn a_count_of_pages_outside_a_read_is_refused() {
        assert_eq!(checked_pages(1).unwrap(), 1);
        assert_eq!(checked_pages(MOST_FEED_PAGES).unwrap(), MOST_FEED_PAGES);
        for wrong in [0, MOST_FEED_PAGES + 1] {
            let refused = checked_pages(wrong).unwrap_err().to_string();
            assert!(refused.contains("nothing was sent"), "{refused}");
        }
    }
}
