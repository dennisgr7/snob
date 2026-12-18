//! A desktop of a test's own, which nobody sees, for the login window this
//! binary starts (Windows only): the test's body runs in a copy of this binary
//! started there (`lpDesktop`), in a job, and what the copy starts makes its
//! windows there too. Two watches, as the app's harness has
//! (`apps/desktop/examples/harness/watch.rs`), fail the test on anything of
//! the job shown on the person's desktop, and prove they hear by hearing it on
//! the test's own.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HWND, LPARAM, RECT, SetHandleInformation,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CREATEMENU, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE,
    DESKTOP_HOOKCONTROL, DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS, GetProcessWindowStation,
    GetThreadDesktop, GetUserObjectInformationW, HDESK, SetThreadDesktop, UOI_NAME,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentThreadId,
    GetExitCodeProcess, GetProcessIdOfThread, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, OpenThread, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, THREAD_QUERY_LIMITED_INFORMATION,
    UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, DestroyWindow, DispatchMessageW, EVENT_OBJECT_SHOW,
    EVENT_SYSTEM_FOREGROUND, EnumWindows, GA_ROOT, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, MSG,
    MsgWaitForMultipleObjects, OBJID_WINDOW, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    SW_SHOWNOACTIVATE, ShowWindow, WINEVENT_OUTOFCONTEXT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_POPUP,
};

use super::Shows;

/// Names, in the copy, the desktop it was started on.
const OWN_DESKTOP: &str = "SNOB_TEST_OWN_DESKTOP";

/// How often a watch looks at every window besides what it hears.
const EVERY: Duration = Duration::from_millis(100);

/// How long a copy may run: under nextest's own limit (`.config/nextest.toml`,
/// five minutes), so the copy's output is still printed.
const PATIENCE: Duration = Duration::from_secs(4 * 60);

/// What a test's desktop may make to work in, without the right to be
/// switched to (`DESKTOP_SWITCHDESKTOP`): nothing holding this handle can put
/// it in front of the person.
const ACCESS: u32 = DESKTOP_CREATEMENU
    | DESKTOP_CREATEWINDOW
    | DESKTOP_ENUMERATE
    | DESKTOP_HOOKCONTROL
    | DESKTOP_READOBJECTS
    | DESKTOP_WRITEOBJECTS;

/// Whether this process is the copy a test started on its own desktop, there
/// to run the body. **A copy that finds itself on any other desktop stops**,
/// rather than show the person what it was started to keep from them.
pub fn is_the_copy() -> bool {
    let Some(wanted) = std::env::var_os(OWN_DESKTOP) else {
        return false;
    };
    // SAFETY: it takes this thread's id and only answers.
    let here = name_of(unsafe { GetThreadDesktop(GetCurrentThreadId()) });
    assert_eq!(
        here.as_deref(),
        Some(wanted.to_string_lossy().as_ref()),
        "the copy is not on the desktop it was started on, and runs nothing"
    );
    true
}

/// Runs `test` in a copy of this binary on a desktop of its own, watched,
/// and fails when the copy failed, ran no test, or put anything on the
/// person's desktop; when it `shows` a window that was not heard on its own,
/// which would mean the watching heard nothing; or when it shows one on its
/// own it should not have, a headless browser's.
pub fn run(test: &str, shows: Shows) {
    watched(test, shows, false);
}

/// [`run`], with the test's own desktop watched as though it were the
/// person's: what a test shows there fails it as shown to the person would.
pub fn run_taking_its_own_for_the_persons(test: &str, shows: Shows) {
    watched(test, shows, true);
}

fn watched(test: &str, shows: Shows, its_own_is_the_persons: bool) {
    let desktop = Desktop::made();
    let job = Job::made();
    let persons = Watch::start(its_own_is_the_persons.then_some(&desktop), &job);
    let its_own = Watch::start(Some(&desktop), &job);

    let output = tempfile::tempdir().expect("a temporary directory");
    let said = output.path().join("copy.txt");
    let file = File::create(&said).expect("a file for what the copy says");
    let ended = run_the_copy(test, &desktop, &job, &file);
    // What the system was still telling when the copy ended.
    std::thread::sleep(EVERY * 3);
    let on_the_persons = persons.stop();
    let on_its_own = its_own.stop();
    drop(job);
    drop(file);
    drop(desktop);

    let said = std::fs::read_to_string(&said).unwrap_or_default();
    print!("{said}");
    println!("on the person's desktop: {}", on_the_persons.told());
    println!("on the test's own desktop: {}", on_its_own.told());
    assert!(
        on_the_persons.said.is_empty(),
        "the test put this on the person's desktop: {}",
        on_the_persons.said.join("; ")
    );
    assert_eq!(ended, Ok(0), "the copy of {test} failed");
    // With `--exact`, one passed is the test of that name; what it says may
    // fall between its name and its `ok`.
    let ran = format!("test {test} ... ");
    assert!(
        said.lines().any(|line| line.starts_with(&ran))
            && said
                .lines()
                .any(|line| line.starts_with("test result: ok. 1 passed;")),
        "the copy ran no test called {test}, or more than it"
    );
    match shows {
        Shows::AWindow if !said.contains("; skipping") => assert!(
            !on_its_own.said.is_empty(),
            "no window was heard on the test's own desktop, so the watching cannot say that \
             nothing was shown on the person's"
        ),
        Shows::AWindow => {}
        Shows::Nothing => assert!(
            on_its_own.said.is_empty(),
            "a test with nothing to show showed this: {}",
            on_its_own.said.join("; ")
        ),
    }
}

