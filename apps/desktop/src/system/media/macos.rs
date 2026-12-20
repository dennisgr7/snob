use std::io::{self, Read};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Once;

use anyhow::{Result, anyhow};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAsset, AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVMediaType,
    AVMediaTypeAudio, AVMediaTypeVideo, AVURLAsset,
};
use objc2_avf_audio::{
    AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsBigEndianKey, AVLinearPCMIsFloatKey,
    AVLinearPCMIsNonInterleaved, AVNumberOfChannelsKey, AVSampleRateKey,
};
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_core_foundation::CFString;
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMSampleBuffer, CMTime, CMTimeRange,
    kCMTimePositiveInfinity,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType,
    CVPixelBufferGetPlaneCount, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL};
use snob_engine::platform::ffmpeg::play::{FrameRate, Layout, Picture};

use super::{fit_decode, validate_local_file};

const VP9: u32 = u32::from_be_bytes(*b"vp09");

const TIMESCALE: i32 = 90_000;

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTRegisterSupplementalVideoDecoderIfAvailable(codec_type: u32);
}

pub fn available() -> bool {
    true
}

fn register_vp9() {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: VideoToolbox's registration takes a codec type by value and is
        // documented to do nothing where the decoder is not offered (macOS 11 and later).
        unsafe { VTRegisterSupplementalVideoDecoderIfAvailable(VP9) };
    });
}

fn described(error: Option<Retained<NSError>>) -> String {
    error.map_or_else(
        || "AVFoundation gave no reason".to_string(),
        |error| error.localizedDescription().to_string(),
    )
}

fn key(cf: &CFString) -> &NSString {
    let ptr: *const CFString = cf;
    // SAFETY: `CFString` and `NSString` are toll-free bridged: the same object
    // read through either type, for as long as the `CFString` lives.
    unsafe { &*ptr.cast::<NSString>() }
}

fn settings(
    pairs: &[(&NSString, Retained<NSNumber>)],
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<&NSString> = pairs.iter().map(|(key, _)| *key).collect();
    let values: Vec<&AnyObject> = pairs
        .iter()
        .map(|(_, value)| -> &AnyObject { value })
        .collect();
    NSDictionary::from_slices(&keys, &values)
}

fn known(key: Option<&'static NSString>) -> Result<&'static NSString> {
    key.ok_or_else(|| anyhow!("AVFoundation does not name an output setting"))
}

struct Reading {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
}

impl Reading {
    fn open(
        path: &Path,
        media: Option<&'static AVMediaType>,
        output_settings: &NSDictionary<NSString, AnyObject>,
        from_secs: f64,
    ) -> Result<Self> {
        let media = media.ok_or_else(|| anyhow!("AVFoundation does not name the media type"))?;
        let path = path
            .to_str()
            .ok_or_else(|| anyhow!("{} is not UTF-8", path.display()))?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        // SAFETY: `url` is a file URL and no options are given.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        let asset: &AVAsset = &asset;
        #[allow(deprecated)]
        // SAFETY: `asset` is a valid asset and `media` one of AVFoundation's media types.
        let tracks = unsafe { asset.tracksWithMediaType(media) };
        let track = tracks
            .firstObject()
            .ok_or_else(|| anyhow!("{path} has no {media} track"))?;
        // SAFETY: `asset` is a valid asset, not a mutable composition.
        let reader = unsafe { AVAssetReader::assetReaderWithAsset_error(asset) }
            .map_err(|error| anyhow!("AVAssetReader failed: {}", described(Some(error))))?;
        // SAFETY: `track` is one of the asset's tracks and `output_settings` holds
        // `NSString` keys and `NSNumber` values AVFoundation documents for its kind.
        let output = unsafe {
            AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                &track,
                Some(output_settings),
            )
        };
        // SAFETY: `output` is a fresh output not yet added to a reader.
        unsafe { output.setAlwaysCopiesSampleData(false) };
        // SAFETY: `reader` and `output` are valid and reading has not started.
        if !unsafe { reader.canAddOutput(&output) } {
            return Err(anyhow!("AVAssetReader cannot read {media} as asked"));
        }
        // SAFETY: as above, and `canAddOutput` said yes.
        unsafe { reader.addOutput(&output) };
        if from_secs > 0.0 && from_secs.is_finite() {
            // SAFETY: plain value constructors and a static CoreMedia constant.
            let range = unsafe {
                CMTimeRange::new(
                    CMTime::with_seconds(from_secs, TIMESCALE),
                    kCMTimePositiveInfinity,
                )
            };
            // SAFETY: the range is set before reading starts.
            unsafe { reader.setTimeRange(range) };
        }
        // SAFETY: `reader` has its output and has not started.
        if !unsafe { reader.startReading() } {
            // SAFETY: `reader` is valid.
            let error = unsafe { reader.error() };
            return Err(anyhow!("AVAssetReader did not start: {}", described(error)));
        }
        Ok(Self { reader, output })
    }

    fn next(&self) -> io::Result<Option<Retained<CMSampleBuffer>>> {
        // SAFETY: `output` belongs to `reader`, which has started.
        if let Some(sample) = unsafe { self.output.copyNextSampleBuffer() } {
            return Ok(Some(sample));
        }
        // SAFETY: `reader` is valid.
        if unsafe { self.reader.status() } == AVAssetReaderStatus::Failed {
            // SAFETY: `reader` is valid.
            let error = unsafe { self.reader.error() };
            return Err(io::Error::other(format!(
                "AVAssetReader failed: {}",
                described(error)
            )));
        }
        Ok(None)
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        // SAFETY: `reader` is valid; canceling one that ended does nothing.
        unsafe { self.reader.cancelReading() };
    }
}

