//! The Unix half of a native crash's record: `sigaction` for `SIGSEGV`,
//! `SIGBUS`, `SIGILL`, `SIGFPE` and `SIGABRT`, run on the thread's
//! alternate stack (Rust gives every thread it starts one, which its own
//! stack-overflow guard needs too), the faulting instruction read off the
//! signal's context, and the record written with `mkdir`, `open`, `write`
//! and `close`, which POSIX lists as safe in a signal handler.
//!
//! **What was installed before is kept and handed the signal**: Rust's
//! guard, which says a stack overflowed and aborts, or else puts the default
//! back so the fault kills the process; a handler of its own; the default,
//! put back and raised again; or an ignored signal, put back as it was.

use std::ffi::{CString, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::{Image, Installed};

/// The signals a crash is.
const SIGNALS: [c_int; 5] = [
    libc::SIGSEGV,
    libc::SIGBUS,
    libc::SIGILL,
    libc::SIGFPE,
    libc::SIGABRT,
];

/// Where the record goes, and what each signal did before.
pub(super) struct Os {
    dir: CString,
    file: CString,
    previous: [libc::sigaction; SIGNALS.len()],
}

impl Os {
    /// The paths, made now, since the handler may not, and what each signal
    /// does now. `None` when a path will not do or the system does not say.
    pub(super) fn prepare(dir: &Path, run: u64) -> Option<Self> {
        let file = CString::new(dir.join(super::file_name(run)).as_os_str().as_bytes()).ok()?;
        let dir = CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: `sigaction` is plain data, for which all zeros is valid.
        let mut previous: [libc::sigaction; SIGNALS.len()] = unsafe { std::mem::zeroed() };
        for (signal, previous) in SIGNALS.iter().zip(previous.iter_mut()) {
            // SAFETY: with no new action, `sigaction` only writes what the
            // signal does now into `previous`, a valid `sigaction`.
            if unsafe { libc::sigaction(*signal, std::ptr::null(), previous) } != 0 {
                return None;
            }
        }
        Some(Self {
            dir,
            file,
            previous,
        })
    }
}

/// Installs the handler for every signal of [`SIGNALS`].
pub(super) fn arm(_installed: &'static Installed) {
    let handler: extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) = on_fault;
    // SAFETY: `sigaction` is plain data, for which all zeros is valid.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = handler as libc::sighandler_t;
    action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
    // SAFETY: `action.sa_mask` is a valid `sigset_t` this function owns.
    unsafe { libc::sigemptyset(&raw mut action.sa_mask) };
    for signal in SIGNALS {
        // SAFETY: `action` is a valid `sigaction` naming a handler of the
        // signature `SA_SIGINFO` asks for; the old action is not wanted, it
        // was read by `Os::prepare`.
        unsafe { libc::sigaction(signal, &raw const action, std::ptr::null_mut()) };
    }
}

/// The handler: leaves the record, then hands the signal on.
extern "C" fn on_fault(signal: c_int, info: *mut libc::siginfo_t, context: *mut c_void) {
    let errno = errno();
    let Some(installed) = super::installed() else {
        default_again(signal);
        return;
    };
    installed.leave(u32::try_from(signal).unwrap_or(0), pc(context));
    set_errno(errno);
    let Some(previous) = SIGNALS
        .iter()
        .position(|known| *known == signal)
        .and_then(|at| installed.os.previous.get(at))
    else {
        default_again(signal);
        return;
    };
    match previous.sa_sigaction {
        libc::SIG_DFL => default_again(signal),
        libc::SIG_IGN => {
            // SAFETY: `previous` is the valid action read for this signal
            // before the handler was installed.
            unsafe { libc::sigaction(signal, previous, std::ptr::null_mut()) };
        }
        handler if previous.sa_flags & libc::SA_SIGINFO != 0 => {
            // SAFETY: an action with `SA_SIGINFO` holds a handler of this
            // signature, which the system would have called the same way.
            let handler: extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) =
                unsafe { std::mem::transmute(handler) };
            handler(signal, info, context);
        }
        handler => {
            // SAFETY: an action without `SA_SIGINFO` holds a handler taking
            // the signal alone.
            let handler: extern "C" fn(c_int) = unsafe { std::mem::transmute(handler) };
            handler(signal);
        }
    }
}

