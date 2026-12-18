//! Starting the browser with its debugging protocol on a private pipe, and
//! tying its lifetime to ours.
//!
//! **The protocol is on a pipe rather than a loopback port because a port hands
//! the session out**, which was demonstrated rather than supposed.
//!
//! **No other child catches an end on its way to the browser.**
//!
//! **Why this module exists at all** is that `std::process::Command` cannot
//! start that browser.
//!
//! **The browser ends with this process however it ends.** When this process
//! dies without closing it — a panic under the release profile, which aborts, a
//! second Ctrl+C, Task Manager, `kill -9` — its end of the pipe closes, and the
//! browser closes itself on that, within a few hundred milliseconds (measured
//! on Windows 11 against Chrome 153). The cost, measured the same way: a
//! browser the job ends loses the cookies it had not yet committed to its
//! profile, about its last half minute; the profile goes on from what it last
//! committed.
//!
//! **What locks its profile stays locked until the last of it is gone**
//! ([`BrowserProcess::hand_down`]), this process gone first or not.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::Result;

/// Ceiling on one protocol message.
pub(crate) const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

/// How much of a message past the ceiling is kept: enough to read the `id` it
/// answers, which the browser writes first.
const OVERSIZED_HEAD_BYTES: usize = 256;

/// For starting the owner of the browsers the same careful way (`owner`).
#[cfg(windows)]
pub(crate) use windows_impl::{command_line, wide};

/// Held while this process starts another, and while a pipe's ends are not yet
/// what they will be: inheritable on Windows for the instant the browser is
/// created, not yet close-on-exec on macOS.
pub(crate) fn one_start_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    super::sync::lock(&STARTING)
}

/// How the two ends of the protocol are numbered.
///
/// Chromium's own constants: it reads commands from 3 and writes events and
/// replies to 4. They are not configurable, on either platform.
const CHILD_READ_FD: usize = 3;
const CHILD_WRITE_FD: usize = 4;

/// One message, in either direction, without its NUL terminator.
pub type Message = Vec<u8>;

/// What the reader hands over: a message, or word of one that was too large to
/// keep.
#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    /// A whole message, without its terminator.
    Message(Message),
    /// A message past [`MAX_MESSAGE_BYTES`], skipped to its terminator.
    Oversized { head: Vec<u8> },
}

/// The browser's end of the protocol.
pub struct PipeTransport {
    /// Unbounded, so that nothing sending ever waits on the browser: the
    /// dispatcher answers a target's attach by writing, and a write that could
    /// wait would be a dispatcher that could stop reading.
    pub(crate) to_browser: tokio::sync::mpsc::UnboundedSender<Message>,
    /// Bounded, so a browser narrating faster than it is read cannot grow this
    /// without limit; the dispatcher drains it continuously.
    pub(crate) from_browser: tokio::sync::mpsc::Receiver<Frame>,
}

/// Pulls whole messages out of whatever has arrived so far.
#[derive(Debug, Default)]
struct Framer {
    /// The message in progress, never past the ceiling.
    buffer: Vec<u8>,
    /// Set while a message past the ceiling is being skipped: its head.
    skipping: Option<Vec<u8>>,
}

impl Framer {
    /// Everything that `bytes` completes, in order.
    fn push(&mut self, mut bytes: &[u8]) -> Vec<Frame> {
        let mut out = Vec::new();
        loop {
            let end = bytes.iter().position(|byte| *byte == 0);
            if let Some(head) = &mut self.skipping {
                let Some(end) = end else {
                    return out;
                };
                out.push(Frame::Oversized {
                    head: std::mem::take(head),
                });
                self.skipping = None;
                bytes = &bytes[end + 1..];
                continue;
            }
            let taken = end.unwrap_or(bytes.len());
            if self.buffer.len() + taken > MAX_MESSAGE_BYTES {
                // Copied out rather than truncated in place, which would keep
                // the eight megabytes allocated for as long as the skip lasts.
                let head: Vec<u8> = self
                    .buffer
                    .iter()
                    .chain(&bytes[..taken])
                    .take(OVERSIZED_HEAD_BYTES)
                    .copied()
                    .collect();
                self.buffer = Vec::new();
                match end {
                    Some(end) => {
                        out.push(Frame::Oversized { head });
                        bytes = &bytes[end + 1..];
                        continue;
                    }
                    None => {
                        self.skipping = Some(head);
                        return out;
                    }
                }
            }
            self.buffer.extend_from_slice(&bytes[..taken]);
            let Some(end) = end else {
                return out;
            };
            out.push(Frame::Message(std::mem::take(&mut self.buffer)));
            bytes = &bytes[end + 1..];
        }
    }
}

/// Wires two blocking file handles up to the channels above.
pub(crate) fn pump<R, W>(reader: R, writer: W) -> PipeTransport
where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    let (to_browser, mut outgoing) = tokio::sync::mpsc::unbounded_channel::<Message>();
    // Sixty-four frames of slack between the reader thread and the dispatcher,
    // which never waits on anything but this channel.
    let (incoming, from_browser) = tokio::sync::mpsc::channel::<Frame>(64);

    let mut reader = reader;
    std::thread::spawn(move || {
        let mut framer = Framer::default();
        // 64 KiB rather than 8: a cookie answer runs to hundreds of
        // kilobytes, and the chunk size is how many syscalls that costs.
        let mut chunk = [0u8; 65536];
        loop {
            let read = match reader.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            for frame in framer.push(&chunk[..read]) {
                if let Frame::Oversized { .. } = frame {
                    tracing::warn!("the browser sent a protocol message past the ceiling");
                }
                if incoming.blocking_send(frame).is_err() {
                    return;
                }
            }
        }
    });

    let mut writer = writer;
    std::thread::spawn(move || {
        while let Some(mut message) = outgoing.blocking_recv() {
            message.push(0);
            if writer.write_all(&message).is_err() || writer.flush().is_err() {
                return;
            }
        }
    });

    PipeTransport {
        to_browser,
        from_browser,
    }
}

