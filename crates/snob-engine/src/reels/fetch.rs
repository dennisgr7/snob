//! A reel's files for the player: the tracks it plays, chosen for the size
//! it is drawn at ([`tracks`], [`Settling`]), and fetched whole from the CDN
//! into the session's scratch directory ([`Fetcher`]).
//!
//! - **The smallest video track at least as large as the decode size, else
//!   the largest**, then decoded at its own size and scaled up; and the one
//!   sound track. The decode size is the size shown, in physical pixels (the
//!   owner's full resolution).
//! - **Chosen again once a changed decode size has held [`SETTLE`]**, and
//!   only for a larger track ([`chosen_again`]): a smaller column keeps the
//!   track on disk and decodes it down.
//! - **Each file is preceded by the person's pace**
//!   (`Pacer::clear_for_the_person`): the CDN client has no pacer, and this
//!   is what stops the bytes in a cooldown or after a cancel.
//! - **Addresses older than [`REFRESH_AFTER`] are read again** before a
//!   file is fetched ([`refreshed`], `media_info` asked of the reels tab).
//! - **The files of the [`KEPT`] nearest reels are kept** as the viewer
//!   moves ([`Fetcher::keep_only`]); leaving the section, a sign-out and a
//!   switch of account remove them all ([`Fetcher::clear`]).
//!
//! The page's own player never plays one: the tab's guard refuses every
//! video address the page would load (`guard::video_patterns`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use snob_core::EpochMs;
use snob_ig::client::{CdnClient, IgClient};
use snob_ig::model::dash::{self, Representation, Track};
use snob_ig::shortcode::MediaPk;

use super::reel::Reel;
use crate::posts::MAX_POST_BYTES;

/// How long a changed decode size holds before the tracks are chosen again
/// (the spec's D.2.14).
pub const SETTLE: Duration = Duration::from_millis(500);

/// How old a reel's addresses may be before they are read again: the
/// progressive file and the sound track lapsed 32.1 hours after the answer
/// at the soonest (the recording of 2026-11-22).
pub const REFRESH_AFTER: Duration = Duration::from_secs(30 * 60 * 60);

/// How many reels' files are kept: the current one and its neighbors.
pub const KEPT: usize = 3;

/// A size in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// The tracks chosen for one reel at one decode size.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    pub video: Track,
    /// The one sound track; `None` for a reel whose manifest has none.
    pub audio: Option<Track>,
    pub frame_rate: Option<f64>,
    pub duration_ms: Option<u64>,
}

/// The tracks `reel` plays at `decode`: the smallest video track at least
/// as large in both directions, else the largest, the lower bandwidth
/// between two of one size, and the sound. `None` when its manifest reads
/// as no video track with a size.
pub fn tracks(reel: &Reel, decode: Size) -> Option<Chosen> {
    let manifest = dash::manifest(reel.media().video_dash_manifest.as_deref()?)?;
    let sized: Vec<&Representation> = manifest
        .videos
        .iter()
        .filter(|video| video.track.width.is_some() && video.track.height.is_some())
        .collect();
    let fits = |video: &&Representation| {
        video.track.width.unwrap_or(0) >= decode.width
            && video.track.height.unwrap_or(0) >= decode.height
    };
    let rank = |video: &&Representation| (area(&video.track), video.track.bandwidth.unwrap_or(0));
    let chosen = sized
        .iter()
        .copied()
        .filter(fits)
        .min_by_key(rank)
        .or_else(|| sized.iter().copied().max_by_key(rank))?;
    Some(Chosen {
        video: chosen.track.clone(),
        audio: manifest.audio,
        frame_rate: chosen.frame_rate,
        duration_ms: manifest.duration_ms,
    })
}

/// The tracks `reel` plays at `decode`, when that is a larger video track
/// than `chosen`'s: what a column that grew is fetched again for. `None`
/// when the one on disk does.
pub fn chosen_again(reel: &Reel, chosen: &Chosen, decode: Size) -> Option<Chosen> {
    let again = tracks(reel, decode)?;
    (area(&again.video) > area(&chosen.video)).then_some(again)
}

fn area(track: &Track) -> u64 {
    u64::from(track.width.unwrap_or(0)) * u64::from(track.height.unwrap_or(0))
}

