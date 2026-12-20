use std::io;
#[cfg(unix)]
use std::path::PathBuf;

use crate::store::paths::AppPaths;

#[cfg(unix)]
pub use unix::{Listener, ServerStream, Stream, bind, connect};
#[cfg(unix)]
pub(crate) use unix::{Owner, owner_of};
#[cfg(windows)]
pub use windows::{Listener, ServerStream, Stream, bind, connect};
#[cfg(windows)]
pub(crate) use windows::{Owner, owner_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoint {
    pub file: &'static str,
    pub pipe: &'static str,
}

pub fn nobody_there(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    )
}

fn data_dir(paths: &AppPaths) -> io::Result<std::path::PathBuf> {
    std::path::absolute(paths.data_dir())
}

#[cfg(unix)]
mod unix {
    use std::io;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;
    use std::path::PathBuf;

    use crate::store::paths::AppPaths;

    use super::Endpoint;

    pub type Stream = tokio::net::UnixStream;
    pub type ServerStream = tokio::net::UnixStream;

    pub struct Listener {
        listener: tokio::net::UnixListener,
        socket: PathBuf,
        _lock: std::fs::File,
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.socket);
        }
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            loop {
                let (stream, _) = self.listener.accept().await?;
                match same_user(&stream) {
                    Ok(()) => return Ok(stream),
                    Err(e) => tracing::warn!(error = %e, "refused a connection"),
                }
            }
        }
    }

    pub fn bind(paths: &AppPaths, at: &Endpoint) -> io::Result<Option<Listener>> {
        let (socket, lock) = super::names(paths, at)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(lock)?;
        // SAFETY: a descriptor this process owns, for as long as `lock` lives.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let error = io::Error::last_os_error();
            return match error.kind() {
                io::ErrorKind::WouldBlock => Ok(None),
                _ => Err(error),
            };
        }
        match std::fs::remove_file(&socket) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = tokio::net::UnixListener::bind(&socket)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
        Ok(Some(Listener {
            listener,
            socket,
            _lock: lock,
        }))
    }

    pub async fn connect(paths: &AppPaths, at: &Endpoint) -> io::Result<Stream> {
        let (socket, _) = super::names(paths, at)?;
        let stream = tokio::net::UnixStream::connect(socket).await?;
        same_user(&stream)?;
        Ok(stream)
    }

    pub(crate) struct Owner;

    impl Owner {
        pub(crate) fn wait_up_to(self, _patience: std::time::Duration) {}
    }

    pub(crate) fn owner_of(_stream: &Stream) -> Option<Owner> {
        None
    }

    fn same_user(stream: &tokio::net::UnixStream) -> io::Result<()> {
        let theirs = stream.peer_cred()?.uid();
        // SAFETY: takes nothing and cannot fail.
        let ours = unsafe { libc::geteuid() };
        if theirs == ours {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("the other end runs as user {theirs}, not {ours}"),
            ))
        }
    }
}

#[cfg(unix)]
fn names(paths: &AppPaths, at: &Endpoint) -> io::Result<(PathBuf, PathBuf)> {
    let dir = data_dir(paths)?;
    Ok((
        dir.join(format!("{}.sock", at.file)),
        dir.join(format!("{}.lock", at.file)),
    ))
}

