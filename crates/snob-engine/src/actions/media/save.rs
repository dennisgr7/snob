//! A download from the CDN: one story, the files of a post, and the document
//! that says what became of each.

use std::path::{Path, PathBuf};

use crate::store::config::VideoQuality;
use anyhow::{Context, Result, anyhow};
use serde::Serialize;
use snob_core::doc::media::SavedPicture;
use snob_core::doc::saved::{self, FailedFile, LeftFile, Past, Report, SavedFile};
use snob_core::model::printable;
use snob_ig::client::IgClient;
use snob_ig::error::{IgError, Reaction};
use snob_ig::model::dash::Track;

use super::{Kind, MAX_STORY_BYTES, Story};
use crate::foundations::exit::ExitError;
use crate::foundations::host;
use crate::platform::ffmpeg::{self, Ffmpeg};
use crate::platform::files::{self, ABANDONED_AFTER};
use crate::session::app::Acting;
use snob_core::outcome::Outcome;

/// What [`save_story`] found: the file it wrote, or the one already there.
pub enum Saved {
    Now(PathBuf),
    Already(PathBuf),
}

/// Saves one story under the name the listing implies, to disk as it arrives:
/// a video at its best when `videos` keeps its best tracks ([`save_file`]).
///
/// **Nothing is fetched for a story already on disk**, and the file is
/// written to `<stem>.<pid>.part` and put under its name once whole, never
/// over one that is there (`files::place_new`).
pub async fn save_story(
    app: &Acting,
    stem_base: &str,
    items: &[Story],
    number: usize,
    dir: &Path,
    videos: &Videos,
) -> Result<Saved> {
    let [file] = &story_files(stem_base, items, &[number], videos)[..] else {
        return Err(anyhow!("story {number} has no downloadable version"));
    };
    save_file(app, file, dir).await
}

/// [`save_story`] into `path`, replacing it as `-o` does, but only with a
/// file that arrived whole ([`save_file_to`]).
pub async fn save_story_to(
    app: &Acting,
    stem_base: &str,
    items: &[Story],
    number: usize,
    path: &Path,
    videos: &Videos,
) -> Result<()> {
    let [file] = &story_files(stem_base, items, &[number], videos)[..] else {
        return Err(anyhow!("story {number} has no downloadable version"));
    };
    save_file_to(app, file, path).await
}

/// Saves item `index` of `items` where the user works, as a view's key keeps
/// it, into `dir` under the name `-d` gives: **a video at its best when
/// `videos` keeps its tracks**, as `-d` saves it; otherwise the copy `seen`
/// fetched to look at, when there is one, and else the CDN's. Never over a
/// file already there. With it the sentence a video kept as the app's file
/// instead says.
pub async fn keep_story(
    app: &Acting,
    stem_base: &str,
    items: &[Story],
    index: usize,
    seen: Option<&Path>,
    videos: &Videos,
    dir: &Path,
) -> Result<(PathBuf, Option<String>)> {
    let number = index + 1;
    let [file] = &story_files(stem_base, items, &[number], videos)[..] else {
        return Err(anyhow!("story {number} has no downloadable version"));
    };
    if file.best.is_none()
        && let Some(seen) = seen.filter(|path| path.is_file())
    {
        let bytes = std::fs::read(seen)?;
        let path = dir.join(default_name(dir, stem_base, number, extension_of(&bytes))?);
        std::io::Write::write_all(&mut files::create_new(&path)?, &bytes)
            .with_context(|| format!("could not write {}", path.display()))?;
        return Ok((path, None));
    }
    match save_file_saying(app, file, dir).await? {
        (Saved::Now(path), said) => Ok((path, said)),
        (Saved::Already(path), _) => Err(anyhow!("{} is already here", path.display())),
    }
}

/// Stories `numbers` of `items` (counted from one) as files to save, each
/// `<stem_base>-<number>`, made ready as `videos` says. A number that is none
/// of them is a file with nothing to fetch, which a save refuses.
pub fn story_files(
    stem_base: &str,
    items: &[Story],
    numbers: &[usize],
    videos: &Videos,
) -> Vec<Named> {
    let files = numbers
        .iter()
        .map(|&number| {
            let stem = format!("{}-{number}", printable(stem_base));
            let what = format!("story {number}");
            match number.checked_sub(1).and_then(|i| items.get(i)) {
                Some(story) => story.file(number, stem, what),
                None => Named {
                    number,
                    stem,
                    url: None,
                    what,
                    cap: MAX_STORY_BYTES,
                    best: None,
                    ffmpeg: None,
                },
            }
        })
        .collect();
    videos.prepare(files)
}

/// Stories or a highlight's items `numbers` of `items` as files a download
/// told as a document saves ([`save_told`]), each under its
/// [`stable_stem`] with `kind` (`story` or `highlight`) the word in it, made
/// ready as `videos` says. A number that is none of them is left out.
pub fn told_files(
    username: &str,
    kind: &str,
    items: &[Story],
    numbers: &[usize],
    videos: &Videos,
) -> Vec<Told> {
    let found: Vec<(&Story, Named)> = numbers
        .iter()
        .filter_map(|&number| {
            let story = items.get(number.checked_sub(1)?)?;
            let file = story.file(
                number,
                stable_stem(username, kind, &story.pk),
                format!("{kind} {number}"),
            );
            Some((story, file))
        })
        .collect();
    let (stories, files): (Vec<&Story>, Vec<Named>) = found.into_iter().unzip();
    stories
        .into_iter()
        .zip(videos.prepare(files))
        .map(|(story, file)| Told {
            file,
            pk: story.pk.clone(),
            kind: story.kind,
        })
        .collect()
}

