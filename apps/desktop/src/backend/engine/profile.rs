//! Profiles, highlights, post tabs, profile pictures and known accounts on
//! the engine.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use snob_core::{Epoch, Pk};
use snob_engine::actions::posts::{After, Grid};
use snob_engine::platform::log;
use snob_engine::platform::system::sync::lock;
use snob_engine::runtime::CancelToken;
use snob_engine::runtime::app::App;
use snob_engine::runtime::cache::Drawing;
use tokio::sync::{mpsc, watch};

use super::{Engine, acting_as, in_use, opened_as, unread};
use crate::backend::{
    Account, Answer, Cursor, Highlight, MOST_PICTURES, Profile, ProfileBackend, Tile, TileKind,
    Tiles, Unread,
};
use crate::state::flow::Named;
use crate::state::profile::Tab;

/// Where an account's largest picture is (`snob_engine::profile::picture`).
#[derive(Clone)]
pub(super) struct Largest {
    username: String,
    fallback: Option<String>,
    full_size: Option<String>,
}

/// How many cursors are held for the views at most: a tab of each profile
/// page the way back can still show, and more. Past it the oldest goes, and
/// its tab reads no further.
const MOST_CURSORS: usize = 64;

/// How many known accounts one call answers at most, whatever is asked.
const MOST_KNOWN: usize = 50;

/// Whose tab a cursor reads on: the account in use it was handed out to,
/// and the profile and tab it is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Whose {
    viewer: Pk,
    pk: Pk,
    tab: Tab,
}

/// Where each tab handed to a view reads on (the engine's [`After`]), by
/// the id its [`Cursor`] carries, with whose tab it is.
pub(super) struct Cursors<T = After> {
    made: u64,
    /// Moved on by [`Self::let_go`]: what a page read before it found is
    /// neither put back nor handed out.
    era: u64,
    held: BTreeMap<u64, (Whose, T)>,
}

impl<T> Default for Cursors<T> {
    fn default() -> Self {
        Self {
            made: 0,
            era: 0,
            held: BTreeMap::new(),
        }
    }
}

impl<T> Cursors<T> {
    /// Keeps `at` for `whose` tab under an id no cursor had, unless the
    /// cursors were let go of since `era`.
    fn hand_out(&mut self, era: u64, whose: Whose, at: T) -> Option<Cursor> {
        if era != self.era {
            return None;
        }
        self.made += 1;
        self.held.insert(self.made, (whose, at));
        while self.held.len() > MOST_CURSORS {
            self.held.pop_first();
        }
        Some(Cursor(self.made))
    }

    /// What `cursor` stands for, taken out while its page is read, and the
    /// era it was taken in: none when it is not held, or not `whose` tab
    /// (another account's in use included), which leaves it held.
    fn take(&mut self, cursor: Cursor, whose: Whose) -> Option<(T, u64)> {
        match self.held.get(&cursor.0) {
            Some((of, _)) if *of == whose => {
                let (_, at) = self.held.remove(&cursor.0)?;
                Some((at, self.era))
            }
            _ => None,
        }
    }

    /// Puts `at` back under `cursor`, as its page left it, unless the
    /// cursors were let go of since it was taken in `era`.
    fn put_back(&mut self, era: u64, cursor: Cursor, whose: Whose, at: T) {
        if era == self.era {
            self.held.insert(cursor.0, (whose, at));
        }
    }

    /// Forgets every cursor, and what a page being read would hand back:
    /// **a browser released or another account's may never have been
    /// navigated to the tab**, nor see what the account that was handed
    /// it saw.
    pub(super) fn let_go(&mut self) {
        self.held.clear();
        self.era += 1;
    }
}

