//! The home page, one read for every front: the stories tray of the
//! accounts the viewer follows (`api::media::StoriesTray`) and the home
//! feed's first page (`api::content::HomeFeed`), both read off the home
//! document (`snob_ig::client::IgClient::home`), loaded once a minute at
//! most whichever of the two asks.
//!
//! **Reading the tray marks nothing as seen**
//! (`crates/snob-core/tests/no_seen.rs`). **Neither asks consent**
//! (docs/instagram.md, "Consent"): what the viewer's own home page shows
//! is no one else's list.
//!
//! **The feed's next pages are not read**: the one call that reads them was
//! recorded on a build Instagram has since moved from (docs/instagram.md,
//! "Open questions").

use anyhow::Result;
use snob_core::Epoch;
use snob_core::doc::home as doc;
use snob_ig::error::IgError;
use snob_ig::model::home::{FeedPost, HomeFeed, TrayReel};

use crate::actions::posts::{Post, post_document};
use crate::session::app::Acting;

/// The stories tray, as the home page shows it.
pub async fn tray(app: &Acting) -> Result<doc::StoriesTray> {
    let page = app.client().home().await?;
    let tray = page
        .tray
        .ok_or_else(|| IgError::Decode("the home page held no stories tray".into()))?;
    Ok(tray_document(&tray))
}

/// The home feed's first page, as the home page shows it.
pub async fn feed(app: &Acting) -> Result<doc::HomeFeed> {
    let page = app.client().home().await?;
    let feed = page
        .feed
        .ok_or_else(|| IgError::Decode("the home page held no feed".into()))?;
    Ok(feed_document(&feed))
}

pub fn tray_document(tray: &[TrayReel]) -> doc::StoriesTray {
    doc::StoriesTray {
        reels: tray
            .iter()
            .enumerate()
            .map(|(index, reel)| {
                let user = reel.user.as_ref();
                doc::TrayReel {
                    number: index + 1,
                    pk: reel.id.to_string(),
                    username: user.and_then(|u| u.username.clone()),
                    all_seen: reel.all_seen(),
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
        more: feed.next.is_some(),
    }
}

fn feed_post(entry: &FeedPost, number: usize) -> doc::FeedPost {
    let owner = entry.media.owner().unwrap_or_default();
    let post = Post::from_media(&entry.media, owner);
    doc::FeedPost {
        post: post_document(&post, Some(number)),
        suggested: entry.suggested,
        following: entry.following,
    }
}

#[cfg(test)]
mod tests {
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
                {"id":"8","seen":9,"latest_reel_media":9}]"#,
        );
        let document = tray_document(&tray);
        assert_eq!(document.reels.len(), 2);
        let first = &document.reels[0];
        assert_eq!((first.number, first.pk.as_str()), (1, "7"));
        assert_eq!(first.username.as_deref(), Some("a"));
        assert!(!first.all_seen);
        assert_eq!(first.latest_at, Some(Epoch::new(9)));
        assert_eq!(first.expiring_at, Some(Epoch::new(99)));
        assert_eq!(first.picture.as_deref(), Some("https://cdn.test/a.jpg"));
        assert_eq!(first.close_friends, Some(true));
        let second = &document.reels[1];
        assert!(second.all_seen);
        assert_eq!(second.username, None);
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
        let first = &document.posts[0];
        assert_eq!(first.post.owner, "someone");
        assert_eq!(first.post.number, Some(1));
        assert_eq!(first.post.likes, Some(12));
        assert_eq!(first.post.url, "https://www.instagram.com/p/DAAAAAAAAA1/");
        assert_eq!(first.following, Some(true));
        assert!(!first.suggested);
    }
}
