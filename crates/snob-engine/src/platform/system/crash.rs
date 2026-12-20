#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

pub const SIZE: usize = 40;

const MAGIC: [u8; 8] = *b"snob-nc1";

const PREFIX: &str = "native-";
const SUFFIX: &str = ".crash";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left {
    pub code: u32,
    pub offset: Option<u64>,
    pub at_ms: i64,
    pub run: u64,
}

impl Left {
    pub fn bytes(&self) -> [u8; SIZE] {
        let mut out = [0u8; SIZE];
        let (magic, rest) = out.split_at_mut(8);
        magic.copy_from_slice(&MAGIC);
        let (code, rest) = rest.split_at_mut(4);
        code.copy_from_slice(&self.code.to_le_bytes());
        let (flags, rest) = rest.split_at_mut(4);
        flags.copy_from_slice(&u32::from(self.offset.is_some()).to_le_bytes());
        let (offset, rest) = rest.split_at_mut(8);
        offset.copy_from_slice(&self.offset.unwrap_or(0).to_le_bytes());
        let (at, run) = rest.split_at_mut(8);
        at.copy_from_slice(&self.at_ms.to_le_bytes());
        run.copy_from_slice(&self.run.to_le_bytes());
        out
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; SIZE] = bytes.try_into().ok()?;
        if bytes[..8] != MAGIC {
            return None;
        }
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or([0; 4]));
        let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]));
        let in_snob = u32_at(12) & 1 == 1;
        Some(Self {
            code: u32_at(8),
            offset: in_snob.then(|| u64_at(16)),
            at_ms: i64::from_le_bytes(u64_at(24).to_le_bytes()),
            run: u64_at(32),
        })
    }
}

pub fn file_name(run: u64) -> String {
    format!("{PREFIX}{run:016x}{SUFFIX}")
}

pub fn is_left(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(SUFFIX))
        .is_some_and(|run| run.len() == 16 && run.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Image {
    start: usize,
    end: usize,
}

impl Image {
    fn offset_of(self, address: usize) -> Option<u64> {
        (self.start <= address && address < self.end).then(|| (address - self.start) as u64)
    }
}

struct Installed {
    run: u64,
    armed: fn() -> bool,
    image: Option<Image>,
    written: AtomicBool,
    os: sys::Os,
}

impl Installed {
    fn leave(&self, code: u32, pc: Option<usize>) {
        if !(self.armed)() || self.written.swap(true, Ordering::AcqRel) {
            return;
        }
        let left = Left {
            code,
            offset: self
                .image
                .zip(pc)
                .and_then(|(image, pc)| image.offset_of(pc)),
            at_ms: sys::now_ms(),
            run: self.run,
        };
        sys::write(&self.os, &left.bytes());
    }
}

static INSTALLED: AtomicPtr<Installed> = AtomicPtr::new(std::ptr::null_mut());

fn installed() -> Option<&'static Installed> {
    let installed = INSTALLED.load(Ordering::Acquire);
    // SAFETY: the pointer is null or was leaked from a `Box` by `install`
    // before it was stored, and is never freed or written through again.
    unsafe { installed.as_ref() }
}

pub fn install(dir: &Path, run: u64, armed: fn() -> bool) {
    if installed().is_some() {
        return;
    }
    let Some(os) = sys::Os::prepare(dir, run) else {
        return;
    };
    let installed = Box::into_raw(Box::new(Installed {
        run,
        armed,
        image: sys::image(),
        written: AtomicBool::new(false),
        os,
    }));
    if INSTALLED
        .compare_exchange(
            std::ptr::null_mut(),
            installed,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        // SAFETY: `installed` came from `Box::into_raw` just above and was
        // not published, so nothing else holds it.
        drop(unsafe { Box::from_raw(installed) });
        return;
    }
    if let Some(installed) = self::installed() {
        sys::arm(installed);
    }
}

pub fn forgo() {
    if let Some(installed) = installed() {
        installed.written.store(true, Ordering::Release);
    }
}

pub fn offset_in_snob(address: usize) -> Option<u64> {
    sys::image()?.offset_of(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back_as_it_was_left() {
        let left = Left {
            code: 11,
            offset: Some(0x4_2a10),
            at_ms: 1_764_547_200_000,
            run: 0xdead_beef_0123_4567,
        };
        assert_eq!(Left::read(&left.bytes()), Some(left));
        let elsewhere = Left {
            offset: None,
            ..left
        };
        assert_eq!(Left::read(&elsewhere.bytes()), Some(elsewhere));
    }

    #[test]
    fn anything_but_a_record_is_not_read_as_one() {
        let bytes = Left {
            code: 6,
            offset: None,
            at_ms: 0,
            run: 1,
        }
        .bytes();
        assert_eq!(Left::read(&bytes[..SIZE - 1]), None);
        assert_eq!(Left::read(&[bytes.as_slice(), &[0]].concat()), None);
        let mut other = bytes;
        other[0] = b'x';
        assert_eq!(Left::read(&other), None);
        assert_eq!(Left::read(&[]), None);
    }

    #[test]
    fn a_record_is_named_after_its_run_and_nothing_else() {
        let name = file_name(0x00ab_cdef_0123_4567);
        assert_eq!(name, "native-00abcdef01234567.crash");
        assert!(is_left(&name));
        assert!(!is_left("native-xyz.crash"));
        assert!(!is_left("crash-1764547200000-42.json"));
        assert!(!is_left("native-00abcdef01234567.crash.tmp"));
    }

    #[test]
    fn this_program_lies_in_its_image_and_its_stack_does_not() {
        let Some(image) = sys::image() else {
            panic!("the executable's image is found on every release target");
        };
        let code = (this_program_lies_in_its_image_and_its_stack_does_not as *const ()).addr();
        assert!(image.offset_of(code).is_some(), "{image:?} {code:#x}");
        let on_the_stack = 0u8;
        assert_eq!(
            image.offset_of(std::ptr::from_ref(&on_the_stack).addr()),
            None
        );
        assert_eq!(offset_in_snob(code), image.offset_of(code));
    }
}