#[cfg(windows)]
fn pipe_name(paths: &AppPaths, at: &Endpoint) -> io::Result<String> {
    let dir = data_dir(paths)?;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in dir.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Ok(format!(r"\\.\pipe\snob-ig-{}-{hash:016x}", at.pipe))
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::os::windows::io::AsRawHandle;

    use crate::store::paths::AppPaths;
    use crate::store::windows_user::{OneUserAcl, User};
    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, PipeMode, ServerOptions,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows_sys::Win32::Security::{
        EqualSid, InitializeSecurityDescriptor, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        PSID, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl,
        SetSecurityDescriptorOwner,
    };
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Pipes::{
        GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
    };

    use super::Endpoint;

    pub type Stream = NamedPipeClient;
    pub type ServerStream = NamedPipeServer;

    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    fn user_of(pid: u32) -> io::Result<User> {
        // SAFETY: asks for the least access that lets its token be read.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle just opened, with that access.
        let user = unsafe { User::of(process) };
        // SAFETY: a process handle this function opened.
        unsafe { CloseHandle(process) };
        user
    }

    fn this_user(sid: PSID, what: impl std::fmt::Display) -> io::Result<()> {
        let ours = User::this_process()?;
        // SAFETY: two SIDs, alive for the call.
        if unsafe { EqualSid(ours.sid(), sid) } != 0 {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{what} is another user's"),
            ))
        }
    }

    pub(crate) struct Owner(HANDLE);

    // SAFETY: a process handle owned by this struct alone; Windows handles
    // have no thread affinity.
    unsafe impl Send for Owner {}
    // SAFETY: nothing reachable through `&self` touches the handle.
    unsafe impl Sync for Owner {}

    impl Owner {
        pub(crate) fn wait_up_to(self, patience: std::time::Duration) {
            let millis = u32::try_from(patience.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: a process handle opened with `SYNCHRONIZE`.
            unsafe { WaitForSingleObject(self.0, millis) };
        }
    }

    impl Drop for Owner {
        fn drop(&mut self) {
            // SAFETY: owned by this struct, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    pub(crate) fn owner_of(stream: &Stream) -> Option<Owner> {
        let mut pid: u32 = 0;
        // SAFETY: a pipe handle `stream` holds, and an out-parameter.
        if unsafe { GetNamedPipeServerProcessId(stream.as_raw_handle(), &mut pid) } == 0 {
            return None;
        }
        // SAFETY: asks only to wait on it.
        let process = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
        (!process.is_null()).then_some(Owner(process))
    }

    fn the_client_is_this_users(pipe: HANDLE) -> io::Result<()> {
        let mut pid: u32 = 0;
        // SAFETY: a pipe handle the caller holds, and an out-parameter.
        if unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let theirs = user_of(pid)?;
        this_user(theirs.sid(), format_args!("process {pid} at the other end"))
    }

    fn the_pipe_is_this_users(pipe: HANDLE) -> io::Result<()> {
        let mut owner: PSID = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: a pipe handle the caller holds, opened for reading, which
        // includes reading who owns it; out-parameters, the descriptor freed
        // below and the owner pointing into it.
        let read = unsafe {
            GetSecurityInfo(
                pipe,
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if read != 0 {
            return Err(io::Error::from_raw_os_error(read as i32));
        }
        let checked = this_user(owner, "the pipe");
        // SAFETY: the descriptor the read produced, freed once.
        unsafe { LocalFree(descriptor) };
        checked
    }

    struct OnlyThisUser {
        user: User,
        acl: OneUserAcl,
        descriptor: Box<SECURITY_DESCRIPTOR>,
        attributes: SECURITY_ATTRIBUTES,
    }

    // SAFETY: the pointers inside point into buffers this struct owns, which
    // nothing else reaches; they are only read, by the call that creates a
    // pipe.
    unsafe impl Send for OnlyThisUser {}
    // SAFETY: the same; nothing reachable through `&self` writes.
    unsafe impl Sync for OnlyThisUser {}

    impl OnlyThisUser {
        fn new() -> io::Result<Box<Self>> {
            let user = User::this_process()?;
            let acl = OneUserAcl::new(&user, 0)?;
            let mut this = Box::new(Self {
                user,
                acl,
                descriptor: Box::new(SECURITY_DESCRIPTOR::default()),
                attributes: SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: std::ptr::null_mut(),
                    bInheritHandle: 0,
                },
            });
            let descriptor: PSECURITY_DESCRIPTOR =
                (&mut *this.descriptor as *mut SECURITY_DESCRIPTOR).cast();
            // SAFETY: a descriptor this function owns, in absolute format.
            if unsafe { InitializeSecurityDescriptor(descriptor, SECURITY_DESCRIPTOR_REVISION) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: the SID lives in `this.user`, beside the descriptor.
            if unsafe { SetSecurityDescriptorOwner(descriptor, this.user.sid(), 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: the ACL lives in `this.acl`, beside the descriptor.
            if unsafe { SetSecurityDescriptorDacl(descriptor, 1, this.acl.as_ptr(), 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            this.attributes.lpSecurityDescriptor = descriptor;
            Ok(this)
        }
    }

    pub struct Listener {
        name: String,
        security: Box<OnlyThisUser>,
        next: NamedPipeServer,
    }

    fn create(name: &str, security: &OnlyThisUser, first: bool) -> io::Result<NamedPipeServer> {
        let attributes = (&security.attributes as *const SECURITY_ATTRIBUTES).cast_mut();
        // SAFETY: the attributes and what they point at live in `security`,
        // which outlives the call.
        unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .pipe_mode(PipeMode::Byte)
                .create_with_security_attributes_raw(name, attributes.cast())
        }
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            loop {
                self.next.connect().await?;
                let fresh = create(&self.name, &self.security, false)?;
                let connected = std::mem::replace(&mut self.next, fresh);
                match the_client_is_this_users(connected.as_raw_handle()) {
                    Ok(()) => return Ok(connected),
                    Err(e) => tracing::warn!(error = %e, "refused a connection"),
                }
            }
        }
    }

    pub fn bind(paths: &AppPaths, at: &Endpoint) -> io::Result<Option<Listener>> {
        let name = super::pipe_name(paths, at)?;
        let security = OnlyThisUser::new()?;
        match create(&name, &security, true) {
            Ok(next) => Ok(Some(Listener {
                name,
                security,
                next,
            })),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn connect(paths: &AppPaths, at: &Endpoint) -> io::Result<Stream> {
        let name = super::pipe_name(paths, at)?;
        let mut tries = 0;
        let client = loop {
            match ClientOptions::new().open(&name) {
                Ok(client) => break client,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && tries < 50 => {
                    tries += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                Err(e) => return Err(e),
            }
        };
        the_pipe_is_this_users(client.as_raw_handle())?;
        Ok(client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Endpoint = Endpoint {
        file: "a-test",
        pipe: "a-test",
    };
    const ELSEWHERE: Endpoint = Endpoint {
        file: "another-test",
        pipe: "another-test",
    };

    #[tokio::test]
    async fn one_process_listens_and_this_user_reaches_it() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        crate::store::fs_security::create_private_dir(paths.data_dir()).unwrap();
        fn bind(paths: &AppPaths) -> io::Result<Option<Listener>> {
            super::bind(paths, &HERE)
        }
        async fn connect(paths: &AppPaths) -> io::Result<Stream> {
            super::connect(paths, &HERE).await
        }

        assert!(nobody_there(&connect(&paths).await.unwrap_err()));

        let mut listener = bind(&paths).unwrap().expect("the first listens");
        assert!(
            bind(&paths).unwrap().is_none(),
            "a second finds the first there"
        );
        assert!(nobody_there(
            &super::connect(&paths, &ELSEWHERE).await.unwrap_err()
        ));
        assert!(super::bind(&paths, &ELSEWHERE).unwrap().is_some());

        #[cfg(unix)]
        let (socket, _) = names(&paths, &HERE).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "the socket is this user's alone");
        }

        for _ in 0..2 {
            let (client, server) = tokio::join!(connect(&paths), listener.accept());
            let client = client.expect("this user reaches it");
            server.expect("and is let in");
            #[cfg(windows)]
            assert!(
                owner_of(&client).is_some(),
                "the listener's process can be waited for"
            );
            #[cfg(unix)]
            let _ = owner_of(&client);
        }

        drop(listener);
        #[cfg(unix)]
        assert!(!socket.exists(), "the socket goes with its listener");
        let mut next = None;
        for _ in 0..200 {
            next = bind(&paths).unwrap();
            if next.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(next.is_some(), "and the next can take over");
    }
}
