use std::io::{self, Read};
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use snob_engine::platform::ffmpeg::play::{FrameRate, Layout, Picture};
use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFMediaBuffer, IMFMediaType, IMFSourceReader, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
    MFAudioFormat_Float, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL,
    MFMediaType_Audio, MFMediaType_Video, MFSTARTUP_NOSOCKET, MFStartup, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{GUID, HSTRING, Interface};

use super::{fit_decode, pack_nv12, validate_local_file};

const HNS_PER_SECOND: f64 = 10_000_000.0;

static MF_STARTED: OnceLock<std::result::Result<(), String>> = OnceLock::new();

struct ComGuard {
    owns: bool,
}

impl ComGuard {
    fn init() -> Self {
        // SAFETY: initializes COM on the current thread as multithreaded.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let owns = hr == S_OK || hr == S_FALSE;
        if !owns && hr != RPC_E_CHANGED_MODE {
            tracing::debug!(?hr, "CoInitializeEx returned unexpected status");
        }
        Self { owns }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owns {
            // SAFETY: matches a successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

thread_local! {
    static COM_THREAD: ComGuard = ComGuard::init();
}

pub fn available() -> bool {
    true
}

pub(super) fn ensure_com_mta() {
    COM_THREAD.with(|_| ());
}

fn ensure_mf_started() -> Result<()> {
    ensure_com_mta();
    let res = MF_STARTED.get_or_init(|| {
        // SAFETY: starts Windows Media Foundation once per process.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.map_err(|e| e.to_string())
    });
    match res {
        Ok(()) => Ok(()),
        Err(msg) => Err(anyhow!("Media Foundation startup failed: {msg}")),
    }
}

fn unpack_frame_size(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, (packed & 0xFFFF_FFFF) as u32)
}

fn pack_frame_size(width: u32, height: u32) -> u64 {
    (u64::from(width) << 32) | u64::from(height)
}

fn query_video_format(reader: &IMFSourceReader) -> Result<(u32, u32, usize)> {
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: `reader` is a valid opened `IMFSourceReader` on this MTA thread.
    let current: IMFMediaType = unsafe { reader.GetCurrentMediaType(stream) }
        .map_err(|e| anyhow!("failed to query current video media type: {e}"))?;
    // SAFETY: `current` is a valid `IMFMediaType`.
    let packed = unsafe { current.GetUINT64(&MF_MT_FRAME_SIZE) }
        .map_err(|e| anyhow!("failed to read MF_MT_FRAME_SIZE: {e}"))?;
    let (width, height) = unpack_frame_size(packed);
    if width == 0 || height == 0 {
        return Err(anyhow!("decoded video dimensions are zero"));
    }
    // SAFETY: `current` is a valid `IMFMediaType`.
    let stride = match unsafe { current.GetUINT32(&MF_MT_DEFAULT_STRIDE) } {
        Ok(raw) => {
            let signed = raw as i32;
            (signed.unsigned_abs() as usize).max(width as usize)
        }
        Err(_) => width as usize,
    };
    Ok((width, height, stride))
}

struct BufferLock<'a> {
    buffer: &'a IMFMediaBuffer,
    ptr: *mut u8,
    len: usize,
}

impl<'a> BufferLock<'a> {
    fn lock(buffer: &'a IMFMediaBuffer) -> io::Result<Self> {
        let mut ptr = std::ptr::null_mut();
        let mut cur_len = 0u32;
        // SAFETY: `buffer` is a valid `IMFMediaBuffer`; output pointers are valid locals.
        unsafe { buffer.Lock(&mut ptr, None, Some(&mut cur_len)) }
            .map_err(|e| io::Error::other(format!("IMFMediaBuffer::Lock failed: {e}")))?;
        Ok(Self {
            buffer,
            ptr,
            len: cur_len as usize,
        })
    }

