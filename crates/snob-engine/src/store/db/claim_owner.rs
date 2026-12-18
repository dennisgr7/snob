//! Whether the process that claimed a walk is gone, so its claim frees the
//! walk at once instead of when it ages out (`snapshots::CLAIM_TTL_SECS`);
//! a lost job's walk is asked the same (`jobs::Seen::claim_frees_at`).
//!
//! A claim reads `"<pid>-<ms>"`, the ms being when that process first claimed
//! anything. **Only a certain answer frees a claim**: a pid no process has, a
//! zombie, or a process started after the claim was made (the pid was handed
//! on). Anything unreadable, refused or unknown counts as alive, and the TTL
//! stays the fallback.

/// How much later than the claim a process may seem to have started and still
/// be its owner: Linux knows the boot time to the second only.
const START_SLACK_MS: i64 = 2_000;

/// Whether the process named by `claim` has certainly ended.
pub(super) fn gone(claim: &str) -> bool {
    let Some((pid, at)) = claim.split_once('-') else {
        return false;
    };
    let (Ok(pid), Ok(at)) = (pid.parse::<u32>(), at.parse::<i64>()) else {
        return false;
    };
    ended(pid, at)
}

/// Whether the process `pid`, known to be running at `at` (Unix ms), has
/// certainly ended since.
pub(crate) fn ended(pid: u32, at: i64) -> bool {
    if pid == 0 {
        return false;
    }
    match platform::look(pid) {
        Seen::Gone => true,
        Seen::Started(started_ms) => started_ms > at.saturating_add(START_SLACK_MS),
        Seen::Unknown => false,
    }
}

/// What the system says of a pid.
#[cfg_attr(not(any(windows, unix)), allow(dead_code))]
enum Seen {
    /// No running process has it.
    Gone,
    /// A running process has it, started at this moment (Unix ms).
    Started(i64),
    /// It exists, or cannot be asked about.
    Unknown,
}

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, GetLastError, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
    };

    use super::Seen;

    /// Milliseconds from 1601, where `FILETIME` counts, to 1970.
    const FILETIME_TO_UNIX_MS: i64 = 11_644_473_600_000;

    pub(super) fn look(pid: u32) -> Seen {
        // SAFETY: asks only to wait on it and to read its times.
        let handle =
            unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            // SAFETY: no arguments; the error of the call just made.
            return if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER {
                Seen::Gone
            } else {
                Seen::Unknown
            };
        }
        // SAFETY: a handle opened with `SYNCHRONIZE`; zero waits not at all.
        let exited = unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0;
        let mut times = [FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        }; 4];
        let [born, ended, kernel, user] = &mut times;
        // SAFETY: a handle with limited query access, and four locals.
        let ok = unsafe { GetProcessTimes(handle, born, ended, kernel, user) } != 0;
        // SAFETY: the handle this function opened, closed once.
        unsafe { CloseHandle(handle) };
        if exited {
            return Seen::Gone;
        }
        if !ok {
            return Seen::Unknown;
        }
        let ticks = (u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime);
        match i64::try_from(ticks / 10_000) {
            Ok(ms) => Seen::Started(ms - FILETIME_TO_UNIX_MS),
            Err(_) => Seen::Unknown,
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::Seen;

    pub(super) fn look(pid: u32) -> Seen {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return Seen::Unknown;
        };
        // SAFETY: signal 0 sends nothing; it only asks whether `pid` exists.
        if unsafe { libc::kill(pid, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        {
            return Seen::Gone;
        }
        started(pid)
    }

    /// From `/proc`: the start in clock ticks after boot, and the boot time.
    #[cfg(target_os = "linux")]
    fn started(pid: libc::pid_t) -> Seen {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return Seen::Unknown;
        };
        // The name, field 2, is in parentheses and may hold anything.
        let Some((_, rest)) = stat.rsplit_once(')') else {
            return Seen::Unknown;
        };
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // `rest` starts at field 3, the state; field 22 is the start.
        if fields.first() == Some(&"Z") {
            return Seen::Gone;
        }
        let Some(Ok(ticks)) = fields.get(19).map(|f| f.parse::<i64>()) else {
            return Seen::Unknown;
        };
        let Some(boot) = std::fs::read_to_string("/proc/stat").ok().and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("btime "))
                .and_then(|v| v.trim().parse::<i64>().ok())
        }) else {
            return Seen::Unknown;
        };
        // SAFETY: no pointers; asks a constant of the system.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if hz <= 0 {
            return Seen::Unknown;
        }
        Seen::Started(boot * 1000 + ticks * 1000 / hz as i64)
    }

    /// From `proc_pidinfo`: the status and the start, to the microsecond.
    #[cfg(target_os = "macos")]
    fn started(pid: libc::pid_t) -> Seen {
        // SAFETY: plain data, for which all zeros is valid.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: a local buffer of the size given, for the flavor that fills it.
        let read = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size)
        };
        if read != size {
            return Seen::Unknown;
        }
        if info.pbi_status == libc::SZOMB {
            return Seen::Gone;
        }
        match i64::try_from(info.pbi_start_tvsec) {
            Ok(secs) => Seen::Started(secs * 1000 + (info.pbi_start_tvusec / 1000) as i64),
            Err(_) => Seen::Unknown,
        }
    }

    /// Elsewhere only its being there is known.
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn started(_: libc::pid_t) -> Seen {
        Seen::Unknown
    }
}

#[cfg(not(any(windows, unix)))]
mod platform {
    use super::Seen;

    pub(super) fn look(_: u32) -> Seen {
        Seen::Unknown
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::gone;
    use snob_core::clock::now_ms;

    fn claim(pid: u32, at: i64) -> String {
        format!("{pid}-{at}")
    }

    #[test]
    fn a_running_process_that_made_the_claim_is_not_gone() {
        assert!(!gone(&claim(std::process::id(), now_ms().get())));
    }

    /// Its pid now belongs to a process started after the claim was made.
    #[test]
    fn a_pid_handed_on_since_the_claim_is_gone() {
        assert!(gone(&claim(std::process::id(), 0)));
    }

    #[test]
    fn a_process_that_has_exited_is_gone() {
        let at = now_ms().get();
        let pid = exited_child();
        assert!(gone(&claim(pid, at)));
    }

    /// Nothing certain: the TTL decides.
    #[test]
    fn what_cannot_be_read_counts_as_alive() {
        for odd in ["another-process", "", "12", "x-1", "0-1", "-5-1"] {
            assert!(!gone(odd), "{odd}");
        }
    }

    /// A child run to its end and waited for, whose pid nothing has yet.
    pub(crate) fn exited_child() -> u32 {
        #[cfg(unix)]
        let mut command = std::process::Command::new("true");
        #[cfg(windows)]
        let mut command = {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "exit"]);
            c
        };
        let mut child = command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the child runs");
        let pid = child.id();
        child.wait().unwrap();
        pid
    }
}