/// [`save_story`] for any file of the CDN: `url` saved into `dir` as
/// `<stem>.<extension>`, the extension read from the bytes, by the same steps
/// and for the same reasons.
///
/// **The stem passes `files::usable_stem` before anything is made of it.**
pub(crate) async fn save_named(
    client: &IgClient,
    stem: &str,
    url: Option<&str>,
    what: &str,
    cap: usize,
    dir: &Path,
) -> Result<Saved> {
    files::usable_stem(stem)?;
    if let Some(existing) = already_saved(dir, stem) {
        return Ok(Saved::Already(existing));
    }
    let url = url.ok_or_else(|| anyhow!("{what} has no downloadable version"))?;

    // The scratch name carries the process id, so two runs saving into the same
    // directory never share one: neither can unlink the other's half-written
    // download, nor publish the other's truncated bytes under the final name
    // with its rename.
    sweep_stale_parts(dir, stem);
    let part = dir.join(format!("{stem}.{}.part", std::process::id()));
    let file = files::create_new(&part)?;
    // Only once the file is this download's own: one found there is not.
    let part = files::Part(part);
    // Bound after `part`, so it is closed before `part` is removed.
    let mut file = file;
    let downloaded = client.download_to(url, cap, &mut file).await?;
    file.sync_all()
        .with_context(|| format!("could not finish writing {}", part.0.display()))?;
    drop(file);
    files::place_new(&part.0, dir, stem, extension_of(&downloaded.head)).map(Saved::Now)
}

/// Removes `.part` files for this stem that no live download can still own.
fn sweep_stale_parts(dir: &Path, stem: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // `user-3.part` and `user-3.<pid>.part` both belong to this stem;
        // `user-33.part` does not, which is what the dot after the stem asks.
        let ours = name
            .strip_prefix(stem)
            .is_some_and(|rest| rest.starts_with('.') && rest.ends_with(".part"));
        if !ours {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        if now
            .duration_since(modified)
            .is_ok_and(|age| age > ABANDONED_AFTER)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The file a story with this stem was saved to earlier, if any extension
/// `extension_of` can produce is already there.
pub(crate) fn already_saved(dir: &Path, stem: &str) -> Option<PathBuf> {
    ["mp4", "webp", "png", "jpg"]
        .into_iter()
        .map(|ext| dir.join(format!("{stem}.{ext}")))
        .find(|candidate| candidate.is_file())
}

/// Downloads all of them into a directory, each video as `videos` says.
pub async fn download_many(
    app: &Acting,
    stem_base: String,
    items: Vec<Story>,
    numbers: Vec<usize>,
    destination: Option<&Path>,
    videos: &Videos,
) -> Result<Outcome> {
    let files = story_files(&stem_base, &items, &numbers, videos);
    download_named(app, files, destination, "stories").await
}

/// One file of a [`download_named`]: the number it is reported under, the
/// name it is saved as (filtered, without its extension), where it is, what
/// a sentence calls it, and the ceiling on its size; and for a video, its
/// best tracks and the ffmpeg that joins them, when it is to be saved from
/// those ([`save_file`]).
#[derive(Debug, Clone)]
pub struct Named {
    pub number: usize,
    pub stem: String,
    pub url: Option<String>,
    pub what: String,
    pub cap: usize,
    pub best: Option<Best>,
    pub ffmpeg: Option<std::sync::Arc<Ffmpeg>>,
}

/// A video's widest track and its sound, from its DASH manifest, when they
/// are wider than its progressive file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Best {
    pub video: Track,
    pub audio: Option<Track>,
}

/// The ceiling on a video saved from its best tracks, the two together. The
/// largest best track of the capture of 2026-11-13 was 210.6 MB, past
/// [`crate::actions::posts::MAX_POST_BYTES`]; both stream to disk, so the ceiling is
/// only there so that something endless cannot fill it.
pub const MAX_BEST_BYTES: u64 = 512 * 1024 * 1024;

impl Best {
    /// What the two tracks say they weigh, together.
    fn bytes(&self) -> u64 {
        let video = self.video.bytes.unwrap_or(0);
        let audio = self.audio.as_ref().and_then(|a| a.bytes).unwrap_or(0);
        video.saturating_add(audio)
    }
}

/// What a run saves a post's or a story's videos as (`--quality`, or
/// `quality` in `watch.toml`).
#[derive(Debug, Clone)]
pub enum Videos {
    /// The progressive file; `say_how` when it is so because no ffmpeg was
    /// found, which a run that would have saved better says once.
    Compat { say_how: bool },
    /// The best tracks, joined by this ffmpeg.
    Best(std::sync::Arc<Ffmpeg>),
}

/// What a download was asked to save a video as, before ffmpeg is looked
/// for: `--quality` and `--ffmpeg`, or an agent's `quality`, as a request
/// carries them ([`Videos::resolve`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VideosAsked {
    pub quality: Option<VideoQuality>,
    pub ffmpeg: Option<PathBuf>,
}

