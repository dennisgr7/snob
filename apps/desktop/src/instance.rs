//! One instance: a second start of the app hands over to the first, which
//! comes to the front, and leaves. **The command line is no instance of the
//! app**: both run at once, and the engine's own locks keep them apart.
//!
//! The first instance listens where only this user reaches it
//! (`snob_engine::platform::system::local_socket`), one listener per data directory, so a test
//! build in its sandbox is never taken for the real app. On Windows the first
//! replies with its PID so the second grants it foreground permission
//! (`AllowSetForegroundWindow`) before activation; on Linux the second forwards
//! `XDG_ACTIVATION_TOKEN` when present in its environment.

use std::time::Duration;

use snob_engine::local::paths::AppPaths;
use snob_engine::platform::system::local_socket::{self, Endpoint, Listener};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

/// Where the first instance listens.
const INSTANCE: Endpoint = Endpoint {
    file: "desktop",
    pipe: "desktop",
};

/// Prefix of what a second start says to the first.
const ACTIVATE_PREFIX: &str = "activate";

/// Maximum size of one IPC message line in bytes.
const MAX_LINE_BYTES: usize = 512;

/// Maximum length of a forwarded `XDG_ACTIVATION_TOKEN`.
const MAX_TOKEN_LEN: usize = 256;

/// How long either end waits for the other.
const PATIENCE: Duration = Duration::from_secs(2);

/// How long the first waits for the second to grant foreground permission
/// after sending its PID before activating anyway.
const HANDOFF_WAIT: Duration = Duration::from_millis(250);

/// Which start this is.
pub enum Instance {
    /// The first: it listens for those that come after.
    First(Listener),
    /// Another already runs, and was told to come to the front.
    Second,
}

/// Validates and trims an `XDG_ACTIVATION_TOKEN` value so control characters
/// or oversized strings never cross the IPC line.
fn sanitize_token(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_TOKEN_LEN
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b.is_ascii_whitespace())
    {
        return None;
    }
    Some(trimmed)
}

/// Formats the activation request line sent by a second start.
fn format_activate(token: Option<&str>) -> String {
    match token.and_then(sanitize_token) {
        Some(token) => format!("{ACTIVATE_PREFIX} {token}\n"),
        None => format!("{ACTIVATE_PREFIX}\n"),
    }
}

/// Parses an activation line: `Some(None)` for bare `activate`, `Some(Some(token))`
/// when a valid activation token was carried, or `None` for any other message.
fn parse_activate(line: &str) -> Option<Option<String>> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line == ACTIVATE_PREFIX {
        return Some(None);
    }
    let rest = line.strip_prefix("activate ")?;
    Some(sanitize_token(rest).map(str::to_string))
}

/// Parses the running instance's PID reply line.
fn parse_pid(line: &str) -> Option<u32> {
    let pid = line.trim().parse::<u32>().ok()?;
    (pid > 0).then_some(pid)
}

/// Grants the running Windows instance permission to take foreground focus.
#[cfg(windows)]
fn allow_foreground(pid: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: `pid` is a plain process identifier; a failure is harmless and
    // leaves Windows' default foreground policy intact.
    let ok = unsafe { AllowSetForegroundWindow(pid) };
    if ok == 0 {
        tracing::debug!(pid, "AllowSetForegroundWindow was not granted");
    }
}

#[cfg(not(windows))]
fn allow_foreground(_pid: u32) {}

/// Reads a single newline-terminated line bounded to [`MAX_LINE_BYTES`].
async fn read_bounded_line<R: tokio::io::AsyncRead + Unpin>(reader: R) -> std::io::Result<String> {
    let mut limited = BufReader::new(reader.take(MAX_LINE_BYTES as u64));
    let mut line = String::new();
    limited.read_line(&mut line).await?;
    Ok(line)
}

