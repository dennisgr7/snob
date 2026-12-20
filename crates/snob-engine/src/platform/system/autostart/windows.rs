use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn failed(status: WIN32_ERROR) -> std::io::Error {
    std::io::Error::from_raw_os_error(status as i32)
}

fn bytes(key: &str, value: &str, flags: u32) -> std::io::Result<Option<Vec<u8>>> {
    let (key, value) = (wide(key), wide(value));
    let mut data = vec![0u8; 4096];
    let mut size = data.len() as u32;
    // SAFETY: both names are NUL-terminated and outlive the call; the call
    // writes at most `size` bytes to `data`, which holds that many.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            flags,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    match status {
        ERROR_SUCCESS => {
            data.truncate(size as usize);
            Ok(Some(data))
        }
        ERROR_FILE_NOT_FOUND => Ok(None),
        status => Err(failed(status)),
    }
}

fn delete(key: &str, value: &str) -> std::io::Result<()> {
    let (key, value) = (wide(key), wide(value));
    // SAFETY: both names are NUL-terminated and outlive the call.
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) };
    match status {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        status => Err(failed(status)),
    }
}

pub fn read(name: &str) -> std::io::Result<Option<String>> {
    let Some(data) = bytes(RUN, name, RRF_RT_REG_SZ)? else {
        return Ok(None);
    };
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    Ok(Some(String::from_utf16_lossy(&units)))
}

pub fn turned_off(name: &str) -> std::io::Result<bool> {
    let approved = bytes(APPROVED, name, RRF_RT_REG_BINARY)?;
    Ok(approved.is_some_and(|bytes| bytes.first().is_some_and(|first| first & 1 == 1)))
}

pub fn write(name: &str, command: &str) -> std::io::Result<()> {
    let (key, value, data) = (wide(RUN), wide(name), wide(command));
    let size = u32::try_from(data.len() * 2).map_err(std::io::Error::other)?;
    // SAFETY: the names and the data are NUL-terminated and outlive the
    // call; `size` is the data's length in bytes, its NUL included, as a
    // `REG_SZ` value is written.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            size,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(failed(status));
    }
    Ok(())
}

pub fn remove(name: &str) -> std::io::Result<()> {
    delete(RUN, name)?;
    delete(APPROVED, name)
}