/// What a tab's post is, for its tile, as the cache keeps it
/// (`snob_engine::runtime::cache::kept_post`) whether it was read now or before.
fn tile_of(post: snob_engine::runtime::cache::KeptPost, thumb: Option<PathBuf>) -> Tile {
    use snob_engine::runtime::cache::KeptKind;
    Tile {
        code: post.code,
        kind: match post.kind {
            Some(KeptKind::Photo) | None => TileKind::Photo,
            Some(KeptKind::Video) => TileKind::Video,
            Some(KeptKind::Reel) => TileKind::Reel,
            Some(KeptKind::Carousel(items)) => TileKind::Carousel(items),
        },
        thumb,
        caption: post.caption,
        owner: post.owner,
        taken_at: post.taken_at,
        likes: post.likes,
        comments: post.comments,
        pinned: post.pinned,
        ai_label: post.ai_label,
    }
}

/// The tab of a profile's page `tab` is read as.
fn profile_tab(tab: Tab) -> Option<snob_engine::runtime::ig::ProfileTab> {
    use snob_engine::runtime::ig::ProfileTab;
    match tab {
        Tab::Posts => None,
        Tab::Reposts => Some(ProfileTab::Reposts),
        Tab::Tagged => Some(ProfileTab::Tagged),
    }
}

/// The tiles of the posts a page of `grid` read, their small pictures on
/// disk: one already kept is not downloaded again.
async fn tiles_of(app: &App, grid: &Grid) -> Vec<Tile> {
    let keeper = app.cache();
    let mut tiles = Vec::with_capacity(grid.posts.len());
    for post in &grid.posts {
        let address = post.items.first().and_then(|item| item.thumb.as_deref());
        let thumb = match (&keeper, address) {
            (Some(keeper), Some(address)) => {
                keeper.fetch_thumb(app.client(), &post.code, address).await
            }
            _ => None,
        };
        tiles.push(tile_of(snob_engine::runtime::cache::kept_post(post), thumb));
    }
    tiles
}

/// When a rest of `left` that begins now ends, to the second after.
fn rest_ends(left: std::time::Duration) -> Epoch {
    let seconds = left
        .as_secs()
        .saturating_add(u64::from(left.subsec_nanos() > 0));
    let now = snob_core::clock::now().get();
    Epoch::new(now.saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX)))
}