/// How a process ended.
#[derive(Debug, Clone, Copy)]
pub struct Ended {
    /// `None` on Unix when a signal killed it, which is a different story from
    /// an exit code and is told as one.
    pub code: Option<i32>,
}

/// The browser this process started.
pub struct BrowserProcess {
    #[cfg(windows)]
    inner: windows_impl::Process,
    #[cfg(unix)]
    inner: std::process::Child,
    /// Set once none of its group is left.
    #[cfg(unix)]
    group_gone: bool,
    /// What keeps its profile locked past this process ([`Self::hand_down`]).
    #[cfg(unix)]
    keeper: Option<keeper::Keeper>,
}

impl BrowserProcess {
    pub fn id(&self) -> u32 {
        #[cfg(windows)]
        {
            self.inner.pid
        }
        #[cfg(unix)]
        {
            self.inner.id()
        }
    }

    /// Whether it has already exited, without waiting for it.
    pub fn try_wait(&mut self) -> std::io::Result<Option<Ended>> {
        #[cfg(windows)]
        {
            self.inner.try_wait()
        }
        #[cfg(unix)]
        {
            Ok(self.inner.try_wait()?.map(|status| Ended {
                code: status.code(),
            }))
        }
    }

    /// Waits for it to leave, and for every process it started — its job on
    /// Windows, its process group on Unix — giving up after `patience`.
    pub async fn wait_up_to(&mut self, patience: Duration) -> Option<Ended> {
        let deadline = std::time::Instant::now() + patience;
        loop {
            match self.try_wait() {
                Ok(Some(ended)) if self.nothing_left() => return Some(ended),
                Ok(_) => {}
                Err(_) => return None,
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Whether nothing it started is still running.
    fn nothing_left(&mut self) -> bool {
        #[cfg(windows)]
        {
            self.inner.job_is_empty()
        }
        #[cfg(unix)]
        {
            if !self.group_gone {
                // SAFETY: signal 0 sends nothing; it asks whether any process
                // of the group is left.
                let asked = unsafe { libc::kill(-self.group(), 0) };
                self.group_gone = asked != 0
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
            }
            if self.group_gone
                && let Some(keeper) = self.keeper.take()
            {
                keeper.dismiss();
            }
            self.group_gone
        }
    }

    /// Keeps `held`, a lock on the profile the browser runs on, locked until
    /// no process of the browser is left, **this process gone first
    /// included**: killed, crashed, or its terminal closed.
    ///
    /// **On Linux and macOS a keeper does it**, a process forked for this
    /// alone that holds the lock and nothing else. The browser outlives this
    /// process there: it closes itself once its pipe is closed, writing into
    /// its profile as it goes, while a lock this process held goes with it at
    /// once. Measured on Linux with Chrome 158 in December 2026: the last
    /// process left 97 to 117 ms after the pipe closed and the profile was
    /// written until 72 to 84 ms after it. The keeper then gives the browser
    /// what [`crate::browser::cdp::Cdp::close`] would have, five seconds to
    /// leave, the kill and five more, so no profile is held for good; it is
    /// let go of here once this process has seen the browser gone.
    ///
    /// **On Windows nothing is needed**: the job ends the browser with this
    /// process, and a process ended writes nothing more.
    pub fn hand_down(&mut self, held: &std::fs::File) {
        #[cfg(unix)]
        match keeper::start(self.group(), held) {
            Ok(keeper) => self.keeper = Some(keeper),
            Err(e) => tracing::warn!(
                error = %e,
                "nothing keeps the browser's profile locked should this process end first"
            ),
        }
        #[cfg(not(unix))]
        let _ = held;
    }

    /// Moves it, with every process it started, to `mode` (`power::qos`): its
    /// job on Windows, its process group on Linux and macOS.
    pub fn set_mode(&mut self, mode: crate::platform::system::power::qos::Mode) {
        #[cfg(windows)]
        crate::platform::system::power::qos::in_job(self.inner.job, mode);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if !self.nothing_left() {
            crate::platform::system::power::qos::in_group(self.group(), mode);
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let _ = mode;
    }

    /// Its process group's number, which is its own id.
    #[cfg(unix)]
    fn group(&self) -> libc::pid_t {
        self.inner.id() as libc::pid_t
    }

    /// Ends it now, with every process it started: its job on Windows, its
    /// process group on Unix.
    pub fn kill(&mut self) {
        #[cfg(windows)]
        {
            self.inner.kill();
        }
        #[cfg(unix)]
        {
            // While any of the group is left its number names it and no one
            // else, since a group's number is not reused while it lasts.
            if !self.group_gone {
                // SAFETY: a signal to the browser's own group.
                unsafe { libc::killpg(self.group(), libc::SIGKILL) };
            }
            // Reaped as well: std does not wait on drop, and the process that
            // closes a browser, the owner or the monitor, can live for weeks.
            let _ = self.inner.wait();
            // A process sent the kill writes nothing more.
            if let Some(keeper) = self.keeper.take() {
                keeper.dismiss();
            }
        }
    }
}

/// `std` neither kills nor reaps a child it drops.
#[cfg(unix)]
impl Drop for BrowserProcess {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Starts `program` with `args`, talking the debugging protocol over a pipe.
pub fn spawn(program: &Path, args: &[String]) -> Result<(BrowserProcess, PipeTransport)> {
    #[cfg(windows)]
    {
        windows_impl::spawn(program, args)
    }
    #[cfg(unix)]
    {
        unix_impl::spawn(program, args)
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::path::Path;

    use anyhow::Result;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
        SetHandleInformation, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
        InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread, STARTUPINFOEXW,
        TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    use super::{CHILD_READ_FD, CHILD_WRITE_FD, Ended};

    /// The two flag bits the C runtime wants on an inherited descriptor.
    ///
    /// They are not in any header this can import: the layout of `lpReserved2`
    /// is a private arrangement between a Microsoft C runtime and its own
    /// `CreateProcess` wrapper, which is why it has to be written out by hand
    /// here. libuv builds the same structure for Node, which is how every
    /// `--remote-debugging-pipe` client on Windows already works.
    const FOPEN: u8 = 0x01;
    const FPIPE: u8 = 0x08;

    /// A process that is inside a job that ends it when this struct is
    /// dropped, or when this process is gone.
    pub(super) struct Process {
        handle: HANDLE,
        /// Held for exactly as long as the browser should live.
        pub(super) job: HANDLE,
        pub(super) pid: u32,
        ended: Option<Ended>,
    }

    // SAFETY: the two handles are owned by this struct and reached only through
    // it, and `&mut self` on every method that touches them means no two threads
    // hold one at once. Windows handles are process-wide values with no thread
    // affinity, so moving one across a thread is what the API already expects.
    unsafe impl Send for Process {}
    // SAFETY: the same, for a shared reference. Nothing reachable through `&self`
    // reads or writes either handle.
    unsafe impl Sync for Process {}

    impl Process {
        pub(super) fn try_wait(&mut self) -> std::io::Result<Option<Ended>> {
            if let Some(ended) = self.ended {
                return Ok(Some(ended));
            }
            // SAFETY: `handle` is a process handle this struct owns.
            let waited = unsafe { WaitForSingleObject(self.handle, 0) };
            if waited != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code: u32 = 0;
            // SAFETY: the process has signaled, so the code is final.
            unsafe { GetExitCodeProcess(self.handle, &mut code) };
            let ended = Ended {
                code: Some(code as i32),
            };
            self.ended = Some(ended);
            Ok(Some(ended))
        }

        pub(super) fn kill(&mut self) {
            // SAFETY: `job` is a job handle this struct owns, and the browser
            // and everything it started are in it. An empty job answers
            // nothing worth hearing.
            unsafe { TerminateJobObject(self.job, 1) };
        }

        /// Whether the job has no process left in it.
        pub(super) fn job_is_empty(&self) -> bool {
            // SAFETY: all-zero is a valid value of this plain structure.
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: `job` is a job handle this struct owns, and the buffer
            // is the structure of the class asked for, with its size.
            let asked = unsafe {
                QueryInformationJobObject(
                    self.job,
                    JobObjectBasicAccountingInformation,
                    &mut info as *mut _ as *mut std::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                )
            };
            asked == 0 || info.ActiveProcesses == 0
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // The job goes first. Closing the last handle to it is what takes
            // the browser down, and it must happen whether or not anybody
            // remembered to kill anything.
            // SAFETY: both handles are owned by this struct and closed once.
            unsafe {
                CloseHandle(self.job);
                CloseHandle(self.handle);
            }
        }
    }

    /// An owned handle, so that every early return closes what it opened.
    struct Owned(HANDLE);

    impl Owned {
        fn take(&mut self) -> HANDLE {
            std::mem::replace(&mut self.0, INVALID_HANDLE_VALUE)
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
                // SAFETY: owned, and replaced with a sentinel when handed on.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn last_error(what: &str) -> anyhow::Error {
        // SAFETY: reads a thread-local error code.
        anyhow::anyhow!("{what} failed: Windows error {}", unsafe { GetLastError() })
    }

    /// One pipe, neither end inheritable.
    fn pipe() -> Result<(Owned, Owned)> {
        let mut read: HANDLE = std::ptr::null_mut();
        let mut write: HANDLE = std::ptr::null_mut();
        // SAFETY: both out-parameters are valid for the call, and no security
        // attributes means handles that are not inherited.
        if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) } == 0 {
            return Err(last_error("CreatePipe"));
        }
        Ok((Owned(read), Owned(write)))
    }

    /// Marks one of the child's ends inheritable, which the handle list below
    /// requires.
    fn let_the_child_have(handle: HANDLE) -> Result<()> {
        // SAFETY: a handle this process owns.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(last_error("SetHandleInformation"));
        }
        Ok(())
    }

    /// The C runtime's handle-inheritance blob.
    fn inheritance_blob(child_read: HANDLE, child_write: HANDLE) -> Vec<u8> {
        let count = CHILD_WRITE_FD + 1;
        let mut blob = Vec::with_capacity(4 + count + count * std::mem::size_of::<HANDLE>());

        blob.extend_from_slice(&(count as u32).to_ne_bytes());
        for fd in 0..count {
            let open = fd == CHILD_READ_FD || fd == CHILD_WRITE_FD;
            blob.push(if open { FOPEN | FPIPE } else { 0 });
        }
        for fd in 0..count {
            let handle = match fd {
                CHILD_READ_FD => child_read,
                CHILD_WRITE_FD => child_write,
                _ => INVALID_HANDLE_VALUE,
            };
            blob.extend_from_slice(&(handle as usize).to_ne_bytes());
        }
        blob
    }

    /// Quotes one argument the way the C runtime un-quotes it.
    fn quote(argument: &str) -> String {
        if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
            return argument.to_string();
        }
        let mut out = String::with_capacity(argument.len() + 2);
        out.push('"');
        let mut backslashes = 0;
        for ch in argument.chars() {
            match ch {
                '\\' => {
                    backslashes += 1;
                    out.push('\\');
                }
                '"' => {
                    for _ in 0..=backslashes {
                        out.push('\\');
                    }
                    backslashes = 0;
                    out.push('"');
                }
                _ => {
                    backslashes = 0;
                    out.push(ch);
                }
            }
        }
        for _ in 0..backslashes {
            out.push('\\');
        }
        out.push('"');
        out
    }

    /// The one string `CreateProcessW` takes, quoted and wide.
    pub(crate) fn command_line(program: &Path, args: &[String]) -> Vec<u16> {
        let mut command_line = quote(&program.display().to_string());
        for argument in args {
            command_line.push(' ');
            command_line.push_str(&quote(argument));
        }
        wide(&command_line)
    }

    pub(crate) fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub(super) fn spawn(
        program: &Path,
        args: &[String],
    ) -> Result<(super::BrowserProcess, super::PipeTransport)> {
        // Named from the browser's point of view, which is the direction that
        // keeps getting mixed up: `to_browser` is the pipe it reads commands
        // from, so we hold the write end and it inherits the read end.
        let (mut to_browser_read, mut to_browser_write) = pipe()?;
        let (mut from_browser_read, mut from_browser_write) = pipe()?;
        // From here until our copies of the child's ends are closed, no other
        // process is started by this one, so none can inherit them.
        let starting = super::one_start_at_a_time();
        let_the_child_have(to_browser_read.0)?;
        let_the_child_have(from_browser_write.0)?;

        let mut blob = inheritance_blob(to_browser_read.0, from_browser_write.0);

        // Exactly the two protocol handles, and nothing else this process
        // happens to hold open.
        let mut inherited: [HANDLE; 2] = [to_browser_read.0, from_browser_write.0];
        let mut attribute_size: usize = 0;
        // SAFETY: the documented way to ask for the size; it fails and sets the
        // size, which is why the return value is ignored here.
        unsafe {
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut attribute_size)
        };
        let mut attribute_storage = vec![0u8; attribute_size];
        let attributes = attribute_storage.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        // SAFETY: `attributes` points at `attribute_size` bytes, which is what
        // the call above asked for.
        if unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut attribute_size) } == 0
        {
            return Err(last_error("InitializeProcThreadAttributeList"));
        }
        // SAFETY: the handle array outlives the call to `CreateProcessW`, which
        // is what this attribute requires.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                inherited.as_mut_ptr() as *mut std::ffi::c_void,
                std::mem::size_of_val(&inherited),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if updated == 0 {
            // SAFETY: initialized above.
            unsafe { DeleteProcThreadAttributeList(attributes) };
            return Err(last_error("UpdateProcThreadAttribute"));
        }

        // SAFETY: all-zero is the documented empty value for this structure —
        // `cb` and the fields below are what fill it in, and every pointer in it
        // is one Windows reads as absent when null.
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.cbReserved2 = blob.len() as u16;
        startup.StartupInfo.lpReserved2 = blob.as_mut_ptr();
        startup.lpAttributeList = attributes;

        let mut command_line = command_line(program, args);
        // This process's environment without what no child of snob's gets
        // (`detach`): the browser would keep it for its whole life.
        let environment = crate::platform::system::detach::environment_block(std::env::vars_os());

        // SAFETY: an out parameter. `CreateProcessW` fills it, and all-zero is
        // what it is documented to be handed.
        let mut information: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // Suspended, so the job below is joined before a single instruction of
        // the browser runs. Created after the job would leave an instant in
        // which a browser exists outside it, and that instant is the whole of
        // what this is protecting against.
        //
        // SAFETY: every pointer here is to storage that outlives the call, and
        // `command_line` is the writable buffer `CreateProcessW` requires.
        let created = unsafe {
            CreateProcessW(
                std::ptr::null(),
                command_line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                std::ptr::null(),
                &startup.StartupInfo,
                &mut information,
            )
        };
        // SAFETY: initialized above, and no longer needed either way.
        unsafe { DeleteProcThreadAttributeList(attributes) };
        if created == 0 {
            return Err(last_error("CreateProcessW"));
        }

        let mut process = Owned(information.hProcess);
        let thread = Owned(information.hThread);

        // The child holds its own copies now, and ours have to go: a pipe stays
        // open while any handle to either end is open, so keeping these would
        // mean the reader thread never sees the browser leave.
        //
        // SAFETY: handed to the child by inheritance; these are our own copies,
        // taken out of their owners so nothing closes them twice.
        unsafe {
            CloseHandle(to_browser_read.take());
            CloseHandle(from_browser_write.take());
        }
        drop(starting);

        let job = match make_job() {
            Ok(job) => job,
            Err(e) => {
                // SAFETY: a process handle we own, suspended and unreachable.
                unsafe { TerminateProcess(process.0, 1) };
                return Err(e);
            }
        };
        // SAFETY: both handles are ours; the process has not run yet.
        if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0 {
            let failure = last_error("AssignProcessToJobObject");
            // SAFETY: as above.
            unsafe { TerminateProcess(process.0, 1) };
            return Err(failure);
        }

        // SAFETY: the thread handle from `CreateProcessW`, resumed once.
        if unsafe { ResumeThread(thread.0) } == u32::MAX {
            let failure = last_error("ResumeThread");
            // SAFETY: as above.
            unsafe { TerminateProcess(process.0, 1) };
            return Err(failure);
        }
        drop(thread);

        let mut job = job;
        let inner = Process {
            handle: process.take(),
            job: job.take(),
            pid: information.dwProcessId,
            ended: None,
        };

        // SAFETY: two pipe handles this process owns and hands over exactly
        // once; `File` closes them from here on.
        let writer = unsafe { std::fs::File::from_raw_handle(to_browser_write.take() as _) };
        // SAFETY: the same, for the other end. `take` is what makes each handover
        // happen exactly once.
        let reader = unsafe { std::fs::File::from_raw_handle(from_browser_read.take() as _) };

        Ok((super::BrowserProcess { inner }, super::pump(reader, writer)))
    }