impl VideosAsked {
    /// [`Videos::resolve`] of what was asked: refused, sending nothing,
    /// when best was asked and no ffmpeg is found.
    pub fn resolve(&self) -> Result<Videos> {
        Videos::resolve(self.quality, self.ffmpeg.as_deref())
    }
}

impl Videos {
    /// What `asked` and `named` (`--ffmpeg`) make of this run: best when
    /// ffmpeg is found and nothing else was asked, and `--quality best`
    /// with no ffmpeg refused before anything is asked of Instagram.
    pub fn resolve(asked: Option<VideoQuality>, named: Option<&Path>) -> Result<Self> {
        let found = Ffmpeg::find(named).map(std::sync::Arc::new);
        match (asked, found) {
            (Some(VideoQuality::Compat), _) => Ok(Self::Compat { say_how: false }),
            (_, Some(ffmpeg)) => Ok(Self::Best(ffmpeg)),
            (None, None) => Ok(Self::Compat { say_how: true }),
            (Some(VideoQuality::Best), None) => Err(ExitError::new(
                Outcome::Error,
                "--quality best joins a video's tracks with ffmpeg, and none was found",
            )
            .with_hint(format!(
                "install it ({}), or name it with --ffmpeg or {}",
                ffmpeg::how_to_install(),
                ffmpeg::ENV
            ))
            .into()),
        }
    }

    /// What the full-screen view keeps a video as: the run's default, which
    /// never fails.
    pub fn for_the_view() -> Self {
        Self::resolve(None, None).unwrap_or(Self::Compat { say_how: false })
    }

    /// `files` made ready to save as this says: each video's best tracks kept,
    /// with the ffmpeg that joins them, or dropped.
    pub fn prepare(&self, files: Vec<Named>) -> Vec<Named> {
        if matches!(self, Self::Compat { say_how: true }) && files.iter().any(|f| f.best.is_some())
        {
            host::info(&format!(
                "Videos are saved as the app's 720-wide file: with ffmpeg installed ({}), \
                 snob saves them at their best, joined into one MP4",
                ffmpeg::how_to_install()
            ));
        }
        files
            .into_iter()
            .map(|file| match self {
                Self::Best(ffmpeg) => Named {
                    ffmpeg: Some(std::sync::Arc::clone(ffmpeg)),
                    ..file
                },
                Self::Compat { .. } => Named { best: None, ..file },
            })
            .collect()
    }
}

/// `file` saved into `dir`: from its best tracks, joined by ffmpeg, when it has
/// them and an ffmpeg to join them; from its progressive file otherwise, and
/// when the join fails, which is said on standard error.
pub async fn save_file(app: &Acting, file: &Named, dir: &Path) -> Result<Saved> {
    save_file_with(app.client(), file, dir).await
}

async fn save_file_with(client: &IgClient, file: &Named, dir: &Path) -> Result<Saved> {
    let (saved, said) = save_file_saying_with(client, file, dir).await?;
    if let Some(said) = said {
        host::warn(&said);
    }
    Ok(saved)
}

/// [`save_file`], with what it would have said handed back rather than
/// written: a full-screen view draws on standard error, where a line written
/// in the middle of a frame breaks it, and shows the sentence in its own
/// note line instead.
pub(crate) async fn save_file_saying(
    app: &Acting,
    file: &Named,
    dir: &Path,
) -> Result<(Saved, Option<String>)> {
    save_file_saying_with(app.client(), file, dir).await
}

async fn save_file_saying_with(
    client: &IgClient,
    file: &Named,
    dir: &Path,
) -> Result<(Saved, Option<String>)> {
    // Before a path is made of it, as `save_named` asks: a video's tracks
    // are looked for and fetched under the stem first.
    files::usable_stem(&file.stem)?;
    let (best, mut said) = joinable(file);
    if let Some(best) = best {
        if let Some(existing) = already_saved(dir, &file.stem) {
            return Ok((Saved::Already(existing), None));
        }
        sweep_stale_parts(dir, &file.stem);
        match join_best(
            client,
            &file.stem,
            best,
            file.ffmpeg.as_deref(),
            dir,
            || async { Ok(()) },
        )
        .await
        {
            Ok(part) => {
                let placed = files::place_new(&part, dir, &file.stem, "mp4")?;
                return Ok((Saved::Now(placed), None));
            }
            // A stop, and a push-back: neither is a reason to go on to the
            // smaller file, which would be one more fetch after a refusal.
            Err(e) if stopped_the_run(&e) => return Err(e),
            Err(e) => said = Some(smaller(file, &format!("{e:#}"))),
        }
    }
    let saved = save_named(
        client,
        &file.stem,
        file.url.as_deref(),
        &file.what,
        file.cap,
        dir,
    )
    .await?;
    Ok((saved, said))
}

/// [`save_file`] into `path`, replacing it as `-o` does, but only with a
/// file that arrived whole.
pub async fn save_file_to(app: &Acting, file: &Named, path: &Path) -> Result<()> {
    if let Some(said) = save_file_to_saying(app, file, path).await? {
        host::warn(&said);
    }
    Ok(())
}

