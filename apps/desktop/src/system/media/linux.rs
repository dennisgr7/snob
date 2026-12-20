use std::ffi::{CString, c_char, c_int, c_uint, c_void};
use std::io::{self, Read};
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use libloading::Library;
use snob_engine::platform::ffmpeg::play::{FrameRate, Layout, Picture};

use super::{fit_decode, pack_nv12, validate_local_file};

const STATE_NULL: c_int = 1;
const STATE_PAUSED: c_int = 3;
const STATE_PLAYING: c_int = 4;
const STATE_CHANGE_FAILURE: c_int = 0;
const STATE_CHANGE_SUCCESS: c_int = 1;
const STATE_CHANGE_NO_PREROLL: c_int = 3;
const FORMAT_TIME: c_int = 3;
const SEEK_FLUSH_ACCURATE: c_int = 1 | 2;
const MAP_READ: c_int = 1;
const MESSAGE_ERROR: c_uint = 1 << 1;
const NS_PER_SECOND: f64 = 1_000_000_000.0;
const PREROLL_NS: u64 = 10_000_000_000;
const PULL_NS: u64 = 100_000_000;

const NEEDED: [&str; 8] = [
    "uridecodebin",
    "qtdemux",
    "videoconvert",
    "videoscale",
    "audioconvert",
    "audioresample",
    "appsink",
    "capsfilter",
];

const DECODERS: [&str; 13] = [
    "avdec_h264",
    "openh264dec",
    "vah264dec",
    "vaapih264dec",
    "v4l2h264dec",
    "nvh264dec",
    "nvh264sldec",
    "avdec_vp9",
    "vp9dec",
    "vavp9dec",
    "vaapivp9dec",
    "v4l2vp9dec",
    "nvvp9dec",
];

#[repr(C)]
struct MapInfo {
    memory: *mut c_void,
    flags: c_int,
    data: *mut u8,
    size: usize,
    maxsize: usize,
    user_data: [*mut c_void; 4],
    reserved: [*mut c_void; 4],
}

type Object = *mut c_void;

struct Gst {
    _core: Library,
    _app: Library,
    parse_launch: unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> Object,
    bin_get_by_name: unsafe extern "C" fn(Object, *const c_char) -> Object,
    object_unref: unsafe extern "C" fn(Object),
    mini_object_unref: unsafe extern "C" fn(Object),
    set_state: unsafe extern "C" fn(Object, c_int) -> c_int,
    get_state: unsafe extern "C" fn(Object, *mut c_int, *mut c_int, u64) -> c_int,
    seek_simple: unsafe extern "C" fn(Object, c_int, c_int, i64) -> c_int,
    get_bus: unsafe extern "C" fn(Object) -> Object,
    bus_pop_filtered: unsafe extern "C" fn(Object, c_uint) -> Object,
    factory_find: unsafe extern "C" fn(*const c_char) -> Object,
    sample_get_buffer: unsafe extern "C" fn(Object) -> Object,
    sample_get_caps: unsafe extern "C" fn(Object) -> Object,
    caps_get_structure: unsafe extern "C" fn(Object, c_uint) -> Object,
    structure_get_int: unsafe extern "C" fn(Object, *const c_char, *mut c_int) -> c_int,
    buffer_map: unsafe extern "C" fn(Object, *mut MapInfo, c_int) -> c_int,
    buffer_unmap: unsafe extern "C" fn(Object, *mut MapInfo),
    try_pull_sample: unsafe extern "C" fn(Object, u64) -> Object,
    is_eos: unsafe extern "C" fn(Object) -> c_int,
}

fn symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T> {
    // SAFETY: each name is a GStreamer 1.0 function whose C signature the field
    // it is stored in declares, stable across the 1.x series.
    let found = unsafe { library.get::<T>(name) };
    found
        .map(|symbol| *symbol)
        .map_err(|e| anyhow!("GStreamer lacks {}: {e}", String::from_utf8_lossy(name)))
}

