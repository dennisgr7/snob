//! What a view shows of an account at once, while the requests it makes
//! anyway run (`crate::store::cache`): read here without a request, and kept
//! from the answers those requests bring.
//!
//! **The cache adds no request, and takes none away but one**: a post's
//! thumbnail already kept, which never changes, is not downloaded again
//! ([`Keeper::fetch_thumb`]). It is filled where an answer already arrives: a
//! profile read ([`crate::session::app::Acting::profile_named`], and its highlights'
//! tray in [`crate::actions::profile::read`]), the first page of a grid or a tab
//! ([`crate::actions::posts::first_page`]), a counter poll (`actions::lists::freshness`), a
//! picture a view downloads from the CDN for itself
//! ([`Keeper::fetch_picture`], [`Keeper::fetch_drawing`]). Nothing else
//! reads it to decide whether to ask: a view shows it, then shows what the
//! request answered. There is no rule for when to refresh it, since nothing
//! refreshes it but those answers.
//!
//! Beside it, the accounts the account's database already knows, found by
//! their first letters ([`known_named`]): read without writing it.

use std::path::PathBuf;

use crate::store::cache::{self, Shown, Tab};
pub use crate::store::cache::{
    Addresses, Drawing, KeptGrid, KeptHighlight, KeptKind, KeptPost, KeptTray,
};
use crate::store::db::{Store, users};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::viewer::Card;
use snob_core::model::printable;
use snob_core::session::Session;
use snob_core::{Epoch, Pk};
use snob_ig::client::{IgClient, ProfileTab};
use snob_ig::model::{Counters, WebProfileInfo};

use crate::actions::highlights::Highlight;
use crate::actions::lists::target::clean;
use crate::actions::media::{MAX_LARGE_PICTURE, MAX_SMALL_PICTURE, picture_type};
use crate::actions::posts::{Grid, Post, PostKind};
use crate::actions::profile::Visibility;
use crate::session::app::Acting;

/// What `viewer` was last shown of account `pk`, at once: none when nothing is
/// kept. For the viewer's own account, what its card says fills what the
/// cache lacks. **Reads two small files and sends nothing.**
pub fn shown(paths: &AppPaths, viewer: Pk, pk: Pk) -> Option<Shown> {
    let account = paths.account(viewer);
    let kept = cache::load(&account, pk);
    if pk != viewer {
        return kept;
    }
    let card = Card::load(&account).map(|card| Shown {
        full_name: card.full_name,
        biography: card.biography,
        seen_at: card.seen_at,
        ..Shown::default()
    });
    match (card, kept) {
        (Some(card), Some(kept)) => Some(card.updated_by(kept)),
        (card, kept) => kept.or(card),
    }
}

/// The small picture of `pk` that `viewer` was last shown, when one is kept:
/// for the viewer's own account, its card's first (`viewer::picture`).
pub fn picture(paths: &AppPaths, viewer: Pk, pk: Pk) -> Option<PathBuf> {
    let account = paths.account(viewer);
    if pk == viewer {
        let own = account.viewer_picture();
        if own.is_file() {
            return Some(own);
        }
    }
    cache::picture(&account, pk)
}

/// An account `viewer` has seen, as its database keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub pk: Pk,
    pub username: String,
    pub full_name: Option<String>,
    /// The small picture kept of it ([`picture`]), when there is one.
    pub picture: Option<PathBuf>,
}

/// At most `limit` accounts of `viewer`'s database whose name begins with
/// `typed`, in any case, with the picture kept of each. **Reads the database
/// without creating or writing it, and sends nothing**: no database is no
/// account. A database of an older schema is copied into memory to be read
/// (`Store::read_existing`), on every call until something opens it to write.
pub fn known_named(
    paths: &AppPaths,
    viewer: Pk,
    typed: &str,
    limit: usize,
) -> anyhow::Result<Vec<Known>> {
    let Some(store) = Store::read_existing(&paths.account(viewer))? else {
        return Ok(Vec::new());
    };
    let found = users::named_from(store.conn(), clean(typed.trim()), limit)?;
    Ok(found
        .into_iter()
        .map(|user| Known {
            pk: user.pk,
            username: printable(&user.username),
            full_name: user
                .full_name
                .as_deref()
                .map(printable)
                .filter(|name| !name.trim().is_empty()),
            picture: picture(paths, viewer, user.pk),
        })
        .collect())
}