/// Shows a window of this process for a moment, never active, off every
/// display and with no taskbar button: where it is heard is where this
/// process's windows go.
pub fn show_a_window_for_a_moment() {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (class, title) = (wide("STATIC"), wide("snob test: where the windows go"));
    // SAFETY: both strings are this frame's and end in a nul; a class of the
    // system's, no parent, no menu and nothing handed to it.
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            -32000,
            -32000,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    assert!(!window.is_null(), "{}", std::io::Error::last_os_error());
    // SAFETY: the window this thread just made, shown without being activated.
    unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    // Long enough for a look besides the hearing.
    std::thread::sleep(EVERY * 5);
    // SAFETY: the window made above, destroyed once, on the thread that made it.
    unsafe { DestroyWindow(window) };
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// The name of a window station or a desktop.
fn name_of(object: HANDLE) -> Option<String> {
    if object.is_null() {
        return None;
    }
    let mut name = [0u16; 256];
    let mut needed = 0;
    // SAFETY: `name` and `needed` are this frame's, and the length given is
    // `name`'s in bytes.
    let read = unsafe {
        GetUserObjectInformationW(
            object,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            std::mem::size_of_val(&name) as u32,
            &mut needed,
        )
    };
    let end = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    (read != 0).then(|| String::from_utf16_lossy(&name[..end]))
}

/// A handle this process owns, closed once.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a handle this process opened and closes only here.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// A desktop made for one test, in this process's window station.
struct Desktop {
    handle: HDESK,
    /// As `is_the_copy` reads it.
    name: String,
    /// The window station and the desktop, as `lpDesktop` takes them.
    full: String,
}

impl Desktop {
    fn made() -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "snob-test-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, Ordering::SeqCst)
        );
        // SAFETY: it takes nothing and only answers; the handle is not closed.
        let station = name_of(unsafe { GetProcessWindowStation() })
            .expect("this process's window station has a name");
        let wide_name = wide(name.as_ref());
        // SAFETY: a nul-ended name of this frame; no device, no mode and the
        // default security, which is this user's.
        let handle = unsafe {
            CreateDesktopW(
                wide_name.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                ACCESS,
                std::ptr::null(),
            )
        };
        assert!(
            !handle.is_null(),
            "no desktop could be made for the test ({}), and without one its window would \
             be on the person's",
            std::io::Error::last_os_error()
        );
        Self {
            handle,
            full: format!("{station}\\{name}"),
            name,
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: the desktop made above, closed once, once no thread of this
        // process is on it: its watch has been joined.
        unsafe { CloseDesktop(self.handle) };
    }
}

/// A job whose closing ends every process in it.
struct Job(Owned);

