use std::ffi::OsString;
use std::process::Stdio;
use std::time::Duration;

use std::sync::Arc;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::Notify;

use snob_core::outcome::Outcome;

pub const GRACE: Duration = crate::jobs::GRACE;

const TICK_WITHIN: Duration = Duration::from_secs(5);

const STDERR_KEPT: usize = 4 * 1024;

const MOST_OUTPUT: usize = 64 << 20;

const MOST_SAID: usize = 4 << 20;

const NEVER_INHERITED: &[&str] = crate::jobs::NEVER_INHERITED;

#[derive(Debug)]
pub struct Finished {
    pub code: Outcome,
    pub json: Option<Value>,
    pub text: String,
    pub error: Option<Value>,
    pub said: String,
    pub served: Vec<Value>,
}

#[derive(Debug, Clone)]
pub struct Launch {
    pub exe: std::path::PathBuf,
    pub globals: Vec<OsString>,
    started_from: Option<Stamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl Stamp {
    fn of(path: &std::path::Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

fn upgraded(then: Option<&Stamp>, now: Option<&Stamp>) -> bool {
    match (then, now) {
        (_, None) => true,
        (Some(then), Some(now)) => then != now,
        (None, Some(_)) => false,
    }
}

impl Launch {
    pub fn new(exe: std::path::PathBuf, globals: Vec<OsString>) -> Self {
        let started_from = Stamp::of(&exe);
        Self {
            exe,
            globals,
            started_from,
        }
    }

    pub fn upgraded(&self) -> bool {
        upgraded(self.started_from.as_ref(), Stamp::of(&self.exe).as_ref())
    }

    fn command(&self, args: &[String]) -> Command {
        let mut command = Command::new(&self.exe);
        command
            .args(&self.globals)
            .arg("--stop-when-stdin-closes")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in NEVER_INHERITED {
            command.env_remove(name);
        }
        #[cfg(windows)]
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP);
        #[cfg(unix)]
        command.process_group(0);
        command
    }

    pub async fn run<F>(
        &self,
        args: &[String],
        stop: impl std::future::Future<Output = ()>,
        every: Duration,
        mut tick: impl FnMut(Duration) -> F,
    ) -> anyhow::Result<Finished>
    where
        F: std::future::Future<Output = ()>,
    {
        let mut child = self.command(args).spawn()?;
        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");

        let over = Arc::new(Notify::new());
        let out = tokio::spawn(within(stdout, MOST_OUTPUT, Arc::clone(&over)));
        let err = tokio::spawn(within(stderr, MOST_SAID, Arc::clone(&over)));
        let stop = async {
            tokio::select! {
                () = stop => {}
                () = over.notified() => {}
            }
        };

        let started = tokio::time::Instant::now();
        let mut beat = tokio::time::interval_at(started + every, every);
        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tokio::pin!(stop);
        let status = loop {
            tokio::select! {
                status = child.wait() => break status?,
                () = &mut stop, if stdin.is_some() => {
                    drop(stdin.take());
                    match tokio::time::timeout(GRACE, child.wait()).await {
                        Ok(status) => break status?,
                        Err(_) => {
                            child.kill().await?;
                            break child.wait().await?;
                        }
                    }
                }
                _ = beat.tick() => {
                    let _ = tokio::time::timeout(TICK_WITHIN, tick(started.elapsed())).await;
                }
            }
        };

        let (Some(out), Some(err)) = (out.await??, err.await??) else {
            return Ok(too_much());
        };
        Ok(read(status.code(), &out, &String::from_utf8_lossy(&err)))
    }
}

async fn within(
    mut from: impl AsyncRead + Unpin,
    most: usize,
    over: Arc<Notify>,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut kept = Vec::new();
    let one_more = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
    (&mut from).take(one_more).read_to_end(&mut kept).await?;
    if kept.len() <= most {
        return Ok(Some(kept));
    }
    drop(kept);
    over.notify_one();
    tokio::io::copy(&mut from, &mut tokio::io::sink()).await?;
    Ok(None)
}

fn too_much() -> Finished {
    Finished {
        code: Outcome::Error,
        json: None,
        text: String::new(),
        error: None,
        said: format!(
            "snob printed more than this server reads of one answer ({} MiB of output, {} MiB \
             of messages), so it was stopped and nothing it printed is handed back; what it \
             had already done stands",
            MOST_OUTPUT >> 20,
            MOST_SAID >> 20
        ),
        served: Vec::new(),
    }
}

fn read(code: Option<i32>, out: &[u8], err: &str) -> Finished {
    let text = String::from_utf8_lossy(out);
    let json = serde_json::from_str::<Value>(text.trim()).ok().or_else(|| {
        let lines: Option<Vec<Value>> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).ok())
            .collect();
        lines.filter(|lines| !lines.is_empty()).map(Value::Array)
    });
    let error = err
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .and_then(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|value| value.get("error").is_some());
    let said = match err.len().checked_sub(STDERR_KEPT) {
        Some(from) => {
            let from = (from..err.len())
                .find(|i| err.is_char_boundary(*i))
                .unwrap_or(err.len());
            err[from..].to_string()
        }
        None => err.to_string(),
    };
    let served = err
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .filter_map(|value| value.get("progress").cloned())
        .filter(|progress| progress["event"] == "served")
        .collect();
    let text = match json {
        Some(_) => String::new(),
        None => text.into_owned(),
    };
    Finished {
        code: code.map_or(Outcome::Interrupted, |number| {
            from_number(
                number,
                error.as_ref().and_then(|e| e["error"]["reason"].as_str()),
            )
        }),
        json,
        text,
        error,
        said,
        served,
    }
}