impl ProfileBackend for Engine {
    fn profile_kept(&self, who: Named, viewer: Pk) -> Answer<Option<Profile>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let shown = snob_engine::runtime::cache::shown(&paths, viewer, who.pk)?;
            Some(Profile {
                named: Named {
                    pk: who.pk,
                    username: shown.username.or(who.username),
                },
                full_name: shown.full_name,
                biography: shown.biography,
                external_url: shown.external_url,
                category: shown.category,
                is_private: shown.is_private.unwrap_or(false),
                is_verified: shown.is_verified.unwrap_or(false),
                followers: shown.followers,
                following: shown.following,
                posts: shown.posts,
                story_up: false,
                picture: snob_engine::runtime::cache::picture(&paths, viewer, who.pk),
                highlights: snob_engine::runtime::cache::tray(&paths, viewer, who.pk)
                    .map(|tray| {
                        tray.highlights
                            .into_iter()
                            .map(|highlight| Highlight {
                                cover: snob_engine::runtime::cache::drawing(
                                    &paths,
                                    viewer,
                                    Drawing::Cover,
                                    &highlight.id,
                                ),
                                id: highlight.id,
                                title: highlight.title.unwrap_or_default(),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                visible: None,
                you_follow: shown.you_follow,
                follows_you: shown.follows_you,
                read: false,
            })
        })
    }

    fn profile(&self, who: Named, viewer: Pk) -> Answer<Result<Profile, Unread>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let engine = self.engine().clone();
        let addresses = Arc::clone(&self.addresses);
        self.runtime.run(move || async move {
            use snob_engine::actions::profile::{MutualPolicy, Visibility};
            use snob_engine::api::{self, Call, Who};
            let viewer = acting_as(&paths, viewer).ok_or(Unread::NoSession)?;
            let username = who.username.clone().ok_or(Unread::Nobody)?;
            // `snob profile`'s own read, less the stories, of the account
            // whose pk the page already holds.
            let request = api::content::profile::Request {
                target: Some(username),
                mutual: MutualPolicy::Defer,
                stories: false,
                known: Some(who.pk),
            };
            let read = engine
                .run::<api::content::Profile>(Call::quiet(Who::Pk(viewer)), request)
                .await
                .map_err(|failure| unread(&paths, viewer, failure.error()))?
                .profile;
            // The pictures the page draws come from the CDN through the
            // account's tab, as every picture of a view does.
            let (_, app) = opened_as(&paths, &secrets, viewer, None, None)?;
            // The default avatar is no picture to fetch large, as `snob pfp`
            // says of it.
            if !read.pfp_anonymous {
                lock(&addresses).insert(
                    read.pk,
                    Largest {
                        username: read.username.clone(),
                        fallback: read.pfp_url.clone(),
                        full_size: read.pfp_full_size.clone(),
                    },
                );
            }
            let keeper = app.cache();
            let picture = match snob_engine::runtime::cache::picture(&paths, viewer, read.pk) {
                Some(kept) => Some(kept),
                None if read.pfp_anonymous => None,
                None => match (&keeper, read.pfp_small.as_deref()) {
                    (Some(keeper), Some(address)) => {
                        keeper.fetch_picture(app.client(), read.pk, address).await
                    }
                    _ => None,
                },
            };
            let visible = matches!(read.highlights, Visibility::Shown(_));
            let mut highlights = Vec::new();
            if let Visibility::Shown(tray) = read.highlights {
                for highlight in tray {
                    let cover = match (&keeper, highlight.cover.as_deref()) {
                        (Some(keeper), Some(address)) => {
                            keeper
                                .fetch_drawing(app.client(), Drawing::Cover, &highlight.id, address)
                                .await
                        }
                        _ => None,
                    };
                    highlights.push(Highlight {
                        id: highlight.id,
                        title: highlight.title,
                        cover,
                    });
                }
            }
            Ok(Profile {
                named: Named {
                    pk: read.pk,
                    username: Some(read.username).filter(|name| !name.is_empty()),
                },
                full_name: read.full_name,
                biography: read.biography,
                external_url: read.external_url,
                category: read.category,
                is_private: read.is_private,
                is_verified: read.is_verified,
                followers: read.followers,
                following: read.following,
                posts: read.posts,
                story_up: read.story_up,
                picture,
                highlights,
                visible: Some(visible),
                you_follow: read.relation.map(|relation| relation.you_follow),
                follows_you: read.relation.map(|relation| relation.follows_you),
                read: true,
            })
        })
    }

    fn tiles(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Result<Tiles, Unread>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let held = Arc::clone(&self.cursors);
        let era = lock(&held).era;
        self.runtime.run(move || async move {
            let (viewer, app) = opened_as(&paths, &secrets, viewer, None, None)?;
            let username = who.username.clone().ok_or(Unread::Nobody)?;
            let grid =
                snob_engine::actions::posts::first_page(&app, &username, who.pk, profile_tab(tab))
                    .await
                    .map_err(|e| unread(&paths, viewer, &e))?;
            let tiles = tiles_of(&app, &grid).await;
            let whose = Whose {
                viewer,
                pk: who.pk,
                tab,
            };
            let next = grid
                .after()
                .and_then(|after| lock(&held).hand_out(era, whose, after));
            Ok(Tiles {
                tiles,
                more: grid.next.is_some(),
                next,
            })
        })
    }

