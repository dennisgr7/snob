//! An IOKit power assertion holding off idle sleep. See the module above.

use std::ffi::c_void;

/// `kCFStringEncodingUTF8` from `CoreFoundation/CFString.h`.
const UTF8: u32 = 0x0800_0100;
/// `kIOPMAssertionLevelOn` from `IOKit/pwr_mgt/IOPMLib.h`.
const LEVEL_ON: u32 = 255;
/// `kIOReturnSuccess` from `IOKit/IOReturn.h`.
const OK: i32 = 0;
/// `kIOPMAssertionTypePreventUserIdleSystemSleep`.
const NO_IDLE_SLEEP: &str = "PreventUserIdleSystemSleep";
/// Maximum length accepted by `IOPMAssertionCreateWithName` for its name.
const MAX_NAME_CHARS: usize = 128;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: u8,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: *const c_void,
        assertion_level: u32,
        assertion_name: *const c_void,
        assertion_id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(assertion_id: u32) -> i32;
}

/// Owned `CFStringRef`, released on drop.
struct CfString(*const c_void);

impl CfString {
    fn new(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        // SAFETY: `bytes` is valid UTF-8 for `bytes.len()` bytes; `alloc` is
        // null for the default allocator and the returned reference is owned.
        let ptr = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len().cast_signed(),
                UTF8,
                0,
            )
        };
        (!ptr.is_null()).then_some(Self(ptr))
    }
}

impl Drop for CfString {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a non-null `CFStringRef` created by `CfString::new`.
        unsafe { CFRelease(self.0) };
    }
}

/// An active IOKit idle-sleep assertion: released on drop, and released by
/// `powerd` automatically if the process exits without dropping it.
pub(super) struct Request(u32);

pub(super) fn request(reason: &'static str) -> Option<Request> {
    let trimmed: String = reason.chars().take(MAX_NAME_CHARS).collect();
    let kind = CfString::new(NO_IDLE_SLEEP)?;
    let name = CfString::new(&trimmed)?;
    let mut id = 0u32;
    // SAFETY: both `CFStringRef` values are valid for the duration of the call
    // and `id` points to a local `u32` written on success.
    let status = unsafe { IOPMAssertionCreateWithName(kind.0, LEVEL_ON, name.0, &raw mut id) };
    if status == OK {
        Some(Request(id))
    } else {
        tracing::debug!(status, "IOKit would not hold off idle sleep");
        None
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an assertion id returned by `IOPMAssertionCreateWithName`.
        let status = unsafe { IOPMAssertionRelease(self.0) };
        if status != OK {
            tracing::debug!(status, "IOKit assertion release returned an error");
        }
    }
}