/// The drawing named `key` that `viewer` was last shown, when one is kept.
pub fn drawing(paths: &AppPaths, viewer: Pk, drawing: Drawing, key: &str) -> Option<PathBuf> {
    cache::drawing(&paths.account(viewer), drawing, key)
}

/// The highlights of `pk` that `viewer` was last shown, none when nothing is
/// kept. **Reads one file and sends nothing.**
pub fn tray(paths: &AppPaths, viewer: Pk, pk: Pk) -> Option<KeptTray> {
    cache::load_tray(&paths.account(viewer), pk)
}

/// The first page of `pk`'s grid (`tab` `None`) or tab that `viewer` was
/// last shown, none when nothing is kept. **Reads one file and sends
/// nothing.**
pub fn grid(paths: &AppPaths, viewer: Pk, pk: Pk, tab: Option<ProfileTab>) -> Option<KeptGrid> {
    cache::load_grid(&paths.account(viewer), pk, tab_of(tab))
}

fn tab_of(tab: Option<ProfileTab>) -> Tab {
    match tab {
        None => Tab::Posts,
        Some(ProfileTab::Reels) => Tab::Reels,
        Some(ProfileTab::Reposts) => Tab::Reposts,
        Some(ProfileTab::Tagged) => Tab::Tagged,
    }
}

/// `post` as its tile shows it, its words made printable: what a grid keeps
/// of it.
pub fn kept_post(post: &Post) -> KeptPost {
    KeptPost {
        code: post.code.clone(),
        kind: Some(match post.kind {
            PostKind::Photo => KeptKind::Photo,
            PostKind::Video => KeptKind::Video,
            PostKind::Reel => KeptKind::Reel,
            PostKind::Carousel(items) => KeptKind::Carousel(items),
        }),
        caption: Some(printable(post.headline())).filter(|line| !line.trim().is_empty()),
        owner: Some(printable(&post.owner)).filter(|owner| !owner.is_empty()),
        taken_at: (post.taken_at != Epoch::default()).then_some(post.taken_at),
        // Never read under hidden counts: the number is then a placeholder.
        likes: post.likes.filter(|_| !post.likes_hidden),
        comments: post.comments,
        pinned: post.pinned,
        ai_label: post.ai_label.clone(),
        plays: post.plays,
        views: post.views,
    }
}

/// Where `pk`'s largest picture is, as the last profile read `viewer` was
/// shown named it, with its name: none for the default avatar, or when no
/// read named it. **Read from the cache, sending nothing**, so a page opened
/// before a restart offers its picture after it.
pub fn largest_at(paths: &AppPaths, viewer: Pk, pk: Pk) -> Option<(String, Addresses)> {
    let shown = cache::load(&paths.account(viewer), pk)?;
    let largest = shown.largest?;
    let username = shown.username?;
    (largest.fallback.is_some() || largest.full_size.is_some()).then_some((username, largest))
}

/// The largest picture of `pk` kept for `viewer`, else its small one.
pub fn largest(paths: &AppPaths, viewer: Pk, pk: Pk) -> Option<PathBuf> {
    drawing(paths, viewer, Drawing::Largest, &pk.to_string()).or_else(|| picture(paths, viewer, pk))
}

/// Keeps what answers showed one account, for as long as its session may
/// still be sent as here. **Never an error**: the cache is cosmetic, and no
/// read fails for it.
#[derive(Debug, Clone)]
pub struct Keeper {
    account: AccountPaths,
    /// When the session the answers came with was made.
    made: Epoch,
}