    fn tiles_kept(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Option<Tiles>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let grid = snob_engine::runtime::cache::grid(&paths, viewer, who.pk, profile_tab(tab))?;
            let tiles = grid
                .posts
                .into_iter()
                .map(|post| {
                    let thumb = snob_engine::runtime::cache::drawing(
                        &paths,
                        viewer,
                        Drawing::Thumb,
                        &post.code,
                    );
                    tile_of(post, thumb)
                })
                .collect();
            Some(Tiles {
                tiles,
                more: grid.more,
                next: None,
            })
        })
    }

    fn more_tiles(
        &self,
        who: Named,
        tab: Tab,
        after: Cursor,
        viewer: Pk,
        resting: watch::Sender<Option<Epoch>>,
        stop: CancelToken,
    ) -> Answer<Result<Tiles, Unread>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let held = Arc::clone(&self.cursors);
        self.runtime.run(move || async move {
            let whose = Whose {
                viewer,
                pk: who.pk,
                tab,
            };
            let Some((mut at, era)) = lock(&held).take(after, whose) else {
                // Spent by the page it led to, let go of, being read, or
                // handed to another account than the one in use: nothing
                // is sent from it, and no failure is told.
                tracing::debug!("a page was asked from a cursor not held for it");
                return Err(Unread::Failed(String::new()));
            };
            let (viewer, app) = match opened_as(&paths, &secrets, viewer, Some(stop.clone()), None)
            {
                Ok(opened) => opened,
                Err(why) => {
                    lock(&held).put_back(era, after, whose, at);
                    return Err(why);
                }
            };
            // **The cursor as the page left it**, a navigation to the tab
            // already sent included, whether the page came or not.
            let read = snob_engine::actions::posts::page_after(&app, &mut at, |left| {
                resting.send_replace(Some(rest_ends(left)));
            })
            .await;
            resting.send_replace(None);
            match read {
                Ok((grid, next)) => {
                    let tiles = tiles_of(&app, &grid).await;
                    let next = next.and_then(|next| lock(&held).hand_out(era, whose, next));
                    Ok(Tiles {
                        tiles,
                        more: grid.next.is_some(),
                        next,
                    })
                }
                Err(e) => {
                    lock(&held).put_back(era, after, whose, at);
                    if stop.is_canceled() {
                        return Err(Unread::Failed(String::new()));
                    }
                    Err(unread(&paths, viewer, &e))
                }
            }
        })
    }

    fn known_accounts(&self, typed: String, limit: usize) -> Answer<Vec<Account>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let Some(viewer) = in_use(&paths) else {
                return Vec::new();
            };
            let known = match snob_engine::runtime::cache::known_named(
                &paths,
                viewer,
                &typed,
                limit.min(MOST_KNOWN),
            ) {
                Ok(known) => known,
                Err(e) => {
                    log::failed(&e.context("the accounts known could not be read"));
                    return Vec::new();
                }
            };
            known
                .into_iter()
                .map(|known| {
                    let kept_at = known
                        .picture
                        .as_ref()
                        .and_then(|picture| std::fs::metadata(picture).ok())
                        .and_then(|file| file.modified().ok());
                    Account {
                        named: Named {
                            pk: known.pk,
                            username: Some(known.username).filter(|name| !name.is_empty()),
                        },
                        full_name: known.full_name,
                        biography: None,
                        picture: known.picture,
                        picture_kept_at: kept_at,
                        active: known.pk == viewer,
                    }
                })
                .collect()
        })
    }

    fn pictures(
        &self,
        wanted: Vec<(Pk, String)>,
        viewer: Pk,
        came: mpsc::UnboundedSender<(Pk, PathBuf, bool)>,
        stop: CancelToken,
    ) -> Answer<()> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        self.runtime.run(move || async move {
            let Some(viewer) = acting_as(&paths, viewer) else {
                return;
            };
            snob_engine::runtime::cache::fetch_avatars_batch(
                &paths,
                &secrets,
                viewer,
                wanted,
                came,
                stop,
                MOST_PICTURES,
            )
            .await;
        })
    }

    fn full_picture(&self, who: Named, viewer: Pk) -> Answer<Option<PathBuf>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let largest = lock(&self.addresses).get(&who.pk).cloned();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let key = who.pk.to_string();
            if let Some(kept) =
                snob_engine::runtime::cache::drawing(&paths, viewer, Drawing::Largest, &key)
            {
                return Some(kept);
            }
            let small = || snob_engine::runtime::cache::picture(&paths, viewer, who.pk);
            let Some(largest) = largest else {
                return small();
            };
            let (_, app) = opened_as(&paths, &secrets, viewer, None, None).ok()?;
            // `snob pfp`'s own choice of picture.
            let picture = snob_engine::actions::profile::picture(
                app.client(),
                who.pk,
                &largest.username,
                largest.fallback,
                largest.full_size,
            )
            .await;
            let kept = match (picture, app.cache()) {
                (Ok(picture), Some(keeper)) => {
                    keeper.drawing(Drawing::Largest, &key, &picture.bytes)
                }
                (Ok(_), None) => None,
                // Not the error's own words: they can hold the address.
                (Err(_), _) => {
                    tracing::debug!("the largest picture was not fetched");
                    None
                }
            };
            kept.or_else(small)
        })
    }

    fn picture_bytes(&self, who: Named, viewer: Pk) -> Answer<Option<Vec<u8>>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            std::fs::read(snob_engine::runtime::cache::largest(
                &paths, viewer, who.pk,
            )?)
            .ok()
        })
    }

    fn save_picture(&self, who: Named, viewer: Pk, folder: PathBuf) -> Answer<Option<PathBuf>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let stem = who.username.as_deref().unwrap_or("picture");
            match snob_engine::runtime::cache::save_cached_picture(
                &paths, viewer, who.pk, stem, &folder,
            ) {
                Ok(saved) => saved,
                Err(e) => {
                    log::failed(&e);
                    None
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whose(viewer: u64, pk: u64, tab: Tab) -> Whose {
        Whose {
            viewer: Pk::new(viewer),
            pk: Pk::new(pk),
            tab,
        }
    }

    #[test]
    fn a_cursor_is_taken_by_whose_tab_it_is_alone_and_put_back_under_its_id() {
        let mut held = Cursors::<&str>::default();
        let mine = whose(1, 7, Tab::Tagged);
        let cursor = held.hand_out(held.era, mine, "page 2").unwrap();

        for other in [
            whose(2, 7, Tab::Tagged),
            whose(1, 8, Tab::Tagged),
            whose(1, 7, Tab::Posts),
        ] {
            assert_eq!(held.take(cursor, other), None, "{other:?}");
        }
        let (at, era) = held.take(cursor, mine).expect("still held");
        assert_eq!(at, "page 2");
        assert_eq!(held.take(cursor, mine), None, "out while its page is read");

        held.put_back(era, cursor, mine, "page 2, the tab opened");
        assert_eq!(
            held.take(cursor, mine).map(|(at, _)| at),
            Some("page 2, the tab opened"),
            "the same cursor, as its page left it"
        );
    }

    #[test]
    fn past_the_most_cursors_the_oldest_goes() {
        let mut held = Cursors::<usize>::default();
        let mine = whose(1, 7, Tab::Posts);
        let first = held.hand_out(held.era, mine, 0).unwrap();
        let second = held.hand_out(held.era, mine, 1).unwrap();
        for n in 2..=MOST_CURSORS {
            held.hand_out(held.era, mine, n);
        }
        assert_eq!(held.held.len(), MOST_CURSORS);
        assert_eq!(held.take(first, mine), None);
        assert_eq!(held.take(second, mine).map(|(at, _)| at), Some(1));
    }

    #[test]
    fn a_page_read_before_the_cursors_were_let_go_of_hands_nothing_back() {
        let mut held = Cursors::<&str>::default();
        let mine = whose(1, 7, Tab::Reposts);
        let era = held.era;
        let cursor = held.hand_out(era, mine, "page 2").unwrap();
        let other = held.hand_out(era, mine, "page 3").unwrap();
        let (at, taken_in) = held.take(cursor, mine).unwrap();

        held.let_go();
        assert_eq!(held.take(other, mine), None, "every cursor is forgotten");
        held.put_back(taken_in, cursor, mine, at);
        assert_eq!(held.take(cursor, mine), None, "nor is a page's put back");
        assert_eq!(held.hand_out(era, mine, "page 3"), None);
        assert!(held.hand_out(held.era, mine, "page 2").is_some());
    }
}