/// The decode size, told as it changes, said once a change has held
/// [`SETTLE`]: a window being resized is not chosen for at every step.
#[derive(Debug, Clone)]
pub struct Settling {
    shown: Size,
    changed: Option<(Size, Instant)>,
}

impl Settling {
    pub fn new(shown: Size) -> Self {
        Self {
            shown,
            changed: None,
        }
    }

    /// The size the column is now, at `now`.
    pub fn saw(&mut self, size: Size, now: Instant) {
        if size == self.shown {
            self.changed = None;
        } else if self.changed.map(|(changed, _)| changed) != Some(size) {
            self.changed = Some((size, now));
        }
    }

    /// The new size, once it has held [`SETTLE`] at `now`, said once.
    pub fn settled(&mut self, now: Instant) -> Option<Size> {
        let (size, since) = self.changed?;
        if now.saturating_duration_since(since) < SETTLE {
            return None;
        }
        self.shown = size;
        self.changed = None;
        Some(size)
    }
}

/// Whether `reel`'s addresses are older than [`REFRESH_AFTER`] at `now`, by
/// the wall clock, which counts the time a machine slept.
fn lapsing(reel: &Reel, now: EpochMs) -> bool {
    let age = now.get().saturating_sub(reel.served_at().get());
    u128::try_from(age).unwrap_or(0) >= REFRESH_AFTER.as_millis()
}

/// `reel` with its addresses read again from `from`, the current reel's
/// address, when they are older than [`REFRESH_AFTER`]; as it is otherwise.
pub async fn refreshed(client: &IgClient, reel: &Reel, from: &str) -> Result<Reel> {
    if !lapsing(reel, snob_core::clock::now_ms()) {
        return Ok(reel.clone());
    }
    let media = client
        .reel_info(reel.served(), from)
        .await?
        .ok_or_else(|| anyhow!("Instagram no longer says what this reel is"))?;
    if media.pk != reel.pk() {
        return Err(anyhow!("Instagram answered with another reel"));
    }
    Ok(reel.with_media(media))
}

/// A reel's files on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub video: PathBuf,
    pub audio: Option<PathBuf>,
}

/// The reels' files of one session, fetched into its scratch directory and
/// removed as the viewer leaves them.
pub struct Fetcher {
    dir: PathBuf,
    cdn: CdnClient,
    kept: Vec<(MediaPk, PathBuf)>,
}

impl Fetcher {
    /// Fetches into `dir`, the session's scratch directory, made when it is
    /// not there, from the CDN, sending `client`'s User-Agent and stopped
    /// by its cancel.
    pub fn new(client: &IgClient, dir: PathBuf) -> Result<Self> {
        let cdn = CdnClient::new(
            &client.session().user_agent,
            snob_ig::client::site(),
            client.pacer().cancel_token().clone(),
        )?;
        Self::with(cdn, dir)
    }

    fn with(cdn: CdnClient, dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("could not make {}", dir.display()))?;
        Ok(Self {
            dir,
            cdn,
            kept: Vec::new(),
        })
    }

    /// `chosen`'s files of `reel`, each fetched whole unless it is on disk
    /// already, each after the person's pace has said nothing stops it.
    pub async fn fetch(
        &mut self,
        client: &IgClient,
        reel: &Reel,
        chosen: &Chosen,
    ) -> Result<Files> {
        let pk = reel.pk();
        let video_name = format!(
            "{pk}-video-{}x{}.mp4",
            chosen.video.width.unwrap_or(0),
            chosen.video.height.unwrap_or(0)
        );
        let video = self.file(client, pk, &video_name, &chosen.video).await?;
        let audio = match &chosen.audio {
            Some(track) => Some(
                self.file(client, pk, &format!("{pk}-audio.mp4"), track)
                    .await?,
            ),
            None => None,
        };
        Ok(Files { video, audio })
    }

    async fn file(
        &mut self,
        client: &IgClient,
        pk: MediaPk,
        name: &str,
        track: &Track,
    ) -> Result<PathBuf> {
        let path = self.dir.join(name);
        if self.kept.iter().any(|(_, kept)| *kept == path) && path.is_file() {
            return Ok(path);
        }
        client.pacer().clear_for_the_person().await?;
        Part::create(self.dir.join(format!("{name}.part")))?
            .fetched(&self.cdn, &track.url, &path)
            .await?;
        self.kept.push((pk, path.clone()));
        Ok(path)
    }

    /// Removes the files of every reel but `nearest`'s, the current one and
    /// its neighbors (at most [`KEPT`] of them are meant).
    pub fn keep_only(&mut self, nearest: &[MediaPk]) {
        self.kept.retain(|(pk, path)| {
            let keep = nearest.contains(pk);
            if !keep {
                let _ = std::fs::remove_file(path);
            }
            keep
        });
    }

    /// Removes every file it fetched.
    pub fn clear(&mut self) {
        self.keep_only(&[]);
    }
}

