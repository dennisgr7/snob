#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Eco,
}

impl Mode {
    pub fn for_attention(attended: bool) -> Self {
        if attended { Self::Normal } else { Self::Eco }
    }
}

pub fn this_program(mode: Mode) {
    own(mode);
    #[cfg(windows)]
    windows::priority(mode);
}

#[cfg(windows)]
pub(crate) use windows::{in_job, own};

#[cfg(target_os = "linux")]
pub(crate) use linux::{in_group, own};

#[cfg(target_os = "macos")]
pub(crate) use macos::{in_group, own};

#[cfg(windows)]
mod windows {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        JobObjectBasicProcessIdList, QueryInformationJobObject,
    };

    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetPriorityClass, IDLE_PRIORITY_CLASS, OpenProcess,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE, PROCESS_SET_INFORMATION, ProcessPowerThrottling,
        SetPriorityClass, SetProcessInformation,
    };

    use super::Mode;

    const MOST_PROCESSES: usize = 128;

    #[repr(C)]
    struct Listed {
        assigned: u32,
        listed: u32,
        ids: [usize; MOST_PROCESSES],
    }

    pub(crate) fn in_job(job: HANDLE, mode: Mode) {
        let mut list = Listed {
            assigned: 0,
            listed: 0,
            ids: [0; MOST_PROCESSES],
        };
        // SAFETY: `job` is a job handle the caller holds, and the buffer is a
        // `JOBOBJECT_BASIC_PROCESS_ID_LIST` with the room its size says.
        let read = unsafe {
            QueryInformationJobObject(
                job,
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                std::mem::size_of::<Listed>() as u32,
                std::ptr::null_mut(),
            )
        };
        if read == 0 {
            tracing::debug!(error = %std::io::Error::last_os_error(), "could not list the browser's processes");
            return;
        }
        let listed = (list.listed as usize).min(MOST_PROCESSES);
        for &pid in &list.ids[..listed] {
            let Ok(pid) = u32::try_from(pid) else {
                continue;
            };
            // SAFETY: opening a process by id for one right; a null handle is
            // checked before use.
            let process = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
            if process.is_null() {
                continue;
            }
            set(process, mode);
            // SAFETY: the handle was opened above and is not used after this.
            unsafe { CloseHandle(process) };
        }
    }

    pub(crate) fn own(mode: Mode) {
        // SAFETY: the pseudo-handle of the current process, which needs no
        // closing.
        set(unsafe { GetCurrentProcess() }, mode);
    }

    static BEFORE: AtomicU32 = AtomicU32::new(0);

    pub(super) fn priority(mode: Mode) {
        // SAFETY: the pseudo-handle of the current process, which needs no
        // closing.
        let this = unsafe { GetCurrentProcess() };
        let class = match mode {
            Mode::Eco => {
                // SAFETY: as above; zero is a failure, and nothing is changed.
                let now = unsafe { GetPriorityClass(this) };
                if now == 0 || now == IDLE_PRIORITY_CLASS {
                    return;
                }
                BEFORE.store(now, Ordering::SeqCst);
                IDLE_PRIORITY_CLASS
            }
            Mode::Normal => match BEFORE.swap(0, Ordering::SeqCst) {
                0 => return,
                before => before,
            },
        };
        // SAFETY: as above, with a priority class the system defines.
        if unsafe { SetPriorityClass(this, class) } == 0 {
            tracing::debug!(error = %std::io::Error::last_os_error(), ?mode, "the system would not set this process's priority");
        }
    }

    fn set(process: HANDLE, mode: Mode) {
        let speed = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: if mode == Mode::Eco { speed } else { 0 },
            StateMask: if mode == Mode::Eco { speed } else { 0 },
        };
        // SAFETY: `process` is a handle with `PROCESS_SET_INFORMATION`, and
        // the structure and its size are the ones this class takes.
        let set = unsafe {
            SetProcessInformation(
                process,
                ProcessPowerThrottling,
                (&raw const state).cast(),
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        };
        if set == 0 {
            tracing::debug!(error = %std::io::Error::last_os_error(), ?mode, "the system would not set a process's power throttling");
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::Mode;

    const ECO_CLAMP: u32 = 512;
    const NO_CLAMP: u32 = 1024;

    const SCHED_FLAG_KEEP_POLICY: u64 = 0x08;
    const SCHED_FLAG_KEEP_PARAMS: u64 = 0x10;
    const SCHED_FLAG_UTIL_CLAMP_MAX: u64 = 0x40;

    #[repr(C)]
    struct SchedAttr {
        size: u32,
        sched_policy: u32,
        sched_flags: u64,
        sched_nice: i32,
        sched_priority: u32,
        sched_runtime: u64,
        sched_deadline: u64,
        sched_period: u64,
        sched_util_min: u32,
        sched_util_max: u32,
    }

    static NO_CLAMPS: AtomicBool = AtomicBool::new(false);

    pub(crate) fn in_group(group: i32, mode: Mode) {
        let Ok(processes) = std::fs::read_dir("/proc") else {
            return;
        };
        for process in processes.flatten() {
            let Some(pid) = process
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<i32>().ok())
            else {
                continue;
            };
            if group_of(pid) != Some(group) {
                continue;
            }
            each_thread(pid, mode);
        }
    }

    pub(crate) fn own(mode: Mode) {
        each_thread(std::process::id().cast_signed(), mode);
    }

    fn group_of(pid: i32) -> Option<i32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat_group(&stat)
    }

    pub(super) fn stat_group(stat: &str) -> Option<i32> {
        let after = &stat[stat.rfind(')')? + 1..];
        after.split_whitespace().nth(2)?.parse().ok()
    }

    fn each_thread(pid: i32, mode: Mode) {
        let Ok(threads) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
            return;
        };
        for thread in threads.flatten() {
            if let Some(tid) = thread
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<i32>().ok())
            {
                set(tid, mode);
            }
        }
    }

    fn set(tid: i32, mode: Mode) {
        let policy = match mode {
            Mode::Eco => libc::SCHED_BATCH,
            Mode::Normal => libc::SCHED_OTHER,
        };
        // SAFETY: all-zero is a valid `sched_param`, priority 0 included,
        // which is the only one these two policies take. Zeroed rather than
        // written out: musl's has fields glibc's does not.
        let param: libc::sched_param = unsafe { std::mem::zeroed() };
        // SAFETY: `param` is a valid `sched_param` that outlives the call.
        let set = unsafe {
            libc::syscall(
                libc::SYS_sched_setscheduler,
                libc::c_long::from(tid),
                libc::c_long::from(policy),
                &raw const param,
            )
        };
        if set != 0 {
            tracing::debug!(tid, error = %std::io::Error::last_os_error(), "could not set a thread's policy");
        }
        if NO_CLAMPS.load(Ordering::Relaxed) {
            return;
        }
        let attr = SchedAttr {
            size: std::mem::size_of::<SchedAttr>() as u32,
            sched_policy: 0,
            sched_flags: SCHED_FLAG_KEEP_POLICY
                | SCHED_FLAG_KEEP_PARAMS
                | SCHED_FLAG_UTIL_CLAMP_MAX,
            sched_nice: 0,
            sched_priority: 0,
            sched_runtime: 0,
            sched_deadline: 0,
            sched_period: 0,
            sched_util_min: 0,
            sched_util_max: if mode == Mode::Eco {
                ECO_CLAMP
            } else {
                NO_CLAMP
            },
        };
        // SAFETY: `attr` is a `sched_attr` whose `size` says how long it is,
        // valid for the call; the last argument is the flags, which are zero.
        let clamped = unsafe {
            libc::syscall(
                libc::SYS_sched_setattr,
                libc::c_long::from(tid),
                &raw const attr,
                0 as libc::c_long,
            )
        };
        if clamped != 0 {
            let error = std::io::Error::last_os_error();
            if matches!(
                error.raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::EINVAL | libc::ENOSYS | libc::E2BIG)
            ) {
                tracing::debug!(%error, "this kernel has no utilization clamps");
                NO_CLAMPS.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::Mode;

    pub(crate) fn in_group(_group: i32, _mode: Mode) {}

    pub(crate) fn own(_mode: Mode) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_waits_on_the_browser_gets_the_normal_treatment() {
        assert_eq!(Mode::for_attention(true), Mode::Normal);
        assert_eq!(Mode::for_attention(false), Mode::Eco);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_group_is_read_past_a_name_with_parentheses() {
        let stat = "4242 (chrome (renderer) x) S 4200 4100 4100 0 -1 4194560";
        assert_eq!(linux::stat_group(stat), Some(4100));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_group_goes_efficient_and_back() {
        use std::os::unix::process::CommandExt;

        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id().cast_signed();
        let policy = || {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
            let after = &stat[stat.rfind(')').unwrap() + 1..];
            after.split_whitespace().nth(41 - 3).unwrap().to_string()
        };

        in_group(pid, Mode::Eco);
        assert_eq!(policy(), "3", "SCHED_BATCH");
        in_group(pid, Mode::Normal);
        assert_eq!(policy(), "0", "SCHED_OTHER");

        child.kill().unwrap();
        child.wait().unwrap();
    }
}