/// [`save_file_to`], with any smaller-file notice handed back instead of
/// printed directly.
pub(crate) async fn save_file_to_saying(
    app: &Acting,
    file: &Named,
    path: &Path,
) -> Result<Option<String>> {
    let client = app.client();
    let (best, mut said) = joinable(file);
    if let Some(best) = best {
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        match join_best(
            client,
            &file.stem,
            best,
            file.ffmpeg.as_deref(),
            dir,
            || async { Ok(()) },
        )
        .await
        {
            Ok(part) => {
                std::fs::rename(&part, path).map_err(|e| {
                    let _ = std::fs::remove_file(&part);
                    anyhow::Error::new(e).context(format!("could not replace {}", path.display()))
                })?;
                return Ok(None);
            }
            Err(e) if stopped_the_run(&e) => return Err(e),
            Err(e) => said = Some(smaller(file, &format!("{e:#}"))),
        }
    }
    let url = file
        .url
        .as_deref()
        .ok_or_else(|| anyhow!("{} has no downloadable version", file.what))?;
    let mut out = files::Replacing::open(path)?;
    client.download_to(url, file.cap, out.file()).await?;
    out.commit()?;
    Ok(said)
}

/// Streams `file` into `sink` as it arrives, capped at `file.cap`, returning
/// the byte count streamed.
pub async fn stream_file(
    app: &Acting,
    file: &Named,
    sink: &mut (impl std::io::Write + Send),
) -> Result<u64> {
    let url = file
        .url
        .as_deref()
        .ok_or_else(|| anyhow!("{} has no downloadable version", file.what))?;
    let downloaded = app.client().download_to(url, file.cap, sink).await?;
    Ok(downloaded.len)
}

/// The sentence for a video saved as the app's file because `why`.
pub(crate) fn smaller(file: &Named, why: &str) -> String {
    format!("{} is saved as the app's smaller file: {why}", file.what)
}

/// `file`'s best tracks, when they are to be what is saved: there are some,
/// the sound can be joined (or there is none to join), and they weigh no
/// more than [`MAX_BEST_BYTES`]; with the sentence that says so when they
/// do not, for the caller to say where it can.
pub(crate) fn joinable(file: &Named) -> (Option<&Best>, Option<String>) {
    let Some(best) = file.best.as_ref() else {
        return (None, None);
    };
    if best.audio.is_some() && file.ffmpeg.is_none() {
        return (None, None);
    }
    if best.bytes() > MAX_BEST_BYTES {
        let why = format!(
            "its best tracks weigh {} MB, past {} MB",
            best.bytes() / 1_000_000,
            MAX_BEST_BYTES / 1_000_000
        );
        return (None, Some(smaller(file, &why)));
    }
    (Some(best), None)
}

/// The best tracks of `stem` fetched into `dir` and joined into one MP4,
/// answered as the finished `.part` the caller moves into place.
#[cfg(test)]
pub(super) async fn joined(
    client: &IgClient,
    stem: &str,
    best: &Best,
    ffmpeg: Option<&Ffmpeg>,
    dir: &Path,
) -> Result<PathBuf> {
    join_best(client, stem, best, ffmpeg, dir, || async { Ok(()) }).await
}

/// The best tracks of `stem` fetched into `dir` and joined into one MP4,
/// calling `before_track` before each track is fetched from the CDN, answered
/// as the finished `.part` the caller moves into place.
pub(crate) async fn join_best<F, Fut>(
    client: &IgClient,
    stem: &str,
    best: &Best,
    ffmpeg: Option<&Ffmpeg>,
    dir: &Path,
    mut before_track: F,
) -> Result<PathBuf>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    files::usable_stem(stem)?;
    let pid = std::process::id();
    let video = dir.join(format!("{stem}.{pid}.v.part"));
    let audio = dir.join(format!("{stem}.{pid}.a.part"));
    let out = dir.join(format!("{stem}.{pid}.part"));
    let result = async {
        before_track().await?;
        let fetched = fetch_track(client, &best.video.url, MAX_BEST_BYTES, &video).await?;
        let (Some(track), Some(ffmpeg)) = (best.audio.as_ref(), ffmpeg) else {
            // A video with no sound is its video track alone.
            std::fs::rename(&video, &out)
                .with_context(|| format!("could not move {}", video.display()))?;
            return Ok(());
        };
        before_track().await?;
        fetch_track(
            client,
            &track.url,
            MAX_BEST_BYTES.saturating_sub(fetched),
            &audio,
        )
        .await?;
        ffmpeg
            .join(&video, &audio, &out, client.pacer().cancel_token())
            .await
    }
    .await;
    let _ = std::fs::remove_file(&video);
    let _ = std::fs::remove_file(&audio);
    match result {
        Ok(()) => Ok(out),
        Err(e) => {
            let _ = std::fs::remove_file(&out);
            Err(e)
        }
    }
}

/// One track from `url` into `part`, a file this creates, synced: its byte length.
async fn fetch_track(client: &IgClient, url: &str, cap: u64, part: &Path) -> Result<u64> {
    let mut file = files::create_new(part)?;
    let cap = usize::try_from(cap).unwrap_or(usize::MAX);
    let downloaded = client.download_track_to(url, cap, &mut file).await?;
    file.sync_all()
        .with_context(|| format!("could not finish writing {}", part.display()))?;
    Ok(downloaded.len)
}

