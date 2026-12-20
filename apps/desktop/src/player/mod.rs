use std::sync::Arc;
use std::sync::mpsc::Sender;

use gpui_kit::RenderImage;
use tokio::sync::mpsc::{self, UnboundedReceiver};

pub mod clock;
pub mod pace;
pub mod read;
pub mod sound;
pub mod yuv;

pub use pace::{
    Command, Config, Ended, LOOP_LEAD, Played, PlayerEvent, PresentedFrame, RELEASE_AFTER,
    RESIZE_SETTLE, STALL_AFTER, StartKind,
};
pub use read::{
    AudioStream, DecodedFrame, FfmpegOpener, FfmpegReel, FrameReader, MediaOpener, OpenRequest,
    OpenedPair, OpenedVideo, ReelMeta,
};

use crate::system::audio::Audio;

pub struct Player {
    cmds: Sender<Command>,
}

impl Player {
    pub fn start(
        config: Config,
        opener: Arc<dyn MediaOpener>,
        audio: Arc<dyn Audio>,
    ) -> (Self, UnboundedReceiver<PlayerEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let cmds = pace::spawn(config, opener, audio, tx);
        (Self { cmds }, rx)
    }

    pub fn play(&self, reel: u64, next: Option<u64>) {
        let _ = self.cmds.send(Command::Play { reel, next });
    }

    pub fn prestart(&self, next: Option<u64>) {
        let _ = self.cmds.send(Command::Prestart(next));
    }

    pub fn keep_behind(&self, behind: Option<u64>) {
        let _ = self.cmds.send(Command::Behind(behind));
    }

    pub fn set_paused(&self, paused: bool) {
        let _ = self.cmds.send(Command::SetPaused(paused));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.cmds.send(Command::SetMuted(muted));
    }

    pub fn set_loops(&self, loops: bool) {
        let _ = self.cmds.send(Command::SetLoops(loops));
    }

    pub fn resize(&self, column: (u32, u32)) {
        let _ = self.cmds.send(Command::Resize { column });
    }

    pub fn close(&self, ended: Ended) {
        let _ = self.cmds.send(Command::Close(ended));
    }

    pub fn stop(&self) {
        let _ = self.cmds.send(Command::Stop);
    }

    pub fn shutdown(&self) {
        let (ack, done) = std::sync::mpsc::channel();
        if self.cmds.send(Command::Shutdown(ack)).is_ok() {
            let _ = done.recv_timeout(std::time::Duration::from_secs(5));
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn render_image(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(width, height, bgra)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

pub fn fit_column(viewport: (u32, u32)) -> (u32, u32, u32, u32) {
    let (vw, vh) = viewport;
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    let mut h = (vh & !1).max(2);
    let mut w = even(f64::from(h) * 9.0 / 16.0);
    if w > vw {
        w = (vw & !1).max(2);
        h = even(f64::from(w) * 16.0 / 9.0).min(vh.max(2)) & !1;
        h = h.max(2);
    }
    ((vw.saturating_sub(w)) / 2, (vh.saturating_sub(h)) / 2, w, h)
}

pub fn fit_decode_size(column: (u32, u32), source: (u32, u32)) -> (u32, u32) {
    let (cw, ch) = column;
    let (sw, sh) = source;
    if sw == 0 || sh == 0 {
        return (2, 2);
    }
    if cw >= sw && ch >= sh {
        return (sw, sh);
    }
    let scale = (f64::from(cw) / f64::from(sw))
        .min(f64::from(ch) / f64::from(sh))
        .min(1.0);
    if scale >= 1.0 {
        return (sw, sh);
    }
    let even = |v: f64| ((v.floor() as u32) & !1).max(2);
    (even(f64::from(sw) * scale), even(f64::from(sh) * scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_size_fits_column_preserves_aspect_never_exceeds_source_and_is_never_capped() {
        assert_eq!(fit_decode_size((1440, 2560), (1080, 1920)), (1080, 1920));
        assert_eq!(fit_decode_size((2160, 3840), (2160, 3840)), (2160, 3840));
        assert_eq!(fit_decode_size((566, 1008), (1080, 1920)), (566, 1006));
        assert_eq!(fit_decode_size((566, 1008), (720, 720)), (566, 566));
        assert_eq!(fit_decode_size((566, 1008), (1920, 1080)), (566, 318));
    }

    #[test]
    fn fit_column_centers_a_9_by_16_rect_in_whole_even_physical_pixels() {
        let (x, y, w, h) = fit_column((1920, 1080));
        assert_eq!(w % 2, 0);
        assert_eq!(h % 2, 0);
        assert_eq!(h, 1080);
        assert_eq!(w, 608);
        assert_eq!(x, (1920 - 608) / 2);
        assert_eq!(y, 0);
    }
}
