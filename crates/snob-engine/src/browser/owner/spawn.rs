use std::ffi::OsString;
use std::io;
use std::path::Path;

const LOG_LIMIT: u64 = 1024 * 1024;

pub(super) use crate::platform::system::detach::Started;

pub(super) fn spawn(program: &Path, args: &[OsString], log: &Path) -> io::Result<Started> {
    if std::fs::metadata(log).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = std::fs::rename(log, log.with_extension("log.old"));
    }
    crate::platform::system::detach::spawn(program, args, None, log)
}