impl Job {
    fn made() -> Self {
        // SAFETY: an unnamed job with default security.
        let job = Owned(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
        assert!(!job.0.is_null(), "{}", std::io::Error::last_os_error());
        // SAFETY: all-zero is no limit, the base this sets one flag on.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structure is the one the class names, and its size is
        // the one given.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        assert!(set != 0, "{}", std::io::Error::last_os_error());
        Self(job)
    }
}

/// This process's environment, and the desktop the copy is started on.
fn environment(desktop: &str) -> Vec<u16> {
    let mut variables: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(name, _)| !name.eq_ignore_ascii_case(OWN_DESKTOP))
        .collect();
    variables.push((OWN_DESKTOP.into(), desktop.into()));
    variables.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    let mut block = Vec::new();
    for (name, value) in variables {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// Starts this binary again on `desktop`, in `job`, to run `test` alone and
/// say everything into `file`; its exit code, or why there is none.
fn run_the_copy(test: &str, desktop: &Desktop, job: &Job, file: &File) -> Result<u32, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command_line = wide(
        format!(
            "\"{}\" {test} --exact --nocapture --test-threads 1",
            program.display()
        )
        .as_ref(),
    );
    let mut lp_desktop = wide(desktop.full.as_ref());
    let environment = environment(&desktop.name);
    let said = file.as_raw_handle() as HANDLE;

    // SAFETY: a handle of the file this frame holds open; inheritable, and
    // handed to the copy alone by the list below.
    if unsafe { SetHandleInformation(said, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let mut inherited: [HANDLE; 1] = [said];
    let mut size: usize = 0;
    // SAFETY: the documented way to ask for the size: it fails and sets it.
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
    let mut storage = vec![0u8; size];
    let attributes = storage.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
    // SAFETY: `attributes` points at the `size` bytes the call above asked for.
    if unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut size) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: `inherited` outlives the call to `CreateProcessW`, as this
    // attribute requires.
    let updated = unsafe {
        UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            inherited.as_mut_ptr().cast(),
            std::mem::size_of_val(&inherited),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if updated == 0 {
        let failure = std::io::Error::last_os_error().to_string();
        // SAFETY: initialized above.
        unsafe { DeleteProcThreadAttributeList(attributes) };
        return Err(failure);
    }

    // SAFETY: all-zero is the empty value of this structure; every pointer in
    // it is read as absent when null.
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.lpDesktop = lp_desktop.as_mut_ptr();
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdOutput = said;
    startup.StartupInfo.hStdError = said;
    startup.lpAttributeList = attributes;
    // SAFETY: an out parameter, all-zero as it is documented to be handed.
    let mut information: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // Suspended, so it is in the job before it runs. With a console of its
    // own that has no window, which what it starts shares.
    //
    // SAFETY: every pointer is to storage of this frame that outlives the
    // call, and `command_line` is the writable buffer the call requires.
    let created = unsafe {
        CreateProcessW(
            std::ptr::null(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT
                | CREATE_SUSPENDED
                | CREATE_UNICODE_ENVIRONMENT
                | CREATE_NO_WINDOW,
            environment.as_ptr().cast(),
            std::ptr::null(),
            &startup.StartupInfo,
            &mut information,
        )
    };
    let failure = std::io::Error::last_os_error().to_string();
    // SAFETY: initialized above, and no longer needed either way.
    unsafe { DeleteProcThreadAttributeList(attributes) };
    if created == 0 {
        return Err(failure);
    }
    let process = Owned(information.hProcess);
    let thread = Owned(information.hThread);
    // SAFETY: both handles are this process's, and the copy has not run.
    if unsafe { AssignProcessToJobObject(job.0.0, process.0) } == 0 {
        let failure = std::io::Error::last_os_error().to_string();
        // SAFETY: the job holds nothing that has run.
        unsafe { TerminateJobObject(job.0.0, 1) };
        return Err(failure);
    }
    // SAFETY: the copy's thread, resumed once.
    if unsafe { ResumeThread(thread.0) } == u32::MAX {
        let failure = std::io::Error::last_os_error().to_string();
        // SAFETY: the job, which holds the copy alone.
        unsafe { TerminateJobObject(job.0.0, 1) };
        return Err(failure);
    }
    drop(thread);

    // SAFETY: the copy's process handle, open until `process` drops.
    let waited = unsafe { WaitForSingleObject(process.0, PATIENCE.as_millis() as u32) };
    if waited != WAIT_OBJECT_0 {
        // SAFETY: the job, every process of which is the copy's.
        unsafe { TerminateJobObject(job.0.0, 1) };
        return Err(format!(
            "the copy did not end within {} s",
            PATIENCE.as_secs()
        ));
    }
    let mut code = 0;
    // SAFETY: the copy's process handle and a `u32` of this frame.
    if unsafe { GetExitCodeProcess(process.0, &mut code) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(code)
}

/// A watch on one desktop, on a thread of its own, until [`Watch::stop`].
struct Watch {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Seen>,
}

impl Watch {
    /// Watches `on`, else the desktop this process's threads are on, which
    /// is the person's; for the windows of the processes in `job`.
    fn start(on: Option<&Desktop>, job: &Job) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let desktop = on.map(|desktop| desktop.handle as isize);
        let job = job.0.0 as isize;
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || watch(desktop, job, &stop, &ready))
        };
        if let Ok(Err(why)) | Err(why) = started
            .recv()
            .map_err(|_| "the watch ended before it began".to_string())
        {
            stop.store(true, Ordering::SeqCst);
            let _ = thread.join();
            panic!("{why}");
        }
        Self { stop, thread }
    }

    /// Everything seen.
    fn stop(self) -> Seen {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.join().expect("the watch ends")
    }
}

/// What a hook heard: whether it was the foreground, the window, and, when
/// its process is in the job, the process's name and the window described.
type Heard = (bool, isize, Option<(String, String)>);

thread_local! {
    /// What this thread's hooks heard and have not been read.
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
    /// The job this thread watches for.
    static JOB: Cell<isize> = const { Cell::new(0) };
}

fn watch(
    desktop: Option<isize>,
    job: isize,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Seen {
    if let Some(desktop) = desktop {
        // SAFETY: a desktop handle that outlives this thread, which has made
        // no window and set no hook yet, as moving to another desktop needs.
        if unsafe { SetThreadDesktop(desktop as HDESK) } == 0 {
            let why = std::io::Error::last_os_error();
            let _ = ready.send(Err(format!("the watch could not go to the desktop: {why}")));
            return Seen::default();
        }
    }
    JOB.set(job);
    let hooks: Vec<HWINEVENTHOOK> = [EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND]
        .into_iter()
        // SAFETY: `heard` is a function of this program for the life of the
        // process; out of context, it runs on this thread as it reads its
        // queue.
        .map(|event| unsafe {
            SetWinEventHook(
                event,
                event,
                std::ptr::null_mut(),
                Some(heard),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        })
        .collect();
    let unhook = |hooks: Vec<HWINEVENTHOOK>| {
        for hook in hooks.into_iter().filter(|hook| !hook.is_null()) {
            // SAFETY: a hook set above, taken off once.
            unsafe { UnhookWinEvent(hook) };
        }
    };
    if hooks.iter().any(|hook| hook.is_null()) {
        let why = std::io::Error::last_os_error();
        unhook(hooks);
        let _ = ready.send(Err(format!("the watch could not hear the desktop: {why}")));
        return Seen::default();
    }
    let _ = ready.send(Ok(()));

    let mut seen = Seen::default();
    let mut looked: Option<Instant> = None;
    loop {
        let stopping = stop.load(Ordering::SeqCst);
        let mut message = MSG::default();
        // SAFETY: `message` is this frame's; reading the queue is what hands
        // the hooks what they heard.
        while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            // SAFETY: a message the call above filled.
            unsafe { DispatchMessageW(&message) };
        }
        for (foreground, window, of_the_job) in HEARD.take() {
            seen.heard += 1;
            if let Some((name, about)) = of_the_job {
                seen.note(foreground, window, &name, || about);
            }
        }
        if stopping || looked.is_none_or(|at| at.elapsed() >= EVERY) {
            looked = Some(Instant::now());
            let visible = visible_windows();
            seen.most = seen.most.max(visible.len());
            for window in visible {
                seen.add(false, window, pid_of(window));
            }
            // SAFETY: it takes nothing and only answers.
            let front = unsafe { GetForegroundWindow() } as isize;
            if front != 0 {
                seen.add(true, front, pid_of(front));
            }
        }
        if stopping {
            break;
        }
        // Woken by anything heard, so the hooks ask after a window's process
        // while it is still there.
        //
        // SAFETY: no handle to wait on; it returns on a message or after 10 ms.
        unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 10, QS_ALLINPUT) };
    }
    unhook(hooks);
    seen
}

/// What a watch saw of the job's windows, once each, oldest first; and of
/// every process's, how much, which says that it heard and looked.
#[derive(Default)]
struct Seen {
    told: HashSet<(bool, isize)>,
    said: Vec<String>,
    /// Windows shown or brought to the front, heard of any process.
    heard: usize,
    /// The most windows shown at one look, of any process.
    most: usize,
}

impl Seen {
    fn told(&self) -> String {
        let mine = if self.said.is_empty() {
            "nothing of the test's".to_string()
        } else {
            self.said.join("; ")
        };
        format!(
            "{mine} ({} heard of every process, and up to {} windows shown at a look)",
            self.heard, self.most
        )
    }

