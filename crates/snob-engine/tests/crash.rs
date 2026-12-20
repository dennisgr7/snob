mod common;

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use snob_core::telemetry::{Event, Front, OfferAfter, Process, Role};
use snob_engine::local::paths::AppPaths;
use snob_engine::platform::system::crash::{self, Left};
use snob_engine::telemetry;

const CRASH: &str = "SNOB_TEST_CRASH";
const ROOT: &str = "SNOB_TEST_CRASH_ROOT";

const COMMAND: Process = Process {
    front: Front::Cli,
    role: Role::Command,
};

#[test]
fn a_native_crash_is_recorded_where_in_snob_it_happened_and_offered_next() {
    if let Some(root) = told("fault") {
        crash_in(&root, fault);
    }
    if skipped()
        || !common::records_or_ran_again(
            "a_native_crash_is_recorded_where_in_snob_it_happened_and_offered_next",
        )
    {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    paths.ensure_dirs().unwrap();

    let died = run(
        "a_native_crash_is_recorded_where_in_snob_it_happened_and_offered_next",
        "fault",
        tmp.path(),
    );
    let code = fault_code(&died);
    let left = the_record(&paths);
    assert_eq!(left.code, code, "{}", said(&died));
    let fault_at = crash::offset_in_snob((fault as *const ()).addr())
        .expect("this function lies in this program");
    let offset = left.offset.expect("the fault happened in this program");
    assert!(
        (fault_at..fault_at + 256).contains(&offset),
        "the fault at {offset:#x} is in `fault`, which starts at {fault_at:#x}"
    );

    telemetry::begin(&paths, COMMAND);
    telemetry::flush(Duration::from_secs(5));
    let records = telemetry::recorded(&paths, 100).unwrap();
    let crashed: Vec<_> = records
        .iter()
        .filter_map(|record| match record.event {
            Event::Crashed {
                code,
                in_snob,
                offset,
            } => Some((record.run, code, in_snob, offset)),
            _ => None,
        })
        .collect();
    assert_eq!(
        crashed,
        [(left.run, code, true, Some(offset))],
        "{records:#?}"
    );
    assert_eq!(telemetry::offer::pending(&paths), Some(OfferAfter::Crash));
    assert!(
        records_left(&paths).is_empty(),
        "the record is gone once written"
    );
}

#[cfg(unix)]
#[test]
fn rusts_own_guard_still_says_a_stack_overflowed_once_the_record_is_left() {
    if let Some(root) = told("overflow") {
        crash_in(&root, || {
            std::hint::black_box(overflow(0));
        });
    }
    if skipped()
        || !common::records_or_ran_again(
            "rusts_own_guard_still_says_a_stack_overflowed_once_the_record_is_left",
        )
    {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    paths.ensure_dirs().unwrap();

    let died = run(
        "rusts_own_guard_still_says_a_stack_overflowed_once_the_record_is_left",
        "overflow",
        tmp.path(),
    );
    let stderr = String::from_utf8_lossy(&died.stderr);
    assert!(
        stderr.contains("has overflowed its stack"),
        "{}",
        said(&died)
    );
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(
        died.status.signal(),
        Some(libc::SIGABRT),
        "Rust's guard aborts: {}",
        said(&died)
    );
    let left = the_record(&paths);
    assert!(
        [libc::SIGSEGV, libc::SIGBUS].contains(&i32::try_from(left.code).unwrap()),
        "the overflow's fault is recorded, not the abort after it: {left:?}"
    );
    assert!(left.offset.is_some(), "{left:?}");
}

#[inline(never)]
fn fault() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: none is claimed: the load faults on purpose, in a test's
    // child that is meant to die of it.
    unsafe {
        std::arch::asm!("mov {0}, qword ptr [{1}]", out(reg) _, in(reg) 16usize, options(nostack));
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: none is claimed: the load faults on purpose, in a test's
    // child that is meant to die of it.
    unsafe {
        std::arch::asm!("ldr {0}, [{1}]", out(reg) _, in(reg) 16usize, options(nostack));
    }
}

#[cfg(unix)]
#[inline(never)]
fn overflow(depth: u64) -> u64 {
    if depth == u64::MAX {
        return 0;
    }
    let room = std::hint::black_box([depth; 64]);
    overflow(depth + 1).wrapping_add(room[0])
}

fn told(how: &str) -> Option<std::path::PathBuf> {
    (std::env::var(CRASH).ok()? == how).then(|| std::env::var_os(ROOT).map(Into::into))?
}

fn crash_in(root: &Path, how: impl FnOnce()) -> ! {
    keep_no_core();
    let paths = AppPaths::rooted_at(root);
    telemetry::begin(&paths, COMMAND);
    assert!(telemetry::enabled(), "the child records");
    how();
    panic!("the crash did not happen");
}

fn run(test: &str, how: &str, root: &Path) -> Output {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", test, "--nocapture"])
        .env(CRASH, how)
        .env(ROOT, root)
        .stdin(Stdio::null());
    for name in telemetry::setting::VARIABLES {
        child.env_remove(name);
    }
    child.output().unwrap()
}

fn fault_code(died: &Output) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let signal = died.status.signal();
        assert!(
            signal == Some(libc::SIGSEGV)
                || (cfg!(target_os = "macos") && signal == Some(libc::SIGBUS)),
            "the child dies of the fault: {}",
            said(died)
        );
        u32::try_from(signal.unwrap_or(0)).unwrap()
    }
    #[cfg(windows)]
    {
        const ACCESS_VIOLATION: u32 = 0xC000_0005;
        assert_eq!(
            died.status
                .code()
                .map(|code| u32::from_ne_bytes(code.to_ne_bytes())),
            Some(ACCESS_VIOLATION),
            "the child dies of the fault: {}",
            said(died)
        );
        ACCESS_VIOLATION
    }
}