    fn as_slice(&self) -> &[u8] {
        if self.len == 0 || self.ptr.is_null() {
            &[]
        } else {
            // SAFETY: `Lock` returned a readable buffer of `self.len` bytes valid until `Unlock`.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }
}

impl Drop for BufferLock<'_> {
    fn drop(&mut self) {
        // SAFETY: matches a successful `IMFMediaBuffer::Lock` on `self.buffer`.
        let _ = unsafe { self.buffer.Unlock() };
    }
}

struct Buffer2dLock<'a> {
    buffer: &'a IMF2DBuffer,
    scanline0: *mut u8,
    pitch: i32,
}

impl<'a> Buffer2dLock<'a> {
    fn lock(buffer: &'a IMF2DBuffer) -> io::Result<Self> {
        let mut scanline0 = std::ptr::null_mut();
        let mut pitch = 0i32;
        // SAFETY: `buffer` is a valid `IMF2DBuffer`; output pointers are valid locals.
        unsafe { buffer.Lock2D(&mut scanline0, &mut pitch) }
            .map_err(|e| io::Error::other(format!("IMF2DBuffer::Lock2D failed: {e}")))?;
        Ok(Self {
            buffer,
            scanline0,
            pitch,
        })
    }
}

impl Drop for Buffer2dLock<'_> {
    fn drop(&mut self) {
        // SAFETY: matches a successful `IMF2DBuffer::Lock2D` on `self.buffer`.
        let _ = unsafe { self.buffer.Unlock2D() };
    }
}

pub struct NativeVideo {
    reader: IMFSourceReader,
    picture: Picture,
    stride: usize,
    next_frame: u64,
    skip_before_hns: Option<i64>,
    half_frame_hns: i64,
    scratch: Vec<u8>,
    first: Option<(u64, Vec<u8>)>,
}

// SAFETY: `NativeVideo` owns its `IMFSourceReader` exclusively, accesses it only via `&mut self`,
// and every thread interacting with it initializes COM in the multithreaded apartment.
unsafe impl Send for NativeVideo {}

impl NativeVideo {
    pub fn picture(&self) -> Picture {
        self.picture
    }

    pub fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        if let Some((index, first)) = self.first.take() {
            *buf = first;
            return Ok(Some(index));
        }
        self.decode_into(buf)
    }

    fn decode_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        ensure_com_mta();
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        loop {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample = None;
            // SAFETY: `self.reader` is a valid `IMFSourceReader` owned by `self`.
            unsafe {
                self.reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
            }
            .map_err(|e| io::Error::other(format!("ReadSample video failed: {e}")))?;

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                return Ok(None);
            }
            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                let (w, h, stride) = query_video_format(&self.reader)
                    .map_err(|e| io::Error::other(e.to_string()))?;
                if w != self.picture.width || h != self.picture.height {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "video stream dimensions changed mid-stream",
                    ));
                }
                self.stride = stride;
            }
            let Some(sample) = sample else {
                continue;
            };
            if let Some(target) = self.skip_before_hns {
                if timestamp + self.half_frame_hns < target {
                    continue;
                }
                self.skip_before_hns = None;
            }

            // SAFETY: `sample` is a valid `IMFSample` returned by `ReadSample`.
            let buffer = unsafe { sample.ConvertToContiguousBuffer() }
                .map_err(|e| io::Error::other(format!("ConvertToContiguousBuffer failed: {e}")))?;

            self.extract_nv12(&buffer, buf)?;
            let index = self.next_frame;
            self.next_frame += 1;
            return Ok(Some(index));
        }
    }

    fn extract_nv12(&mut self, buffer: &IMFMediaBuffer, dst: &mut Vec<u8>) -> io::Result<()> {
        let width = self.picture.width as usize;
        let height = self.picture.height as usize;
        let packed_len = self.picture.frame_bytes();

        if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
            // SAFETY: `buf2d` is a valid `IMF2DBuffer` queried from `buffer`.
            if let Ok(contig_len) = unsafe { buf2d.GetContiguousLength() } {
                let contig_len = contig_len as usize;
                if contig_len == packed_len {
                    dst.resize(packed_len, 0);
                    // SAFETY: `dst` has `packed_len == contig_len` writable bytes.
                    if unsafe { buf2d.ContiguousCopyTo(dst) }.is_ok() {
                        return Ok(());
                    }
                } else if contig_len > packed_len {
                    self.scratch.resize(contig_len, 0);
                    // SAFETY: `self.scratch` has `contig_len` writable bytes.
                    if unsafe { buf2d.ContiguousCopyTo(&mut self.scratch) }.is_ok() {
                        let total_rows = height + height / 2;
                        let stride = (contig_len / total_rows.max(1)).max(width);
                        return pack_nv12(&self.scratch, stride, width, height, dst);
                    }
                }
            }
            if let Ok(locked) = Buffer2dLock::lock(&buf2d)
                && locked.pitch > 0
                && !locked.scanline0.is_null()
            {
                let stride = locked.pitch as usize;
                if stride >= width {
                    let total_rows = height + height / 2;
                    let total_bytes = stride * total_rows;
                    // SAFETY: `Lock2D` exposes `total_rows` rows of `stride` bytes starting at `scanline0`.
                    let slice =
                        unsafe { std::slice::from_raw_parts(locked.scanline0, total_bytes) };
                    return pack_nv12(slice, stride, width, height, dst);
                }
            }
        }

        let locked = BufferLock::lock(buffer)?;
        pack_nv12(locked.as_slice(), self.stride, width, height, dst)
    }
}