impl Drop for Fetcher {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A file being fetched, removed unless it was kept under its own name: on
/// a failure, and when the fetch is dropped half-way, as the viewer moves
/// on. Closed before it is removed, which Windows needs.
struct Part {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl Part {
    fn create(path: PathBuf) -> Result<Self> {
        let file = std::fs::File::create(&path)
            .with_context(|| format!("could not write {}", path.display()))?;
        Ok(Self {
            path,
            file: Some(file),
        })
    }

    /// Fetches `url` whole from `cdn` into it, then keeps it as `to`.
    async fn fetched(mut self, cdn: &CdnClient, url: &str, to: &Path) -> Result<()> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| anyhow!("the file being fetched was closed"))?;
        cdn.download_to(url, MAX_POST_BYTES, file).await?;
        if let Some(file) = self.file.take() {
            file.sync_all()?;
        }
        std::fs::rename(&self.path, to).with_context(|| format!("could not keep {}", to.display()))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;
    use snob_core::EpochMs;
    use snob_core::budget::{RateBudget, RateBudgetError};
    use snob_ig::allowlist::Operation;
    use snob_ig::model::clips::Connection;
    use snob_ig::pace::Pacer;

    use super::*;

    const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

    /// The feed's `n`th reel as the fake serves it, its files at `base`.
    fn reel(n: usize, base: &str) -> Reel {
        let pk = snob_fake_ig::clips::reel_pk(n);
        let answer = json!({ "data": { Operation::ClipsHome.root_field(): {
            "edges": [{ "node": { "media": {
                "pk": pk.to_string(),
                "product_type": "clips",
                "media_type": 2,
                "video_dash_manifest": snob_fake_ig::clips::manifest(n, base),
            }}}],
            "page_info": { "end_cursor": "c", "has_next_page": true },
        }}});
        let page = Connection::of(&answer).unwrap();
        Reel::new(page.items.into_iter().next().unwrap(), 1)
    }

    fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    /// The smallest track as large as the column in both directions; the
    /// largest when none is; and the sound with either.
    #[test]
    fn the_smallest_track_as_large_as_the_column_is_chosen_else_the_largest() {
        let reel = reel(3, "https://scontent.cdninstagram.com");
        let pick = |w, h| tracks(&reel, size(w, h)).unwrap();
        assert_eq!(pick(200, 400).video.width, Some(270));
        assert_eq!(pick(270, 480).video.width, Some(270));
        assert_eq!(pick(271, 480).video.width, Some(720));
        assert_eq!(pick(700, 1300).video.width, Some(1080));
        assert_eq!(pick(2000, 3000).video.width, Some(1080), "the largest");
        let chosen = pick(500, 900);
        assert_eq!(chosen.video.height, Some(1280));
        assert!(chosen.audio.unwrap().url.ends_with("-audio.mp4"));
        assert_eq!(chosen.frame_rate, Some(30.0));
    }

    /// A column that grew is chosen for again once it has held half a
    /// second, and only when a larger track now fits; one that shrank keeps
    /// the track on disk.
    #[test]
    fn a_larger_track_is_chosen_once_the_column_has_grown_for_half_a_second() {
        let reel = reel(4, "https://scontent.cdninstagram.com");
        let small = size(270, 480);
        let chosen = tracks(&reel, small).unwrap();
        let start = Instant::now();
        let mut settling = Settling::new(small);

        settling.saw(size(700, 1200), start);
        assert_eq!(settling.settled(start + SETTLE / 2), None, "still moving");
        settling.saw(size(1000, 1800), start + SETTLE / 2);
        assert_eq!(
            settling.settled(start + SETTLE),
            None,
            "changed again since"
        );
        let grown = settling.settled(start + SETTLE / 2 + SETTLE).unwrap();
        assert_eq!(grown, size(1000, 1800));
        assert_eq!(settling.settled(start + SETTLE * 4), None, "said once");

        let again = chosen_again(&reel, &chosen, grown).expect("a larger track");
        assert_eq!(again.video.width, Some(1080));
        assert_eq!(
            chosen_again(&reel, &again, small),
            None,
            "a smaller column keeps it"
        );
        assert_eq!(
            chosen_again(&reel, &again, size(4000, 4000)),
            None,
            "none larger"
        );

        settling.saw(size(1000, 1800), start + SETTLE * 5);
        assert_eq!(
            settling.settled(start + SETTLE * 9),
            None,
            "back to the size shown"
        );
    }

