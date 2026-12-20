use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use snob_ig::pace::CancelToken;

use crate::platform::system::sync::lock;

static TOKEN: OnceLock<Root> = OnceLock::new();

struct Root {
    stop: CancelToken,
    adopted: bool,
}

static BY_THE_SYSTEM: AtomicBool = AtomicBool::new(false);

static ON_STDIN_EOF: AtomicBool = AtomicBool::new(false);

static BEFORE_EXIT: OnceLock<fn()> = OnceLock::new();

pub fn before_a_forced_exit(undo: fn()) {
    let _ = BEFORE_EXIT.set(undo);
}

pub fn stop_when_stdin_closes() {
    ON_STDIN_EOF.store(true, Ordering::SeqCst);
}

static PARENT: std::sync::Mutex<Option<crate::platform::system::parent::Parent>> =
    std::sync::Mutex::new(None);

pub fn stop_when_parent_exits(detached_command: bool) {
    if !crate::platform::system::parent::worth_watching(crate::platform::system::parent::situation(
        detached_command,
    )) {
        return;
    }
    let parent = crate::platform::system::parent::arm();
    *lock(&PARENT) = Some(parent);
}

fn parent_gone() -> Option<tokio::sync::mpsc::Receiver<()>> {
    let parent = lock(&PARENT).take()?;
    let (gone, heard) = tokio::sync::mpsc::channel(1);
    std::thread::spawn(move || {
        parent.wait();
        let _ = gone.blocking_send(());
    });
    Some(heard)
}

fn stdin_closed() -> tokio::sync::mpsc::Receiver<()> {
    let (closed, heard) = tokio::sync::mpsc::channel(1);
    std::thread::spawn(move || {
        wait_for_the_end_of_stdin();
        let _ = closed.blocking_send(());
    });
    heard
}

#[cfg(unix)]
fn wait_for_the_end_of_stdin() {
    use std::io::Read;
    let mut stdin = std::io::stdin().lock();
    let mut sink = [0u8; 256];
    while matches!(stdin.read(&mut sink), Ok(n) if n > 0) {}
}

