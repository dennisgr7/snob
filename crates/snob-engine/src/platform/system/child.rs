use std::fs::File;
use std::io;
use std::process::{Command, ExitStatus, Stdio};

#[cfg(windows)]
const CREATION_FLAGS: u32 = windows_sys::Win32::System::Threading::CREATE_NO_WINDOW
    | windows_sys::Win32::System::Threading::CREATE_SUSPENDED;

pub fn without_a_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub struct Child {
    inner: std::process::Child,
    #[cfg(windows)]
    job: windows_impl::Job,
}

pub fn start(command: Command) -> io::Result<Child> {
    Ok(started(command, None)?.0)
}

pub fn start_into_a_pipe(command: Command, bytes: usize) -> io::Result<(Child, File)> {
    let (child, read) = started(command, Some(bytes))?;
    let read = read.ok_or_else(|| io::Error::other("the pipe was not made"))?;
    Ok((child, read))
}

fn started(mut command: Command, pipe: Option<usize>) -> io::Result<(Child, Option<File>)> {
    for name in super::detach::NEVER_INHERITED {
        command.env_remove(name);
    }
    #[cfg(windows)]
    let job = windows_impl::Job::new()?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATION_FLAGS);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(feature = "testing")]
    tracing::debug!(
        program = %command.get_program().to_string_lossy(),
        args = ?command.get_args().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>(),
        "started a program"
    );
    let (spawned, read) = {
        let _starting = super::pipe::one_start_at_a_time();
        let read = match pipe {
            Some(bytes) => {
                let (read, write) = frame_pipe(bytes)?;
                command.stdout(write);
                Some(read)
            }
            None => None,
        };
        let spawned = command.spawn();
        drop(command);
        (spawned, read)
    };
    let mut inner = spawned?;
    #[cfg(windows)]
    if let Err(e) = job.take(&inner) {
        let _ = inner.kill();
        let _ = inner.wait();
        return Err(e);
    }
    #[cfg(unix)]
    let _ = &mut inner;
    Ok((
        Child {
            inner,
            #[cfg(windows)]
            job,
        },
        read,
    ))
}

impl Child {
    pub fn id(&self) -> u32 {
        self.inner.id()
    }

    pub fn ids(&self) -> Vec<u32> {
        #[cfg(windows)]
        {
            self.job.ids()
        }
        #[cfg(unix)]
        {
            vec![self.inner.id()]
        }
    }

    pub fn take_stdout(&mut self) -> Option<std::process::ChildStdout> {
        self.inner.stdout.take()
    }

    pub fn take_stderr(&mut self) -> Option<std::process::ChildStderr> {
        self.inner.stderr.take()
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.inner.try_wait()
    }

    pub fn nothing_left(&mut self) -> bool {
        #[cfg(windows)]
        {
            self.job.is_empty()
        }
        #[cfg(unix)]
        {
            if !matches!(self.inner.try_wait(), Ok(Some(_))) {
                return false;
            }
            // SAFETY: signal 0 sends nothing; it asks whether any process of
            // the group is left.
            let asked = unsafe { libc::kill(-(self.inner.id() as libc::pid_t), 0) };
            asked != 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        }
    }

    pub fn kill(&mut self) {
        #[cfg(windows)]
        self.job.end();
        #[cfg(unix)]
        if matches!(self.inner.try_wait(), Ok(None)) {
            // SAFETY: a signal to the child's own group.
            unsafe { libc::killpg(self.inner.id() as libc::pid_t, libc::SIGKILL) };
        }
        let _ = self.inner.wait();
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(windows)]
fn frame_pipe(bytes: usize) -> io::Result<(File, Stdio)> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Pipes::CreatePipe;
    let size = u32::try_from(bytes).unwrap_or(u32::MAX);
    let (mut read, mut write): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: two out-handles, owned below; no security attributes means
    // neither is inherited (std makes the child's copy of the write end
    // inheritable itself, under its own lock, for the child alone).
    if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both handles are fresh and owned by nobody else; each is
    // handed over once.
    let (read, write) = unsafe {
        (
            File::from_raw_handle(read as _),
            OwnedHandle::from_raw_handle(write as _),
        )
    };
    Ok((read, Stdio::from(write)))
}