    /// A budget whose account stands in a cooldown, or not.
    struct Cooled(bool);

    impl RateBudget for Cooled {
        fn reserve(&self) -> std::result::Result<Duration, RateBudgetError> {
            Ok(Duration::ZERO)
        }
        fn reserve_write(&self) -> std::result::Result<Duration, RateBudgetError> {
            Ok(Duration::ZERO)
        }
        fn cooldown(&self) -> std::result::Result<Option<EpochMs>, RateBudgetError> {
            Ok(self.0.then(|| EpochMs::new(i64::MAX / 2)))
        }
        fn start_cooldown(
            &self,
            _: &str,
            _: Duration,
        ) -> std::result::Result<EpochMs, RateBudgetError> {
            Ok(EpochMs::new(0))
        }
    }

    fn client(cooled: bool) -> IgClient {
        let session = snob_core::session::Session::from_sessionid(
            "42%3Areels%3A1",
            UA,
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        IgClient::new(session, Pacer::new(Arc::new(Cooled(cooled)))).unwrap()
    }

    /// A server of files, counting the requests it answers.
    async fn cdn() -> (wiremock::MockServer, Arc<AtomicUsize>) {
        use wiremock::{Mock, Request, ResponseTemplate};

        let server = wiremock::MockServer::start().await;
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&asked);
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(move |request: &Request| {
                counted.fetch_add(1, Ordering::SeqCst);
                ResponseTemplate::new(200).set_body_raw(
                    format!("the bytes of {}", request.url.path()).into_bytes(),
                    "video/mp4",
                )
            })
            .mount(&server)
            .await;
        (server, asked)
    }

    fn fetcher(server: &wiremock::MockServer, dir: PathBuf) -> Fetcher {
        let cdn = CdnClient::new(
            UA,
            server.uri().parse().unwrap(),
            snob_ig::pace::CancelToken::default(),
        )
        .unwrap();
        Fetcher::with(cdn, dir).unwrap()
    }

    /// A reel's two tracks come whole from the CDN into the scratch
    /// directory, once each: a track already on disk is not fetched again.
    #[tokio::test]
    async fn a_reels_tracks_are_fetched_whole_from_the_cdn() {
        let (server, asked) = cdn().await;
        let tmp = tempfile::tempdir().unwrap();
        let client = client(false);
        let mut fetcher = fetcher(&server, tmp.path().join("reels"));
        let reel = reel(5, &server.uri());
        let chosen = tracks(&reel, size(700, 1200)).unwrap();

        let files = fetcher.fetch(&client, &reel, &chosen).await.unwrap();
        let video = std::fs::read_to_string(&files.video).unwrap();
        assert!(
            video.ends_with(&format!("reel-{}-v1280.mp4", reel.pk())),
            "{video}"
        );
        let audio = std::fs::read_to_string(files.audio.as_ref().unwrap()).unwrap();
        assert!(audio.ends_with("-audio.mp4"), "{audio}");
        assert_eq!(asked.load(Ordering::SeqCst), 2);

        let again = fetcher.fetch(&client, &reel, &chosen).await.unwrap();
        assert_eq!(again, files);
        assert_eq!(asked.load(Ordering::SeqCst), 2, "nothing fetched twice");
        assert!(
            std::fs::read_dir(tmp.path().join("reels"))
                .unwrap()
                .all(|entry| !entry.unwrap().path().to_string_lossy().ends_with(".part")),
            "no piece left behind"
        );
    }

