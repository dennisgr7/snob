use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, anyhow, bail};
use snob_desktop::control::{Answer, CONTROL, Node, Pointing, Request, Said};
use snob_engine::local::paths::AppPaths;
use snob_engine::platform::system::local_socket::{self, Stream};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, ReadHalf, WriteHalf};

pub const SOON: Duration = Duration::from_secs(30);

const CLOSES_WITHIN: Duration = Duration::from_secs(10);

const TAKEN_DOWN_WITHIN: Duration = Duration::from_secs(60);

const ENDED_WITHIN_LINES: usize = 400;

const LAST_SAID: usize = 8;

#[derive(Clone, Default)]
pub struct Start {
    pub instagram: Option<String>,
    pub dark: bool,
    pub more_contrast: bool,
    pub reduce_motion: bool,
    pub text_scale: Option<f32>,
    pub locale: Option<String>,
    pub browsers: usize,
    pub fixed_storage: bool,
    pub fixed_now: Option<i64>,
    pub hidden: bool,
    pub still_reels: bool,
    pub feed_fixtures: bool,
    pub through_the_browser: bool,
    pub no_ffmpeg: bool,
    pub unrecorded: bool,
    pub log: Option<&'static str>,
}

pub struct Driven {
    child: Child,
    pub paths: AppPaths,
    reading: tokio::io::Lines<BufReader<ReadHalf<Stream>>>,
    writing: WriteHalf<Stream>,
    pub started: Instant,
    pub answered_after: Duration,
    pub film: Option<(PathBuf, usize)>,
}

fn arguments(root: &Path, start: &Start) -> Vec<String> {
    let mut args = vec![
        "--test-root".to_string(),
        root.display().to_string(),
        "--simulate-system".to_string(),
        "--browsers".to_string(),
        start.browsers.max(1).to_string(),
    ];
    if let Some(instagram) = &start.instagram {
        args.extend(["--instagram".to_string(), instagram.clone()]);
    }
    for (on, name) in [
        (start.dark, "--dark"),
        (start.more_contrast, "--more-contrast"),
        (start.reduce_motion, "--reduce-motion"),
        (start.fixed_storage, "--fixed-storage"),
        (start.hidden, "--hidden-window"),
        (start.still_reels, "--still-reels"),
        (start.feed_fixtures, "--feed-fixtures"),
        (start.through_the_browser, "--through-the-browser"),
    ] {
        if on {
            args.push(name.to_string());
        }
    }
    if let Some(scale) = start.text_scale {
        args.extend(["--text-scale".to_string(), scale.to_string()]);
    }
    if let Some(locale) = &start.locale {
        args.extend(["--locale".to_string(), locale.clone()]);
    }
    if let Some(at) = start.fixed_now {
        args.extend(["--fixed-now".to_string(), at.to_string()]);
    }
    args
}

pub fn spawn(exe: &Path, root: &Path, start: &Start) -> anyhow::Result<Child> {
    let mut cmd = Command::new(exe);
    cmd.args(arguments(root, start))
        .env_remove("SNOB_LOG")
        .env_remove("SNOB_FLAGS")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for recording in snob_engine::telemetry::setting::VARIABLES {
        cmd.env_remove(recording);
    }
    if start.unrecorded {
        cmd.env("SNOB_TELEMETRY", "0");
    }
    if let Some(log) = start.log {
        cmd.env("SNOB_LOG", log);
    }
    if start.no_ffmpeg {
        cmd.env("SNOB_FFMPEG", "missing");
    } else {
        cmd.env_remove("SNOB_FFMPEG");
    }
    cmd.spawn()
        .with_context(|| format!("starting {}", exe.display()))
}