/// [`download_many`] for any set of files of the CDN, each under the name it
/// carries: into `destination`, three at a time, past the ones that fail,
/// said at the end as so many of the `noun`.
pub async fn download_named(
    app: &Acting,
    files: Vec<Named>,
    destination: Option<&Path>,
    noun: &str,
) -> Result<Outcome> {
    use tokio::sync::Semaphore;
    use tokio::task::JoinSet;

    let client = app.client_shared();
    let dir = destination.unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;

    // Several in flight rather than one after another.
    let dir = std::sync::Arc::new(dir.to_path_buf());
    let slots = std::sync::Arc::new(Semaphore::new(STORY_DOWNLOADS_IN_FLIGHT));
    let total = files.len();
    let mut tasks = JoinSet::new();
    // Each task's number, for one that ends without saying what it saved.
    let mut numbers = std::collections::HashMap::new();
    for file in files {
        let (client, dir, slots) = (
            std::sync::Arc::clone(&client),
            std::sync::Arc::clone(&dir),
            std::sync::Arc::clone(&slots),
        );
        let number = file.number;
        let task = tasks.spawn(async move {
            // Nothing closes the semaphore, so this is the runtime shutting down.
            let _slot = slots
                .acquire_owned()
                .await
                .map_err(|_| anyhow!("its download could not start"))?;
            save_file_with(&client, &file, &dir).await
        });
        numbers.insert(task.id(), number);
    }

    let mut failed: Vec<(usize, String)> = Vec::new();
    while let Some(joined) = tasks.join_next_with_id().await {
        let (number, saved) = match joined {
            Ok((id, saved)) => (numbers.get(&id).copied().unwrap_or(0), saved),
            // A task that panicked, in a build that unwinds, failed its file
            // like any other failure: it is said, never skipped.
            Err(ended) => (
                numbers.get(&ended.id()).copied().unwrap_or(0),
                Err(anyhow!("its download stopped unexpectedly")),
            ),
        };
        match saved {
            // Numbered, because they finish in whichever order the network
            // decides and the listing's numbers are what the user reads.
            Ok(Saved::Now(path)) => host::info(&format!("Saved {number}: {}", path.display())),
            Ok(Saved::Already(path)) => {
                host::info(&format!("Already saved {number}: {}", path.display()));
            }
            Err(e) if was_canceled(&e) => {
                // The token is shared, so every download still running has
                // already answered `Canceled` or is about to; aborting only
                // stops their reports from arriving after "stopped".
                tasks.abort_all();
                return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
            }
            // A push-back, or the cooldown it started: the run ends, with no
            // further file asked for.
            Err(e) if stopped_the_run(&e) => {
                tasks.abort_all();
                return Err(e);
            }
            Err(e) => failed.push((number, e.to_string())),
        }
    }

    if failed.is_empty() {
        return Ok(Outcome::Ok);
    }
    failed.sort_by_key(|(number, _)| *number);
    let lines: Vec<String> = failed
        .iter()
        .map(|(number, why)| format!("{number}: {why}"))
        .collect();
    Err(ExitError::new(
        Outcome::Error,
        format!(
            "{} of {} {noun} could not be downloaded:\n{}",
            failed.len(),
            total,
            lines.join("\n")
        ),
    )
    .into())
}

/// Whether a failure answers every highlight after it: anything Instagram
/// said that is not worth retrying (`IgError::reaction`, the one authority).
pub(crate) fn is_a_refusal(e: &anyhow::Error) -> bool {
    e.chain()
        .find_map(|cause| cause.downcast_ref::<IgError>())
        .is_some_and(|ig| ig.reaction() != Reaction::Retry)
}

/// The closing sentence of a download that did not save everything: the
/// highlights that failed, and those never tried after a refusal, both
/// counted.
pub(crate) fn not_saved(failed: &[String], not_tried: &[usize], asked: usize) -> String {
    let mut lines = failed.to_vec();
    if !not_tried.is_empty() {
        let rest: Vec<String> = not_tried.iter().map(ToString::to_string).collect();
        lines.push(format!("not tried after that: {}", rest.join(", ")));
    }
    format!(
        "{} of {asked} highlights could not be fully saved:\n{}",
        failed.len() + not_tried.len(),
        lines.join("\n")
    )
}

/// How many stories download at once under `-d all` or a set.
const STORY_DOWNLOADS_IN_FLIGHT: usize = 3;

/// Whether a failed download was the user stopping it.
pub fn was_canceled(e: &anyhow::Error) -> bool {
    e.chain()
        .any(|cause| matches!(cause.downcast_ref::<IgError>(), Some(IgError::Canceled)))
}

/// Whether `e` ends the run whatever it was fetching, rather than failing one
/// file of several: the stop itself, a push-back of Instagram's, the cooldown
/// one started, and a wait past `--max-wait`.
///
/// **A loop over files that collects its failures asks this first.** A
/// push-back counted as one file that failed lets the files after it be asked
/// for, and the run end as a success, against "a hard stop on the first
/// push-back" (docs/instagram.md, "Hard lines").
pub(crate) fn ends_the_run(e: &IgError) -> bool {
    e.stops_a_batch()
}