pub fn open_video(
    path: &Path,
    width: u32,
    height: u32,
    rate: FrameRate,
    from_frame: u64,
    decode: (u32, u32),
) -> Result<NativeVideo> {
    validate_local_file(path)?;
    ensure_mf_started()?;

    let mut attrs = None;
    // SAFETY: creates a Media Foundation attribute store with capacity for 1 attribute.
    unsafe { MFCreateAttributes(&mut attrs, 1) }
        .map_err(|e| anyhow!("MFCreateAttributes failed: {e}"))?;
    let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned null"))?;
    // SAFETY: `attrs` is a valid `IMFAttributes`.
    unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) }
        .map_err(|e| anyhow!("failed to enable video processing: {e}"))?;

    let url = HSTRING::from(path.as_os_str());
    // SAFETY: `url` and `attrs` are valid for the duration of the call.
    let reader = unsafe { MFCreateSourceReaderFromURL(&url, &attrs) }
        .map_err(|e| anyhow!("MFCreateSourceReaderFromURL video failed: {e}"))?;

    let all = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: `reader` is a valid `IMFSourceReader`.
    unsafe {
        reader
            .SetStreamSelection(all, false)
            .map_err(|e| anyhow!("SetStreamSelection(all, false) failed: {e}"))?;
        reader
            .SetStreamSelection(video_stream, true)
            .map_err(|e| anyhow!("SetStreamSelection(video, true) failed: {e}"))?;
    }

    let ((target_w, target_h), scaled) = fit_decode((width, height), decode);
    let configured = if scaled {
        configure_video_nv12(&reader, video_stream, Some((target_w, target_h))).is_ok()
    } else {
        false
    };
    if !configured {
        configure_video_nv12(&reader, video_stream, None)?;
    }

    let (actual_w, actual_h, stride) = query_video_format(&reader)?;
    let even_w = actual_w & !1;
    let even_h = actual_h & !1;
    if even_w == 0 || even_h == 0 || even_w != actual_w || even_h != actual_h {
        return Err(anyhow!(
            "decoded video dimensions {actual_w}x{actual_h} are not valid even NV12 dimensions"
        ));
    }

    let skip_before_hns = if from_frame > 0 {
        let target_hns = (rate.seconds_at(from_frame) * HNS_PER_SECOND).round() as i64;
        let pos = PROPVARIANT::from(target_hns);
        // SAFETY: `reader` is valid and `pos` is a valid VT_I8 `PROPVARIANT` in 100ns units.
        unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &pos) }
            .map_err(|e| anyhow!("SetCurrentPosition video failed: {e}"))?;
        Some(target_hns)
    } else {
        None
    };

    let half_frame_hns = ((0.5 / rate.per_second()) * HNS_PER_SECOND).round() as i64;
    let picture = Picture {
        width: actual_w,
        height: actual_h,
        layout: Layout::Nv12,
        rate,
    };
    let mut video = NativeVideo {
        reader,
        picture,
        stride,
        next_frame: from_frame,
        skip_before_hns,
        half_frame_hns,
        scratch: Vec::new(),
        first: None,
    };
    let mut first = Vec::new();
    let index = video
        .decode_into(&mut first)
        .map_err(|e| anyhow!("Media Foundation could not decode {}: {e}", path.display()))?
        .ok_or_else(|| anyhow!("{} has no picture to show", path.display()))?;
    video.first = Some((index, first));
    Ok(video)
}

