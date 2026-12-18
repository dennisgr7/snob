//! A reel's files for the player: the tracks it plays, chosen for the size
//! it is drawn at ([`tracks`]), and fetched whole from the CDN into the
//! session's scratch directory ([`Fetcher`]).
//!
//! - **The smallest video track at least as large as the decode size, else
//!   the largest**, then decoded at its own size and scaled up; and the one
//!   sound track. The decode size is the size shown, in physical pixels (the
//!   owner's full resolution).
//! - **A track in the codec the shipped ffmpeg decodes best, of those the
//!   manifest has** ([`plays`]): VP9 or H.264 before AV1, and a codec it does
//!   not decode only when it is all there is.
//! - **Chosen again for a larger track alone** ([`chosen_again`]), once the
//!   player says the column has grown: a smaller column keeps the track on
//!   disk and decodes it down.
//! - **Each file is preceded by the person's pace**
//!   (`Pacer::clear_for_the_person`): the CDN client has no pacer, and this
//!   is what stops the bytes in a cooldown or after a cancel.
//! - **One file at a time, the reel shown first** ([`Turns`]): when a file
//!   is done, the next goes to the reel on screen, then the one after it,
//!   then the one before, then the others in the order they were asked
//!   for. Nothing asked is dropped for a reel passed by, and a reel's rank
//!   is read when its turn is given, not when it was asked. The unit is the
//!   file, not the reel: the sound of a reel passed by never holds the
//!   video of the one shown behind it.
//! - **Addresses older than [`REFRESH_AFTER`] are read again** before a
//!   file is fetched ([`refreshed`], `media_info` asked of the reels tab).
//! - **The files of the [`KEPT`] nearest reels are kept** as the viewer
//!   moves ([`Fetcher::keep_only`]); leaving the section, a sign-out and a
//!   switch of account remove them all ([`Fetcher::clear`]).
//!
//! The page's own player never plays one: the tab's guard refuses every
//! video address the page would load (`guard::video_patterns`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use snob_core::EpochMs;
use snob_ig::client::CdnClient;
use snob_ig::model::dash::{self, Representation, Track};
use snob_ig::shortcode::MediaPk;

use super::reel::Reel;
use crate::actions::posts::MAX_POST_BYTES;
use crate::platform::system::sync::lock;
use crate::session::app::Acting;

/// How old a reel's addresses may be before they are read again: the
/// progressive file and the sound track lapsed 32.1 hours after the answer
/// at the soonest (the recording of 2026-11-22).
pub const REFRESH_AFTER: Duration = Duration::from_secs(30 * 60 * 60);

/// How many reels' files are kept: the current one, the one after it and
/// the three before it, so a quick scroll back fetches nothing again.
pub const KEPT: usize = 5;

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

/// How far down the list a track's codec is, the lower the better, for the
/// ffmpeg snob ships (`packaging/ffmpeg/build.sh`):
///
/// 0. VP9 and H.264, all the web's manifests held (369 and 8 of 377 video
///    tracks, the recording of 2026-11-22), and the two a graphics card
///    decodes for it on Windows. A track that names no codec is taken as one.
/// 1. AV1, which it decodes in software alone.
/// 2. Any other, which it does not decode.
fn plays(track: &Track) -> u8 {
    let starts = |known: &[&str]| {
        track
            .codecs
            .as_deref()
            .is_none_or(|codecs| known.iter().any(|known| codecs.starts_with(known)))
    };
    if starts(&["vp09", "vp9", "avc1", "avc3"]) {
        0
    } else if starts(&["av01"]) {
        1
    } else {
        2
    }
}