impl Gst {
    fn load() -> Result<Self> {
        // SAFETY: GStreamer's libraries run no code on load that could break
        // this process's invariants.
        let core = unsafe { Library::new("libgstreamer-1.0.so.0") }
            .map_err(|e| anyhow!("GStreamer is not installed: {e}"))?;
        // SAFETY: as above.
        let app = unsafe { Library::new("libgstapp-1.0.so.0") }
            .map_err(|e| anyhow!("GStreamer's app library is not installed: {e}"))?;
        let init_check: unsafe extern "C" fn(*mut c_int, *mut c_void, *mut *mut c_void) -> c_int =
            symbol(&core, b"gst_init_check\0")?;
        // SAFETY: GStreamer may be initialized from any thread, more than once,
        // with no arguments.
        if unsafe {
            init_check(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(anyhow!("GStreamer did not start"));
        }
        Ok(Self {
            parse_launch: symbol(&core, b"gst_parse_launch\0")?,
            bin_get_by_name: symbol(&core, b"gst_bin_get_by_name\0")?,
            object_unref: symbol(&core, b"gst_object_unref\0")?,
            mini_object_unref: symbol(&core, b"gst_mini_object_unref\0")?,
            set_state: symbol(&core, b"gst_element_set_state\0")?,
            get_state: symbol(&core, b"gst_element_get_state\0")?,
            seek_simple: symbol(&core, b"gst_element_seek_simple\0")?,
            get_bus: symbol(&core, b"gst_element_get_bus\0")?,
            bus_pop_filtered: symbol(&core, b"gst_bus_pop_filtered\0")?,
            factory_find: symbol(&core, b"gst_element_factory_find\0")?,
            sample_get_buffer: symbol(&core, b"gst_sample_get_buffer\0")?,
            sample_get_caps: symbol(&core, b"gst_sample_get_caps\0")?,
            caps_get_structure: symbol(&core, b"gst_caps_get_structure\0")?,
            structure_get_int: symbol(&core, b"gst_structure_get_int\0")?,
            buffer_map: symbol(&core, b"gst_buffer_map\0")?,
            buffer_unmap: symbol(&core, b"gst_buffer_unmap\0")?,
            try_pull_sample: symbol(&app, b"gst_app_sink_try_pull_sample\0")?,
            is_eos: symbol(&app, b"gst_app_sink_is_eos\0")?,
            _core: core,
            _app: app,
        })
    }

    fn has(&self, name: &str) -> bool {
        let Ok(name) = CString::new(name) else {
            return false;
        };
        // SAFETY: `name` is a NUL-terminated string that outlives the call.
        let factory = unsafe { (self.factory_find)(name.as_ptr()) };
        if factory.is_null() {
            return false;
        }
        // SAFETY: `gst_element_factory_find` returned a reference that is ours.
        unsafe { (self.object_unref)(factory) };
        true
    }

    fn decodes(&self) -> bool {
        NEEDED.iter().all(|name| self.has(name)) && DECODERS.iter().any(|name| self.has(name))
    }
}

fn gst() -> Option<&'static Gst> {
    static GST: OnceLock<Option<Gst>> = OnceLock::new();
    GST.get_or_init(|| match Gst::load() {
        Ok(gst) if gst.decodes() => Some(gst),
        Ok(_) => {
            tracing::debug!("GStreamer lacks a plugin snob plays with; ffmpeg plays instead");
            None
        }
        Err(err) => {
            tracing::debug!(error = %err, "GStreamer is not available; ffmpeg plays instead");
            None
        }
    })
    .as_ref()
}

pub fn available() -> bool {
    gst().is_some()
}

fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

struct Owned(Object);

struct Pipeline {
    gst: &'static Gst,
    pipeline: Owned,
    sink: Owned,
    bus: Owned,
}

// SAFETY: GStreamer's objects are reference counted with atomics and may be used
// from any thread; this pipeline is owned here alone and driven through `&mut self`.
unsafe impl Send for Pipeline {}

impl Pipeline {
    fn launch(description: &str, from_secs: f64) -> Result<Self> {
        let gst = gst().ok_or_else(|| anyhow!("GStreamer is not available"))?;
        let description = CString::new(description)?;
        let mut error = std::ptr::null_mut();
        // SAFETY: `description` is a NUL-terminated pipeline description and `error`
        // a place for one error, which is leaked if set: it is rare and small.
        let pipeline = unsafe { (gst.parse_launch)(description.as_ptr(), &mut error) };
        if pipeline.is_null() || !error.is_null() {
            if !pipeline.is_null() {
                // SAFETY: a pipeline `gst_parse_launch` returned is ours.
                unsafe { (gst.object_unref)(pipeline) };
            }
            return Err(anyhow!("GStreamer could not build the pipeline"));
        }
        let pipeline = Owned(pipeline);
        // SAFETY: the pipeline is a bin and the name NUL-terminated.
        let sink = unsafe { (gst.bin_get_by_name)(pipeline.0, c"sink".as_ptr()) };
        // SAFETY: the pipeline is an element.
        let bus = unsafe { (gst.get_bus)(pipeline.0) };
        let built = Self {
            gst,
            pipeline,
            sink: Owned(sink),
            bus: Owned(bus),
        };
        if built.sink.0.is_null() || built.bus.0.is_null() {
            return Err(anyhow!("GStreamer's pipeline has no sink"));
        }
        built.state(STATE_PAUSED)?;
        if from_secs > 0.0 && from_secs.is_finite() {
            let at = (from_secs * NS_PER_SECOND).round() as i64;
            // SAFETY: the pipeline is prerolled and the position in nanoseconds.
            let sought = unsafe {
                (gst.seek_simple)(built.pipeline.0, FORMAT_TIME, SEEK_FLUSH_ACCURATE, at)
            };
            if sought == 0 {
                return Err(anyhow!("GStreamer could not seek to {from_secs} s"));
            }
            built.settle()?;
        }
        built.state(STATE_PLAYING)?;
        Ok(built)
    }