    /// A job whose closing kills what is in it.
    fn make_job() -> Result<Owned> {
        // SAFETY: an unnamed job with default security.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(last_error("CreateJobObjectW"));
        }
        let job = Owned(job);

        // SAFETY: all-zero means "no limits", which is the base this then sets
        // exactly one flag on.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structure matches the class being set.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(last_error("SetInformationJobObject"));
        }
        Ok(job)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Neither end of a new pipe is inheritable, so no process another
        /// thread starts can take one; the child's end becomes inheritable
        /// only when it is handed over.
        #[test]
        fn no_end_of_a_pipe_is_inheritable_until_the_child_is_given_it() {
            use windows_sys::Win32::Foundation::GetHandleInformation;

            let inheritable = |handle: HANDLE| {
                let mut flags = 0;
                // SAFETY: a handle this test owns, and an out-parameter.
                assert_ne!(unsafe { GetHandleInformation(handle, &mut flags) }, 0);
                flags & HANDLE_FLAG_INHERIT != 0
            };
            let (read, write) = pipe().unwrap();
            assert!(!inheritable(read.0));
            assert!(!inheritable(write.0));
            let_the_child_have(read.0).unwrap();
            assert!(inheritable(read.0));
            assert!(!inheritable(write.0));
        }

        /// The blob is positional: five slots, the first three closed, and the
        /// two the protocol uses carrying a pipe's flags.
        #[test]
        fn the_inheritance_blob_puts_the_pipes_at_three_and_four() {
            let read = 0x1111_usize as HANDLE;
            let write = 0x2222_usize as HANDLE;
            let blob = inheritance_blob(read, write);

            let width = std::mem::size_of::<HANDLE>();
            assert_eq!(blob.len(), 4 + 5 + 5 * width);
            assert_eq!(&blob[..4], &5u32.to_ne_bytes());

            let flags = &blob[4..9];
            assert_eq!(flags[0], 0);
            assert_eq!(flags[1], 0);
            assert_eq!(flags[2], 0);
            assert_eq!(flags[3], FOPEN | FPIPE);
            assert_eq!(flags[4], FOPEN | FPIPE);

            let handles = &blob[9..];
            let at = |slot: usize| -> usize {
                let bytes = &handles[slot * width..(slot + 1) * width];
                usize::from_ne_bytes(bytes.try_into().unwrap())
            };
            assert_eq!(at(0), INVALID_HANDLE_VALUE as usize);
            assert_eq!(at(1), INVALID_HANDLE_VALUE as usize);
            assert_eq!(at(2), INVALID_HANDLE_VALUE as usize);
            assert_eq!(at(3), read as usize);
            assert_eq!(at(4), write as usize);
        }

        /// The profile directory sits under the user's own path, which has a
        /// space in it on almost every Windows machine, so this is the ordinary
        /// case rather than the exotic one.
        #[test]
        fn arguments_survive_being_put_on_one_command_line() {
            assert_eq!(quote("--no-first-run"), "--no-first-run");
            assert_eq!(
                quote(r"--user-data-dir=C:\Users\Ann Smith\data"),
                r#""--user-data-dir=C:\Users\Ann Smith\data""#
            );
            // A run of backslashes only doubles in front of a quote.
            assert_eq!(quote(r"a\\b c"), r#""a\\b c""#);
            assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
            // Nothing here needs quoting, so a trailing backslash is left
            // exactly as it came: it is only special in front of the closing
            // quote that this form does not have.
            assert_eq!(quote(r"ends\"), r"ends\");
            // And when there is a closing quote, it doubles.
            assert_eq!(quote(r"a path\"), r#""a path\\""#);
            assert_eq!(quote(""), r#""""#);
        }
    }
}

#[cfg(unix)]
mod unix_impl {
    use std::os::unix::io::FromRawFd;
    use std::os::unix::process::CommandExt;
    use std::path::Path;

    use anyhow::{Context, Result};

    use super::{CHILD_READ_FD, CHILD_WRITE_FD};

    /// Both ends of one pipe, as raw descriptors, close-on-exec: no child but
    /// the browser they are for gets them, and that one through `dup2`.
    pub(super) fn pipe() -> Result<(i32, i32)> {
        let mut ends = [0 as libc::c_int; 2];
        #[cfg(not(target_os = "macos"))]
        {
            // SAFETY: `ends` is the two-element array the call fills in.
            if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                return Err(std::io::Error::last_os_error()).context("could not open a pipe");
            }
        }
        // No `pipe2` on macOS: the flag is set right after, as `std` does
        // there, with every start of a process in this program held off in
        // between, so no child forked meanwhile keeps an end.
        #[cfg(target_os = "macos")]
        {
            let _starting = super::one_start_at_a_time();
            // SAFETY: `ends` is the two-element array the call fills in.
            if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
                return Err(std::io::Error::last_os_error()).context("could not open a pipe");
            }
            for end in ends {
                // SAFETY: a descriptor the call above just opened.
                if unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
                    let failure = std::io::Error::last_os_error();
                    // SAFETY: both opened above, and closed once.
                    unsafe {
                        libc::close(ends[0]);
                        libc::close(ends[1]);
                    }
                    return Err(failure).context("could not open a pipe");
                }
            }
        }
        Ok((ends[0], ends[1]))
    }

    /// Puts `fd` at `target` in the child, open across `exec`.
    fn onto(fd: libc::c_int, target: libc::c_int) -> std::io::Result<()> {
        // SAFETY: `fcntl` and `dup2` on descriptors this process holds, and
        // nothing that allocates or takes a lock.
        let failed = unsafe {
            if fd == target {
                libc::fcntl(fd, libc::F_SETFD, 0) < 0
            } else {
                libc::dup2(fd, target) < 0
            }
        };
        if failed {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn spawn(
        program: &Path,
        args: &[String],
    ) -> Result<(super::BrowserProcess, super::PipeTransport)> {
        // Named from the browser's point of view, as on Windows.
        let (to_browser_read, to_browser_write) = pipe()?;
        let (from_browser_read, from_browser_write) = pipe()?;

        let mut command = std::process::Command::new(program);
        command
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // Nothing of what no child of snob's gets (`detach`): the browser
        // would keep it for its whole life.
        crate::platform::system::detach::without_what_is_never_inherited(&mut command);

        // SAFETY: `onto` is async-signal-safe, which is the whole contract
        // of `pre_exec`, and it is why the descriptor numbers are computed
        // before the fork rather than inside it.
        //
        // The two ends put at 3 and 4 are what goes through the `exec` and in
        // front of Chromium. The other two are close-on-exec, so the `exec`
        // closes them — unless one sat on 3 or 4, where it has just been
        // replaced.
        //
        // A process group of its own, which its helpers are started into:
        // `setpgid` too is async-signal-safe. Done in the child, so the group
        // exists by the time `spawn` returns, which waits for the `exec`.
        unsafe {
            command.pre_exec(move || {
                if libc::setpgid(0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                onto(to_browser_read, CHILD_READ_FD as libc::c_int)?;
                onto(from_browser_write, CHILD_WRITE_FD as libc::c_int)
            });
        }

        // Under the lock, so that no pipe of another browser's is between
        // its birth and its flag on macOS while this one forks.
        let child = {
            let _starting = super::one_start_at_a_time();
            command.spawn()
        }
        .with_context(|| format!("could not start {}", program.display()))?;

        // Ours to close: a pipe stays open while any handle to either end is,
        // so keeping the child's ends would mean never seeing it leave.
        // SAFETY: descriptors this process owns and closes once.
        unsafe {
            libc::close(to_browser_read);
            libc::close(from_browser_write);
        }

        // SAFETY: two descriptors this process owns and hands over exactly
        // once; `File` closes them from here on.
        let writer = unsafe { std::fs::File::from_raw_fd(to_browser_write) };
        // SAFETY: the same, for the other end.
        let reader = unsafe { std::fs::File::from_raw_fd(from_browser_read) };

        Ok((
            super::BrowserProcess {
                inner: child,
                group_gone: false,
                keeper: None,
            },
            super::pump(reader, writer),
        ))
    }
}

/// The process that keeps a browser's profile locked past this one
/// ([`BrowserProcess::hand_down`]).
#[cfg(unix)]
mod keeper {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::Duration;

    /// How long the browser is given to leave once this process is gone, and
    /// to die once killed: what `Cdp::close` gives it.
    const LEAVING: Duration = Duration::from_secs(5);

    /// How often the keeper looks for what is left of the browser once this
    /// process is gone: well under the 100 ms a sign-out looks again in
    /// (`owner::let_go_of`).
    const LOOK: Duration = Duration::from_millis(10);

    /// Where descriptors are closed one by one, the most there are: what
    /// `sysconf` says, up to this.
    const AT_MOST_CLOSED: libc::c_long = 1 << 16;

    /// A keeper this process started, and the one end of a pipe it waits on:
    /// open in this process alone, so it reads the end of the pipe once this
    /// process is gone, however it went.
    pub(super) struct Keeper {
        pid: libc::pid_t,
        _alive: OwnedFd,
    }

    impl Keeper {
        /// Ends it: the browser is gone, or sent the kill.
        pub(super) fn dismiss(self) {
            // SAFETY: a child of this process, not yet waited for, so its
            // number names it and nobody else.
            unsafe {
                libc::kill(self.pid, libc::SIGKILL);
                libc::waitpid(self.pid, std::ptr::null_mut(), 0);
            }
        }
    }

    /// Forks a keeper of `held` for the browser whose process group is
    /// `group`.
    pub(super) fn start(group: libc::pid_t, held: &std::fs::File) -> std::io::Result<Keeper> {
        let (alive_read, alive_write) =
            super::unix_impl::pipe().map_err(|e| std::io::Error::other(format!("{e:#}")))?;
        let kept = held.as_raw_fd();
        // SAFETY: asks a number of the system, before the fork.
        let highest = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
        let highest = if highest <= 0 {
            AT_MOST_CLOSED
        } else {
            highest.min(AT_MOST_CLOSED)
        } as libc::c_int;
        // SAFETY: the child calls only what is safe after a fork from a
        // process with threads: system calls, no allocation, no lock.
        let pid = unsafe { libc::fork() };
        match pid {
            -1 => {
                let failure = std::io::Error::last_os_error();
                // SAFETY: both opened above, and closed once.
                unsafe {
                    libc::close(alive_read);
                    libc::close(alive_write);
                }
                Err(failure)
            }
            // SAFETY: in the forked child, which never returns.
            0 => unsafe { keep(kept, alive_read, group, highest) },
            pid => {
                // SAFETY: opened above, and the child holds its own copy.
                unsafe { libc::close(alive_read) };
                Ok(Keeper {
                    pid,
                    // SAFETY: opened above, owned from here on.
                    _alive: unsafe { OwnedFd::from_raw_fd(alive_write) },
                })
            }
        }
    }

    /// The keeper's whole life.
    ///
    /// # Safety
    ///
    /// Called in the child of a fork, with `kept` and `alive` open.
    unsafe fn keep(
        kept: libc::c_int,
        alive: libc::c_int,
        group: libc::pid_t,
        highest: libc::c_int,
    ) -> ! {
        // SAFETY: each a system call on what this process holds.
        unsafe {
            // A session of its own: no terminal's hangup or Ctrl+C reaches it.
            libc::setsid();
            close_all_but(kept, alive, highest);
            let mut byte = 0u8;
            loop {
                let read = libc::read(alive, (&raw mut byte).cast(), 1);
                if read >= 0 {
                    break;
                }
                // Never taken for this process's end: the browser is not
                // killed on a guess.
                if errno() != libc::EINTR {
                    libc::_exit(0);
                }
            }
            if !left_within(group, LEAVING) {
                libc::killpg(group, libc::SIGKILL);
                left_within(group, LEAVING);
            }
            libc::_exit(0)
        }
    }

    /// Closes every descriptor but `kept` and `alive`, the terminal's and
    /// the browser's pipe among them.
    ///
    /// # Safety
    ///
    /// Called in the keeper only.
    unsafe fn close_all_but(kept: libc::c_int, alive: libc::c_int, highest: libc::c_int) {
        let (low, high) = (kept.min(alive), kept.max(alive));
        #[cfg(target_os = "linux")]
        {
            let range = |from: libc::c_int, to: libc::c_uint| {
                // SAFETY: closes descriptors of this process only.
                unsafe { libc::syscall(libc::SYS_close_range, from as libc::c_uint, to, 0) == 0 }
            };
            let whole = (low == 0 || range(0, (low - 1) as libc::c_uint))
                && (high - low <= 1 || range(low + 1, (high - 1) as libc::c_uint))
                && range(high + 1, libc::c_uint::MAX);
            if whole {
                return;
            }
        }
        for fd in 0..highest {
            if fd != low && fd != high {
                // SAFETY: closes a descriptor of this process, open or not.
                unsafe { libc::close(fd) };
            }
        }
    }

    /// Whether no process of `group` is left within `patience`.
    ///
    /// # Safety
    ///
    /// Called in the keeper only.
    unsafe fn left_within(group: libc::pid_t, patience: Duration) -> bool {
        let pause = libc::timespec {
            tv_sec: 0,
            tv_nsec: LOOK.as_nanos() as libc::c_long,
        };
        for _ in 0..=patience.as_millis() / LOOK.as_millis() {
            // SAFETY: signal 0 sends nothing; it asks whether any process of
            // the group is left, which a group's number names while it lasts.
            if unsafe { libc::kill(-group, 0) } != 0 && errno() == libc::ESRCH {
                return true;
            }
            // SAFETY: a pause, its length read from a value on the stack.
            unsafe { libc::nanosleep(&pause, std::ptr::null_mut()) };
        }
        false
    }

    fn errno() -> libc::c_int {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// A process group standing in for a browser: a shell, the group's
        /// leader, that leaves after `seconds`.
        fn group_leaving_after(seconds: &str) -> std::process::Child {
            use std::os::unix::process::CommandExt;
            let mut command = std::process::Command::new("/bin/sh");
            command
                .args(["-c", &format!("exec sleep {seconds}")])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            // SAFETY: `setpgid` is async-signal-safe.
            unsafe {
                command.pre_exec(|| {
                    if libc::setpgid(0, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            command.spawn().unwrap()
        }

        /// The lock is held while the browser lives, past the end of what
        /// started it (its end of the pipe closed and its lock let go, as
        /// when it dies), and let go of once nothing of the browser is left.
        #[test]
        fn a_profile_stays_locked_until_the_browser_is_gone_after_its_starter() {
            let tmp = tempfile::tempdir().unwrap();
            let lock = tmp.path().join("snob-browser.lock");
            let held = crate::store::fs_security::try_lock_file(&lock)
                .unwrap()
                .expect("nobody holds it yet");
            let mut browser = group_leaving_after("1");
            let keeper = start(browser.id() as libc::pid_t, &held).unwrap();
            let pid = keeper.pid;

            // What dying does to this process's part.
            drop(held);
            drop(keeper);
            let is_held = || crate::store::fs_security::lock_is_held(&lock).unwrap();
            assert_eq!(is_held(), Some(true), "let go of with the browser running");

            browser.wait().unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while is_held() == Some(true) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "held after the browser"
                );
                std::thread::sleep(LOOK);
            }
            // SAFETY: the keeper is this test's child, and has left.
            assert_eq!(unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) }, pid);
        }

        /// A keeper dismissed leaves at once, and the lock is what this
        /// process holds of it.
        #[test]
        fn a_keeper_dismissed_leaves_the_lock_to_this_process() {
            let tmp = tempfile::tempdir().unwrap();
            let lock = tmp.path().join("snob-browser.lock");
            let held = crate::store::fs_security::try_lock_file(&lock)
                .unwrap()
                .expect("nobody holds it yet");
            let mut browser = group_leaving_after("30");
            start(browser.id() as libc::pid_t, &held).unwrap().dismiss();
            drop(held);
            assert_eq!(
                crate::store::fs_security::lock_is_held(&lock).unwrap(),
                Some(false)
            );
            browser.kill().unwrap();
            browser.wait().unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read returns whatever the pipe had, which is not whatever the browser
    /// sent: half a message, three messages, a message and the start of the
    /// next. The reassembly is this transport's own, and the one part of it
    /// that can be tested without a browser.
    #[test]
    fn messages_are_reassembled_across_reads() {
        let mut framer = Framer::default();

        assert!(
            framer.push(br#"{"id":1}"#).is_empty(),
            "no terminator has arrived yet"
        );
        assert_eq!(
            framer.push(b"\0"),
            vec![Frame::Message(br#"{"id":1}"#.to_vec())]
        );
        assert!(framer.buffer.is_empty());

        // Two whole messages and the beginning of a third, in one read.
        let rest = framer.push(b"{\"id\":2}\0{\"id\":3}\0{\"id\"");
        assert_eq!(
            rest,
            vec![
                Frame::Message(br#"{"id":2}"#.to_vec()),
                Frame::Message(br#"{"id":3}"#.to_vec()),
            ]
        );
        assert_eq!(framer.buffer, b"{\"id\"");
        assert_eq!(
            framer.push(b":4}\0"),
            vec![Frame::Message(br#"{"id":4}"#.to_vec())]
        );
    }

    /// An empty message is a message. Dropping it would desynchronize the
    /// stream rather than skip a blank line.
    #[test]
    fn an_empty_message_is_still_one() {
        assert_eq!(
            Framer::default().push(b"\0a\0"),
            vec![Frame::Message(Vec::new()), Frame::Message(b"a".to_vec())]
        );
    }

    /// A message past the ceiling is skipped to its end, in pieces or whole,
    /// and the stream carries on after it: the message behind it arrives, and
    /// the head that names the call it answered is kept.
    #[test]
    fn a_message_past_the_ceiling_is_skipped_and_the_next_one_arrives() {
        let head = br#"{"id":9,"result":{"body":""#;
        let mut huge = head.to_vec();
        huge.resize(MAX_MESSAGE_BYTES + 10, b'x');

        // Arriving in pieces, the way a pipe hands it over.
        let mut framer = Framer::default();
        let mut frames = Vec::new();
        for piece in huge.chunks(65536) {
            frames.extend(framer.push(piece));
        }
        assert!(frames.is_empty(), "nothing is complete yet");
        assert!(framer.buffer.capacity() < 1024, "the skip holds no buffer");
        frames.extend(framer.push(b"xx\0{\"id\":10}\0"));
        match frames.as_slice() {
            [Frame::Oversized { head: kept }, Frame::Message(next)] => {
                assert!(
                    kept.starts_with(head),
                    "{:?}",
                    String::from_utf8_lossy(kept)
                );
                assert!(kept.len() <= OVERSIZED_HEAD_BYTES);
                assert_eq!(next, br#"{"id":10}"#);
            }
            other => panic!("{} frames", other.len()),
        }

        // And whole, terminator included, in one read.
        let mut whole = huge.clone();
        whole.push(0);
        whole.extend_from_slice(b"{\"id\":11}\0");
        let frames = Framer::default().push(&whole);
        assert!(matches!(frames.first(), Some(Frame::Oversized { .. })));
        assert_eq!(
            frames.get(1),
            Some(&Frame::Message(br#"{"id":11}"#.to_vec()))
        );
    }

    /// Both ends of a pipe are close-on-exec from the moment `pipe` hands
    /// them over, so no child but the browser, which gets two by `dup2`,
    /// keeps one.
    #[cfg(unix)]
    #[test]
    fn both_ends_of_a_pipe_are_close_on_exec() {
        let (read, write) = unix_impl::pipe().unwrap();
        for end in [read, write] {
            // SAFETY: a descriptor the call above opened; asking changes nothing.
            let flags = unsafe { libc::fcntl(end, libc::F_GETFD) };
            assert!(
                flags >= 0 && flags & libc::FD_CLOEXEC != 0,
                "{end}: {flags}"
            );
            // SAFETY: opened above and closed once.
            unsafe { libc::close(end) };
        }
    }

    /// A message exactly at the ceiling is still a message.
    #[test]
    fn a_message_at_the_ceiling_is_kept() {
        let mut exact = vec![b' '; MAX_MESSAGE_BYTES];
        exact.push(0);
        let frames = Framer::default().push(&exact);
        assert!(matches!(frames.as_slice(), [Frame::Message(m)] if m.len() == MAX_MESSAGE_BYTES));
    }
}