/// The tracks `reel` plays at `decode`: among those in the codec the shipped
/// ffmpeg decodes best ([`plays`]), the smallest video track
/// at least as large in both directions, else the largest, the lower
/// bandwidth between two of one size, and the sound. `None` when its
/// manifest reads as no video track with a size.
pub fn tracks(reel: &Reel, decode: Size) -> Option<Chosen> {
    let manifest = dash::manifest(reel.media().video_dash_manifest.as_deref()?)?;
    let mut sized: Vec<&Representation> = manifest
        .videos
        .iter()
        .filter(|video| video.track.width.is_some() && video.track.height.is_some())
        .collect();
    let best = sized.iter().map(|video| plays(&video.track)).min()?;
    sized.retain(|video| plays(&video.track) == best);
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

/// Whether `reel`'s addresses are older than [`REFRESH_AFTER`] at `now`, by
/// the wall clock, which counts the time a machine slept.
fn lapsing(reel: &Reel, now: EpochMs) -> bool {
    let age = now.get().saturating_sub(reel.served_at().get());
    u128::try_from(age).unwrap_or(0) >= REFRESH_AFTER.as_millis()
}

/// `reel` with its addresses read again from `from`, the current reel's
/// address, when they are older than [`REFRESH_AFTER`]; as it is otherwise.
pub async fn refreshed(app: &Acting, reel: &Reel, from: &str) -> Result<Reel> {
    if !lapsing(reel, snob_core::clock::now_ms()) {
        return Ok(reel.clone());
    }
    let media = app
        .client()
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

/// One of a reel's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Video,
    Audio,
}

impl Chosen {
    /// The files these tracks are, the video's first.
    pub fn parts(&self) -> Vec<Part> {
        let mut parts = vec![Part::Video];
        if self.audio.is_some() {
            parts.push(Part::Audio);
        }
        parts
    }
}

/// Where a file stands in the line ([`Turns::ticket`]): the order it was
/// asked for in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket(u64);

/// Who fetches the next file of a visit's reels: **one file at a time**,
/// the reel shown first, then the one after it, then the one before, then
/// the rest by their [`Ticket`]. A reel is named by its place in the feed.
#[derive(Default)]
pub struct Turns {
    line: std::sync::Mutex<Line>,
}

#[derive(Default)]
struct Line {
    shown: Option<usize>,
    /// A [`Turn`] is out.
    busy: bool,
    asked: u64,
    waiting: Vec<Waiting>,
}

struct Waiting {
    at: usize,
    ticket: Ticket,
    given: tokio::sync::oneshot::Sender<Turn>,
}

/// How soon the reel at `at` goes when `shown` is on screen, the lower the
/// sooner.
fn rank(at: usize, shown: Option<usize>) -> u8 {
    match shown {
        Some(shown) if at == shown => 0,
        Some(shown) if at == shown + 1 => 1,
        Some(shown) if at + 1 == shown => 2,
        _ => 3,
    }
}

impl Turns {
    /// A place in the line, taken when the reel's files are asked for.
    pub fn ticket(&self) -> Ticket {
        let mut line = lock(&self.line);
        line.asked += 1;
        Ticket(line.asked)
    }

    /// The reel at `at` is the one on screen; `None` when none is.
    pub fn show(&self, at: Option<usize>) {
        lock(&self.line).shown = at;
    }

    /// The turn of the reel at `at`, holding `ticket`: at once when no file
    /// is being fetched, else when its rank comes up.
    pub async fn turn(self: &Arc<Self>, at: usize, ticket: Ticket) -> Turn {
        let given = {
            let mut line = lock(&self.line);
            if !line.busy {
                line.busy = true;
                return Turn {
                    turns: Some(Arc::clone(self)),
                    at,
                    ticket,
                };
            }
            let (given, taken) = tokio::sync::oneshot::channel();
            line.waiting.push(Waiting { at, ticket, given });
            taken
        };
        Self::taken(given).await
    }

    async fn taken(taken: tokio::sync::oneshot::Receiver<Turn>) -> Turn {
        // Each waiting one is handed a turn or dropped with the line, which
        // outlives every caller holding it.
        taken.await.expect("a waiting turn is handed one")
    }

    /// Gives the turn to the waiting one ranked first, while `shown` is on
    /// screen; frees it when none waits.
    fn hand_over(self: &Arc<Self>) {
        let mut line = lock(&self.line);
        loop {
            let shown = line.shown;
            let Some(first) = line
                .waiting
                .iter()
                .enumerate()
                .min_by_key(|(_, waiting)| (rank(waiting.at, shown), waiting.ticket))
                .map(|(index, _)| index)
            else {
                line.busy = false;
                return;
            };
            let waiting = line.waiting.swap_remove(first);
            let turn = Turn {
                turns: Some(Arc::clone(self)),
                at: waiting.at,
                ticket: waiting.ticket,
            };
            // One that stopped waiting is passed over.
            match waiting.given.send(turn) {
                Ok(()) => return,
                Err(mut unwanted) => unwanted.turns = None,
            }
        }
    }

    #[cfg(test)]
    fn waiting(&self) -> usize {
        lock(&self.line).waiting.len()
    }
}

/// The right to fetch one file; dropping it hands the turn over.
pub struct Turn {
    turns: Option<Arc<Turns>>,
    at: usize,
    ticket: Ticket,
}

impl Turn {
    /// A turn for the same reel's next file, by the same ticket: given back
    /// and waited for again, so a reel ranked before it goes first.
    pub async fn again(mut self) -> Turn {
        let turns = self.turns.take().expect("a turn held");
        let (given, taken) = tokio::sync::oneshot::channel();
        lock(&turns.line).waiting.push(Waiting {
            at: self.at,
            ticket: self.ticket,
            given,
        });
        turns.hand_over();
        Turns::taken(taken).await
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(turns) = self.turns.take() {
            turns.hand_over();
        }
    }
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
    /// not there, from the CDN, sending `app`'s User-Agent and stopped
    /// by its cancel.
    pub fn new(app: &Acting, dir: PathBuf) -> Result<Self> {
        let client = app.client();
        let cdn = CdnClient::new(
            &client.session().user_agent,
            snob_ig::client::site(),
            client.pacer().cancel_token().clone(),
        )?
        .observed_by(crate::telemetry::requests::fetching(
            snob_core::telemetry::FetchPurpose::Reel,
        ));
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
    pub async fn fetch(&mut self, app: &Acting, reel: &Reel, chosen: &Chosen) -> Result<Files> {
        let video = self.part(app, reel, chosen, Part::Video).await?;
        let audio = match chosen.audio {
            Some(_) => Some(self.part(app, reel, chosen, Part::Audio).await?),
            None => None,
        };
        Ok(Files { video, audio })
    }

    /// One of `chosen`'s files of `reel`, as [`Self::fetch`] fetches each.
    pub async fn part(
        &mut self,
        app: &Acting,
        reel: &Reel,
        chosen: &Chosen,
        part: Part,
    ) -> Result<PathBuf> {
        let pk = reel.pk();
        match part {
            Part::Video => {
                let name = format!(
                    "{pk}-video-{}x{}.mp4",
                    chosen.video.width.unwrap_or(0),
                    chosen.video.height.unwrap_or(0)
                );
                self.file(app, pk, &name, &chosen.video).await
            }
            Part::Audio => {
                let track = chosen
                    .audio
                    .as_ref()
                    .ok_or_else(|| anyhow!("this reel has no sound track"))?;
                self.file(app, pk, &format!("{pk}-audio.mp4"), track).await
            }
        }
    }

    async fn file(
        &mut self,
        app: &Acting,
        pk: MediaPk,
        name: &str,
        track: &Track,
    ) -> Result<PathBuf> {
        let path = self.dir.join(name);
        if self.kept.iter().any(|(_, kept)| *kept == path) && path.is_file() {
            return Ok(path);
        }
        app.client().pacer().clear_for_the_person().await?;
        let mut part = crate::platform::files::Replacing::open(&path)?;
        self.cdn
            .download_to(&track.url, MAX_POST_BYTES, part.file())
            .await?;
        part.commit()?;
        self.kept.push((pk, path.clone()));
        Ok(path)
    }

    /// Removes the files of every reel but `nearest`'s, the current one and
    /// those around it (at most [`KEPT`] of them are meant).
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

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

    /// A column that grew is chosen for again only when a larger track now
    /// fits; one that shrank keeps the track on disk.
    #[test]
    fn a_larger_track_is_chosen_for_a_column_that_grew_and_none_for_one_that_shrank() {
        let reel = reel(4, "https://scontent.cdninstagram.com");
        let small = size(270, 480);
        let chosen = tracks(&reel, small).unwrap();

        let again = chosen_again(&reel, &chosen, size(1000, 1800)).expect("a larger track");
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
    }

    /// A reel whose manifest is `manifest`.
    fn reel_of(manifest: &str) -> Reel {
        let answer = json!({ "data": { Operation::ClipsHome.root_field(): {
            "edges": [{ "node": { "media": {
                "pk": "7",
                "product_type": "clips",
                "media_type": 2,
                "video_dash_manifest": manifest,
            }}}],
            "page_info": { "end_cursor": "c", "has_next_page": true },
        }}});
        let page = Connection::of(&answer).unwrap();
        Reel::new(page.items.into_iter().next().unwrap(), 1)
    }

    fn video(codecs: &str, width: u32, bandwidth: u32) -> String {
        format!(
            concat!(
                r#"<Representation id="{codecs}{width}" mimeType="video/mp4" codecs="{codecs}" "#,
                r#"width="{width}" height="{height}" bandwidth="{bandwidth}" frameRate="30">"#,
                r#"<BaseURL>https://scontent.cdninstagram.com/{codecs}-{width}.mp4</BaseURL>"#,
                r#"</Representation>"#
            ),
            codecs = codecs,
            width = width,
            height = width * 16 / 9,
            bandwidth = bandwidth,
        )
    }

    /// A track the shipped ffmpeg cannot decode is passed over, lighter or
    /// larger as it may be, while another can be played; alone, it is what
    /// there is.
    #[test]
    fn a_track_in_a_codec_the_shipped_ffmpeg_decodes_is_chosen_over_one_it_does_not() {
        let mixed = reel_of(&format!(
            "<MPD><Period><AdaptationSet>{}{}{}{}</AdaptationSet></Period></MPD>",
            video("av01.0.08M.08", 720, 500_000),
            video("vp09.00.31.08", 720, 900_000),
            video("avc1.64001f", 360, 300_000),
            video("hvc1.1.6.L120.90", 1080, 2_000_000),
        ));
        let pick = |w, h| tracks(&mixed, size(w, h)).unwrap().video.codecs.unwrap();
        assert_eq!(pick(700, 1200), "vp09.00.31.08", "not the lighter AV1");
        assert_eq!(pick(300, 500), "avc1.64001f");
        assert_eq!(pick(1080, 1920), "vp09.00.31.08", "not the larger HEVC");

        let without = reel_of(&format!(
            "<MPD><Period><AdaptationSet>{}{}</AdaptationSet></Period></MPD>",
            video("av01.0.08M.08", 720, 900_000),
            video("hvc1.1.6.L120.90", 720, 500_000),
        ));
        let chosen = tracks(&without, size(700, 1200)).unwrap();
        assert_eq!(
            chosen.video.codecs.as_deref(),
            Some("av01.0.08M.08"),
            "not the lighter HEVC"
        );

        let alone = reel_of(&format!(
            "<MPD><Period><AdaptationSet>{}</AdaptationSet></Period></MPD>",
            video("hvc1.1.6.L120.90", 720, 500_000),
        ));
        let chosen = tracks(&alone, size(700, 1200)).unwrap();
        assert_eq!(chosen.video.codecs.as_deref(), Some("hvc1.1.6.L120.90"));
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

    fn app(cooled: bool) -> Acting {
        let session = snob_core::session::Session::from_sessionid(
            "42%3Areels%3A1",
            UA,
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client =
            snob_ig::client::IgClient::new(session, Pacer::new(Arc::new(Cooled(cooled)))).unwrap();
        Acting::for_test_in_memory(
            client,
            crate::session::app::Viewer {
                pk: snob_core::Pk::new(42),
                username: None,
            },
        )
        .unwrap()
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
        let app = app(false);
        let mut fetcher = fetcher(&server, tmp.path().join("reels"));
        let reel = reel(5, &server.uri());
        let chosen = tracks(&reel, size(700, 1200)).unwrap();

        let files = fetcher.fetch(&app, &reel, &chosen).await.unwrap();
        let video = std::fs::read_to_string(&files.video).unwrap();
        assert!(
            video.ends_with(&format!("reel-{}-v1280.mp4", reel.pk())),
            "{video}"
        );
        let audio = std::fs::read_to_string(files.audio.as_ref().unwrap()).unwrap();
        assert!(audio.ends_with("-audio.mp4"), "{audio}");
        assert_eq!(asked.load(Ordering::SeqCst), 2);

        let again = fetcher.fetch(&app, &reel, &chosen).await.unwrap();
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
        let error = fetcher.fetch(&app(true), &reel, &chosen).await.unwrap_err();
        assert!(
            matches!(
                error.downcast_ref::<snob_ig::error::IgError>(),
                Some(snob_ig::error::IgError::InCooldown { .. })
            ),
            "{error:?}"
        );
        let canceled = app(false);
        canceled.cancel().cancel();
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
        let app = app(false);
        let mut fetcher = fetcher(&server, dir.clone());
        let reel = reel(8, &server.uri());
        let chosen = tracks(&reel, size(270, 480)).unwrap();
        let on_disk = || std::fs::read_dir(&dir).unwrap().count();

        let mut fetching = Box::pin(fetcher.fetch(&app, &reel, &chosen));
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
        let app = app(false);
        let kept = refreshed(&app, &reel, "/reels/x/").await.unwrap();
        assert_eq!(kept.served_at(), reel.served_at(), "fresh, not read again");
        let old = reel.clone().handed_out_at(EpochMs::new(served - lapse));
        let error = refreshed(&app, &old, "/reels/x/").await.unwrap_err();
        assert!(
            matches!(
                error.downcast_ref::<snob_ig::error::IgError>(),
                Some(snob_ig::error::IgError::BrowserOnly { .. })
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
        let app = app(false);
        let mut fetcher = fetcher(&server, dir.clone());
        let mut reels = Vec::new();
        for n in 0..KEPT + 2 {
            let reel = reel(n, &server.uri());
            let chosen = tracks(&reel, size(270, 480)).unwrap();
            fetcher.fetch(&app, &reel, &chosen).await.unwrap();
            reels.push(reel.pk());
        }
        let on_disk = || std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(on_disk(), 2 * (KEPT + 2));
        fetcher.keep_only(&reels[1..1 + KEPT]);
        assert_eq!(on_disk(), 2 * KEPT);
        fetcher.clear();
        assert_eq!(on_disk(), 0);
    }

    /// The line as the person moves: each reel held at its turn until the
    /// test lets go of it, `given` saying in which order turns came.
    struct Held {
        turns: Arc<Turns>,
        given: Arc<std::sync::Mutex<Vec<usize>>>,
        done: std::collections::HashMap<usize, tokio::sync::oneshot::Sender<()>>,
    }

    impl Held {
        fn new(turns: &Arc<Turns>) -> Self {
            Self {
                turns: Arc::clone(turns),
                given: Arc::default(),
                done: std::collections::HashMap::new(),
            }
        }

        fn ask(&mut self, at: usize) {
            let ticket = self.turns.ticket();
            let (turns, given) = (Arc::clone(&self.turns), Arc::clone(&self.given));
            let (done, until) = tokio::sync::oneshot::channel();
            self.done.insert(at, done);
            tokio::spawn(async move {
                let turn = turns.turn(at, ticket).await;
                lock(&given).push(at);
                let _ = until.await;
                drop(turn);
            });
        }

        async fn given(&self, count: usize) -> Vec<usize> {
            let started = Instant::now();
            while lock(&self.given).len() < count {
                assert!(started.elapsed() < Duration::from_secs(5), "no turn came");
                tokio::task::yield_now().await;
            }
            lock(&self.given).clone()
        }

        fn let_go(&mut self, at: usize) {
            let _ = self.done.remove(&at).unwrap().send(());
        }
    }

    /// With files of several reels waiting, the reel shown goes next, then
    /// the one after it, then the one before, then the rest in the order
    /// asked; each by where the person is when the turn is given, not when
    /// it was asked.
    #[tokio::test]
    async fn the_reel_shown_goes_first_then_its_neighbors_then_the_rest_in_order() {
        let turns = Arc::new(Turns::default());
        let first = turns.turn(9, turns.ticket()).await;
        let mut held = Held::new(&turns);
        for at in [10, 11, 12, 13, 14] {
            held.ask(at);
        }
        while turns.waiting() < 5 {
            tokio::task::yield_now().await;
        }
        turns.show(Some(12));
        drop(first);
        assert_eq!(held.given(1).await, [12]);
        // Back to reel 10 while reel 12's file comes.
        turns.show(Some(10));
        held.let_go(12);
        assert_eq!(held.given(2).await, [12, 10]);
        held.let_go(10);
        assert_eq!(held.given(3).await, [12, 10, 11]);
        held.let_go(11);
        assert_eq!(held.given(4).await, [12, 10, 11, 13], "the rest in order");
        held.let_go(13);
        assert_eq!(held.given(5).await, [12, 10, 11, 13, 14]);
        held.let_go(14);
    }

    /// One that stopped waiting is passed over, and the line goes on.
    #[tokio::test]
    async fn a_reel_no_longer_waiting_does_not_hold_the_line() {
        let turns = Arc::new(Turns::default());
        let first = turns.turn(1, turns.ticket()).await;
        let ticket = turns.ticket();
        let waiting = {
            let turns = Arc::clone(&turns);
            tokio::spawn(async move { drop(turns.turn(2, ticket).await) })
        };
        while turns.waiting() < 1 {
            tokio::task::yield_now().await;
        }
        waiting.abort();
        let _ = waiting.await;
        drop(first);
        let next = tokio::time::timeout(Duration::from_secs(5), turns.turn(3, turns.ticket()));
        assert!(next.await.is_ok(), "the line stalled");
        assert_eq!(turns.waiting(), 0);
    }

    /// Reels asked for while one's video comes are fetched a file at a
    /// time, the reel made current last first, then the rest by closeness,
    /// every file once: the sound of the reel that came first waits behind
    /// the video of the one shown.
    #[tokio::test]
    async fn the_files_of_the_reel_shown_come_before_those_of_reels_passed_by() {
        use wiremock::{Mock, Request, ResponseTemplate};

        let server = wiremock::MockServer::start().await;
        let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let first_video = reel(9, &server.uri());
        let first_video = tracks(&first_video, size(270, 480)).unwrap().video.url;
        let slow = first_video.trim_start_matches(&server.uri()).to_string();
        let counted = Arc::clone(&asked);
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(move |request: &Request| {
                let path = request.url.path().to_string();
                lock(&counted).push(path.clone());
                let answer =
                    ResponseTemplate::new(200).set_body_raw(b"bytes".to_vec(), "video/mp4");
                if path == slow {
                    answer.set_delay(Duration::from_millis(500))
                } else {
                    answer
                }
            })
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let app = std::rc::Rc::new(app(false));
        let fetcher = Arc::new(tokio::sync::Mutex::new(fetcher(
            &server,
            tmp.path().join("reels"),
        )));
        let turns = Arc::new(Turns::default());
        let holding = Arc::new(AtomicUsize::new(0));
        let prepare = |at: usize| {
            let ticket = turns.ticket();
            let (app, fetcher, turns, holding) = (
                std::rc::Rc::clone(&app),
                Arc::clone(&fetcher),
                Arc::clone(&turns),
                Arc::clone(&holding),
            );
            let reel = reel(at, &server.uri());
            tokio::task::spawn_local(async move {
                let chosen = tracks(&reel, size(270, 480)).unwrap();
                let mut turn: Option<Turn> = None;
                for part in chosen.parts() {
                    let held = match turn.take() {
                        Some(turn) => turn.again().await,
                        None => turns.turn(at, ticket).await,
                    };
                    assert_eq!(holding.fetch_add(1, Ordering::SeqCst), 0, "two at once");
                    let fetched = fetcher.lock().await.part(&app, &reel, &chosen, part).await;
                    holding.fetch_sub(1, Ordering::SeqCst);
                    fetched.unwrap();
                    turn = Some(held);
                }
            })
        };

        // `Acting` is not shared across threads: the prepares take turns on one.
        tokio::task::LocalSet::new()
            .run_until(async {
                turns.show(Some(9));
                let mut prepares = vec![prepare(9)];
                let started = Instant::now();
                while lock(&asked).is_empty() {
                    assert!(
                        started.elapsed() < Duration::from_secs(5),
                        "nothing fetched"
                    );
                    tokio::task::yield_now().await;
                }
                for at in 10..=13 {
                    prepares.push(prepare(at));
                }
                while turns.waiting() < 4 {
                    tokio::task::yield_now().await;
                }
                turns.show(Some(12));
                for prepare in prepares {
                    prepare.await.unwrap();
                }
            })
            .await;

        let file = |n: usize, part: &str| {
            let pk = snob_fake_ig::clips::reel_pk(n);
            match part {
                "audio" => format!("/media/reel-{pk}-audio.mp4"),
                _ => format!("/media/reel-{pk}-v480.mp4"),
            }
        };
        let order: Vec<String> = [
            (9, "video"),
            (12, "video"),
            (12, "audio"),
            (13, "video"),
            (13, "audio"),
            (11, "video"),
            (11, "audio"),
            (9, "audio"),
            (10, "video"),
            (10, "audio"),
        ]
        .into_iter()
        .map(|(n, part)| file(n, part))
        .collect();
        assert_eq!(*lock(&asked), order, "nothing dropped, nothing twice");
    }
}