fn configure_video_nv12(
    reader: &IMFSourceReader,
    stream: u32,
    size: Option<(u32, u32)>,
) -> Result<()> {
    // SAFETY: allocates a new empty `IMFMediaType`.
    let media_type = unsafe { MFCreateMediaType() }
        .map_err(|e| anyhow!("MFCreateMediaType video failed: {e}"))?;
    // SAFETY: `media_type` is a valid `IMFMediaType`.
    unsafe {
        media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| anyhow!("SetGUID major type failed: {e}"))?;
        media_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
            .map_err(|e| anyhow!("SetGUID NV12 subtype failed: {e}"))?;
        if let Some((w, h)) = size {
            media_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_frame_size(w, h))
                .map_err(|e| anyhow!("SetUINT64 frame size failed: {e}"))?;
        }
        reader
            .SetCurrentMediaType(stream, None, &media_type)
            .map_err(|e| anyhow!("SetCurrentMediaType video failed: {e}"))?;
    }
    Ok(())
}

pub struct NativeAudio {
    reader: IMFSourceReader,
    rate: u32,
    skip_before_hns: Option<i64>,
    pending: Vec<u8>,
    offset: usize,
    eof: bool,
}

// SAFETY: `NativeAudio` owns its `IMFSourceReader` exclusively, accesses it only via `&mut self`,
// and every thread interacting with it initializes COM in the multithreaded apartment.
unsafe impl Send for NativeAudio {}

impl NativeAudio {
    fn fill_next(&mut self) -> io::Result<()> {
        ensure_com_mta();
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        self.pending.clear();
        self.offset = 0;
        loop {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample = None;
            // SAFETY: `self.reader` is a valid `IMFSourceReader` owned by `self`.
            unsafe {
                self.reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
            }
            .map_err(|e| io::Error::other(format!("ReadSample audio failed: {e}")))?;

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                self.eof = true;
                return Ok(());
            }
            let Some(sample) = sample else {
                continue;
            };
            // SAFETY: `sample` is a valid `IMFSample` returned by `ReadSample`.
            let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(|e| {
                io::Error::other(format!("ConvertToContiguousBuffer audio failed: {e}"))
            })?;
            let locked = BufferLock::lock(&buffer)?;
            let mut bytes = locked.as_slice();
            if let Some(target) = self.skip_before_hns {
                if timestamp < target {
                    let diff_hns = target - timestamp;
                    let skip_frames = ((diff_hns as f64 / HNS_PER_SECOND) * f64::from(self.rate))
                        .round() as usize;
                    let skip_bytes = skip_frames.saturating_mul(8);
                    if skip_bytes >= bytes.len() {
                        continue;
                    }
                    bytes = &bytes[skip_bytes..];
                }
                self.skip_before_hns = None;
            }
            if bytes.is_empty() {
                continue;
            }
            self.pending.extend_from_slice(bytes);
            return Ok(());
        }
    }
}

