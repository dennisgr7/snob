//! What a hidden run puts on the person's desktop: nothing, and this holds
//! it to that. **Every window shown and every change of the foreground is
//! heard as it happens** (`SetWinEventHook`), and every top-level window is
//! looked at ten times a second besides. A window counts when its process
//! is the run's: in the job this harness puts itself in when the watch
//! starts, which holds every process it starts however far down, whoever's
//! parent ended first; where no job can be made, one started under it.
//! **The watch proves itself**: it shows a window of its own for an
//! instant, off every display and never active, and fails the run when it
//! did not hear it. What it cannot tell is whose a window was when it was
//! shown and destroyed within the moment it takes to ask, nor a foreground
//! taken and given back within that moment: a foreground event counts
//! when the window is the foreground as it is heard. The input indicator
//! Windows shows at no size in any process is not counted
//! ([`nothing_to_see`]); its taking the foreground would be.
//! **Windows only**: elsewhere it watches nothing.

/// The watch, running until [`Watch::stop`].
pub struct Watch {
    #[cfg(windows)]
    running: Option<desktop::Running>,
}

impl Watch {
    /// Starts watching, when the run's windows are `hidden` on Windows.
    pub fn start(hidden: bool) -> Self {
        #[cfg(windows)]
        return Self {
            running: hidden.then(desktop::Running::start),
        };
        #[cfg(not(windows))]
        {
            let _ = hidden;
            Self {}
        }
    }

    /// Whether anything is watched.
    pub fn watches(&self) -> bool {
        #[cfg(windows)]
        return self.running.is_some();
        #[cfg(not(windows))]
        false
    }

    /// Stops watching: everything seen, once each, oldest first.
    pub fn stop(self) -> Vec<String> {
        #[cfg(windows)]
        return self.running.map(desktop::Running::stop).unwrap_or_default();
        #[cfg(not(windows))]
        Vec::new()
    }
}

/// The input indicator Windows makes in a process of its own accord
/// (`InputSwitch.dll`): shown, and of no size, so nothing a person sees.
#[cfg(any(windows, test))]
const INDICATOR: [&str; 2] = ["UAC_InputIndicatorOverlayWnd", "UAC Input Indicator"];

/// Whether a window shown is nothing a person sees: the input indicator, of
/// no size. One that grows is seen by the next look at the desktop.
#[cfg(any(windows, test))]
fn nothing_to_see(class: &str, width: i32, height: i32) -> bool {
    INDICATOR.contains(&class) && (width <= 0 || height <= 0)
}

#[cfg(windows)]
mod desktop {
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, CreateWindowExW, DestroyWindow, DispatchMessageW, EVENT_OBJECT_SHOW,
        EVENT_SYSTEM_FOREGROUND, EnumWindows, GA_ROOT, GetAncestor, GetClassNameW,
        GetForegroundWindow, GetMessageW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible, MSG, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SW_HIDE,
        SW_SHOWNOACTIVATE, ShowWindow, WINEVENT_OUTOFCONTEXT, WM_QUIT, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::nothing_to_see;

    /// How often the desktop is looked at besides what is heard.
    const EVERY: Duration = Duration::from_millis(100);

    /// A window shown or brought to the front, read the moment it is heard.
    struct Heard {
        foreground: bool,
        hwnd: isize,
        pid: u32,
        /// Its process's name, when the job says it is the run's.
        named: Option<String>,
        about: String,
    }

    /// Where the hook hands what it hears: the system calls it with nothing
    /// of ours.
    static HEARD: Mutex<Option<mpsc::Sender<Heard>>> = Mutex::new(None);

    /// The job every process of the run is in, as a number; 0 when none
    /// could be made.
    static JOB: AtomicIsize = AtomicIsize::new(0);

    /// The watch's own window, shown for an instant to prove it is heard.
    static PROBE: AtomicIsize = AtomicIsize::new(0);

    pub struct Running {
        seen: Arc<Mutex<Vec<String>>>,
        thread: JoinHandle<()>,
        hook: Option<(u32, JoinHandle<()>)>,
    }

    impl Running {
        pub fn start() -> Self {
            join_a_job();
            let (said, heard) = mpsc::channel();
            *HEARD.lock().unwrap_or_else(PoisonError::into_inner) = Some(said);
            let hook = hook();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let thread = {
                let seen = Arc::clone(&seen);
                std::thread::spawn(move || watch(&heard, &seen))
            };
            Self { seen, thread, hook }
        }

