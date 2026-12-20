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
use snob_ig::pace::CancelToken;

use super::{Kind, MAX_STORY_BYTES, Story};
use crate::foundations::exit::ExitError;
use crate::foundations::host;
use crate::platform::ffmpeg::{self, Ffmpeg};
use crate::platform::files::{self, ABANDONED_AFTER};
use crate::session::app::Acting;
use snob_core::outcome::Outcome;

pub enum Saved {
    Now(PathBuf),
    Already(PathBuf),
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    File(PathBuf),
    Tracks {
        video: PathBuf,
        audio: Option<PathBuf>,
    },
}

pub async fn keep_shown(
    shown: &Shown,
    stem: &str,
    dir: &Path,
    ffmpeg: Option<&Ffmpeg>,
    cancel: &CancelToken,
) -> Result<Saved> {
    files::usable_stem(stem)?;
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    if let Some(existing) = already_saved(dir, stem) {
        return Ok(Saved::Already(existing));
    }
    sweep_stale_parts(dir, stem);
    let part = dir.join(format!("{stem}.{}.part", std::process::id()));
    let (from, extension) = match shown {
        Shown::Tracks {
            video,
            audio: Some(audio),
        } => {
            let ffmpeg = ffmpeg.ok_or_else(|| {
                anyhow!(
                    "a video's picture and its sound are joined with ffmpeg, and none was found"
                )
            })?;
            let part = files::Part(part);
            ffmpeg.join(video, audio, &part.0, cancel).await?;
            return files::place_new(&part.0, dir, stem, "mp4").map(Saved::Now);
        }
        Shown::Tracks { video, audio: None } => (video.clone(), Some("mp4")),
        Shown::File(file) => (file.clone(), None),
    };
    let (dir, stem) = (dir.to_path_buf(), stem.to_string());
    tokio::task::spawn_blocking(move || copied(&from, part, &dir, &stem, extension))
        .await
        .map_err(anyhow::Error::from)?
}

fn copied(
    from: &Path,
    part: PathBuf,
    dir: &Path,
    stem: &str,
    extension: Option<&'static str>,
) -> Result<Saved> {
    use std::io::Read as _;
    let mut copy = files::create_new(&part)?;
    let part = files::Part(part);
    let mut source =
        std::fs::File::open(from).with_context(|| format!("could not read {}", from.display()))?;
    let mut head = Vec::with_capacity(16);
    (&mut source)
        .take(16)
        .read_to_end(&mut head)
        .with_context(|| format!("could not read {}", from.display()))?;
    std::io::Write::write_all(&mut copy, &head)
        .and_then(|()| std::io::copy(&mut source, &mut copy).map(drop))
        .and_then(|()| copy.sync_all())
        .with_context(|| format!("could not write {}", part.0.display()))?;
    drop(copy);
    let extension = extension.unwrap_or_else(|| extension_of(&head));
    files::place_new(&part.0, dir, stem, extension).map(Saved::Now)
}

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

    sweep_stale_parts(dir, stem);
    let part = dir.join(format!("{stem}.{}.part", std::process::id()));
    let file = files::create_new(&part)?;
    let part = files::Part(part);
    let mut file = file;
    let downloaded = client.download_to(url, cap, &mut file).await?;
    file.sync_all()
        .with_context(|| format!("could not finish writing {}", part.0.display()))?;
    drop(file);
    files::place_new(&part.0, dir, stem, extension_of(&downloaded.head)).map(Saved::Now)
}