    fn add(&mut self, foreground: bool, window: isize, pid: u32) {
        if let Some(name) = in_the_job(pid) {
            self.note(foreground, window, &name, || described(window));
        }
    }

    fn note(
        &mut self,
        foreground: bool,
        window: isize,
        name: &str,
        about: impl FnOnce() -> String,
    ) {
        if self.told.insert((foreground, window)) {
            let about = about();
            self.said.push(if foreground {
                format!("{name} took the foreground with {about}")
            } else {
                format!("{name} showed {about}")
            });
        }
    }
}

/// What the system says was shown or brought to the front: its process, and
/// whether that is in the job, read at once, by the window or else by the
/// thread that made the event. Only a window whose thread and process have
/// both ended before the event is read (the watch wakes for it at once), the
/// process held open by nothing, goes untold.
unsafe extern "system" fn heard(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    thread: u32,
    _: u32,
) {
    if window.is_null() || object != OBJID_WINDOW || child != CHILDID_SELF as i32 {
        return;
    }
    // SAFETY: a handle the system handed out, asked one question.
    if unsafe { GetAncestor(window, GA_ROOT) } != window {
        return;
    }
    // A hidden window raises a foreground event of its own while the
    // person's keeps the foreground: only one that is the foreground when
    // heard took it.
    // SAFETY: it takes nothing and only answers.
    if event == EVENT_SYSTEM_FOREGROUND && unsafe { GetForegroundWindow() } != window {
        return;
    }
    let window = window as isize;
    let pid = match pid_of(window) {
        0 => pid_of_thread(thread),
        pid => pid,
    };
    let of_the_job = in_the_job(pid).map(|name| (name, described(window)));
    HEARD.with_borrow_mut(|heard| {
        heard.push((event == EVENT_SYSTEM_FOREGROUND, window, of_the_job));
    });
}

/// The name of process `pid` when it is in this thread's job.
fn in_the_job(pid: u32) -> Option<String> {
    let job = JOB.get();
    if job == 0 || pid == 0 {
        return None;
    }
    // SAFETY: the least a process can be opened with; one gone answers null.
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if process.0.is_null() {
        return None;
    }
    let (mut member, mut path) = (0, [0u16; 1024]);
    let mut length = path.len() as u32;
    // SAFETY: `process` is open until it drops; `member`, `path` and
    // `length` are this frame's, `length` saying how long `path` is.
    let (in_it, read) = unsafe {
        let in_it = IsProcessInJob(process.0, job as HANDLE, &mut member) != 0 && member != 0;
        let read =
            in_it && QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) != 0;
        (in_it, read)
    };
    in_it.then(|| {
        if read {
            let path = String::from_utf16_lossy(&path[..length as usize]);
            path.rsplit(['\\', '/'])
                .next()
                .unwrap_or_default()
                .to_string()
        } else {
            format!("process {pid}")
        }
    })
}