fn the_record(paths: &AppPaths) -> Left {
    let left = records_left(paths);
    let [file] = left.as_slice() else {
        panic!("one record is left: {left:?}");
    };
    let bytes = std::fs::read(file).unwrap();
    assert_eq!(bytes.len(), crash::SIZE, "a record holds nothing more");
    Left::read(&bytes).expect("the record reads")
}

fn records_left(paths: &AppPaths) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(paths.telemetry_dir())
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| crash::is_left(&entry.file_name().to_string_lossy()))
                .map(|entry| entry.path())
                .collect()
        })
        .unwrap_or_default()
}

fn said(died: &Output) -> String {
    format!(
        "{:?}\n--- stdout\n{}\n--- stderr\n{}",
        died.status,
        String::from_utf8_lossy(&died.stdout),
        String::from_utf8_lossy(&died.stderr)
    )
}

fn skipped() -> bool {
    let why = if cfg!(miri) {
        "Miri takes faults for itself"
    } else if sanitized() {
        "a sanitizer takes faults for itself"
    } else {
        return false;
    };
    eprintln!("skipped: {why}");
    true
}

#[cfg(unix)]
fn sanitized() -> bool {
    ["__asan_init", "__hwasan_init", "__msan_init", "__tsan_init"]
        .iter()
        .any(|name| {
            let name = std::ffi::CString::new(*name).unwrap();
            // SAFETY: `dlsym` only looks the name up, a valid C string.
            !unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) }.is_null()
        })
}

#[cfg(windows)]
fn sanitized() -> bool {
    false
}

fn keep_no_core() {
    #[cfg(unix)]
    {
        let none = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `none` is a valid `rlimit`.
        unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const none) };
    }
    #[cfg(target_os = "linux")]
    {
        let not: libc::c_ulong = 0;
        // SAFETY: `PR_SET_DUMPABLE` takes one `unsigned long` and only marks
        // this process.
        unsafe { libc::prctl(libc::PR_SET_DUMPABLE, not) };
    }
    #[cfg(windows)]
    // SAFETY: `SetErrorMode` only sets this process's error mode.
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
        };
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}