/// [`ends_the_run`], for an error with its context around it.
pub fn stopped_the_run(e: &anyhow::Error) -> bool {
    e.chain()
        .any(|cause| cause.downcast_ref::<IgError>().is_some_and(ends_the_run))
}

/// `text` with every address in it replaced by the word: a failure's
/// sentence as a program is handed it (`post -d --json`, read by `snob
/// mcp`). **An error of the network names the address it was fetching**
/// (`reqwest` appends "for url (...)"), which for a file of the CDN is the
/// signed address no agent is handed (`answer::without_media_addresses`
/// makes null only a string that is an address as a whole).
pub(crate) fn without_addresses(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            if word.contains("://") {
                "(an address)"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What `file`'s best tracks are declared to weigh when they are what a
/// save tries first ([`joinable`]), and 0 when it goes straight to the one
/// file: what a save that ends with the smaller file, or with none, may
/// have fetched and thrown away, for a caller that bounds what it fetches.
pub(crate) fn best_weight(file: &Named) -> u64 {
    joinable(file).0.map_or(0, Best::bytes)
}

/// The bytes of one story, from the CDN.
pub async fn bytes_of(app: &Acting, story: &Story) -> Result<Vec<u8>> {
    let url = story
        .url
        .as_deref()
        .ok_or_else(|| anyhow!("Instagram described this story but offered no media for it"))?;
    Ok(app.client().download_capped(url, MAX_STORY_BYTES).await?)
}

/// What arrived, read from the bytes rather than from the URL.
pub fn extension_of(bytes: &[u8]) -> &'static str {
    let webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    match bytes {
        _ if bytes.get(4..8) == Some(b"ftyp") => "mp4",
        _ if webp => "webp",
        [0x89, b'P', b'N', b'G', ..] => "png",
        _ => "jpg",
    }
}

/// `someone-3.mp4`, next to whatever is already there.
pub fn default_name(dir: &Path, username: &str, number: usize, extension: &str) -> Result<PathBuf> {
    files::default_path(dir, &format!("{}-{number}", printable(username)), extension)
}

/// The stem a story or a highlight's item is saved under when what became of
/// the download is told as a document ([`save_told`]):
/// `<username>-<kind>-<pk>`.
///
/// **Named by what the item is, not by where it stands**: a tray's numbers
/// move as stories are added and expire, so a name built on one would later
/// be another story's, and a reader that comes back to the same directory
/// would take it for a file it has.
pub fn stable_stem(username: &str, kind: &str, pk: &str) -> String {
    let pk: String = pk.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("{}-{kind}-{pk}", printable(username))
}

/// What a download told as a document stops at ([`save_told`],
/// `posts::save_told`): the bytes it may fetch and the time it may take
/// before it starts no further file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Bounds {
    pub bytes: Option<u64>,
    pub within: Option<std::time::Duration>,
}

impl Bounds {
    /// The bound a run that has fetched `fetched` bytes since `started` is
    /// past, as an item it leaves says why.
    pub(crate) fn passed(&self, fetched: u64, started: std::time::Instant) -> Option<Past> {
        if self.bytes.is_some_and(|most| fetched >= most) {
            Some(Past::Bytes)
        } else if self.within.is_some_and(|most| started.elapsed() >= most) {
            Some(Past::Time)
        } else {
            None
        }
    }
}

/// One file of a download told as a document ([`save_told`]), with what
/// its listing says of it.
#[derive(Debug, Clone)]
pub struct Told {
    pub file: Named,
    pub pk: String,
    pub kind: Kind,
}

/// One file [`keep_listed`] saves, and what its row of the document says.
pub(crate) struct Listed {
    pub(crate) file: Named,
    pub(crate) pk: Option<String>,
    pub(crate) kind: Option<String>,
    /// What the best tracks weigh. Counted when they are fetched and the file
    /// kept is not them, and when the file fails after they may have been.
    /// `0` when the caller has none.
    pub(crate) tried: u64,
    /// The row carries `note`: how a video was saved.
    pub(crate) noted: bool,
}

/// How a download uses its destination path (`into`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveMode {
    /// Always a directory (created when missing); files go inside under their
    /// stable names, never overwriting.
    #[default]
    Directory,
    /// When one file is saved and `into` is not an existing directory, replace
    /// `into` itself; otherwise treat `into` as a directory.
    PathOrDir,
    /// Stream one file directly to standard output (`-o -`).
    Stdout,
}

impl SaveMode {
    /// Refuses a download to standard output that the request already says
    /// cannot go there: a terminal, several files named up front, or
    /// `--quality best`, which joins two tracks once both are whole.
    pub fn check_ahead(&self, items: &super::Selection, videos: &VideosAsked) -> Result<()> {
        if *self != Self::Stdout {
            return Ok(());
        }
        let count = match items {
            super::Selection::These(numbers) => Some(numbers.len()),
            super::Selection::All => None,
        };
        files::stdout_download_ahead(Some(Path::new("-")), count)?;
        if videos.quality == Some(VideoQuality::Best) {
            anyhow::bail!(
                "-o - streams one file as it arrives, and a video at its best is two \
                 joined once both are whole; save it to a file, or leave out --quality best"
            );
        }
        Ok(())
    }

