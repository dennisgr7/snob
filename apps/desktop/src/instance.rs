use std::time::Duration;

use snob_engine::local::paths::AppPaths;
use snob_engine::platform::system::local_socket::{self, Endpoint, Listener};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

const INSTANCE: Endpoint = Endpoint {
    file: "desktop",
    pipe: "desktop",
};

const ACTIVATE_PREFIX: &str = "activate";

const MAX_LINE_BYTES: usize = 512;

const MAX_TOKEN_LEN: usize = 256;

const PATIENCE: Duration = Duration::from_secs(2);

const HANDOFF_WAIT: Duration = Duration::from_millis(250);

pub enum Instance {
    First(Listener),
    Second,
}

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

fn format_activate(token: Option<&str>) -> String {
    match token.and_then(sanitize_token) {
        Some(token) => format!("{ACTIVATE_PREFIX} {token}\n"),
        None => format!("{ACTIVATE_PREFIX}\n"),
    }
}

fn parse_activate(line: &str) -> Option<Option<String>> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line == ACTIVATE_PREFIX {
        return Some(None);
    }
    let rest = line.strip_prefix("activate ")?;
    Some(sanitize_token(rest).map(str::to_string))
}

fn parse_pid(line: &str) -> Option<u32> {
    let pid = line.trim().parse::<u32>().ok()?;
    (pid > 0).then_some(pid)
}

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

async fn read_bounded_line<R: tokio::io::AsyncRead + Unpin>(reader: R) -> std::io::Result<String> {
    let mut limited = BufReader::new(reader.take(MAX_LINE_BYTES as u64));
    let mut line = String::new();
    limited.read_line(&mut line).await?;
    Ok(line)
}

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

pub async fn serve(listener: Listener, activate: impl Fn() + Send + 'static) {
    serve_with_token(listener, move |_token| activate()).await;
}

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