fn from_number(number: i32, reason: Option<&str>) -> Outcome {
    crate::exit::outcome_told(number, reason).unwrap_or(Outcome::Error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_and_an_error_line_are_both_read() {
        let finished = read(
            Some(5),
            b"{\"a\":1}\n",
            "a sentence\n{\"viewer\":null,\"error\":{\"code\":\"rate_limited\"}}\n",
        );
        assert_eq!(finished.code, Outcome::RateLimited);
        assert_eq!(finished.json.unwrap()["a"], 1);
        assert_eq!(finished.error.unwrap()["error"]["code"], "rate_limited");
    }

    #[test]
    fn ndjson_is_read_as_an_array() {
        let finished = read(Some(0), b"{\"a\":1}\n{\"a\":2}\n", "");
        assert_eq!(finished.json.unwrap().as_array().unwrap().len(), 2);
        assert!(finished.error.is_none());
    }

    #[test]
    fn a_sentence_on_standard_error_is_not_taken_for_an_error_object() {
        let finished = read(Some(1), b"", "{\"not\":\"an error\"}\n");
        assert!(finished.error.is_none());
        assert_eq!(finished.code, Outcome::Error);
    }

    #[tokio::test]
    async fn output_past_the_cap_is_kept_nowhere_and_still_read_to_its_end() {
        use tokio::io::AsyncWriteExt as _;

        let over = Arc::new(Notify::new());
        let kept = within(&b"abcd"[..], 4, Arc::clone(&over)).await.unwrap();
        assert_eq!(kept.as_deref(), Some(&b"abcd"[..]));
        let asked = tokio::time::timeout(Duration::from_millis(20), over.notified()).await;
        assert!(asked.is_err(), "nothing went past the cap");

        let (mut child, ours) = tokio::io::duplex(8);
        let reading = tokio::spawn(within(ours, 4, Arc::clone(&over)));
        child.write_all(&[b'x'; 1000]).await.unwrap();
        drop(child);
        assert_eq!(reading.await.unwrap().unwrap(), None);
        tokio::time::timeout(Duration::from_secs(5), over.notified())
            .await
            .expect("the stop was asked for");
    }

    #[test]
    fn a_child_that_printed_too_much_is_a_failed_call() {
        let stopped = too_much();
        assert_eq!(stopped.code, Outcome::Error);
        assert!(stopped.json.is_none() && stopped.text.is_empty());
        let told = crate::answer::from_walk(
            crate::answer::WalkKind::List {
                offset: 0,
                limit: None,
                paginate: true,
            },
            stopped,
        );
        assert!(told.failed);
        assert!(told.whole.is_none());
        assert_eq!(told.body["error"]["code"], "error");
        let message = told.body["error"]["message"].as_str().unwrap();
        assert!(message.contains("more than this server reads"), "{message}");
        assert!(told.body.get("items").is_none());
    }

    #[test]
    fn a_long_standard_error_keeps_its_end() {
        let long = "\u{2192}".repeat(STDERR_KEPT);
        let finished = read(Some(1), b"", &long);
        assert!(finished.said.len() <= STDERR_KEPT);
        assert!(finished.said.ends_with('\u{2192}'));
    }

    #[test]
    fn a_deleted_binary_is_reported_as_an_upgrade() {
        let at = |len, secs| Stamp {
            len,
            modified: Some(std::time::UNIX_EPOCH + Duration::from_secs(secs)),
        };
        assert!(upgraded(Some(&at(10, 1)), None));
        assert!(upgraded(None, None));
        assert!(upgraded(Some(&at(10, 1)), Some(&at(10, 2))));
        assert!(upgraded(Some(&at(10, 1)), Some(&at(11, 1))));
        assert!(!upgraded(Some(&at(10, 1)), Some(&at(10, 1))));
        assert!(!upgraded(None, Some(&at(10, 1))));
    }

    #[test]
    fn a_binary_moved_aside_is_an_upgrade_and_one_left_alone_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("snob");
        std::fs::write(&exe, b"one").unwrap();
        let launch = Launch::new(exe.clone(), Vec::new());
        assert!(!launch.upgraded());
        std::fs::rename(&exe, tmp.path().join("snob.old")).unwrap();
        assert!(launch.upgraded());
    }

    #[test]
    fn the_mcp_key_never_reaches_a_child() {
        let launch = Launch::new(std::path::PathBuf::from("snob"), Vec::new());
        let command = launch.command(&["status".to_string()]);
        let removed: Vec<&std::ffi::OsStr> = command
            .as_std()
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name)
            .collect();
        for name in ["SNOB_MCP_KEY", "SNOB_MCP_TOKEN", "SNOB_IGNORE_COOLDOWN"] {
            assert!(
                removed.contains(&std::ffi::OsStr::new(name)),
                "{name} reaches the child: {removed:?}"
            );
        }
    }

    #[test]
    fn a_number_no_code_has_is_a_failure() {
        assert_eq!(from_number(130, None), Outcome::Interrupted);
        assert_eq!(from_number(2, None), Outcome::Error);
        assert_eq!(from_number(-1, None), Outcome::Error);
        assert_eq!(
            from_number(6, Some("consent_required")),
            Outcome::Interrupted
        );
        assert_eq!(from_number(5, Some("budget_wait")), Outcome::Interrupted);
        assert_eq!(from_number(5, None), Outcome::RateLimited);
    }
}