    /// Resolves `videos` for this mode: standard output streams the
    /// progressive file without looking for ffmpeg.
    pub fn resolve_videos(&self, videos: &VideosAsked) -> Result<Videos> {
        if *self == Self::Stdout {
            return Ok(Videos::Compat { say_how: false });
        }
        videos.resolve()
    }
}

/// [`keep_listed`], handling a single file to standard output or to a named
/// path when `mode` asks for it.
pub(crate) async fn keep_listed_with_mode(
    app: &Acting,
    files: Vec<Listed>,
    dir: &Path,
    mode: SaveMode,
    bounds: Bounds,
) -> Result<Report> {
    match mode {
        SaveMode::Stdout => {
            files::one_file_to_stdout(files.len())?;
            let listed = &files[0];
            if app.cancel().is_canceled() {
                return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
            }
            let mut sink = files::StdoutSink::default();
            let streamed = stream_file(app, &listed.file, &mut sink).await;
            let bytes = streamed.as_ref().copied().unwrap_or(0);
            sink.finish(streamed)?;
            Ok(Report {
                directory: String::new(),
                saved: vec![SavedFile {
                    item: listed.file.number,
                    pk: listed.pk.clone(),
                    kind: listed.kind.clone(),
                    file: None,
                    bytes,
                    already: false,
                    note: None,
                }],
                failed: Vec::new(),
                left: Vec::new(),
                bytes,
            })
        }
        SaveMode::PathOrDir if files.len() == 1 && !dir.is_dir() => {
            let Listed {
                file,
                pk,
                kind,
                tried,
                noted,
            } = files.into_iter().next().expect("checked len == 1");
            if app.cancel().is_canceled() {
                return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
            }
            let directory = dir
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| parent.to_string_lossy().into_owned())
                .unwrap_or_default();
            let file_name = dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            match save_file_to_saying(app, &file, dir).await {
                Ok(note) => {
                    let bytes = std::fs::metadata(dir).map(|meta| meta.len()).unwrap_or(0);
                    let fetched = if note.is_some() {
                        bytes.saturating_add(tried)
                    } else {
                        bytes
                    };
                    let note = match note {
                        Some(said) => Some(Some(without_addresses(&said))),
                        None if noted => Some(None),
                        None => None,
                    };
                    Ok(Report {
                        directory,
                        saved: vec![SavedFile {
                            item: file.number,
                            pk,
                            kind,
                            file: file_name,
                            bytes,
                            already: false,
                            note,
                        }],
                        failed: Vec::new(),
                        left: Vec::new(),
                        bytes: fetched,
                    })
                }
                Err(e) if was_canceled(&e) => {
                    Err(ExitError::new(Outcome::Interrupted, "stopped").into())
                }
                Err(e) if stopped_the_run(&e) => Err(e),
                Err(e) => Ok(Report {
                    directory,
                    saved: Vec::new(),
                    failed: vec![FailedFile {
                        item: file.number,
                        why: without_addresses(&e.to_string()),
                    }],
                    left: Vec::new(),
                    bytes: tried,
                }),
            }
        }
        SaveMode::Directory | SaveMode::PathOrDir => keep_listed(app, files, dir, bounds).await,
    }
}

/// The loop [`save_told`] and a post's own telling share: each
/// file in order, a rest of `bounds` stopping the ones after it, a push-back
/// ending the run. A row carries `note` when [`Listed::noted`].
pub(crate) async fn keep_listed(
    app: &Acting,
    files: Vec<Listed>,
    dir: &Path,
    bounds: Bounds,
) -> Result<Report> {
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let directory = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let started = std::time::Instant::now();
    let (mut saved, mut failed, mut left) = (Vec::new(), Vec::new(), Vec::new());
    let mut fetched: u64 = 0;
    for Listed {
        file,
        pk,
        kind,
        tried,
        noted,
    } in files
    {
        if app.cancel().is_canceled() {
            return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
        }
        if let Some(why) = bounds.passed(fetched, started) {
            left.push(LeftFile {
                item: file.number,
                why,
            });
            continue;
        }
        let kept = if noted {
            save_file_saying(app, &file, &directory).await
        } else {
            save_file(app, &file, &directory)
                .await
                .map(|kept| (kept, None))
        };
        match kept {
            Ok((kept, note)) => {
                let (path, already) = match kept {
                    Saved::Now(path) => (path, false),
                    Saved::Already(path) => (path, true),
                };
                let bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                if !already {
                    fetched = fetched.saturating_add(bytes);
                    // A note is the best tracks given up for the smaller file:
                    // both were fetched.
                    if note.is_some() {
                        fetched = fetched.saturating_add(tried);
                    }
                }
                saved.push(SavedFile {
                    item: file.number,
                    pk,
                    kind,
                    file: path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned()),
                    bytes,
                    already,
                    note: noted.then(|| note.map(|note| without_addresses(&note))),
                });
            }
            Err(e) if was_canceled(&e) => {
                return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
            }
            // A push-back, or the cooldown it started: the run ends, with no
            // further file asked for.
            Err(e) if stopped_the_run(&e) => return Err(e),
            Err(e) => {
                // What it may have fetched before it failed counts too.
                fetched = fetched.saturating_add(tried);
                failed.push(FailedFile {
                    item: file.number,
                    why: without_addresses(&e.to_string()),
                });
            }
        }
    }
    Ok(Report {
        directory: directory.to_string_lossy().into_owned(),
        saved,
        failed,
        left,
        bytes: fetched,
    })
}