fn seconds(time: CMTime) -> f64 {
    // SAFETY: a plain conversion of a value.
    unsafe { time.seconds() }
}

struct PixelLock<'a>(&'a CVPixelBuffer);

impl<'a> PixelLock<'a> {
    fn lock(pixels: &'a CVPixelBuffer) -> io::Result<Self> {
        // SAFETY: `pixels` is a valid pixel buffer, locked to be read.
        let status =
            unsafe { CVPixelBufferLockBaseAddress(pixels, CVPixelBufferLockFlags::ReadOnly) };
        if status != 0 {
            return Err(io::Error::other(format!(
                "CVPixelBufferLockBaseAddress failed: {status}"
            )));
        }
        Ok(Self(pixels))
    }
}

impl Drop for PixelLock<'_> {
    fn drop(&mut self) {
        // SAFETY: matches the read-only lock taken in `PixelLock::lock`.
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, CVPixelBufferLockFlags::ReadOnly) };
    }
}

fn plane(
    pixels: &CVPixelBuffer,
    index: usize,
    width: usize,
    rows: usize,
    dst: &mut Vec<u8>,
) -> io::Result<()> {
    let base = CVPixelBufferGetBaseAddressOfPlane(pixels, index).cast::<u8>();
    let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, index);
    let held = CVPixelBufferGetHeightOfPlane(pixels, index);
    if base.is_null() || stride < width || held < rows {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a decoded picture's plane is smaller than its size",
        ));
    }
    for row in 0..rows {
        // SAFETY: the buffer is locked, and its plane holds `held >= rows` rows of
        // `stride >= width` bytes from `base`.
        let line = unsafe { std::slice::from_raw_parts(base.add(row * stride), width) };
        dst.extend_from_slice(line);
    }
    Ok(())
}

fn nv12_of(sample: &CMSampleBuffer, dst: &mut Vec<u8>) -> io::Result<(u32, u32)> {
    // SAFETY: `sample` is a valid sample buffer from a video output.
    let image = unsafe { sample.image_buffer() }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a sample with no picture"))?;
    let pixels: &CVPixelBuffer = &image;
    if CVPixelBufferGetPixelFormatType(pixels) != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        || CVPixelBufferGetPlaneCount(pixels) != 2
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "AVFoundation decoded to another pixel format",
        ));
    }
    let width = CVPixelBufferGetWidth(pixels) & !1;
    let height = CVPixelBufferGetHeight(pixels) & !1;
    if width == 0 || height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a decoded picture with no size",
        ));
    }
    let _locked = PixelLock::lock(pixels)?;
    dst.clear();
    dst.reserve(width * height * 3 / 2);
    plane(pixels, 0, width, height, dst)?;
    plane(pixels, 1, width, height / 2, dst)?;
    let size = |n: usize| {
        u32::try_from(n).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "too large"))
    };
    Ok((size(width)?, size(height)?))
}