    fn state(&self, state: c_int) -> Result<()> {
        // SAFETY: the pipeline is an element.
        let changed = unsafe { (self.gst.set_state)(self.pipeline.0, state) };
        if changed == STATE_CHANGE_FAILURE {
            return Err(anyhow!("GStreamer could not play this file"));
        }
        self.settle()
    }

    fn settle(&self) -> Result<()> {
        let (mut now, mut pending) = (0, 0);
        // SAFETY: the pipeline is an element and both outputs are valid locals.
        let changed =
            unsafe { (self.gst.get_state)(self.pipeline.0, &mut now, &mut pending, PREROLL_NS) };
        match changed {
            STATE_CHANGE_SUCCESS | STATE_CHANGE_NO_PREROLL => Ok(()),
            _ => Err(anyhow!("GStreamer could not play this file")),
        }
    }

    fn failed(&self) -> bool {
        // SAFETY: the bus is the pipeline's; popping does not block.
        let message = unsafe { (self.gst.bus_pop_filtered)(self.bus.0, MESSAGE_ERROR) };
        if message.is_null() {
            return false;
        }
        // SAFETY: a popped message is ours.
        unsafe { (self.gst.mini_object_unref)(message) };
        true
    }

    fn pull(&self) -> io::Result<Option<Sample<'_>>> {
        loop {
            // SAFETY: the sink is an appsink, which waits at most `PULL_NS`.
            let sample = unsafe { (self.gst.try_pull_sample)(self.sink.0, PULL_NS) };
            if !sample.is_null() {
                return Ok(Some(Sample {
                    gst: self.gst,
                    sample,
                }));
            }
            if self.failed() {
                return Err(io::Error::other("GStreamer stopped decoding with an error"));
            }
            // SAFETY: the sink is an appsink.
            if unsafe { (self.gst.is_eos)(self.sink.0) } != 0 {
                return Ok(None);
            }
        }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: the pipeline is an element; stopping it ends its threads.
        unsafe { (self.gst.set_state)(self.pipeline.0, STATE_NULL) };
        for object in [&self.bus, &self.sink, &self.pipeline] {
            if !object.0.is_null() {
                // SAFETY: each reference was taken by this pipeline and is let go once.
                unsafe { (self.gst.object_unref)(object.0) };
            }
        }
    }
}

struct Sample<'a> {
    gst: &'a Gst,
    sample: Object,
}

impl Sample<'_> {
    fn size(&self) -> Option<(u32, u32)> {
        // SAFETY: the sample is valid; its caps are borrowed from it.
        let caps = unsafe { (self.gst.sample_get_caps)(self.sample) };
        if caps.is_null() {
            return None;
        }
        // SAFETY: the caps are valid; the structure is borrowed from them.
        let structure = unsafe { (self.gst.caps_get_structure)(caps, 0) };
        if structure.is_null() {
            return None;
        }
        let (mut width, mut height) = (0, 0);
        // SAFETY: the structure is valid and the names NUL-terminated.
        let found = unsafe {
            (self.gst.structure_get_int)(structure, c"width".as_ptr(), &mut width) != 0
                && (self.gst.structure_get_int)(structure, c"height".as_ptr(), &mut height) != 0
        };
        if !found {
            return None;
        }
        Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
    }

    fn bytes<T>(&self, read: impl FnOnce(&[u8]) -> io::Result<T>) -> io::Result<T> {
        // SAFETY: the sample is valid; its buffer is borrowed from it.
        let buffer = unsafe { (self.gst.sample_get_buffer)(self.sample) };
        if buffer.is_null() {
            return read(&[]);
        }
        let mut info = MapInfo {
            memory: std::ptr::null_mut(),
            flags: 0,
            data: std::ptr::null_mut(),
            size: 0,
            maxsize: 0,
            user_data: [std::ptr::null_mut(); 4],
            reserved: [std::ptr::null_mut(); 4],
        };
        // SAFETY: the buffer is valid and `info` is a `GstMapInfo` to fill.
        if unsafe { (self.gst.buffer_map)(buffer, &mut info, MAP_READ) } == 0 {
            return Err(io::Error::other("GStreamer could not map a buffer"));
        }
        let bytes = if info.data.is_null() || info.size == 0 {
            &[][..]
        } else {
            // SAFETY: a mapped buffer holds `size` readable bytes at `data` until unmapped.
            unsafe { std::slice::from_raw_parts(info.data, info.size) }
        };
        let read = read(bytes);
        // SAFETY: matches the map above.
        unsafe { (self.gst.buffer_unmap)(buffer, &mut info) };
        read
    }
}