impl Read for NativeAudio {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        while self.offset >= self.pending.len() {
            if self.eof {
                return Ok(0);
            }
            self.fill_next()?;
        }
        let take = out.len().min(self.pending.len() - self.offset);
        out[..take].copy_from_slice(&self.pending[self.offset..self.offset + take]);
        self.offset += take;
        Ok(take)
    }
}

pub fn open_audio(path: &Path, rate: u32, from_secs: f64) -> Result<NativeAudio> {
    if rate == 0 {
        return Err(anyhow!("no sample rate was given"));
    }
    validate_local_file(path)?;
    ensure_mf_started()?;

    let url = HSTRING::from(path.as_os_str());
    // SAFETY: `url` is valid for the duration of the call.
    let reader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
        .map_err(|e| anyhow!("MFCreateSourceReaderFromURL audio failed: {e}"))?;

    let all = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
    let audio_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    // SAFETY: `reader` is a valid `IMFSourceReader`.
    unsafe {
        reader
            .SetStreamSelection(all, false)
            .map_err(|e| anyhow!("SetStreamSelection(all, false) failed: {e}"))?;
        reader
            .SetStreamSelection(audio_stream, true)
            .map_err(|e| anyhow!("SetStreamSelection(audio, true) failed: {e}"))?;
    }

    // SAFETY: allocates a new empty `IMFMediaType`.
    let media_type = unsafe { MFCreateMediaType() }
        .map_err(|e| anyhow!("MFCreateMediaType audio failed: {e}"))?;
    // SAFETY: `media_type` and `reader` are valid Media Foundation COM objects.
    unsafe {
        media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| anyhow!("SetGUID audio major type failed: {e}"))?;
        media_type
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
            .map_err(|e| anyhow!("SetGUID float subtype failed: {e}"))?;
        media_type
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)
            .map_err(|e| anyhow!("SetUINT32 audio channels failed: {e}"))?;
        media_type
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)
            .map_err(|e| anyhow!("SetUINT32 audio sample rate failed: {e}"))?;
        media_type
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)
            .map_err(|e| anyhow!("SetUINT32 audio bits failed: {e}"))?;
        media_type
            .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)
            .map_err(|e| anyhow!("SetUINT32 audio block alignment failed: {e}"))?;
        media_type
            .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate.saturating_mul(8))
            .map_err(|e| anyhow!("SetUINT32 audio bytes per second failed: {e}"))?;
        reader
            .SetCurrentMediaType(audio_stream, None, &media_type)
            .map_err(|e| anyhow!("SetCurrentMediaType audio failed: {e}"))?;
    }

    // SAFETY: `reader` is valid; verify the negotiated PCM format matches stereo f32 at `rate`.
    let negotiated: IMFMediaType = unsafe { reader.GetCurrentMediaType(audio_stream) }
        .map_err(|e| anyhow!("GetCurrentMediaType audio failed: {e}"))?;
    // SAFETY: `negotiated` is a valid `IMFMediaType`.
    let (channels, actual_rate, bits) = unsafe {
        (
            negotiated.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0),
            negotiated
                .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
                .unwrap_or(0),
            negotiated
                .GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)
                .unwrap_or(0),
        )
    };
    if channels != 2 || actual_rate != rate || bits != 32 {
        return Err(anyhow!(
            "audio decoder negotiated unsupported format: {channels}ch {actual_rate}Hz {bits}bit"
        ));
    }

    let skip_before_hns = if from_secs > 0.0 && from_secs.is_finite() {
        let target_hns = (from_secs * HNS_PER_SECOND).round() as i64;
        let pos = PROPVARIANT::from(target_hns);
        // SAFETY: `reader` is valid and `pos` is a valid VT_I8 `PROPVARIANT` in 100ns units.
        unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &pos) }
            .map_err(|e| anyhow!("SetCurrentPosition audio failed: {e}"))?;
        Some(target_hns)
    } else {
        None
    };

    Ok(NativeAudio {
        reader,
        rate,
        skip_before_hns,
        pending: Vec::new(),
        offset: 0,
        eof: false,
    })
}