impl Keeper {
    /// The keeper of `account`, whose answers come with `session`.
    pub fn new(account: AccountPaths, session: &Session) -> Self {
        Self {
            account,
            made: session.created_at,
        }
    }

    /// Whether anything may still be kept: **nothing after a sign-out**,
    /// which removes the cache, or it would come back.
    fn may_keep(&self) -> bool {
        !self.account.refuses_session(self.made)
    }

    /// Keeps what a profile read answered, where its largest picture is
    /// included ([`largest_at`]).
    pub fn profile(&self, info: &WebProfileInfo) {
        let own = info.id == self.account.pk();
        let text = crate::actions::profile::sanitize(info);
        let counted = info.counters_are_knowable();
        let largest = if info.anonymous_picture == Some(true) {
            Some(Addresses::default())
        } else {
            let fallback = info
                .profile_pic_url_hd
                .clone()
                .or_else(|| info.profile_pic_url.clone());
            let full_size = crate::actions::profile::full_size_of(info);
            // An answer that names no picture says nothing of where it is.
            (fallback.is_some() || full_size.is_some()).then_some(Addresses {
                fallback,
                full_size,
            })
        };
        self.merge(
            info.id,
            Shown {
                username: (!text.username.is_empty()).then_some(text.username),
                full_name: text.full_name,
                biography: text.biography,
                external_url: text.external_url,
                category: text.category,
                is_private: info.is_private,
                is_verified: info.is_verified,
                // The search route counts nothing: unknown, not zero.
                followers: info.follower_count().filter(|_| counted),
                following: info.following_count().filter(|_| counted),
                posts: info.posts.map(|posts| posts.count).filter(|_| counted),
                you_follow: info.followed_by_viewer.filter(|_| !own),
                follows_you: info.follows_viewer.filter(|_| !own),
                seen_at: None,
                largest,
            },
        );
    }

    /// Keeps the two counters a poll of account `pk` answered.
    pub fn counters(&self, pk: Pk, counters: Counters) {
        self.merge(
            pk,
            Shown {
                followers: counters.followers,
                following: counters.following,
                ..Shown::default()
            },
        );
    }

    /// Keeps the highlights a profile read showed of `pk`: **none when it
    /// showed none**, a private account's to a viewer who does not follow it
    /// among them.
    pub fn tray(&self, pk: Pk, highlights: &Visibility<Vec<Highlight>>) {
        if !self.may_keep() {
            return;
        }
        let highlights = match highlights {
            Visibility::Shown(tray) => tray
                .iter()
                .map(|highlight| KeptHighlight {
                    id: highlight.id.clone(),
                    title: Some(highlight.title.clone()).filter(|title| !title.is_empty()),
                })
                .collect(),
            Visibility::Hidden => Vec::new(),
        };
        if let Err(e) = cache::save_tray(&self.account, pk, &KeptTray { highlights }) {
            tracing::debug!(error = %e, "a tray could not be kept");
        }
    }

    /// Keeps the first page of `pk`'s grid or tab a read answered.
    pub fn grid(&self, pk: Pk, grid: &Grid) {
        if !self.may_keep() {
            return;
        }
        let kept = KeptGrid {
            posts: grid.posts.iter().map(kept_post).collect(),
            more: grid.next.is_some(),
        };
        if let Err(e) = cache::save_grid(&self.account, pk, tab_of(grid.tab), &kept) {
            tracing::debug!(error = %e, "a grid could not be kept");
        }
    }

    /// Keeps the small picture of `pk` **a view already downloaded**: what
    /// is not a picture, or weighs more than a small one may, is not kept.
    pub fn picture(&self, pk: Pk, bytes: &[u8]) {
        if bytes.len() > MAX_SMALL_PICTURE || picture_type(bytes).is_none() || !self.may_keep() {
            return;
        }
        if let Err(e) = cache::keep_picture(&self.account, pk, bytes) {
            tracing::debug!(error = %e, "a picture could not be kept");
        }
    }