/// Puts the default action back and raises `signal` again: it is delivered,
/// and kills the process, as the handler returns.
fn default_again(signal: c_int) {
    // SAFETY: `sigaction` is plain data, for which all zeros is valid, and
    // all zeros is `SIG_DFL` with no flags.
    let action: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: `action` is a valid `sigaction`; `raise` is safe in a signal
    // handler.
    unsafe {
        libc::sigaction(signal, &raw const action, std::ptr::null_mut());
        libc::raise(signal);
    }
}

/// Writes `bytes` into a new file of its own, private, making the directory
/// when it is not there but never the data directory above it.
pub(super) fn write(os: &Os, bytes: &[u8]) {
    let mode: libc::c_uint = 0o600;
    // SAFETY: both paths are valid C strings made before the handler was
    // installed and never freed; `mkdir`, `open`, `write` and `close` are
    // safe in a signal handler, and `write` reads at most `bytes.len()`
    // bytes from `bytes`.
    unsafe {
        libc::mkdir(os.dir.as_ptr(), 0o700);
        let fd = libc::open(
            os.file.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            mode,
        );
        if fd < 0 {
            return;
        }
        let mut written = 0;
        while written < bytes.len() {
            let wrote = libc::write(
                fd,
                bytes.as_ptr().add(written).cast(),
                bytes.len() - written,
            );
            match usize::try_from(wrote) {
                Ok(more) if more > 0 => written += more,
                _ => break,
            }
        }
        libc::close(fd);
    }
}

/// The moment, in milliseconds since the epoch; zero when not known.
pub(super) fn now_ms() -> i64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid `timespec`; `clock_gettime` is safe in a
    // signal handler.
    if unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &raw mut now) } != 0 {
        return 0;
    }
    // `time_t` and `c_long` are `i64` on every system snob is released for.
    now.tv_sec
        .saturating_mul(1_000)
        .saturating_add(now.tv_nsec / 1_000_000)
}

/// The faulting instruction, read off the signal's context.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn pc(context: *mut c_void) -> Option<usize> {
    let context = context.cast::<libc::ucontext_t>();
    // SAFETY: with `SA_SIGINFO` the system hands the handler the
    // interrupted thread's `ucontext_t`, checked not null.
    let rip = unsafe { context.as_ref()?.uc_mcontext.gregs[libc::REG_RIP as usize] };
    Some(rip as usize)
}

/// The faulting instruction, read off the signal's context.
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn pc(context: *mut c_void) -> Option<usize> {
    let context = context.cast::<libc::ucontext_t>();
    // SAFETY: with `SA_SIGINFO` the system hands the handler the
    // interrupted thread's `ucontext_t`, checked not null.
    let pc = unsafe { context.as_ref()?.uc_mcontext.pc };
    Some(pc as usize)
}

/// The faulting instruction, read off the signal's context.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn pc(context: *mut c_void) -> Option<usize> {
    let context = context.cast::<libc::ucontext_t>();
    // SAFETY: with `SA_SIGINFO` the system hands the handler the
    // interrupted thread's `ucontext_t`, whose `uc_mcontext` points at its
    // saved registers; both checked not null.
    let pc = unsafe { context.as_ref()?.uc_mcontext.as_ref()?.__ss.__pc };
    Some(pc as usize)
}

/// Nothing is read on a system snob is not released for.
#[cfg(not(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
fn pc(_context: *mut c_void) -> Option<usize> {
    None
}

/// Where the calling thread's `errno` lives.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn errno_at() -> Option<*mut c_int> {
    // SAFETY: `__errno_location` only hands out this thread's `errno`.
    Some(unsafe { libc::__errno_location() })
}

/// Where the calling thread's `errno` lives.
#[cfg(any(target_vendor = "apple", target_os = "freebsd"))]
fn errno_at() -> Option<*mut c_int> {
    // SAFETY: `__error` only hands out this thread's `errno`.
    Some(unsafe { libc::__error() })
}

/// Not known on a system snob is not released for.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd"
)))]
fn errno_at() -> Option<*mut c_int> {
    None
}

/// The thread's `errno`, which the handler's own calls change and puts
/// back before it hands the signal on.
fn errno() -> c_int {
    // SAFETY: the location is this thread's `errno`, valid while it lives.
    errno_at().map_or(0, |at| unsafe { *at })
}

fn set_errno(value: c_int) {
    if let Some(at) = errno_at() {
        // SAFETY: the location is this thread's `errno`, valid while it
        // lives.
        unsafe { *at = value };
    }
}

