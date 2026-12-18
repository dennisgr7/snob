//! Scripted profiles, highlights, post tabs, profile pictures and known accounts.

use std::path::PathBuf;

use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use tokio::sync::{mpsc, watch};

use super::{Asked, Script, Scripted, State};
use crate::backend::feed::FeedUnread;
use crate::backend::{
    Account, Answer, Cursor, Highlight, MOST_PICTURES, Profile, ProfileBackend, Standing, Tile,
    TileKind, Tiles, Unread, answered,
};
use crate::state::flow::Named;
use crate::state::profile::Tab;

/// The invented profile of `who`: an account signed in here says its own
/// name and bio, `someone` (9001) has a story up and three highlights.
pub fn profile_of(who: &Named, accounts: &[Account], private: Option<Pk>) -> Profile {
    let username = who.username.clone().unwrap_or_else(|| who.pk.to_string());
    let here = accounts.iter().find(|account| account.named.pk == who.pk);
    let hidden = private == Some(who.pk);
    let story_up = who.pk == Pk::new(9001);
    let highlights = if hidden {
        Vec::new()
    } else {
        ["Trips", "Food", "35mm"]
            .into_iter()
            .take(if story_up { 3 } else { 2 })
            .enumerate()
            .map(|(at, title)| Highlight {
                id: format!("1790000000000000{at}"),
                title: title.to_string(),
                cover: None,
            })
            .collect()
    };
    Profile {
        named: Named {
            pk: who.pk,
            username: Some(username.clone()),
        },
        full_name: here
            .and_then(|account| account.full_name.clone())
            .or_else(|| Some(format!("Invented {username}"))),
        biography: here
            .and_then(|account| account.biography.clone())
            .or_else(|| Some(format!("the invented bio of {username}"))),
        external_url: None,
        category: None,
        is_private: hidden,
        is_verified: false,
        followers: Some(1_234),
        following: Some(567),
        posts: Some(48),
        story_up,
        picture: here.and_then(|account| account.picture.clone()),
        highlights,
        visible: Some(!hidden),
        you_follow: here.is_none().then_some(!hidden),
        follows_you: here.is_none().then_some(true),
        you_requested: here.is_none().then_some(false),
        read: true,
    }
}

/// The reel of the reels tab whose owner hid its likes, and the one whose
/// small picture never came.
pub const REEL_HIDDEN_LIKES: usize = 1;
pub const REEL_NO_PICTURE: usize = 2;

/// The invented posts `from` to `to` of a tab, numbered from its newest. A
/// video plays; the reels tab holds reels alone.
fn posts(tab: Tab, from: usize, to: usize) -> Vec<Tile> {
    let kinds = [
        TileKind::Photo,
        TileKind::Carousel(3),
        TileKind::Reel,
        TileKind::Video,
    ];
    (from..to)
        .map(|n| {
            let kind = if tab == Tab::Reels {
                TileKind::Reel
            } else {
                kinds[n % kinds.len()]
            };
            let plays =
                matches!(kind, TileKind::Reel | TileKind::Video).then_some(1_000 + n as u64 * 137);
            let hidden = tab == Tab::Reels && n == REEL_HIDDEN_LIKES;
            Tile {
                code: format!("C{n:02}invented"),
                kind,
                thumb: None,
                caption: Some(format!("an invented caption, number {n}")),
                owner: matches!(tab, Tab::Reposts | Tab::Tagged).then(|| format!("user{n}")),
                taken_at: Some(Epoch::new(1_790_000_000 - n as i64 * 86_400)),
                likes: (!hidden).then_some(100 + n as u64 * 7),
                comments: Some(n as u64),
                plays,
                pinned: tab == Tab::Posts && n == 0,
                ai_label: None,
            }
        })
        .collect()
}

/// The invented first page of a tab: twelve posts, more past them.
fn tiles(tab: Tab) -> Tiles {
    let count = match tab {
        Tab::Posts => 12,
        Tab::Reels => 9,
        Tab::Reposts => 5,
        Tab::Tagged => 0,
    };
    Tiles {
        tiles: posts(tab, 0, count),
        more: count == 12,
        next: None,
    }
}

/// A cursor to `pk`'s `tab` at `page`, held by `state`.
fn hand_out(state: &mut State, pk: Pk, tab: Tab, page: u32) -> Cursor {
    state.cursors_made += 1;
    state.cursors.insert(state.cursors_made, (pk, tab, page));
    Cursor(state.cursors_made)
}

