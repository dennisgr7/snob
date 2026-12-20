#[cfg(any(not(target_os = "macos"), test))]
use std::io;
use std::path::Path;

use anyhow::{Result, anyhow};

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
pub use linux::{NativeAudio, NativeVideo, available, open_audio, open_video};
#[cfg(target_os = "macos")]
pub use macos::{NativeAudio, NativeVideo, available, open_audio, open_video};
#[cfg(windows)]
pub use windows::{NativeAudio, NativeVideo, available, open_audio, open_video};

pub fn init_thread() {
    #[cfg(windows)]
    windows::ensure_com_mta();
}

fn validate_local_file(path: &Path) -> Result<()> {
    if path.is_absolute() && path.is_file() {
        Ok(())
    } else {
        Err(anyhow!("{} is not a file on this machine", path.display()))
    }
}

fn fit_decode(source: (u32, u32), decode: (u32, u32)) -> ((u32, u32), bool) {
    if source.0 == 0 || source.1 == 0 {
        return ((2, 2), false);
    }
    if decode.0 == 0 || decode.1 == 0 || (decode.0 >= source.0 && decode.1 >= source.1) {
        return (source, false);
    }
    let even = |n: u32| (n & !1).max(2);
    let w = even(decode.0.min(source.0));
    let h = even(decode.1.min(source.1));
    let scaled = (w, h) != source;
    ((w, h), scaled)
}

#[cfg(any(not(target_os = "macos"), test))]
fn pack_nv12(
    src: &[u8],
    stride: usize,
    width: usize,
    height: usize,
    dst: &mut Vec<u8>,
) -> io::Result<()> {
    if width == 0 || height == 0 {
        dst.clear();
        return Ok(());
    }
    if stride < width {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "NV12 stride is smaller than frame width",
        ));
    }
    let total_rows = height + height / 2;
    let min_needed = (total_rows - 1)
        .checked_mul(stride)
        .and_then(|v| v.checked_add(width))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "NV12 frame size overflow"))?;
    if src.len() < min_needed {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "NV12 sample buffer is shorter than expected",
        ));
    }
    let packed_len = width * total_rows;
    dst.clear();
    dst.reserve(packed_len);
    if stride == width {
        dst.extend_from_slice(&src[..packed_len]);
        return Ok(());
    }
    for row in 0..total_rows {
        let start = row * stride;
        dst.extend_from_slice(&src[start..start + width]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_engine::platform::ffmpeg::play::{FrameRate, Layout};

    #[test]
    fn dimension_fitting_clamps_to_source_and_rounds_to_even() {
        assert_eq!(
            fit_decode((1080, 1920), (1440, 2560)),
            ((1080, 1920), false)
        );
        assert_eq!(
            fit_decode((1080, 1920), (1080, 1920)),
            ((1080, 1920), false)
        );
        assert_eq!(fit_decode((1080, 1920), (567, 1009)), ((566, 1008), true));
        assert_eq!(fit_decode((1080, 1920), (540, 2000)), ((540, 1920), true));
        assert_eq!(fit_decode((1080, 1920), (0, 960)), ((1080, 1920), false));
        assert_eq!(fit_decode((0, 0), (540, 960)), ((2, 2), false));
    }

    #[test]
    fn nonexistent_and_relative_paths_are_rejected() {
        let rate = FrameRate::new(30, 1).unwrap();
        assert!(open_video(Path::new("relative.mp4"), 320, 240, rate, 0, (320, 240)).is_err());
        assert!(open_audio(Path::new("relative.m4a"), 48_000, 0.0).is_err());

        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.mp4");
        assert!(open_video(&missing, 320, 240, rate, 0, (320, 240)).is_err());
        assert!(open_audio(&missing, 48_000, 0.0).is_err());
    }

    #[test]
    fn stride_packing_copies_tight_and_padded_nv12_frames() {
        let (width, height, stride) = (4, 4, 8);
        let total_rows = height + height / 2;
        let mut src = vec![0xEEu8; stride * total_rows];
        for row in 0..total_rows {
            for col in 0..width {
                src[row * stride + col] = (row * 10 + col) as u8;
            }
        }
        let mut packed = Vec::new();
        pack_nv12(&src, stride, width, height, &mut packed).unwrap();
        assert_eq!(
            packed.len(),
            Layout::Nv12.bytes(width as u32, height as u32)
        );
        for row in 0..total_rows {
            for col in 0..width {
                assert_eq!(packed[row * width + col], (row * 10 + col) as u8);
            }
        }

        let mut tight_out = Vec::new();
        pack_nv12(&packed, width, width, height, &mut tight_out).unwrap();
        assert_eq!(tight_out, packed);

        assert!(pack_nv12(&src[..4], stride, width, height, &mut packed).is_err());
        assert!(pack_nv12(&src, 2, width, height, &mut packed).is_err());
    }
}