impl Driven {
    pub async fn start(exe: &Path, root: &Path, start: &Start) -> anyhow::Result<Self> {
        let started = Instant::now();
        let mut child = spawn(exe, root, start)?;
        let paths = AppPaths::rooted_at(root);
        let stream = loop {
            match local_socket::connect(&paths, &CONTROL).await {
                Ok(stream) => break stream,
                Err(_) if started.elapsed() < SOON => {
                    if let Some(status) = child.try_wait()? {
                        bail!("the app left before it could be driven: {status}");
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(e) => {
                    let _ = child.kill();
                    return Err(e).context("the app never listened for the test");
                }
            }
        };
        let (reading, writing) = tokio::io::split(stream);
        let mut driven = Self {
            child,
            paths,
            reading: BufReader::new(reading).lines(),
            writing,
            started,
            answered_after: Duration::ZERO,
            film: None,
        };
        driven.look().await?;
        driven.answered_after = started.elapsed();
        Ok(driven)
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub async fn ask(&mut self, request: Request) -> anyhow::Result<Answer> {
        let acted = !matches!(
            request,
            Request::Look | Request::Draw | Request::Capture { .. } | Request::Quit
        );
        let answer = self.asked(request).await?;
        if acted && let Some((folder, frames)) = self.film.clone() {
            let frame = folder.join(format!("{frames:03}.png"));
            let capture = Request::Capture {
                to: frame,
                pointed: true,
            };
            if self.asked(capture).await.is_ok() {
                self.film = Some((folder, frames + 1));
            }
        }
        Ok(answer)
    }

    async fn asked(&mut self, request: Request) -> anyhow::Result<Answer> {
        let mut line = serde_json::to_vec(&request)?;
        line.push(b'\n');
        self.writing.write_all(&line).await?;
        self.writing.flush().await?;
        let answered = tokio::time::timeout(SOON, self.reading.next_line())
            .await
            .map_err(|_| anyhow!("the app did not answer {request:?}"))??
            .ok_or_else(|| anyhow!("the app hung up on {request:?}"))?;
        let answer: Answer = serde_json::from_str(&answered)?;
        match &answer.error {
            Some(why) => bail!("{request:?}: {why}"),
            None => Ok(answer),
        }
    }

    pub async fn look(&mut self) -> anyhow::Result<Answer> {
        self.ask(Request::Look).await
    }

    pub async fn draw(&mut self) -> anyhow::Result<Answer> {
        self.ask(Request::Draw).await
    }

    pub async fn until(
        &mut self,
        what: &str,
        wanted: impl Fn(&Answer) -> bool,
    ) -> anyhow::Result<Answer> {
        let since = Instant::now();
        loop {
            let seen = self.look().await?;
            if wanted(&seen) {
                return Ok(seen);
            }
            if since.elapsed() > SOON {
                bail!(
                    "never got to: {what}. The screen is \"{}\", the status {:?}, last said {:?}",
                    seen.screen,
                    seen.status,
                    seen.announced
                );
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    pub async fn until_screen(&mut self, screen: &str) -> anyhow::Result<Answer> {
        self.until(&format!("the {screen} screen"), |seen| {
            seen.screen == screen
        })
        .await
    }

    pub async fn until_settings(&mut self) -> anyhow::Result<Answer> {
        self.until("the settings", |seen| seen.settings).await
    }

    pub async fn click(&mut self, id: &str) -> anyhow::Result<Answer> {
        self.ask(Request::Click { id: id.to_string() }).await
    }

    pub async fn press(&mut self, key: &str) -> anyhow::Result<Answer> {
        self.ask(Request::Press {
            key: key.to_string(),
        })
        .await
    }

    pub async fn type_in(&mut self, text: &str) -> anyhow::Result<Answer> {
        self.ask(Request::Type {
            text: text.to_string(),
        })
        .await
    }

    pub async fn copy(&mut self, text: &str) -> anyhow::Result<Answer> {
        self.ask(Request::Copy {
            text: text.to_string(),
        })
        .await
    }

    pub async fn say(&mut self, said: Said) -> anyhow::Result<Answer> {
        self.ask(Request::System { say: said }).await
    }

    pub async fn capture(&mut self, to: &Path) -> anyhow::Result<()> {
        self.capture_as(to, false).await
    }

    pub async fn capture_as(&mut self, to: &Path, pointed: bool) -> anyhow::Result<()> {
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        self.ask(Request::Capture {
            to: to.to_path_buf(),
            pointed,
        })
        .await
        .map(drop)
    }

    pub async fn resize(&mut self, width: f32, height: f32) -> anyhow::Result<Answer> {
        self.ask(Request::Resize { width, height }).await
    }

    pub async fn point(&mut self, x: f32, y: f32, act: Pointing) -> anyhow::Result<Answer> {
        self.ask(Request::Pointer { x, y, act }).await
    }

    pub fn log(&self) -> String {
        let folder = snob_engine::platform::log::dir(&self.paths);
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "log"))
            .collect();
        files.sort();
        files.reverse();
        files
            .iter()
            .filter_map(|file| std::fs::read_to_string(file).ok())
            .collect()
    }

    pub fn keep_owners_log(&self, folder: &Path, name: &str) {
        let log = self.paths.data_dir().join("browser-owner.log");
        if log.exists() && std::fs::create_dir_all(folder).is_ok() {
            let _ = std::fs::copy(log, folder.join(format!("{name}.browser-owner.log")));
        }
    }

    pub fn keep_logs(&self, folder: &Path, name: &str) -> Option<PathBuf> {
        std::fs::create_dir_all(folder).ok()?;
        self.keep_owners_log(folder, name);
        let log = folder.join(format!("{name}.log"));
        std::fs::write(&log, self.log()).ok()?;
        Some(log)
    }

    fn recent_log(&self, most: usize) -> Vec<String> {
        snob_engine::platform::log::Files::open(&snob_engine::platform::log::dir(&self.paths))
            .map(|files| files.recent(most))
            .unwrap_or_default()
    }

    fn ended(&self) -> bool {
        let lines = self.recent_log(ENDED_WITHIN_LINES);
        let last = |msg: &str| {
            let said = format!("\"msg\":\"{msg}\"");
            lines.iter().rposition(|line| line.contains(&said))
        };
        last("the app ended")
            .is_some_and(|ended| last("the app started").is_none_or(|started| ended > started))
    }

    pub async fn quit(mut self) -> anyhow::Result<()> {
        let _ = self.ask(Request::Quit).await;
        let since = Instant::now();
        let mut ended = false;
        while self.child.try_wait()?.is_none() {
            let waited = since.elapsed();
            if !ended && waited > CLOSES_WITHIN {
                ended = self.ended();
                if !ended {
                    let last = self.recent_log(LAST_SAID).join("\n");
                    self.child.kill()?;
                    bail!("the app did not close when asked. The last it logged:\n{last}");
                }
            }
            if waited > CLOSES_WITHIN + TAKEN_DOWN_WITHIN {
                self.child.kill()?;
                bail!(
                    "the app ended when asked, and the system had not taken its process down {} s later",
                    waited.as_secs()
                );
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok(())
    }
}

impl Drop for Driven {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn node<'a>(seen: &'a Answer, id: &str) -> anyhow::Result<&'a Node> {
    seen.nodes
        .iter()
        .find(|node| node.id == id)
        .ok_or_else(|| anyhow!("nothing is called {id} on the {} screen", seen.screen))
}

pub fn label(seen: &Answer, id: &str) -> anyhow::Result<String> {
    Ok(node(seen, id)?.label.clone().unwrap_or_default())
}

pub fn expect(holds: bool, what: impl FnOnce() -> String) -> anyhow::Result<()> {
    if holds { Ok(()) } else { bail!(what()) }
}

pub fn expect_eq<T: PartialEq + std::fmt::Debug>(
    found: T,
    wanted: T,
    what: &str,
) -> anyhow::Result<()> {
    expect(found == wanted, || {
        format!("{what}: found {found:?}, expected {wanted:?}")
    })
}