impl Scripted {
    /// Whether the last page past a tab's first asked for was told to stop.
    pub fn more_stopped(&self) -> bool {
        self.state()
            .more_stop
            .as_ref()
            .is_some_and(CancelToken::is_canceled)
    }
}

impl Script<'_> {
    /// The account `pk` is private, and the viewer does not follow it.
    pub fn private(&mut self, pk: u64) -> &mut Self {
        self.0.private = Some(pk.into());
        self
    }

    /// The viewer follows `pk` when `following`, and has asked to and not
    /// been answered when `requested`.
    pub fn standing(&mut self, pk: u64, following: bool, requested: bool) -> &mut Self {
        self.0.follows.insert(pk.into(), (following, requested));
        self
    }

    /// From now on a follow or an unfollow is refused so.
    pub fn follows_refused(&mut self, why: FeedUnread) -> &mut Self {
        self.0.follow_refused = Some(why);
        self
    }

    /// The posts tab has `pages` pages of twelve past its first, read on
    /// from the cursor each hands out. **None by default**: a first page
    /// hands out no cursor.
    pub fn more_pages(&mut self, pages: u32) -> &mut Self {
        self.0.more_pages = pages;
        self
    }

    /// The next `times` pages past a tab's first fail, leaving their cursor
    /// where it was.
    pub fn more_fails(&mut self, times: u32) -> &mut Self {
        self.0.more_fails = times;
        self
    }

    /// The next pages past a tab's first say they rest until `until` as
    /// soon as they are asked for, and stop saying so when they come.
    pub fn rests_until(&mut self, until: Option<Epoch>) -> &mut Self {
        self.0.rests_until = until;
        self
    }

    /// The accounts a name typed is suggested from, in the order they are
    /// suggested in.
    pub fn known(&mut self, accounts: Vec<Account>) -> &mut Self {
        self.0.known = accounts;
        self
    }

    /// The small picture of the row `pk` is downloaded as `picture`.
    pub fn picture(&mut self, pk: u64, picture: PathBuf) -> &mut Self {
        self.0.pictures.insert(pk.into(), picture);
        self
    }

    /// Every highlight read has `cover` as its cover.
    pub fn highlight_cover(&mut self, cover: PathBuf) -> &mut Self {
        self.0.highlight_cover = Some(cover);
        self
    }

    /// Every post of a tab's first page has `thumbnail` as its picture.
    pub fn thumbnail(&mut self, thumbnail: PathBuf) -> &mut Self {
        self.0.thumbnail = Some(thumbnail);
        self
    }
}

impl ProfileBackend for Scripted {
    // Not among what was asked: it reads files alone.
    fn profile_kept(&self, who: Named, viewer: Pk) -> Answer<Option<Profile>> {
        let state = self.state();
        if state.viewer() != viewer {
            return answered(None);
        }
        let kept = state
            .accounts
            .iter()
            .any(|account| account.named.pk == who.pk)
            .then(|| Profile {
                read: false,
                story_up: false,
                highlights: state.kept_trays.get(&who.pk).cloned().unwrap_or_default(),
                visible: None,
                you_requested: None,
                ..profile_of(&who, &state.accounts, state.private)
            });
        answered(kept)
    }

    fn profile(&self, who: Named, viewer: Pk) -> Answer<Result<Profile, Unread>> {
        self.answer(Asked::Profile(who.pk), move |state| {
            if state.viewer() != viewer {
                return Err(Unread::NoSession);
            }
            let mut profile = profile_of(&who, &state.accounts, state.private);
            if let Some(&(following, requested)) = state.follows.get(&who.pk) {
                profile.you_follow = Some(following);
                profile.you_requested = Some(requested);
            }
            for highlight in &mut profile.highlights {
                highlight.cover.clone_from(&state.highlight_cover);
            }
            state.kept_trays.insert(who.pk, profile.highlights.clone());
            Ok(profile)
        })
    }