fn sweep_stale_parts(dir: &Path, stem: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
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

pub(crate) fn already_saved(dir: &Path, stem: &str) -> Option<PathBuf> {
    ["mp4", "webp", "png", "jpg"]
        .into_iter()
        .map(|ext| dir.join(format!("{stem}.{ext}")))
        .find(|candidate| candidate.is_file())
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Best {
    pub video: Track,
    pub audio: Option<Track>,
}

pub const MAX_BEST_BYTES: u64 = 512 * 1024 * 1024;

impl Best {
    fn bytes(&self) -> u64 {
        let video = self.video.bytes.unwrap_or(0);
        let audio = self.audio.as_ref().and_then(|a| a.bytes).unwrap_or(0);
        video.saturating_add(audio)
    }
}

#[derive(Debug, Clone)]
pub enum Videos {
    Compat { say_how: bool },
    Best(std::sync::Arc<Ffmpeg>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VideosAsked {
    pub quality: Option<VideoQuality>,
    pub ffmpeg: Option<PathBuf>,
}

impl VideosAsked {
    pub fn resolve(&self) -> Result<Videos> {
        Videos::resolve(self.quality, self.ffmpeg.as_deref())
    }
}

impl Videos {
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

    pub fn for_the_view() -> Self {
        Self::resolve(None, None).unwrap_or(Self::Compat { say_how: false })
    }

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

pub(crate) async fn stream_file(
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

pub(crate) fn smaller(file: &Named, why: &str) -> String {
    format!("{} is saved as the app's smaller file: {why}", file.what)
}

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

async fn fetch_track(client: &IgClient, url: &str, cap: u64, part: &Path) -> Result<u64> {
    let mut file = files::create_new(part)?;
    let cap = usize::try_from(cap).unwrap_or(usize::MAX);
    let downloaded = client.download_track_to(url, cap, &mut file).await?;
    file.sync_all()
        .with_context(|| format!("could not finish writing {}", part.display()))?;
    Ok(downloaded.len)
}

pub(crate) fn is_a_refusal(e: &anyhow::Error) -> bool {
    e.chain()
        .find_map(|cause| cause.downcast_ref::<IgError>())
        .is_some_and(|ig| ig.reaction() != Reaction::Retry)
}

pub fn was_canceled(e: &anyhow::Error) -> bool {
    e.chain()
        .any(|cause| matches!(cause.downcast_ref::<IgError>(), Some(IgError::Canceled)))
}

pub(crate) fn ends_the_run(e: &IgError) -> bool {
    e.stops_a_batch()
}

pub fn stopped_the_run(e: &anyhow::Error) -> bool {
    e.chain()
        .any(|cause| cause.downcast_ref::<IgError>().is_some_and(ends_the_run))
}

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

pub(crate) fn best_weight(file: &Named) -> u64 {
    joinable(file).0.map_or(0, Best::bytes)
}

pub async fn bytes_of(app: &Acting, story: &Story) -> Result<Vec<u8>> {
    let url = story
        .url
        .as_deref()
        .ok_or_else(|| anyhow!("Instagram described this story but offered no media for it"))?;
    Ok(app.client().download_capped(url, MAX_STORY_BYTES).await?)
}

pub fn extension_of(bytes: &[u8]) -> &'static str {
    let webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    match bytes {
        _ if bytes.get(4..8) == Some(b"ftyp") => "mp4",
        _ if webp => "webp",
        [0x89, b'P', b'N', b'G', ..] => "png",
        _ => "jpg",
    }
}

pub fn default_name(dir: &Path, username: &str, number: usize, extension: &str) -> Result<PathBuf> {
    files::default_path(dir, &format!("{}-{number}", printable(username)), extension)
}

pub fn stable_stem(username: &str, kind: &str, pk: &str) -> String {
    let pk: String = pk.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("{}-{kind}-{pk}", printable(username))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Bounds {
    pub bytes: Option<u64>,
    pub within: Option<std::time::Duration>,
}

impl Bounds {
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

#[derive(Debug, Clone)]
pub struct Told {
    pub file: Named,
    pub pk: String,
    pub kind: Kind,
}

pub(crate) struct Listed {
    pub(crate) file: Named,
    pub(crate) pk: Option<String>,
    pub(crate) kind: Option<String>,
    pub(crate) tried: u64,
    pub(crate) noted: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveMode {
    #[default]
    Directory,
    PathOrDir,
    Stdout,
}

impl SaveMode {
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

    pub fn resolve_videos(&self, videos: &VideosAsked) -> Result<Videos> {
        if *self == Self::Stdout {
            return Ok(Videos::Compat { say_how: false });
        }
        videos.resolve()
    }
}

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
            let parent = dir
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let directory = std::path::absolute(parent)
                .unwrap_or_else(|_| parent.to_path_buf())
                .to_string_lossy()
                .into_owned();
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
            Err(e) if stopped_the_run(&e) => return Err(e),
            Err(e) => {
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

pub async fn save_told(
    app: &Acting,
    about: saved::About,
    files: Vec<Told>,
    dir: &Path,
    bounds: Bounds,
) -> Result<saved::Saved> {
    save_told_with_mode(app, about, files, dir, SaveMode::Directory, bounds).await
}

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
            noted: file.best.is_some(),
            pk: Some(pk),
            kind: Some(kind.label().to_string()),
            file,
        })
        .collect();
    keep_listed_with_mode(app, files, dir, mode, bounds).await
}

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