    /// The small picture of `pk` at `address`, downloaded for a view that
    /// shows it ([`Self::picture`]): the file kept, when there is one.
    pub async fn fetch_picture(&self, app: &Acting, pk: Pk, address: &str) -> Option<PathBuf> {
        let bytes = downloaded(app.client(), address, MAX_SMALL_PICTURE).await?;
        self.picture(pk, &bytes);
        cache::picture(&self.account, pk)
    }

    /// The small picture of `pk` a page draws: **the one kept, with nothing
    /// downloaded** (for the viewer's own account, its card's first), else
    /// the one at `address`; none for the default avatar.
    pub async fn small_picture(
        &self,
        app: &Acting,
        pk: Pk,
        address: Option<&str>,
        anonymous: bool,
    ) -> Option<PathBuf> {
        if pk == self.account.pk() {
            let own = self.account.viewer_picture();
            if own.is_file() {
                return Some(own);
            }
        }
        if let Some(kept) = cache::picture(&self.account, pk) {
            return Some(kept);
        }
        match address {
            Some(address) if !anonymous => self.fetch_picture(app, pk, address).await,
            _ => None,
        }
    }

    /// The drawing named `key` at `address`, downloaded for a view that
    /// draws it and kept as the small picture is: the file kept, when there
    /// is one.
    pub async fn fetch_drawing(
        &self,
        app: &Acting,
        drawing: Drawing,
        key: &str,
        address: &str,
    ) -> Option<PathBuf> {
        let cap = match drawing {
            Drawing::Largest => MAX_LARGE_PICTURE,
            Drawing::Cover | Drawing::Thumb => MAX_SMALL_PICTURE,
        };
        let bytes = downloaded(app.client(), address, cap).await?;
        self.drawing(drawing, key, &bytes)
    }

    /// The thumbnail of the post `code` at `address`: **the one kept, with
    /// nothing downloaded, when there is one**, since a post's picture never
    /// changes; else downloaded and kept as [`Self::fetch_drawing`] does.
    pub async fn fetch_thumb(&self, app: &Acting, code: &str, address: &str) -> Option<PathBuf> {
        if let Some(kept) = cache::drawing(&self.account, Drawing::Thumb, code) {
            return Some(kept);
        }
        self.fetch_drawing(app, Drawing::Thumb, code, address).await
    }

    /// Keeps the drawing named `key` **a view already downloaded**: what is
    /// not a picture is not kept. The file kept, when there is one.
    pub fn drawing(&self, drawing: Drawing, key: &str, bytes: &[u8]) -> Option<PathBuf> {
        if picture_type(bytes).is_none() || !self.may_keep() {
            return None;
        }
        match cache::keep_drawing(&self.account, drawing, key, bytes) {
            Ok(true) => cache::drawing(&self.account, drawing, key),
            Ok(false) => None,
            Err(e) => {
                tracing::debug!(error = %e, "a picture could not be kept");
                None
            }
        }
    }

    fn merge(&self, pk: Pk, newer: Shown) {
        if !self.may_keep() {
            return;
        }
        let newer = Shown {
            seen_at: Some(snob_core::clock::now()),
            ..newer
        };
        let kept = cache::load(&self.account, pk)
            .unwrap_or_default()
            .updated_by(newer);
        if let Err(e) = cache::save(&self.account, pk, &kept) {
            tracing::debug!(error = %e, "what an answer showed could not be kept");
        }
    }
}

/// The bytes at `address` on the CDN, at most `cap` of them: one download,
/// which Instagram's pace does not count.
async fn downloaded(client: &IgClient, address: &str, cap: usize) -> Option<Vec<u8>> {
    if address.is_empty() {
        return None;
    }
    match client.download_capped(address, cap).await {
        Ok(bytes) => Some(bytes),
        // Not the error's own words: they can hold the address.
        Err(_) => {
            tracing::debug!("a picture could not be fetched");
            None
        }
    }
}

