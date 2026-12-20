use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_NORMAL, WriteFile,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::{K32GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::{Image, Installed};

type Filter = unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32;

pub(super) struct Os {
    dir: Vec<u16>,
    file: Vec<u16>,
    previous: AtomicPtr<c_void>,
}

impl Os {
    pub(super) fn prepare(dir: &Path, run: u64) -> Option<Self> {
        let wide =
            |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain(Some(0)).collect() };
        Some(Self {
            dir: wide(dir),
            file: wide(&dir.join(super::file_name(run))),
            previous: AtomicPtr::new(std::ptr::null_mut()),
        })
    }
}

pub(super) fn arm(installed: &'static Installed) {
    let filter: extern "system" fn(*const EXCEPTION_POINTERS) -> i32 = on_exception;
    // SAFETY: `filter` has the signature a top-level filter has, and lives
    // as long as the program.
    let previous = unsafe { SetUnhandledExceptionFilter(Some(filter)) };
    if let Some(previous) = previous {
        installed
            .os
            .previous
            .store(previous as *mut c_void, Ordering::Release);
    }
}

extern "system" fn on_exception(pointers: *const EXCEPTION_POINTERS) -> i32 {
    let Some(installed) = super::installed() else {
        return EXCEPTION_CONTINUE_SEARCH;
    };
    // SAFETY: the system hands a filter valid exception pointers; each is
    // checked not null before it is read.
    let record = unsafe {
        pointers
            .as_ref()
            .and_then(|pointers| pointers.ExceptionRecord.as_ref())
    };
    if let Some(record) = record {
        installed.leave(
            u32::from_ne_bytes(record.ExceptionCode.to_ne_bytes()),
            Some(record.ExceptionAddress.addr()),
        );
    }
    let previous = installed.os.previous.load(Ordering::Acquire);
    if previous.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // SAFETY: `previous` is the filter `SetUnhandledExceptionFilter` handed
    // back, a function of this signature still loaded.
    let previous: Filter = unsafe { std::mem::transmute::<*mut c_void, Filter>(previous) };
    // SAFETY: called as the system would have called it, with its pointers.
    unsafe { previous(pointers) }
}

pub(super) fn write(os: &Os, bytes: &[u8]) {
    let Ok(len) = u32::try_from(bytes.len()) else {
        return;
    };
    // SAFETY: both paths are valid wide strings ending in a zero, made
    // before the filter was installed and never freed; `WriteFile` reads at
    // most `len` bytes from `bytes`; the handle is closed once.
    unsafe {
        CreateDirectoryW(os.dir.as_ptr(), std::ptr::null());
        let file = CreateFileW(
            os.file.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE {
            return;
        }
        let mut written = 0u32;
        WriteFile(
            file,
            bytes.as_ptr(),
            len,
            &raw mut written,
            std::ptr::null_mut(),
        );
        CloseHandle(file);
    }
}

pub(super) fn now_ms() -> i64 {
    const EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    let mut now = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: `now` is a valid `FILETIME` for the call to fill.
    unsafe { GetSystemTimeAsFileTime(&raw mut now) };
    let ticks = (u64::from(now.dwHighDateTime) << 32) | u64::from(now.dwLowDateTime);
    i64::try_from(ticks.saturating_sub(EPOCH_TICKS) / 10_000).unwrap_or(0)
}

pub(super) fn image() -> Option<Image> {
    // SAFETY: with no name, `GetModuleHandleW` hands back the executable's
    // module, which stays loaded while the process runs.
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    if module.is_null() {
        return None;
    }
    let mut info = MODULEINFO {
        lpBaseOfDll: std::ptr::null_mut(),
        SizeOfImage: 0,
        EntryPoint: std::ptr::null_mut(),
    };
    let size = u32::try_from(std::mem::size_of::<MODULEINFO>()).ok()?;
    // SAFETY: `info` is a valid `MODULEINFO` of the size given, `module` a
    // module of this process.
    if unsafe { K32GetModuleInformation(GetCurrentProcess(), module, &raw mut info, size) } == 0 {
        return None;
    }
    let start = info.lpBaseOfDll.addr();
    Some(Image {
        start,
        end: start.wrapping_add(info.SizeOfImage as usize),
    })
}