/// Every top-level window shown on this thread's desktop.
fn visible_windows() -> Vec<isize> {
    unsafe extern "system" fn found(window: HWND, into: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `into` is the `Vec` handed to `EnumWindows` below, alive and
        // borrowed by nothing else until it returns.
        let windows = unsafe { &mut *(into as *mut Vec<isize>) };
        // SAFETY: a handle `EnumWindows` hands out, asked one question.
        if unsafe { IsWindowVisible(window) } != 0 {
            windows.push(window as isize);
        }
        1
    }
    let mut windows: Vec<isize> = Vec::new();
    // SAFETY: the callback writes only to `windows`, which outlives the call,
    // and keeps no pointer to it after.
    unsafe { EnumWindows(Some(found), (&raw mut windows) as LPARAM) };
    windows
}

fn pid_of(window: isize) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` is this frame's for the call to fill; a window gone
    // leaves it 0, which is nobody's.
    unsafe { GetWindowThreadProcessId(window as HWND, &mut pid) };
    pid
}

fn pid_of_thread(thread: u32) -> u32 {
    // SAFETY: the least a thread can be opened with; one gone answers null.
    let thread = Owned(unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, thread) });
    if thread.0.is_null() {
        return 0;
    }
    // SAFETY: a thread handle open until `thread` drops.
    unsafe { GetProcessIdOfThread(thread.0) }
}

/// A window as a person would tell it: its title, its class and where it is.
fn described(window: isize) -> String {
    let window = window as HWND;
    let (mut title, mut class) = ([0u16; 256], [0u16; 256]);
    let mut at = RECT::default();
    // SAFETY: each buffer is this frame's and as long as the count says; a
    // window gone makes the calls fail and leaves them empty.
    let (titled, classed) = unsafe {
        GetWindowRect(window, &mut at);
        (
            GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32),
            GetClassNameW(window, class.as_mut_ptr(), class.len() as i32),
        )
    };
    let text = |buffer: &[u16], length: i32| {
        String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or(0)])
    };
    format!(
        "a window \"{}\" ({}) at {},{} of {} by {}",
        text(&title, titled),
        text(&class, classed),
        at.left,
        at.top,
        at.right - at.left,
        at.bottom - at.top
    )
}