    fn tiles(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Result<Tiles, Unread>> {
        self.answer(Asked::Tiles(who.pk, tab), move |state| {
            if state.viewer() != viewer {
                return Err(Unread::NoSession);
            }
            if state.private == Some(who.pk) {
                return Err(Unread::Hidden);
            }
            let mut tiles = tiles(tab);
            for (at, tile) in tiles.tiles.iter_mut().enumerate() {
                if tab != Tab::Reels || at != REEL_NO_PICTURE {
                    tile.thumb.clone_from(&state.thumbnail);
                }
            }
            state.kept_tiles.insert((who.pk, tab), tiles.clone());
            if tab == Tab::Posts && state.more_pages > 0 {
                tiles.next = Some(hand_out(state, who.pk, tab, 2));
            }
            Ok(tiles)
        })
    }

    // Not among what was asked: it reads files alone.
    fn tiles_kept(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Option<Tiles>> {
        let state = self.state();
        if state.viewer() != viewer {
            return answered(None);
        }
        answered(state.kept_tiles.get(&(who.pk, tab)).cloned())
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
        let page = {
            let mut state = self.state();
            // A page stopped while held still comes, its cursor spent, as
            // the engine's does when stopped while its pictures load.
            state.more_stop = Some(stop);
            if let Some(until) = state.rests_until {
                resting.send_replace(Some(until));
            }
            state
                .cursors
                .get(&after.0)
                .filter(|(pk, on, _)| *pk == who.pk && *on == tab)
                .map(|(_, _, page)| *page)
        };
        // A cursor no longer held is asked as page 0, which reads nothing.
        let asked = Asked::MoreTiles(who.pk, tab, page.unwrap_or(0));
        self.answer(asked, move |state| {
            resting.send_replace(None);
            if state.viewer() != viewer {
                return Err(Unread::NoSession);
            }
            let Some(page) = page.filter(|_| state.cursors.contains_key(&after.0)) else {
                return Err(Unread::Failed(String::new()));
            };
            if state.more_fails > 0 {
                state.more_fails -= 1;
                return Err(Unread::Failed("7K2Q-PAGE".to_string()));
            }
            state.cursors.remove(&after.0);
            let at = (page as usize - 1) * 12;
            let more = page <= state.more_pages;
            Ok(Tiles {
                tiles: posts(tab, at, at + 12),
                more,
                next: more.then(|| hand_out(state, who.pk, tab, page + 1)),
            })
        })
    }

    fn known_accounts(&self, typed: String, limit: usize) -> Answer<Vec<Account>> {
        self.answer(Asked::KnownAccounts(typed.clone()), move |state| {
            let typed = typed.trim();
            let typed = typed.strip_prefix('@').unwrap_or(typed).to_lowercase();
            if typed.is_empty() {
                return Vec::new();
            }
            state
                .known
                .iter()
                .filter(|account| {
                    account
                        .named
                        .username
                        .as_deref()
                        .is_some_and(|name| name.to_lowercase().starts_with(&typed))
                })
                .take(limit)
                .cloned()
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
        let rows = wanted.iter().map(|(pk, _)| *pk).collect();
        self.answer(Asked::Pictures(rows), move |state| {
            if state.viewer() != viewer {
                return;
            }
            for (pk, _) in wanted.into_iter().take(MOST_PICTURES) {
                if stop.is_canceled() {
                    return;
                }
                if let Some(picture) = state.pictures.get(&pk)
                    && came.send((pk, picture.clone(), true)).is_err()
                {
                    return;
                }
            }
        })
    }

    fn full_picture(&self, who: Named, viewer: Pk) -> Answer<Option<PathBuf>> {
        self.answer(Asked::FullPicture(who.pk), move |state| {
            if state.viewer() != viewer {
                return None;
            }
            state
                .accounts
                .iter()
                .find(|account| account.named.pk == who.pk)
                .and_then(|account| account.picture.clone())
        })
    }

    fn picture_bytes(&self, who: Named, viewer: Pk) -> Answer<Option<Vec<u8>>> {
        self.answer(Asked::PictureBytes(who.pk), move |state| {
            (state.viewer() == viewer).then(|| b"\x89PNG invented".to_vec())
        })
    }

    fn save_picture(&self, who: Named, viewer: Pk, folder: PathBuf) -> Answer<Option<PathBuf>> {
        let name = format!("{}.jpg", who.username.as_deref().unwrap_or("picture"));
        self.answer(Asked::SavePicture(who.pk), move |state| {
            (state.viewer() == viewer).then(|| folder.join(name))
        })
    }

    /// A private account is asked; any other is followed.
    fn follow(&self, who: Named, wanted: bool, viewer: Pk) -> Answer<Result<Standing, FeedUnread>> {
        self.answer(Asked::Follow(who.pk, wanted), move |state| {
            if state.viewer() != viewer {
                return Err(FeedUnread::NoSession);
            }
            if let Some(why) = state.follow_refused.clone() {
                return Err(why);
            }
            let private = state.private == Some(who.pk);
            let now = (wanted && !private, wanted && private);
            state.follows.insert(who.pk, now);
            Ok(Standing {
                following: Some(now.0),
                requested: Some(now.1),
            })
        })
    }
}