#[cfg(unix)]
fn frame_pipe(bytes: usize) -> io::Result<(File, Stdio)> {
    use std::os::fd::{AsRawFd, OwnedFd};
    let (read, write) = io::pipe()?;
    #[cfg(target_os = "linux")]
    {
        let fd = write.as_raw_fd();
        for size in [bytes, 1024 * 1024] {
            let size = libc::c_int::try_from(size).unwrap_or(libc::c_int::MAX);
            // SAFETY: a descriptor this function owns; the call changes only
            // the pipe's buffer.
            if unsafe { libc::fcntl(fd, libc::F_SETPIPE_SZ, size) } >= 0 {
                break;
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (bytes, write.as_raw_fd());
    Ok((File::from(OwnedFd::from(read)), Stdio::from(write)))
}

#[cfg(windows)]
mod windows_impl {
    use std::io;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    pub(super) struct Job(HANDLE);

    // SAFETY: the handle is owned by this struct and reached only through it;
    // a job handle has no thread affinity, and every call on it is safe from
    // any thread.
    unsafe impl Send for Job {}
    // SAFETY: the same, for a shared reference: the calls through `&self`
    // only query the job.
    unsafe impl Sync for Job {}

    const MOST_IDS: usize = 32;

    #[repr(C)]
    struct IdList {
        assigned: u32,
        listed: u32,
        ids: [usize; MOST_IDS],
    }

    fn last_error(what: &str) -> io::Error {
        let error = io::Error::last_os_error();
        io::Error::new(error.kind(), format!("{what} failed: {error}"))
    }

    impl Job {
        pub(super) fn new() -> io::Result<Self> {
            // SAFETY: an unnamed job with default security, not inheritable.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                return Err(last_error("CreateJobObjectW"));
            }
            let job = Self(job);
            // SAFETY: all-zero means no limits, the base this sets one flag on.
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

        pub(super) fn take(&self, child: &std::process::Child) -> io::Result<()> {
            let process = child.as_raw_handle() as HANDLE;
            // SAFETY: a job handle this struct owns and the child's own handle.
            if unsafe { AssignProcessToJobObject(self.0, process) } == 0 {
                return Err(last_error("AssignProcessToJobObject"));
            }
            resume(child.id())
        }

        pub(super) fn end(&self) {
            // SAFETY: a job handle this struct owns; an empty job answers
            // nothing worth hearing.
            unsafe { TerminateJobObject(self.0, 1) };
        }

        pub(super) fn is_empty(&self) -> bool {
            // SAFETY: all-zero is a valid value of this plain structure.
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: the buffer is the structure of the class asked for,
            // with its size.
            let asked = unsafe {
                QueryInformationJobObject(
                    self.0,
                    JobObjectBasicAccountingInformation,
                    &mut info as *mut _ as *mut std::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                )
            };
            asked == 0 || info.ActiveProcesses == 0
        }

        pub(super) fn ids(&self) -> Vec<u32> {
            let mut list = IdList {
                assigned: 0,
                listed: 0,
                ids: [0; MOST_IDS],
            };
            // SAFETY: the buffer is laid out as the list the class answers,
            // with room for `MOST_IDS` ids, and its size is given.
            let asked = unsafe {
                QueryInformationJobObject(
                    self.0,
                    JobObjectBasicProcessIdList,
                    &mut list as *mut _ as *mut std::ffi::c_void,
                    std::mem::size_of::<IdList>() as u32,
                    std::ptr::null_mut(),
                )
            };
            if asked == 0 {
                return Vec::new();
            }
            let listed = (list.listed as usize).min(MOST_IDS);
            list.ids[..listed].iter().map(|id| *id as u32).collect()
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: owned and closed once; closing it ends what is in it.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: a snapshot of every thread, closed below.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(last_error("CreateToolhelp32Snapshot"));
        }
        // SAFETY: all-zero is a valid value of this plain structure, and
        // its size is set as the walk requires.
        let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut resumed = 0;
        // SAFETY: the snapshot is live and the entry has its size set.
        let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: opens a handle that is closed below.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if !thread.is_null() {
                    // SAFETY: a thread handle opened above, with the right to
                    // resume it, closed once.
                    unsafe {
                        if ResumeThread(thread) != u32::MAX {
                            resumed += 1;
                        }
                        CloseHandle(thread);
                    }
                }
            }
            // SAFETY: as for the first entry.
            more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
        }
        // SAFETY: the snapshot is owned here and closed once.
        unsafe { CloseHandle(snapshot) };
        if resumed == 0 {
            return Err(io::Error::other("the started process could not be resumed"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting() -> Command {
        if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "sleep 30"]);
            c
        }
    }

    #[test]
    fn a_child_dropped_leaves_nothing_running() {
        let mut command = waiting();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = start(command).unwrap();
        assert!(!child.nothing_left());
        child.kill();
        let started = std::time::Instant::now();
        while !child.nothing_left() {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(10),
                "something the child started outlived its kill"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn no_child_starts_while_a_browser_is_being_started() {
        let starting = super::super::pipe::one_start_at_a_time();
        let (done, started) = std::sync::mpsc::channel();
        let starter = std::thread::spawn(move || {
            let mut command = waiting();
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let child = start(command);
            let _ = done.send(());
            child
        });
        assert!(
            started
                .recv_timeout(std::time::Duration::from_millis(500))
                .is_err(),
            "a child started while a browser was being started"
        );
        drop(starting);
        started
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the start went ahead once the browser's was done");
        let mut child = starter.join().unwrap().unwrap();
        child.kill();
    }

    #[cfg(windows)]
    #[test]
    fn a_child_is_started_without_a_console_window_and_held_until_it_is_in_its_job() {
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
        assert_eq!(CREATION_FLAGS & CREATE_NO_WINDOW, CREATE_NO_WINDOW);
        assert_eq!(CREATION_FLAGS & CREATE_SUSPENDED, CREATE_SUSPENDED);
    }

    #[test]
    fn what_a_child_writes_into_its_pipe_is_read_to_its_end() {
        use std::io::Read;
        let mut command = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo frame"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "echo frame"]);
            c
        };
        command.stdin(Stdio::null()).stderr(Stdio::null());
        let (_child, mut read) = start_into_a_pipe(command, 64 * 1024).unwrap();
        let mut said = String::new();
        read.read_to_string(&mut said).unwrap();
        assert_eq!(said.trim(), "frame");
    }
}
