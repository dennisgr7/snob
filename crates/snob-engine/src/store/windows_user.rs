use std::io;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_FLAGS, ACL, ACL_REVISION, AddAccessAllowedAceEx, GetLengthSid,
    GetTokenInformation, InitializeAcl, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub struct User {
    buffer: Vec<u64>,
}

impl User {
    /// # Safety
    ///
    /// `process` is a process handle, open for the call, with
    /// `PROCESS_QUERY_LIMITED_INFORMATION`.
    pub unsafe fn of(process: HANDLE) -> io::Result<Self> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: a process handle the caller vouches for, and an
        // out-parameter.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut needed: u32 = 0;
        // SAFETY: a null buffer with a zero length is how the size is asked
        // for; the call is expected to fail.
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed) };
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        // SAFETY: `buffer` holds at least the `needed` bytes just asked for.
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        let failure = io::Error::last_os_error();
        // SAFETY: a token handle this function opened.
        unsafe { CloseHandle(token) };
        if read == 0 {
            return Err(failure);
        }
        Ok(Self { buffer })
    }

    pub fn this_process() -> io::Result<Self> {
        // SAFETY: the pseudo-handle for this process, always open and needing
        // no closing, with every access.
        unsafe { Self::of(GetCurrentProcess()) }
    }

    pub fn sid(&self) -> PSID {
        // SAFETY: `buffer` holds an aligned `TOKEN_USER` written by
        // `GetTokenInformation`, whose `User.Sid` points inside it.
        unsafe { (*self.buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

pub struct OneUserAcl {
    buffer: Vec<u32>,
}

impl OneUserAcl {
    pub fn new(user: &User, inheritance: ACE_FLAGS) -> io::Result<Self> {
        let sid = user.sid();
        // SAFETY: a SID alive in `user`.
        let sid_length = unsafe { GetLengthSid(sid) } as usize;
        let ace =
            std::mem::size_of::<ACCESS_ALLOWED_ACE>() - std::mem::size_of::<u32>() + sid_length;
        let size = std::mem::size_of::<ACL>() + ace;
        let mut this = Self {
            buffer: vec![0u32; size.div_ceil(4)],
        };
        let acl = this.as_ptr();
        // SAFETY: `acl` points at at least `size` bytes, which is what is
        // declared.
        if unsafe { InitializeAcl(acl, size as u32, ACL_REVISION) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the ACL was initialized with room for exactly this entry;
        // the SID is copied into it.
        if unsafe { AddAccessAllowedAceEx(acl, ACL_REVISION, inheritance, FILE_ALL_ACCESS, sid) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(this)
    }

    pub fn as_ptr(&mut self) -> *mut ACL {
        self.buffer.as_mut_ptr().cast()
    }
}