/// Where snob's executable lies: the object `dl_iterate_phdr` lists that
/// holds this very function, from its lowest loaded segment to the end of
/// its highest. Read once, when the handler is installed (it takes a lock).
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn image() -> Option<Image> {
    struct Search {
        anchor: usize,
        found: Option<Image>,
    }
    extern "C" fn each(info: *mut libc::dl_phdr_info, _size: usize, data: *mut c_void) -> c_int {
        // SAFETY: `dl_iterate_phdr` hands each object's valid `dl_phdr_info`
        // and the `data` given below, a `Search` it does not touch.
        let (info, search) = unsafe { (&*info, &mut *data.cast::<Search>()) };
        if info.dlpi_phdr.is_null() {
            return 0;
        }
        // SAFETY: `dlpi_phdr` points at the object's `dlpi_phnum` program
        // headers, mapped while it is loaded.
        let headers =
            unsafe { std::slice::from_raw_parts(info.dlpi_phdr, usize::from(info.dlpi_phnum)) };
        let bias = info.dlpi_addr as usize;
        let mut image: Option<Image> = None;
        for header in headers
            .iter()
            .filter(|header| header.p_type == libc::PT_LOAD)
        {
            let start = bias.wrapping_add(header.p_vaddr as usize);
            let end = start.wrapping_add(header.p_memsz as usize);
            image = Some(match image {
                None => Image { start, end },
                Some(image) => Image {
                    start: image.start.min(start),
                    end: image.end.max(end),
                },
            });
        }
        match image {
            Some(image) if image.offset_of(search.anchor).is_some() => {
                search.found = Some(image);
                1
            }
            _ => 0,
        }
    }
    let this: fn() -> Option<Image> = image;
    let mut search = Search {
        anchor: this as usize,
        found: None,
    };
    let each: extern "C" fn(*mut libc::dl_phdr_info, usize, *mut c_void) -> c_int = each;
    // SAFETY: the callback has the signature `dl_iterate_phdr` asks for and
    // reads `data` as the `Search` passed, which outlives the call.
    unsafe { libc::dl_iterate_phdr(Some(each), (&raw mut search).cast()) };
    search.found
}

/// Where snob's executable lies: the image `dladdr` says holds this very
/// function, from its Mach-O header to the end of its `__TEXT` segment,
/// read from the header's load commands. Read once, when the handler is
/// installed.
#[cfg(target_os = "macos")]
pub(super) fn image() -> Option<Image> {
    /// `MH_MAGIC_64`, `LC_SEGMENT_64`, and the sizes of `mach_header_64`
    /// and of a load command's head (`<mach-o/loader.h>`).
    const MAGIC_64: u32 = 0xfeed_facf;
    const SEGMENT_64: u32 = 0x19;
    const HEADER: usize = 32;
    const COMMAND: usize = 8;
    let this: fn() -> Option<Image> = image;
    // SAFETY: `Dl_info` is plain data, for which all zeros is valid.
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: `dladdr` fills `info` for an address of this program.
    if unsafe { libc::dladdr(this as *const c_void, &raw mut info) } == 0
        || info.dli_fbase.is_null()
    {
        return None;
    }
    let base = info.dli_fbase.cast::<u8>().cast_const();
    // SAFETY: `dli_fbase` is the image's Mach-O header, mapped while it is
    // loaded; every read below stays inside the header and the load
    // commands it says follow it (`sizeofcmds`).
    unsafe {
        let u32_at = |at: usize| base.add(at).cast::<u32>().read_unaligned();
        let u64_at = |at: usize| base.add(at).cast::<u64>().read_unaligned();
        if u32_at(0) != MAGIC_64 {
            return None;
        }
        let commands = u32_at(16) as usize;
        let room = HEADER + u32_at(20) as usize;
        let mut at = HEADER;
        for _ in 0..commands {
            if at + COMMAND > room {
                break;
            }
            let (command, size) = (u32_at(at), u32_at(at + 4) as usize);
            if size < COMMAND || at + size > room {
                break;
            }
            if command == SEGMENT_64 && size >= 40 {
                let name = std::slice::from_raw_parts(base.add(at + 8), 16);
                if name.starts_with(b"__TEXT\0") {
                    let start = base.addr();
                    return Some(Image {
                        start,
                        end: start.wrapping_add(u64_at(at + 32) as usize),
                    });
                }
            }
            at += size;
        }
    }
    None
}

/// Nothing is found on a system snob is not released for.
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
pub(super) fn image() -> Option<Image> {
    None
}