    /// In a cooldown, or once canceled, no byte of a reel is fetched.
    #[tokio::test]
    async fn nothing_of_a_reel_is_fetched_in_a_cooldown() {
        let (server, asked) = cdn().await;
        let tmp = tempfile::tempdir().unwrap();
        let reel = reel(6, &server.uri());
        let chosen = tracks(&reel, size(270, 480)).unwrap();

        let mut fetcher = fetcher(&server, tmp.path().join("reels"));
        let error = fetcher
            .fetch(&client(true), &reel, &chosen)
            .await
            .unwrap_err();
        assert!(
            matches!(
                error.downcast_ref::<snob_ig::error::IgError>(),
                Some(snob_ig::error::IgError::InCooldown { .. })
            ),
            "{error:?}"
        );
        let canceled = client(false);
        canceled.pacer().cancel_token().cancel();
        let error = fetcher.fetch(&canceled, &reel, &chosen).await.unwrap_err();
        assert!(
            matches!(
                error.downcast_ref::<snob_ig::error::IgError>(),
                Some(snob_ig::error::IgError::Canceled)
            ),
            "{error:?}"
        );
        assert_eq!(asked.load(Ordering::SeqCst), 0);
    }

    /// A fetch dropped half-way, as the viewer moves on, leaves no piece of
    /// its file behind.
    #[tokio::test]
    async fn a_fetch_dropped_half_way_leaves_no_piece_behind() {
        use wiremock::{Mock, ResponseTemplate};

        let server = wiremock::MockServer::start().await;
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(b"late".to_vec(), "video/mp4")
                    .set_delay(Duration::from_secs(10)),
            )
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("reels");
        let client = client(false);
        let mut fetcher = fetcher(&server, dir.clone());
        let reel = reel(8, &server.uri());
        let chosen = tracks(&reel, size(270, 480)).unwrap();
        let on_disk = || std::fs::read_dir(&dir).unwrap().count();

        let mut fetching = Box::pin(fetcher.fetch(&client, &reel, &chosen));
        let started = Instant::now();
        while on_disk() == 0 {
            assert!(started.elapsed() < Duration::from_secs(5), "no piece begun");
            tokio::select! {
                biased;
                _ = &mut fetching => panic!("a file that never comes came"),
                () = tokio::time::sleep(Duration::from_millis(10)) => {}
            }
        }
        drop(fetching);
        assert_eq!(on_disk(), 0, "the piece begun is gone");
    }

    /// A reel's addresses are read again once thirty hours old by the wall
    /// clock, which counts the time a machine slept, and not before.
    #[tokio::test]
    async fn a_reels_addresses_are_read_again_once_thirty_hours_old() {
        let reel = reel(7, "https://scontent.cdninstagram.com");
        let served = reel.served_at().get();
        let lapse = i64::try_from(REFRESH_AFTER.as_millis()).unwrap();
        assert!(!lapsing(&reel, EpochMs::new(served + lapse - 1)));
        assert!(lapsing(&reel, EpochMs::new(served + lapse)));

        // A client with no tab: reading again is refused as it asks.
        let client = client(false);
        let kept = refreshed(&client, &reel, "/reels/x/").await.unwrap();
        assert_eq!(kept.served_at(), reel.served_at(), "fresh, not read again");
        let old = reel.clone().handed_out_at(EpochMs::new(served - lapse));
        let error = refreshed(&client, &old, "/reels/x/").await.unwrap_err();
        assert!(
            matches!(
                error.downcast_ref::<snob_ig::error::IgError>(),
                Some(snob_ig::error::IgError::Browser(_))
            ),
            "read again: {error:?}"
        );
    }

    /// Leaving a reel keeps the files of the nearest ones and removes the
    /// rest; leaving the section removes them all.
    #[tokio::test]
    async fn leaving_a_reel_keeps_the_files_of_the_nearest_and_leaving_removes_all() {
        let (server, _) = cdn().await;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("reels");
        let client = client(false);
        let mut fetcher = fetcher(&server, dir.clone());
        let mut reels = Vec::new();
        for n in 0..5 {
            let reel = reel(n, &server.uri());
            let chosen = tracks(&reel, size(270, 480)).unwrap();
            fetcher.fetch(&client, &reel, &chosen).await.unwrap();
            reels.push(reel.pk());
        }
        let on_disk = || std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(on_disk(), 10);
        fetcher.keep_only(&reels[1..1 + KEPT]);
        assert_eq!(on_disk(), 2 * KEPT);
        fetcher.clear();
        assert_eq!(on_disk(), 0);
    }
}