pub struct NativeVideo {
    reading: Reading,
    picture: Picture,
    next_frame: u64,
    skip_before: Option<f64>,
    half_frame: f64,
    first: Option<Vec<u8>>,
}

// SAFETY: the reader and its output are owned here alone and driven only through
// `&mut self`, so from one thread at a time; AVAssetReader may be driven from
// any thread.
unsafe impl Send for NativeVideo {}

impl NativeVideo {
    pub fn picture(&self) -> Picture {
        self.picture
    }

    pub fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        if let Some(first) = self.first.take() {
            *buf = first;
            return Ok(Some(self.counted()));
        }
        let Some(size) = self.decode(buf)? else {
            return Ok(None);
        };
        if size != (self.picture.width, self.picture.height) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "video stream dimensions changed mid-stream",
            ));
        }
        Ok(Some(self.counted()))
    }

    fn counted(&mut self) -> u64 {
        let index = self.next_frame;
        self.next_frame += 1;
        index
    }

    fn decode(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<(u32, u32)>> {
        loop {
            let decoded = autoreleasepool(|_| -> io::Result<Option<Option<(u32, u32)>>> {
                let Some(sample) = self.reading.next()? else {
                    return Ok(None);
                };
                // SAFETY: `sample` is a valid sample buffer.
                let at = seconds(unsafe { sample.presentation_time_stamp() });
                if let Some(target) = self.skip_before {
                    if at.is_finite() && at + self.half_frame < target {
                        return Ok(Some(None));
                    }
                    self.skip_before = None;
                }
                nv12_of(&sample, buf).map(|size| Some(Some(size)))
            })?;
            match decoded {
                None => return Ok(None),
                Some(None) => continue,
                Some(Some(size)) => return Ok(Some(size)),
            }
        }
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
    register_vp9();
    let ((target_w, target_h), scaled) = fit_decode((width, height), decode);
    let from_secs = rate.seconds_at(from_frame);
    autoreleasepool(|_| {
        // SAFETY: static CoreVideo constants.
        let (format_key, width_key, height_key) = unsafe {
            (
                key(kCVPixelBufferPixelFormatTypeKey),
                key(kCVPixelBufferWidthKey),
                key(kCVPixelBufferHeightKey),
            )
        };
        let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        let mut pairs = vec![(format_key, format)];
        if scaled {
            pairs.push((width_key, NSNumber::new_u32(target_w)));
            pairs.push((height_key, NSNumber::new_u32(target_h)));
        }
        // SAFETY: a static AVFoundation constant.
        let media = unsafe { AVMediaTypeVideo };
        let reading = Reading::open(path, media, &settings(&pairs), from_secs)?;
        let mut video = NativeVideo {
            reading,
            picture: Picture {
                width: 2,
                height: 2,
                layout: Layout::Nv12,
                rate,
            },
            next_frame: from_frame,
            skip_before: (from_frame > 0).then_some(from_secs),
            half_frame: 0.5 / rate.per_second(),
            first: None,
        };
        let mut first = Vec::new();
        let (w, h) = video
            .decode(&mut first)?
            .ok_or_else(|| anyhow!("{} has no picture to show", path.display()))?;
        video.picture.width = w;
        video.picture.height = h;
        video.first = Some(first);
        Ok(video)
    })
}

pub struct NativeAudio {
    reading: Reading,
    rate: u32,
    skip_before: Option<f64>,
    pending: Vec<u8>,
    offset: usize,
    eof: bool,
}

// SAFETY: as for `NativeVideo`: owned here alone, driven through `&mut self`.
unsafe impl Send for NativeAudio {}

impl NativeAudio {
    fn fill_next(&mut self) -> io::Result<()> {
        self.pending.clear();
        self.offset = 0;
        loop {
            let filled = autoreleasepool(|_| -> io::Result<Option<bool>> {
                let Some(sample) = self.reading.next()? else {
                    return Ok(None);
                };
                check_pcm(&sample, self.rate)?;
                // SAFETY: `sample` is a valid sample buffer from an audio output.
                let Some(block) = (unsafe { sample.data_buffer() }) else {
                    return Ok(Some(false));
                };
                // SAFETY: `block` is a valid block buffer.
                let len = unsafe { block.data_length() };
                if len == 0 {
                    return Ok(Some(false));
                }
                self.pending.resize(len, 0);
                let dst = NonNull::new(self.pending.as_mut_ptr())
                    .ok_or_else(|| io::Error::other("no room for the sound"))?;
                // SAFETY: `pending` holds `len` writable bytes and the block holds `len`.
                let status = unsafe { block.copy_data_bytes(0, len, dst.cast()) };
                if status != 0 {
                    return Err(io::Error::other(format!(
                        "CMBlockBufferCopyDataBytes failed: {status}"
                    )));
                }
                if let Some(target) = self.skip_before {
                    // SAFETY: `sample` is a valid sample buffer.
                    let at = seconds(unsafe { sample.presentation_time_stamp() });
                    if at.is_finite() && at < target {
                        let frames = ((target - at) * f64::from(self.rate)).round() as usize;
                        let skip = frames.saturating_mul(8);
                        if skip >= self.pending.len() {
                            return Ok(Some(false));
                        }
                        self.offset = skip;
                    }
                    self.skip_before = None;
                }
                Ok(Some(true))
            })?;
            match filled {
                None => {
                    self.eof = true;
                    return Ok(());
                }
                Some(true) => return Ok(()),
                Some(false) => {
                    self.pending.clear();
                    self.offset = 0;
                }
            }
        }
    }
}

fn check_pcm(sample: &CMSampleBuffer, rate: u32) -> io::Result<()> {
    // SAFETY: `sample` is a valid sample buffer.
    let Some(format) = (unsafe { sample.format_description() }) else {
        return Ok(());
    };
    // SAFETY: `format` describes an audio sample, whose stream description it holds
    // for as long as it lives.
    let described = unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref() };
    let Some(described) = described else {
        return Ok(());
    };
    if described.mChannelsPerFrame != 2
        || described.mBitsPerChannel != 32
        || (described.mSampleRate - f64::from(rate)).abs() > 0.5
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "AVFoundation decoded to {} channels of {} bits at {} Hz",
                described.mChannelsPerFrame, described.mBitsPerChannel, described.mSampleRate
            ),
        ));
    }
    Ok(())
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
    autoreleasepool(|_| {
        // SAFETY: static AVFoundation constants.
        let (format, sample_rate, channels, depth, float, split, big) = unsafe {
            (
                known(AVFormatIDKey)?,
                known(AVSampleRateKey)?,
                known(AVNumberOfChannelsKey)?,
                known(AVLinearPCMBitDepthKey)?,
                known(AVLinearPCMIsFloatKey)?,
                known(AVLinearPCMIsNonInterleaved)?,
                known(AVLinearPCMIsBigEndianKey)?,
            )
        };
        let pairs = [
            (format, NSNumber::new_u32(kAudioFormatLinearPCM)),
            (sample_rate, NSNumber::new_f64(f64::from(rate))),
            (channels, NSNumber::new_u32(2)),
            (depth, NSNumber::new_u32(32)),
            (float, NSNumber::new_bool(true)),
            (split, NSNumber::new_bool(false)),
            (big, NSNumber::new_bool(false)),
        ];
        // SAFETY: a static AVFoundation constant.
        let media = unsafe { AVMediaTypeAudio };
        let reading = Reading::open(path, media, &settings(&pairs), from_secs)?;
        let mut audio = NativeAudio {
            reading,
            rate,
            skip_before: (from_secs > 0.0 && from_secs.is_finite()).then_some(from_secs),
            pending: Vec::new(),
            offset: 0,
            eof: false,
        };
        audio.fill_next()?;
        Ok(audio)
    })
}