        pub fn stop(self) -> Vec<String> {
            if let Some((thread_id, thread)) = self.hook {
                // SAFETY: a message posted to the hook's thread, whose queue
                // was made before its id was handed out.
                unsafe { PostThreadMessageW(thread_id, WM_QUIT, 0, 0) };
                let _ = thread.join();
            }
            // Nothing is heard any more: the watch reads what is left, and ends.
            HEARD.lock().unwrap_or_else(PoisonError::into_inner).take();
            let _ = self.thread.join();
            std::mem::take(&mut *self.seen.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }

    /// Puts this process in a job of its own, which every process it starts
    /// from then on is in too, however far down.
    fn join_a_job() {
        if JOB.load(Ordering::SeqCst) != 0 {
            return;
        }
        // SAFETY: no attributes and no name: a job of this process's own.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            println!(
                "The watch could not make a job: it tells the run's processes by their parents."
            );
            return;
        }
        // SAFETY: the job just made, and this process's own pseudo handle.
        if unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) } == 0 {
            // SAFETY: the job made above, closed once and never used again.
            unsafe { CloseHandle(job) };
            println!(
                "The watch could not join a job: it tells the run's processes by their parents."
            );
            return;
        }
        // Kept open for the life of the process, to ask who is in it.
        JOB.store(job as isize, Ordering::SeqCst);
    }

    /// The name of process `pid` when it is in the run's job.
    fn in_the_job(pid: u32) -> Option<String> {
        let job = JOB.load(Ordering::SeqCst);
        if job == 0 || pid == 0 {
            return None;
        }
        // SAFETY: the least a process can be opened with; one gone answers null.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let (mut member, mut path) = (0, [0u16; 1024]);
        let mut length = path.len() as u32;
        // SAFETY: `process` is open until it is closed below; `member`, `path`
        // and `length` are this frame's, `length` saying how long `path` is.
        let (in_it, read) = unsafe {
            let in_it = IsProcessInJob(process, job as HANDLE, &mut member) != 0 && member != 0;
            let read = in_it
                && QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) != 0;
            CloseHandle(process);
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

    /// Starts the thread the system hands what it hears to, and answers its
    /// id once it hears, or none when it cannot.
    fn hook() -> Option<(u32, JoinHandle<()>)> {
        let (ready, started) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut message = MSG::default();
            // SAFETY: `message` is this frame's; it only makes this thread's
            // queue, so a message posted to it before it waits is kept.
            unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
            let hooks: Vec<HWINEVENTHOOK> = [EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND]
                .into_iter()
                // SAFETY: `heard` is a function of this program for the life
                // of the process; out of context, it runs on this thread as
                // it reads its queue.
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
            let hooked = hooks.iter().all(|hook| !hook.is_null());
            let probe = if hooked {
                probe()
            } else {
                std::ptr::null_mut()
            };
            // SAFETY: it takes nothing and only answers.
            let _ = ready.send(hooked.then(|| unsafe { GetCurrentThreadId() }));
            // SAFETY: `message` is this frame's; the loop ends on the
            // `WM_QUIT` the watch posts, or on an error.
            while hooked && unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
                // SAFETY: a message the call above filled.
                unsafe { DispatchMessageW(&message) };
            }
            for hook in hooks.into_iter().filter(|hook| !hook.is_null()) {
                // SAFETY: a hook set above, taken off once.
                unsafe { UnhookWinEvent(hook) };
            }
            if !probe.is_null() {
                // SAFETY: the window this thread made, destroyed once.
                unsafe { DestroyWindow(probe) };
            }
        });
        match started.recv().ok().flatten() {
            Some(thread_id) => Some((thread_id, thread)),
            None => {
                let _ = thread.join();
                None
            }
        }
    }

    /// Shows a window of the watch's own for an instant, never active, off
    /// every display and with no taskbar button, so that hearing it proves
    /// the watch hears.
    fn probe() -> HWND {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (class, title) = (wide("STATIC"), wide("snob harness: the watch's own"));
        // SAFETY: both strings are this frame's and end in a nul; a class of
        // the system's, no parent, no menu and nothing handed to it.
        let hwnd = unsafe {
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
        if !hwnd.is_null() {
            PROBE.store(hwnd as isize, Ordering::SeqCst);
            // SAFETY: the window this thread just made, shown without being
            // activated and hidden again at once.
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                ShowWindow(hwnd, SW_HIDE);
            }
        }
        hwnd
    }

    /// What the system says was shown or brought to the front: read at once,
    /// while the window and its process are still there to ask.
    unsafe extern "system" fn heard(
        _: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        object: i32,
        child: i32,
        _: u32,
        _: u32,
    ) {
        if hwnd.is_null() || object != OBJID_WINDOW || child != CHILDID_SELF as i32 {
            return;
        }
        // SAFETY: a handle the system handed out, asked one question; one
        // gone answers null.
        if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
            return;
        }
        // A hidden window told it is looked at raises a foreground event of
        // its own while the person's window keeps the foreground (read every
        // millisecond through a run): only one that is the foreground when
        // heard took it.
        // SAFETY: it takes nothing and only answers.
        if event == EVENT_SYSTEM_FOREGROUND && unsafe { GetForegroundWindow() } != hwnd {
            return;
        }
        let hwnd = hwnd as isize;
        let pid = pid_of(hwnd);
        let named = in_the_job(pid);
        let probe = hwnd == PROBE.load(Ordering::SeqCst);
        if named.is_none() && JOB.load(Ordering::SeqCst) != 0 && !probe {
            return;
        }
        let foreground = event == EVENT_SYSTEM_FOREGROUND;
        let window = Window::read(hwnd);
        if !foreground && window.nothing_to_see() {
            return;
        }
        let heard = Heard {
            foreground,
            hwnd,
            pid,
            named,
            about: window.described(),
        };
        if let Some(said) = HEARD
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            let _ = said.send(heard);
        }
    }

    /// The processes this harness started, however far down, each by its
    /// pid and when it started, so a pid used again is not taken for it:
    /// what tells the run's processes where no job could be made.
    struct Ours {
        processes: System,
        started: HashMap<u32, u64>,
    }

    impl Ours {
        fn new() -> Self {
            let me = std::process::id();
            let mut ours = Self {
                processes: System::new(),
                started: HashMap::new(),
            };
            ours.refresh();
            let at = ours.start_of(me).unwrap_or(0);
            ours.started.insert(me, at);
            ours.refresh();
            ours
        }

        fn start_of(&self, pid: u32) -> Option<u64> {
            self.processes
                .process(Pid::from_u32(pid))
                .map(sysinfo::Process::start_time)
        }

        /// Reads the processes again, and takes in every one whose parent is
        /// ours and that started after it.
        fn refresh(&mut self) {
            self.processes.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing(),
            );
            loop {
                let found: Vec<(u32, u64)> = self
                    .processes
                    .processes()
                    .iter()
                    .filter_map(|(pid, process)| {
                        let parent = process.parent()?.as_u32();
                        let started = process.start_time();
                        let theirs = self.started.get(&parent)?;
                        let new = !self.started.contains_key(&pid.as_u32());
                        (new && started >= *theirs).then_some((pid.as_u32(), started))
                    })
                    .collect();
                if found.is_empty() {
                    return;
                }
                self.started.extend(found);
            }
        }

        /// The name of the process `pid` when it is ours: by the job, else
        /// by its parents, read again.
        fn named(&mut self, pid: u32) -> Option<String> {
            if JOB.load(Ordering::SeqCst) != 0 {
                return in_the_job(pid);
            }
            self.refresh();
            let process = self.processes.process(Pid::from_u32(pid))?;
            (self.started.get(&pid) == Some(&process.start_time()))
                .then(|| process.name().to_string_lossy().into_owned())
        }
    }

    fn watch(heard: &mpsc::Receiver<Heard>, seen: &Mutex<Vec<String>>) {
        let mut ours = Ours::new();
        let mut told = HashSet::new();
        let mut proven = false;
        let mut looked: Option<Instant> = None;
        let mut say = |foreground: bool, hwnd: isize, name: String, about: &str| {
            if told.insert((foreground, hwnd)) {
                let what = if foreground {
                    format!("{name} took the foreground with {about}")
                } else {
                    format!("{name} showed {about}")
                };
                seen.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(what);
            }
        };
        loop {
            match heard.recv_timeout(EVERY) {
                Ok(heard) if heard.hwnd == PROBE.load(Ordering::SeqCst) => {
                    proven |= !heard.foreground;
                }
                Ok(heard) => {
                    let named = heard.named.or_else(|| ours.named(heard.pid));
                    if let Some(name) = named {
                        say(heard.foreground, heard.hwnd, name, &heard.about);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if looked.is_none_or(|at| at.elapsed() >= EVERY) {
                looked = Some(Instant::now());
                let probe = PROBE.load(Ordering::SeqCst);
                for hwnd in visible_windows().into_iter().filter(|&hwnd| hwnd != probe) {
                    if let Some(name) = ours.named(pid_of(hwnd)) {
                        let window = Window::read(hwnd);
                        if !window.nothing_to_see() {
                            say(false, hwnd, name, &window.described());
                        }
                    }
                }
                // SAFETY: it takes nothing and only answers.
                let front = unsafe { GetForegroundWindow() } as isize;
                if front != 0
                    && front != probe
                    && let Some(name) = ours.named(pid_of(front))
                {
                    say(true, front, name, &Window::read(front).described());
                }
            }
        }
        if !proven {
            seen.lock().unwrap_or_else(PoisonError::into_inner).push(
                "the watch never heard the window it showed itself for an instant, so it cannot \
                 say that nothing else was shown"
                    .to_string(),
            );
        }
    }

    /// Every top-level window that is shown, by its handle.
    fn visible_windows() -> Vec<isize> {
        unsafe extern "system" fn found(hwnd: HWND, into: LPARAM) -> windows_sys::core::BOOL {
            // SAFETY: `into` is the `Vec` handed to `EnumWindows` below,
            // alive and borrowed by nothing else until it returns.
            let windows = unsafe { &mut *(into as *mut Vec<isize>) };
            // SAFETY: a handle `EnumWindows` hands out, asked one question.
            if unsafe { IsWindowVisible(hwnd) } != 0 {
                windows.push(hwnd as isize);
            }
            1
        }
        let mut windows: Vec<isize> = Vec::new();
        // SAFETY: the callback writes only to `windows`, which outlives the
        // call, and keeps no pointer to it after.
        unsafe { EnumWindows(Some(found), &mut windows as *mut Vec<isize> as LPARAM) };
        windows
    }

    fn pid_of(hwnd: isize) -> u32 {
        let mut pid = 0;
        // SAFETY: `pid` is a `u32` of this frame for the call to fill; a
        // handle gone leaves it 0, which is nobody's.
        unsafe { GetWindowThreadProcessId(hwnd as HWND, &mut pid) };
        pid
    }

    /// A window as a person would tell it: its title, its class and where
    /// it is, read once.
    struct Window {
        title: String,
        class: String,
        at: RECT,
    }

    impl Window {
        fn read(hwnd: isize) -> Self {
            let hwnd = hwnd as HWND;
            let (mut title, mut class) = ([0u16; 256], [0u16; 256]);
            let mut at = RECT::default();
            // SAFETY: each buffer is this frame's and as long as the count
            // said; a handle gone makes the calls fail and leaves them empty.
            let (titled, classed) = unsafe {
                GetWindowRect(hwnd, &mut at);
                (
                    GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32),
                    GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32),
                )
            };
            let text = |buffer: &[u16], length: i32| {
                String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or(0)])
            };
            Self {
                title: text(&title, titled),
                class: text(&class, classed),
                at,
            }
        }

        fn width(&self) -> i32 {
            self.at.right - self.at.left
        }

        fn height(&self) -> i32 {
            self.at.bottom - self.at.top
        }

        fn nothing_to_see(&self) -> bool {
            nothing_to_see(&self.class, self.width(), self.height())
        }

        fn described(&self) -> String {
            format!(
                "a window \"{}\" ({}) at {},{} of {} by {}",
                self.title,
                self.class,
                self.at.left,
                self.at.top,
                self.width(),
                self.height()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_input_indicator_at_no_size_is_nothing_to_see() {
        for class in INDICATOR {
            assert!(nothing_to_see(class, 0, 0), "{class}");
        }
    }

    #[test]
    fn the_input_indicator_with_a_size_is_seen() {
        for class in INDICATOR {
            assert!(!nothing_to_see(class, 16, 16), "{class}");
        }
    }

    #[test]
    fn any_other_window_at_no_size_is_seen() {
        assert!(!nothing_to_see("Zed::Window", 0, 0));
    }
}