/// Preview picture download for terminal galleries, capped at the CDN client's
/// default asset limit and never logging the URL on error.
pub(crate) async fn download_preview(
    client: std::sync::Arc<IgClient>,
    address: String,
) -> Option<Vec<u8>> {
    if address.is_empty() {
        return None;
    }
    match client.download(&address).await {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            tracing::debug!("a preview picture could not be fetched");
            None
        }
    }
}

/// Fetches cached profile pictures for up to `max_pictures` `(pk, url)` pairs
/// in chunks of 3, sending `(pk, path, freshly_fetched)` on `came` until all
/// complete, `stop` is canceled, or the receiver drops.
pub async fn fetch_avatars_batch(
    paths: &AppPaths,
    secrets: &crate::store::secrets::SecretStore,
    viewer: Pk,
    wanted: Vec<(Pk, String)>,
    came: tokio::sync::mpsc::UnboundedSender<(Pk, PathBuf, bool)>,
    stop: snob_ig::pace::CancelToken,
    max_pictures: usize,
) {
    const AT_ONCE: usize = 3;
    let mut fetch = Vec::new();
    for (pk, address) in wanted.into_iter().take(max_pictures) {
        match picture(paths, viewer, pk) {
            Some(kept) => {
                if came.send((pk, kept, false)).is_err() {
                    return;
                }
            }
            None if !address.is_empty() => fetch.push((pk, address)),
            None => {}
        }
    }
    if fetch.is_empty() || stop.is_canceled() {
        return;
    }
    let account = paths.account(viewer);
    let Ok(Some(app)) = crate::session::app::Acting::open(
        &secrets.session_of(&account),
        &account,
        crate::foundations::host::Front::quiet,
    ) else {
        return;
    };
    let Some(keeper) = app.cache() else {
        return;
    };
    for some in fetch.chunks(AT_ONCE) {
        if stop.is_canceled() || came.is_closed() {
            return;
        }
        let one = |at: usize| {
            let (keeper, app) = (&keeper, &app);
            async move {
                let (pk, address) = some.get(at)?;
                let kept = keeper.fetch_picture(app, *pk, address).await?;
                Some((*pk, kept))
            }
        };
        let (first, second, third) = tokio::join!(one(0), one(1), one(2));
        for (pk, kept) in [first, second, third].into_iter().flatten() {
            if came.send((pk, kept, true)).is_err() {
                return;
            }
        }
    }
}