impl Drop for Sample<'_> {
    fn drop(&mut self) {
        // SAFETY: a pulled sample is ours.
        unsafe { (self.gst.mini_object_unref)(self.sample) };
    }
}

fn even(n: u32) -> u32 {
    (n & !1).max(2)
}

fn nv12_from(bytes: &[u8], width: usize, height: usize, dst: &mut Vec<u8>) -> io::Result<()> {
    let rows = height + height / 2;
    let padded = width.next_multiple_of(4);
    let stride = if bytes.len() >= padded * rows {
        padded
    } else {
        width
    };
    pack_nv12(bytes, stride, width, height, dst)
}

pub struct NativeVideo {
    pipeline: Pipeline,
    picture: Picture,
    next_frame: u64,
    first: Option<Vec<u8>>,
}

impl NativeVideo {
    pub fn picture(&self) -> Picture {
        self.picture
    }

    pub fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        if let Some(first) = self.first.take() {
            *buf = first;
            return Ok(Some(self.counted()));
        }
        let Some(sample) = self.pipeline.pull()? else {
            return Ok(None);
        };
        if sample.size() != Some((self.picture.width, self.picture.height)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "video stream dimensions changed mid-stream",
            ));
        }
        let (width, height) = (self.picture.width as usize, self.picture.height as usize);
        sample.bytes(|bytes| nv12_from(bytes, width, height, buf))?;
        drop(sample);
        Ok(Some(self.counted()))
    }

    fn counted(&mut self) -> u64 {
        let index = self.next_frame;
        self.next_frame += 1;
        index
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
    let ((w, h), _) = fit_decode((width, height), decode);
    let (w, h) = (even(w), even(h));
    let description = format!(
        "uridecodebin uri={} ! videoconvert ! videoscale ! \
         video/x-raw,format=NV12,width={w},height={h},pixel-aspect-ratio=1/1 ! \
         appsink name=sink sync=false max-buffers=4 enable-last-sample=false",
        file_uri(path)
    );
    let pipeline = Pipeline::launch(&description, rate.seconds_at(from_frame))?;
    let sample = pipeline
        .pull()?
        .ok_or_else(|| anyhow!("{} has no picture to show", path.display()))?;
    let (w, h) = sample
        .size()
        .ok_or_else(|| anyhow!("GStreamer did not say the picture's size"))?;
    let mut first = Vec::new();
    sample.bytes(|bytes| nv12_from(bytes, w as usize, h as usize, &mut first))?;
    drop(sample);
    Ok(NativeVideo {
        pipeline,
        picture: Picture {
            width: w,
            height: h,
            layout: Layout::Nv12,
            rate,
        },
        next_frame: from_frame,
        first: Some(first),
    })
}

pub struct NativeAudio {
    pipeline: Pipeline,
    pending: Vec<u8>,
    offset: usize,
    eof: bool,
}

impl NativeAudio {
    fn fill_next(&mut self) -> io::Result<()> {
        self.pending.clear();
        self.offset = 0;
        loop {
            let Some(sample) = self.pipeline.pull()? else {
                self.eof = true;
                return Ok(());
            };
            let pending = &mut self.pending;
            sample.bytes(|bytes| {
                pending.extend_from_slice(bytes);
                Ok(())
            })?;
            if !self.pending.is_empty() {
                return Ok(());
            }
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
    let description = format!(
        "uridecodebin uri={} ! audioconvert ! audioresample ! \
         audio/x-raw,format=F32LE,layout=interleaved,channels=2,rate={rate} ! \
         appsink name=sink sync=false max-buffers=8 enable-last-sample=false",
        file_uri(path)
    );
    let pipeline = Pipeline::launch(&description, from_secs)?;
    let mut audio = NativeAudio {
        pipeline,
        pending: Vec::new(),
        offset: 0,
        eof: false,
    };
    audio.fill_next()?;
    Ok(audio)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_an_escaped_file_uri() {
        assert_eq!(
            file_uri(Path::new("/tmp/snob reels/a#1 \u{e9}.mp4")),
            "file:///tmp/snob%20reels/a%231%20%C3%A9.mp4"
        );
    }

    #[test]
    fn a_padded_picture_is_packed_tight() {
        let (width, height) = (6, 2);
        let padded = vec![7u8; 8 * 3];
        let mut out = Vec::new();
        nv12_from(&padded, width, height, &mut out).unwrap();
        assert_eq!(out.len(), Layout::Nv12.bytes(6, 2));
        let tight = vec![7u8; 6 * 3];
        nv12_from(&tight, width, height, &mut out).unwrap();
        assert_eq!(out.len(), Layout::Nv12.bytes(6, 2));
    }
}
