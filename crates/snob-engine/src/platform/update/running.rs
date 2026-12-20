use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

pub(crate) fn count_me(path: &Path) -> Option<File> {
    let file = open(path).ok()?;
    match file.try_lock_shared() {
        Ok(()) => Some(file),
        Err(TryLockError::WouldBlock | TryLockError::Error(_)) => None,
    }
}

pub(crate) fn alone(path: &Path) -> Option<File> {
    let file = open(path).ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(TryLockError::WouldBlock | TryLockError::Error(_)) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_alone_while_another_counts_and_anybody_is_once_it_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("running.lock");
        let one = count_me(&path).expect("counted");
        let two = count_me(&path).expect("many count at once");
        assert!(alone(&path).is_none());
        drop(one);
        assert!(alone(&path).is_none());
        drop(two);
        let applying = alone(&path).expect("nobody runs");
        assert!(count_me(&path).is_none(), "nobody counts while one applies");
        drop(applying);
        assert!(count_me(&path).is_some());
    }
}