/// Saves `files` into the directory `dir`, made when it is not there, one
/// after another, and answers with the document of what the download is of
/// (`about`, an account's stories or one highlight's items) and what became
/// of each file: its name, its size, whether an earlier run had saved it, and
/// for a video tried at its best a `note`; what failed and why; what a bound
/// of `bounds` left for a next call. `posts::save_told` is the same for a
/// post's items. **Kept whatever became of them**: a file that failed makes
/// it an error that carries the document ([`saved::Saved::not_all_saved`]).
pub async fn save_told(
    app: &Acting,
    about: saved::About,
    files: Vec<Told>,
    dir: &Path,
    bounds: Bounds,
) -> Result<saved::Saved> {
    save_told_with_mode(app, about, files, dir, SaveMode::Directory, bounds).await
}

/// [`save_told`], using `mode` for a single file to `-o FILE` or `-o -`.
pub async fn save_told_with_mode(
    app: &Acting,
    about: saved::About,
    files: Vec<Told>,
    dir: &Path,
    mode: SaveMode,
    bounds: Bounds,
) -> Result<saved::Saved> {
    let report = told_report(app, files, dir, mode, bounds).await?;
    Ok(saved::Saved { about, report })
}

async fn told_report(
    app: &Acting,
    files: Vec<Told>,
    dir: &Path,
    mode: SaveMode,
    bounds: Bounds,
) -> Result<Report> {
    let files = files
        .into_iter()
        .map(|Told { file, pk, kind }| Listed {
            tried: best_weight(&file),
            // A video tried at its best says how it was saved, as a post's
            // does; every other row keeps its shape.
            noted: file.best.is_some(),
            pk: Some(pk),
            kind: Some(kind.label().to_string()),
            file,
        })
        .collect();
    keep_listed_with_mode(app, files, dir, mode, bounds).await
}

/// `bytes`, the profile picture of `username`, saved into `dir`, a directory
/// made when it is not there, under `<account>-<digest>` and never over a
/// file that is: `already` when an earlier run saved the same picture, which
/// is not written again.
pub fn save_picture(username: &str, bytes: &[u8], dir: &Path) -> Result<SavedPicture> {
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let directory = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let extension = extension_of(bytes);
    let stem = format!("{}-{}", printable(username), super::short_digest(bytes));
    let name = format!("{stem}.{extension}");
    let already = directory.join(&name).is_file();
    if !already {
        let dest = directory.join(files::default_path(&directory, &stem, extension)?);
        std::io::Write::write_all(&mut files::create_new(&dest)?, bytes)
            .with_context(|| format!("could not write {}", dest.display()))?;
    }
    Ok(SavedPicture {
        directory: Some(directory.to_string_lossy().into_owned()),
        file: name,
        already,
    })
}

/// Replaces any path in `text` rooted at `dir` (as given or absolute) so an
/// agent never sees a path on this computer: a file
/// inside `dir` becomes its name alone, and `dir` itself becomes
/// "the destination directory".
pub fn without_dir(text: &str, dir: &Path) -> String {
    let mut roots: Vec<String> = Vec::with_capacity(2);
    if let Ok(abs) = std::path::absolute(dir) {
        let abs = abs.to_string_lossy().into_owned();
        if !abs.is_empty() {
            roots.push(abs);
        }
    }
    let given = dir.to_string_lossy().into_owned();
    if !given.is_empty() && !roots.contains(&given) {
        roots.push(given);
    }
    // Longest first so an absolute path wins over a shorter prefix.
    roots.sort_by_key(|root| std::cmp::Reverse(root.len()));
    let mut out = text.to_string();
    for root in roots {
        let root = root.trim_end_matches(['/', '\\']);
        if root.is_empty() {
            continue;
        }
        for sep in ['/', '\\'] {
            let prefix = format!("{root}{sep}");
            out = out.replace(&prefix, "");
        }
        out = out.replace(root, "the destination directory");
    }
    out
}

/// `error` with every path rooted at `dir` removed from its message and
/// cause chain, so an agent never sees a path on this computer.
pub fn without_dir_error(error: anyhow::Error, dir: &Path) -> anyhow::Error {
    let message = error.to_string();
    let scrubbed = without_dir(&message, dir);
    let any_changed = scrubbed != message
        || error
            .chain()
            .skip(1)
            .any(|cause| without_dir(&cause.to_string(), dir) != cause.to_string());
    if !any_changed {
        return error;
    }
    if let Some(exit) = error.downcast_ref::<ExitError>() {
        return exit.map_text(|text| without_dir(text, dir)).into();
    }
    let chain: Vec<String> = error
        .chain()
        .map(|cause| without_dir(&cause.to_string(), dir))
        .collect();
    anyhow::anyhow!("{}", chain.join(": "))
}