#[cfg(windows)]
fn wait_for_the_end_of_stdin() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    const EVERY: std::time::Duration = std::time::Duration::from_millis(250);

    let handle = std::io::stdin().as_raw_handle();
    let mut sink = [0u8; 256];
    loop {
        let mut available: u32 = 0;
        // SAFETY: `handle` is this process's standard input, which stays open
        // for the life of the process; the only out-pointer is to a local, and
        // a null buffer of size zero asks for the count alone.
        let peeked = unsafe {
            PeekNamedPipe(
                handle,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        };
        if peeked == 0 {
            return;
        }
        if available == 0 {
            std::thread::sleep(EVERY);
            continue;
        }
        let mut read: u32 = 0;
        let wanted = available.min(sink.len() as u32);
        // SAFETY: the same handle; `sink` is a local buffer at least `wanted`
        // bytes long, `read` a local, and no overlapped structure is passed,
        // so the read is synchronous and over when this returns. It does not
        // wait: the pipe already holds `wanted` bytes.
        let ok = unsafe {
            ReadFile(
                handle,
                sink.as_mut_ptr(),
                wanted,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || read == 0 {
            return;
        }
    }
}

pub(crate) fn adopt(stop: CancelToken) -> Result<(), CancelToken> {
    TOKEN
        .set(Root {
            stop,
            adopted: true,
        })
        .map_err(|root| root.stop)
}

pub fn root() -> CancelToken {
    match TOKEN.get() {
        Some(root) => root.stop.clone(),
        None => install(),
    }
}

pub fn run_stop() -> CancelToken {
    run_stop_under(&root())
}

pub(crate) fn run_stop_under(stop: &CancelToken) -> CancelToken {
    match TOKEN.get() {
        Some(Root {
            stop: root,
            adopted: false,
        }) => root.clone(),
        _ => stop.child(),
    }
}

pub fn interrupted() -> bool {
    TOKEN.get().is_some_and(|root| root.stop.is_canceled())
}

pub fn asked_by_the_system() -> bool {
    BY_THE_SYSTEM.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Person,
    System,
}

pub fn install() -> CancelToken {
    TOKEN
        .get_or_init(|| {
            let token = CancelToken::default();
            let copy = token.clone();

            tokio::spawn(async move {
                let mut asked = Requests::listen();
                let Some(first) = asked.next().await else {
                    return;
                };
                if first == Asked::Person {
                    eprintln!(
                        "\nStopping and saving what has been fetched... (Ctrl+C again to quit now)"
                    );
                } else {
                    BY_THE_SYSTEM.store(true, Ordering::SeqCst);
                }
                copy.cancel();

                if let Some(second) = asked.next().await {
                    if second == Asked::Person {
                        eprintln!("\nForced exit.");
                    }
                    if let Some(undo) = BEFORE_EXIT.get() {
                        undo();
                    }
                    std::process::exit(130);
                }
            });

            Root {
                stop: token,
                adopted: false,
            }
        })
        .stop
        .clone()
}

struct Requests {
    stdin: Option<tokio::sync::mpsc::Receiver<()>>,
    parent: Option<tokio::sync::mpsc::Receiver<()>>,
    #[cfg(unix)]
    terminate: Option<tokio::signal::unix::Signal>,
    #[cfg(unix)]
    hangup: Option<tokio::signal::unix::Signal>,
    #[cfg(windows)]
    close: Option<tokio::signal::windows::CtrlClose>,
    #[cfg(windows)]
    logoff: Option<tokio::signal::windows::CtrlLogoff>,
    #[cfg(windows)]
    shutdown: Option<tokio::signal::windows::CtrlShutdown>,
}

macro_rules! next_of {
    ($slot:expr) => {
        async {
            if let Some(slot) = $slot.as_mut()
                && slot.recv().await.is_some()
            {
                return;
            }
            std::future::pending::<()>().await
        }
    };
}

impl Requests {
    fn listen() -> Self {
        let stdin = ON_STDIN_EOF.load(Ordering::SeqCst).then(stdin_closed);
        let parent = parent_gone();
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let hangup = if crate::platform::system::parent::hangup_ignored() {
                None
            } else {
                signal(SignalKind::hangup()).ok()
            };
            Self {
                stdin,
                parent,
                terminate: signal(SignalKind::terminate()).ok(),
                hangup,
            }
        }
        #[cfg(windows)]
        {
            use tokio::signal::windows::{ctrl_close, ctrl_logoff, ctrl_shutdown};
            Self {
                stdin,
                parent,
                close: ctrl_close().ok(),
                logoff: ctrl_logoff().ok(),
                shutdown: ctrl_shutdown().ok(),
            }
        }
    }

    async fn next(&mut self) -> Option<Asked> {
        #[cfg(unix)]
        {
            tokio::select! {
                heard = tokio::signal::ctrl_c() => heard.ok().map(|()| Asked::Person),
                () = next_of!(self.stdin) => Some(Asked::System),
                () = next_of!(self.parent) => Some(Asked::System),
                () = next_of!(self.terminate) => Some(Asked::System),
                () = next_of!(self.hangup) => Some(Asked::System),
            }
        }
        #[cfg(windows)]
        {
            tokio::select! {
                heard = tokio::signal::ctrl_c() => heard.ok().map(|()| Asked::Person),
                () = next_of!(self.stdin) => Some(Asked::System),
                () = next_of!(self.parent) => Some(Asked::System),
                () = next_of!(self.close) => Some(Asked::System),
                () = next_of!(self.logoff) => Some(Asked::System),
                () = next_of!(self.shutdown) => Some(Asked::System),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn installing_twice_hands_back_the_same_token() {
        let first = install();
        let second = install();

        assert!(!second.is_canceled());
        first.cancel();
        assert!(
            second.is_canceled(),
            "the second caller must be watching the token the handler cancels"
        );
    }

    #[tokio::test]
    async fn a_run_with_no_stop_under_the_handlers_root_is_that_root() {
        let root = install();
        let engines = CancelToken::default();
        let runs = [run_stop(), run_stop_under(&engines), run_stop_under(&root)];
        assert!(runs.iter().all(|run| !run.is_canceled()));
        runs[1].cancel();
        assert!(root.is_canceled() && interrupted());
        assert!(runs.iter().all(CancelToken::is_canceled));
        assert!(!engines.is_canceled());
    }
}