/// Copies the cached full-size picture for `pk` into `folder` using `stem` and
/// its detected media extension. Returns `Ok(None)` when no cached large
/// picture exists.
pub fn save_cached_picture(
    paths: &AppPaths,
    viewer: Pk,
    pk: Pk,
    stem: &str,
    folder: &std::path::Path,
) -> anyhow::Result<Option<PathBuf>> {
    use std::io::Write as _;
    let Some(cached) = largest(paths, viewer, pk) else {
        return Ok(None);
    };
    let Ok(bytes) = std::fs::read(cached) else {
        return Ok(None);
    };
    let extension = crate::actions::media::extension_of(&bytes);
    let (path, mut file) = crate::platform::files::create_numbered(folder, stem, extension)?;
    if let Err(err) = file.write_all(&bytes) {
        let _ = std::fs::remove_file(&path);
        return Err(anyhow::Error::new(err).context("a picture could not be saved"));
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::session::SessionOrigin;

    /// A sandbox's account 42, signed in with the session returned.
    fn signed_in(root: &std::path::Path) -> (AppPaths, Session) {
        let paths = AppPaths::rooted_at(root);
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        paths
            .account(Pk::new(42))
            .admit_session(session.created_at)
            .unwrap();
        (paths, session)
    }

    #[test]
    fn a_poll_adds_its_counters_to_what_a_profile_showed() {
        let root = tempfile::tempdir().unwrap();
        let (paths, session) = signed_in(root.path());
        let keeper = Keeper::new(paths.account(Pk::new(42)), &session);
        cache::save(
            &paths.account(Pk::new(42)),
            Pk::new(7),
            &Shown {
                username: Some("someone".into()),
                posts: Some(3),
                ..Shown::default()
            },
        )
        .unwrap();

        keeper.counters(
            Pk::new(7),
            Counters {
                followers: Some(25),
                following: Some(11),
            },
        );

        let shown = shown(&paths, Pk::new(42), Pk::new(7)).unwrap();
        assert_eq!(shown.username.as_deref(), Some("someone"));
        assert_eq!(
            (shown.followers, shown.following, shown.posts),
            (Some(25), Some(11), Some(3))
        );
        assert!(shown.seen_at.is_some());
    }

    #[test]
    fn nothing_is_kept_once_the_account_is_signed_out() {
        let root = tempfile::tempdir().unwrap();
        let (paths, session) = signed_in(root.path());
        let account = paths.account(Pk::new(42));
        let keeper = Keeper::new(account.clone(), &session);

        account.sign_out().unwrap();
        keeper.counters(
            Pk::new(7),
            Counters {
                followers: Some(1),
                following: Some(1),
            },
        );
        keeper.picture(Pk::new(7), b"\xff\xd8\xff");

        assert!(!account.cache_dir().exists());
    }

    #[test]
    fn what_is_not_a_small_picture_is_not_kept() {
        let root = tempfile::tempdir().unwrap();
        let (paths, session) = signed_in(root.path());
        let keeper = Keeper::new(paths.account(Pk::new(42)), &session);

        keeper.picture(Pk::new(7), b"<html>");
        keeper.picture(Pk::new(8), &[0xff; MAX_SMALL_PICTURE + 1]);
        keeper.picture(Pk::new(9), b"\xff\xd8\xff");

        assert_eq!(picture(&paths, Pk::new(42), Pk::new(7)), None);
        assert_eq!(picture(&paths, Pk::new(42), Pk::new(8)), None);
        assert!(picture(&paths, Pk::new(42), Pk::new(9)).is_some());
    }

    #[test]
    fn a_tray_is_kept_as_shown_and_kept_empty_once_hidden() {
        let root = tempfile::tempdir().unwrap();
        let (paths, session) = signed_in(root.path());
        let keeper = Keeper::new(paths.account(Pk::new(42)), &session);
        let shown = Visibility::Shown(vec![Highlight {
            id: "highlight:1".into(),
            title: String::new(),
            declared_items: Some(3),
            created_at: None,
            updated_at: None,
            cover: Some("https://cdn.invalid/1.jpg".into()),
        }]);

        keeper.tray(Pk::new(7), &shown);
        assert_eq!(
            tray(&paths, Pk::new(42), Pk::new(7)),
            Some(KeptTray {
                highlights: vec![KeptHighlight {
                    id: "highlight:1".into(),
                    title: None,
                }],
            })
        );

        keeper.tray(Pk::new(7), &Visibility::Hidden);
        assert_eq!(
            tray(&paths, Pk::new(42), Pk::new(7)),
            Some(KeptTray::default())
        );
    }

    #[test]
    fn a_first_page_is_kept_by_its_tab_as_its_tiles_show_it() {
        let root = tempfile::tempdir().unwrap();
        let (paths, session) = signed_in(root.path());
        let keeper = Keeper::new(paths.account(Pk::new(42)), &session);
        let media = serde_json::from_str(
            r#"{"pk":"2","code":"AAAAAAAAAAC","media_type":8,"taken_at":1790000001,
            "caption":{"text":"first\u0007 line\nsecond"},"like_count":5,
            "like_and_view_counts_disabled":true,"comment_count":4,
            "carousel_media":[{"pk":"21","media_type":1},{"pk":"22","media_type":1}]}"#,
        )
        .unwrap();
        let reel = serde_json::from_str(
            r#"{"pk":"3","code":"AAAAAAAAAAD","product_type":"clips","media_type":2,
            "taken_at":1790000002,"like_count":3,"comment_count":1,"play_count":1234}"#,
        )
        .unwrap();
        let mut grid = Grid::of("someone", Some(ProfileTab::Tagged), Some(Pk::new(7)));
        grid.posts = vec![
            Post::from_media(&media, "owner.two"),
            Post::from_media(&reel, "owner.three"),
        ];
        grid.next = Some("cursor".into());

        keeper.grid(Pk::new(7), &grid);

        assert_eq!(grid_of(&paths, None), None, "a tab each");
        assert_eq!(
            grid_of(&paths, Some(ProfileTab::Tagged)),
            Some(KeptGrid {
                posts: vec![
                    KeptPost {
                        code: "AAAAAAAAAAC".into(),
                        kind: Some(KeptKind::Carousel(2)),
                        caption: Some("first line".into()),
                        owner: Some("owner.two".into()),
                        taken_at: Some(Epoch::new(1_790_000_001)),
                        likes: None,
                        comments: Some(4),
                        pinned: false,
                        ai_label: None,
                        plays: None,
                        views: None,
                    },
                    KeptPost {
                        code: "AAAAAAAAAAD".into(),
                        kind: Some(KeptKind::Reel),
                        caption: None,
                        owner: Some("owner.three".into()),
                        taken_at: Some(Epoch::new(1_790_000_002)),
                        likes: Some(3),
                        comments: Some(1),
                        pinned: false,
                        ai_label: None,
                        plays: Some(1234),
                        views: None,
                    }
                ],
                more: true,
            })
        );
    }

    #[test]
    fn known_accounts_come_with_the_picture_the_cache_keeps() {
        let root = tempfile::tempdir().unwrap();
        let (paths, session) = signed_in(root.path());
        let account = paths.account(Pk::new(42));
        assert_eq!(known_named(&paths, Pk::new(42), "some", 6).unwrap(), []);
        assert!(!account.db_file().exists(), "nothing was created");

        let store = Store::open(&account).unwrap();
        let mut someone = snob_core::model::User::named(Pk::new(7), "someone");
        someone.full_name = Some("Some\u{200b} One".into());
        users::upsert(store.conn(), &someone).unwrap();
        users::upsert(
            store.conn(),
            &snob_core::model::User::named(Pk::new(8), "somebody"),
        )
        .unwrap();
        users::upsert(
            store.conn(),
            &snob_core::model::User::named(Pk::new(42), "someself"),
        )
        .unwrap();
        let own = account.viewer_picture();
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, b"\xff\xd8\xff").unwrap();
        let kept = account.cached_picture(Pk::new(7));
        Keeper::new(account, &session).picture(Pk::new(7), b"\xff\xd8\xff");
        assert!(kept.is_file());

        assert_eq!(
            known_named(&paths, Pk::new(42), " @SOME", 6).unwrap(),
            [
                Known {
                    pk: Pk::new(8),
                    username: "somebody".into(),
                    full_name: None,
                    picture: None,
                },
                Known {
                    pk: Pk::new(7),
                    username: "someone".into(),
                    full_name: Some("Some One".into()),
                    picture: Some(kept),
                },
                Known {
                    pk: Pk::new(42),
                    username: "someself".into(),
                    full_name: None,
                    picture: Some(own),
                },
            ]
        );
    }

    fn grid_of(paths: &AppPaths, tab: Option<ProfileTab>) -> Option<KeptGrid> {
        grid(paths, Pk::new(42), Pk::new(7), tab)
    }

    #[test]
    fn the_own_account_is_shown_from_its_card_where_the_cache_says_nothing() {
        let root = tempfile::tempdir().unwrap();
        let (paths, session) = signed_in(root.path());
        let account = paths.account(Pk::new(42));
        Card {
            full_name: Some("Invented Name".into()),
            ..Card::default()
        }
        .save(&account)
        .unwrap();
        Keeper::new(account, &session).counters(
            Pk::new(42),
            Counters {
                followers: Some(10),
                following: Some(10),
            },
        );

        let own = shown(&paths, Pk::new(42), Pk::new(42)).unwrap();
        assert_eq!(own.full_name.as_deref(), Some("Invented Name"));
        assert_eq!(own.followers, Some(10));
    }
}