/// Claims the place of the first instance, or hands over to whoever has it.
///
/// **A listener that does not answer is not waited on forever**: a first
/// instance that hangs must not keep the app from ever opening again, so the
/// second start gives up on it and still leaves, having changed nothing.
pub async fn claim(paths: &AppPaths) -> std::io::Result<Instance> {
    paths.ensure_dirs().map_err(std::io::Error::other)?;
    if let Some(listener) = local_socket::bind(paths, &INSTANCE)? {
        return Ok(Instance::First(listener));
    }
    let token = if cfg!(target_os = "linux") {
        std::env::var("XDG_ACTIVATION_TOKEN").ok()
    } else {
        None
    };
    let message = format_activate(token.as_deref());
    let handed_over = async {
        let mut first = local_socket::connect(paths, &INSTANCE).await?;
        first.write_all(message.as_bytes()).await?;
        first.flush().await?;
        // Read the first instance's PID reply (if sent) so Windows can grant
        // foreground permission before the first activates its window; also
        // keeps the peer connected long enough for macOS peer-cred checks.
        let mut reply = String::new();
        let mut limited = BufReader::new((&mut first).take(MAX_LINE_BYTES as u64));
        match limited.read_line(&mut reply).await {
            Ok(n) if n > 0 => {
                if let Some(pid) = parse_pid(&reply) {
                    allow_foreground(pid);
                }
            }
            Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => return Err(e),
            _ => {}
        }
        Ok(())
    };
    match tokio::time::timeout(PATIENCE, handed_over).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!(error = %e, "the running app could not be told to open"),
        Err(_) => tracing::warn!("the running app did not answer"),
    }
    Ok(Instance::Second)
}

/// Listens for later starts, calling `activate` for each, until dropped.
pub async fn serve(listener: Listener, activate: impl Fn() + Send + 'static) {
    serve_with_token(listener, move |_token| activate()).await;
}

/// Listens for later starts, calling `activate` with any forwarded Linux
/// `XDG_ACTIVATION_TOKEN`, until dropped.
pub async fn serve_with_token(
    mut listener: Listener,
    activate: impl Fn(Option<String>) + Send + 'static,
) {
    loop {
        let mut stream = match listener.accept().await {
            Ok(stream) => stream,
            Err(e) => {
                tracing::warn!(error = %e, "the app stopped listening for a second start");
                return;
            }
        };
        let heard = tokio::time::timeout(PATIENCE, read_bounded_line(&mut stream)).await;
        if let Ok(Ok(line)) = heard
            && let Some(token) = parse_activate(&line)
        {
            // Reply with our PID so a Windows second start can grant
            // foreground permission before we activate, then wait briefly for
            // the client to finish and close.
            let reply = format!("{}\n", std::process::id());
            if stream.write_all(reply.as_bytes()).await.is_ok() {
                let _ = stream.flush().await;
                let mut drain = [0u8; 16];
                let _ = tokio::time::timeout(HANDOFF_WAIT, stream.read(&mut drain)).await;
            }
            tracing::info!(has_token = token.is_some(), "a second start handed over");
            activate(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn activation_messages_round_trip_and_reject_control_characters() {
        assert_eq!(format_activate(None), "activate\n");
        assert_eq!(parse_activate("activate\n"), Some(None));
        assert_eq!(parse_activate("activate\r\n"), Some(None));
        assert_eq!(parse_activate("nope\n"), None);

        let with_token = format_activate(Some("abc-123_XYZ"));
        assert_eq!(with_token, "activate abc-123_XYZ\n");
        assert_eq!(
            parse_activate(&with_token),
            Some(Some("abc-123_XYZ".to_string()))
        );

        assert_eq!(format_activate(Some("bad\ntoken")), "activate\n");
        assert_eq!(format_activate(Some("has space")), "activate\n");
        assert_eq!(format_activate(Some(&"a".repeat(300))), "activate\n");
        assert_eq!(parse_activate("activate bad\x07\n"), Some(None));
    }

    #[test]
    fn pid_replies_parse_positive_integers_only() {
        assert_eq!(parse_pid("12345\n"), Some(12345));
        assert_eq!(parse_pid("0\n"), None);
        assert_eq!(parse_pid("not-a-pid\n"), None);
    }

    #[tokio::test]
    async fn a_second_start_hands_over_to_the_first_and_leaves() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());

        let Instance::First(listener) = claim(&paths).await.unwrap() else {
            panic!("nothing else runs in a new directory");
        };
        let activated = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&activated);
        let serving = tokio::spawn(serve(listener, move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }));

        for _ in 0..2 {
            assert!(matches!(claim(&paths).await.unwrap(), Instance::Second));
        }
        for _ in 0..100 {
            if activated.load(Ordering::SeqCst) == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(activated.load(Ordering::SeqCst), 2);
        serving.abort();
    }

    #[tokio::test]
    async fn another_data_directory_is_another_app() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = claim(&AppPaths::rooted_at(one.path())).await.unwrap();
        let elsewhere = claim(&AppPaths::rooted_at(other.path())).await.unwrap();
        assert!(matches!(first, Instance::First(_)));
        assert!(matches!(elsewhere, Instance::First(_)));
    }
}
