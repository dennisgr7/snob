use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::Color;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};
use snob_engine::actions::media::{self, Kind};

use crate::ui::browser::input::{self, Raw};
use crate::ui::graphics;
use crate::ui::help;
use crate::ui::theme;
use crate::ui::tui::{self, Tui};

pub const AVAILABLE: bool = cfg!(feature = "preview");

const MAX_BYTES: usize = 8 * 1024 * 1024;

const MAX_SIDE: usize = 4096;

pub const KEY: help::Key = help::key("p", "draw the picture here", KeyCode::Char('p'));

pub fn with_key(keys: &[help::Key]) -> Vec<help::Key> {
    let mut all = keys.to_vec();
    if AVAILABLE {
        let after_save = all
            .iter()
            .position(|key| key.press.code == KeyCode::Char('d'))
            .map_or(all.len(), |at| at + 1);
        all.insert(after_save, KEY);
    }
    all
}

pub fn refused(kind: Option<Kind>) -> Option<String> {
    refusal(AVAILABLE, tui::colors_enabled(), shows_pictures(), kind).map(str::to_string)
}

fn shows_pictures() -> bool {
    theme::truecolor() || graphics::protocol() != graphics::Protocol::Blocks
}

fn refusal(
    available: bool,
    colors: bool,
    truecolor: bool,
    kind: Option<Kind>,
) -> Option<&'static str> {
    if !available {
        Some("")
    } else if kind == Some(Kind::Video) {
        Some("A video has no preview: enter opens it in the viewer")
    } else if !colors {
        Some("A preview is drawn in colors, and this run draws none")
    } else if !truecolor {
        Some("A preview needs 24-bit color: the terminal does not say it has it (COLORTERM)")
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    width: usize,
    height: usize,
    rgb: Arc<[u8]>,
    id: u64,
}

impl Pixels {
    fn made(width: usize, height: usize, rgb: Vec<u8>) -> Self {
        let mut id = 0xcbf2_9ce4_8422_2325u64;
        for byte in (width as u64)
            .to_le_bytes()
            .iter()
            .chain(&(height as u64).to_le_bytes())
            .chain(&rgb)
        {
            id = (id ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self {
            width,
            height,
            rgb: rgb.into(),
            id,
        }
    }

    pub(crate) fn width(&self) -> usize {
        self.width
    }

    pub(crate) fn height(&self) -> usize {
        self.height
    }

    pub(crate) fn rgb(&self) -> &[u8] {
        &self.rgb
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn sized(&self, width: usize, height: usize) -> Pixels {
        let (width, height) = (width.max(1), height.max(1));
        if width <= self.width && height <= self.height {
            return self.scaled(width, height);
        }
        let mut rgb = Vec::with_capacity(width * height * 3);
        let place = |at: usize, of: usize, from: usize| -> (usize, usize, u32) {
            let scaled = ((2 * at + 1) * from * 128 / of).saturating_sub(128);
            let low = (scaled / 256).min(from - 1);
            (low, (low + 1).min(from - 1), (scaled % 256) as u32)
        };
        for y in 0..height {
            let (top, bottom, down) = place(y, height, self.height);
            for x in 0..width {
                let (left, right, across) = place(x, width, self.width);
                let corners = [
                    (self.at(left, top), (256 - across) * (256 - down)),
                    (self.at(right, top), across * (256 - down)),
                    (self.at(left, bottom), (256 - across) * down),
                    (self.at(right, bottom), across * down),
                ];
                let mut sum = [0u32; 3];
                for ((red, green, blue), weight) in corners {
                    sum[0] += u32::from(red) * weight;
                    sum[1] += u32::from(green) * weight;
                    sum[2] += u32::from(blue) * weight;
                }
                rgb.extend(sum.map(|channel| (channel >> 16) as u8));
            }
        }
        Pixels::made(width, height, rgb)
    }

    fn of(width: usize, height: usize, samples: Vec<u8>) -> Option<Self> {
        let pixels = width.checked_mul(height).filter(|n| *n > 0)?;
        let rgb = match samples.len() / pixels {
            _ if !samples.len().is_multiple_of(pixels) => return None,
            3 => samples,
            1 => samples.iter().flat_map(|gray| [*gray; 3]).collect(),
            4 => samples
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
                .collect(),
            _ => return None,
        };
        Some(Self::made(width, height, rgb))
    }

    fn at(&self, x: usize, y: usize) -> (u8, u8, u8) {
        let at = (y * self.width + x) * 3;
        match self.rgb.get(at..at + 3) {
            Some(&[red, green, blue]) => (red, green, blue),
            _ => (0, 0, 0),
        }
    }

    fn scaled(&self, width: usize, height: usize) -> Pixels {
        let width = width.clamp(1, self.width);
        let height = height.clamp(1, self.height);
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            let top = y * self.height / height;
            let bottom = ((y + 1) * self.height / height).max(top + 1);
            for x in 0..width {
                let left = x * self.width / width;
                let right = ((x + 1) * self.width / width).max(left + 1);
                let mut sum = [0u64; 3];
                for from_y in top..bottom {
                    for from_x in left..right {
                        let (red, green, blue) = self.at(from_x, from_y);
                        sum[0] += u64::from(red);
                        sum[1] += u64::from(green);
                        sum[2] += u64::from(blue);
                    }
                }
                let count = ((bottom - top) * (right - left)) as u64;
                rgb.extend(sum.map(|channel| (channel / count) as u8));
            }
        }
        Pixels::made(width, height, rgb)
    }
}

fn fitted(width: usize, height: usize, cols: usize, rows: usize) -> (usize, usize) {
    let (cols, lines) = (cols.min(width), (rows * 2).min(height));
    if width == 0 || height == 0 || cols == 0 || lines == 0 {
        return (0, 0);
    }
    if width * lines <= height * cols {
        ((width * lines / height).max(1), lines)
    } else {
        (cols, (height * cols / width).max(1))
    }
}

fn paint(buffer: &mut Buffer, area: Rect, pixels: &Pixels) {
    let color = |(red, green, blue)| Color::Rgb(red, green, blue);
    for row in 0..usize::from(area.height) {
        let upper = row * 2;
        if upper >= pixels.height {
            break;
        }
        for col in 0..usize::from(area.width).min(pixels.width) {
            let Some(cell) = buffer.cell_mut((area.x + col as u16, area.y + row as u16)) else {
                continue;
            };
            cell.set_char('▀');
            cell.set_fg(color(pixels.at(col, upper)));
            if upper + 1 < pixels.height {
                cell.set_bg(color(pixels.at(col, upper + 1)));
            }
        }
    }
}

fn modal(frame: &mut Frame<'_>, title: &str, pixels: &Pixels, colors: bool) {
    let dim = tui::paint(colors, tui::DIM);
    let bold = tui::paint(colors, tui::BOLD);
    tui::veil(frame, colors);

    let screen = frame.area();
    let cols = usize::from(screen.width.saturating_sub(2 + 2));
    let rows = usize::from(screen.height.saturating_sub(2 + 2));
    let (width, height) = fitted(pixels.width, pixels.height, cols, rows);
    if width == 0 || height == 0 {
        return;
    }

    let closes = " any key closes ";
    let named = format!(" {title} · {}x{} ", pixels.width, pixels.height);
    let wide = width
        .max(closes.len())
        .max(console::measure_text_width(&named))
        .min(cols);
    let area = screen.centered(
        Constraint::Length(wide as u16 + 2),
        Constraint::Length(height.div_ceil(2) as u16 + 2),
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .title_top(Line::from(Span::styled(named, bold)))
        .title_bottom(Line::from(Span::styled(closes, dim)).centered());
    let inner = tui::open_modal(frame, area, block);
    pixels.draw_in(frame, inner);
}

pub fn show(
    tui: &mut Tui,
    title: &str,
    bytes: &[u8],
    mut under: impl FnMut(&mut Frame<'_>),
) -> Result<String> {
    let pixels = match decode(bytes) {
        Ok(pixels) => pixels,
        Err(why) => return Ok(why),
    };
    let colors = tui::colors_enabled();

    loop {
        tui.terminal.draw(|frame| {
            under(frame);
            modal(frame, title, &pixels, colors);
        })?;
        if let Raw::Key(_) = input::read(input::tick()).map_err(input::unreadable)? {
            return Ok(String::new());
        }
    }
}

pub fn show_file(
    tui: &mut Tui,
    fetched: Result<PathBuf>,
    under: impl FnMut(&mut Frame<'_>),
) -> Result<String> {
    let path = match fetched {
        Ok(path) => path,
        Err(e) => return Ok(format!("Could not fetch it: {e}")),
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => return Ok(format!("Could not read {}: {e}", path.display())),
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    show(tui, &name, &bytes, under)
}

fn named(bytes: &[u8]) -> &'static str {
    match self::media::extension_of(bytes) {
        "mp4" => "a video",
        "webp" => "a WebP",
        "png" => "a PNG",
        _ => "something else",
    }
}

#[cfg(feature = "preview")]
fn decode(bytes: &[u8]) -> std::result::Result<Pixels, String> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;

    if bytes.len() > MAX_BYTES {
        return Err(format!(
            "Too large to draw here: {} MiB, and the most is {}",
            bytes.len() / (1024 * 1024),
            MAX_BYTES / (1024 * 1024)
        ));
    }
    if !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Err(format!(
            "Only a JPEG is drawn here, and this is {}: enter opens it in the viewer",
            named(bytes)
        ));
    }
    let options = DecoderOptions::default()
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let samples = decoder
        .decode()
        .map_err(|e| format!("Could not decode the picture: {e}"))?;
    decoder
        .info()
        .and_then(|info| Pixels::of(usize::from(info.width), usize::from(info.height), samples))
        .ok_or_else(|| "Could not decode the picture: it has no pixels to draw".to_string())
}

#[cfg(not(feature = "preview"))]
fn decode(bytes: &[u8]) -> std::result::Result<Pixels, String> {
    let _ = (
        bytes,
        MAX_BYTES,
        MAX_SIDE,
        named(bytes),
        Pixels::of(0, 0, Vec::new()),
    );
    Err(String::new())
}

#[derive(Clone, Copy, Default)]
pub struct Beside<'a> {
    pub on: bool,
    pub picture: Option<&'a Pixels>,
    pub cover: bool,
}

impl Beside<'_> {
    pub fn draw_in(self, frame: &mut Frame<'_>, area: Rect, colors: bool) {
        let Some(pixels) = self.picture else {
            return;
        };
        let rows = area.height.saturating_sub(u16::from(self.cover));
        let taken = pixels.draw_in(frame, Rect::new(area.x, area.y, area.width, rows));
        if self.cover {
            let under = Rect::new(area.x, taken.y + taken.height, area.width, 1);
            frame.render_widget(
                Paragraph::new(
                    Line::from("the video's cover")
                        .style(tui::paint(colors, tui::DIM))
                        .centered(),
                ),
                under,
            );
        }
    }
}

const REST: Duration = Duration::from_millis(300);

const POLL: Duration = Duration::from_millis(20);

const KEPT: usize = 32;

pub type Fetching<'a> = Pin<Box<dyn Future<Output = Option<Vec<u8>>> + 'a>>;

pub struct Gallery<'a> {
    wanted: Option<(String, Instant)>,
    fetching: Option<(String, Fetching<'a>)>,
    kept: HashMap<String, Option<Pixels>>,
    order: VecDeque<String>,
}

impl Default for Gallery<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> Gallery<'a> {
    pub fn new() -> Self {
        Self {
            wanted: None,
            fetching: None,
            kept: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn draws() -> bool {
        refusal(AVAILABLE, tui::colors_enabled(), shows_pictures(), None).is_none()
    }

    pub fn want(&mut self, address: Option<&str>) {
        self.want_at(address, Instant::now());
    }

    fn want_at(&mut self, address: Option<&str>, now: Instant) {
        if self.wanted.as_ref().map(|(wanted, _)| wanted.as_str()) == address {
            return;
        }
        self.wanted = address.map(|address| (address.to_string(), now));
        if self
            .fetching
            .as_ref()
            .is_some_and(|(fetching, _)| Some(fetching.as_str()) != address)
        {
            self.fetching = None;
        }
    }

    pub fn get(&self, address: &str) -> Option<&Pixels> {
        self.kept.get(address).and_then(Option::as_ref)
    }

    fn rest_left(&self, now: Instant) -> Option<Duration> {
        let (address, since) = self.wanted.as_ref()?;
        if self.kept.contains_key(address) || self.fetching.is_some() {
            return None;
        }
        Some(REST.saturating_sub(now.saturating_duration_since(*since)))
    }

    fn keep(&mut self, address: String, bytes: Option<Vec<u8>>) {
        let pixels = bytes.and_then(|bytes| decode(&bytes).ok());
        if self.kept.insert(address.clone(), pixels).is_none() {
            self.order.push_back(address);
        }
        while self.order.len() > KEPT {
            if let Some(oldest) = self.order.pop_front() {
                self.kept.remove(&oldest);
            }
        }
    }

    pub async fn read(
        &mut self,
        fetch: impl FnOnce(String) -> Fetching<'a>,
    ) -> std::io::Result<Raw> {
        let until = Instant::now() + input::tick();
        let mut fetch = Some(fetch);
        loop {
            let now = Instant::now();
            let left = until.saturating_duration_since(now);
            if let Some((_, fetching)) = self.fetching.as_mut() {
                let raw = input::read(Duration::ZERO)?;
                if !matches!(raw, Raw::Tick) {
                    return Ok(raw);
                }
                if left.is_zero() {
                    return Ok(Raw::Tick);
                }
                let arrived = tokio::select! {
                    bytes = fetching.as_mut() => Some(bytes),
                    () = tokio::time::sleep(left.min(POLL)) => None,
                };
                if let Some(bytes) = arrived {
                    if let Some((address, _)) = self.fetching.take() {
                        self.keep(address, bytes);
                    }
                    return Ok(Raw::Tick);
                }
                continue;
            }
            match self.rest_left(now) {
                Some(rest) if rest.is_zero() => {
                    let (Some(fetch), Some((address, _))) = (fetch.take(), self.wanted.as_ref())
                    else {
                        return input::read(left);
                    };
                    self.fetching = Some((address.clone(), fetch(address.clone())));
                }
                Some(rest) if rest < left => {
                    let raw = input::read(rest)?;
                    if !matches!(raw, Raw::Tick) {
                        return Ok(raw);
                    }
                }
                _ => return input::read(left),
            }
        }
    }
}

impl Pixels {
    pub fn draw_in(&self, frame: &mut Frame<'_>, area: Rect) -> Rect {
        let (width, height) = fitted(
            self.width,
            self.height,
            usize::from(area.width),
            usize::from(area.height),
        );
        if width == 0 || height == 0 {
            return Rect::new(area.x, area.y, 0, 0);
        }
        let rows = height.div_ceil(2) as u16;
        let taken = Rect::new(area.x, area.y, area.width, rows.min(area.height))
            .centered_horizontally(Constraint::Length(width as u16));
        if graphics::protocol() == graphics::Protocol::Blocks {
            paint(frame.buffer_mut(), taken, &self.scaled(width, height));
        } else {
            let number = graphics::under(self);
            let buffer = frame.buffer_mut();
            for y in taken.top()..taken.bottom() {
                for x in taken.left()..taken.right() {
                    if let Some(cell) = buffer.cell_mut((x, y)) {
                        cell.reset();
                        cell.set_fg(number);
                    }
                }
            }
            graphics::place(taken, self);
        }
        taken
    }

    #[cfg(test)]
    pub(crate) fn plain(width: usize, height: usize, (red, green, blue): (u8, u8, u8)) -> Self {
        let rgb = [red, green, blue].repeat(width * height);
        Self::made(width, height, rgb)
    }

    #[cfg(test)]
    pub(crate) fn with(&self, rgb: Vec<u8>) -> Self {
        Self::made(self.width, self.height, rgb)
    }

    pub fn rows_in(&self, cols: u16, rows: u16) -> u16 {
        let (_, height) = fitted(
            self.width,
            self.height,
            usize::from(cols),
            usize::from(rows),
        );
        height.div_ceil(2) as u16
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::ui::browser::input::{Action, action_of};

    const RED: (u8, u8, u8) = (255, 0, 0);
    const GREEN: (u8, u8, u8) = (0, 255, 0);
    const BLUE: (u8, u8, u8) = (0, 0, 255);
    const WHITE: (u8, u8, u8) = (255, 255, 255);

    fn picture(width: usize, rows: &[&[(u8, u8, u8)]]) -> Pixels {
        let rgb = rows
            .iter()
            .flat_map(|row| row.iter())
            .flat_map(|(red, green, blue)| [*red, *green, *blue])
            .collect();
        Pixels::of(width, rows.len(), rgb).unwrap()
    }

    fn rgb((red, green, blue): (u8, u8, u8)) -> Color {
        Color::Rgb(red, green, blue)
    }

    #[test]
    fn a_picture_is_drawn_two_pixels_to_a_cell() {
        let pixels = picture(2, &[&[RED, GREEN], &[BLUE, WHITE], &[WHITE, RED]]);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 3));
        paint(&mut buffer, Rect::new(1, 0, 3, 3), &pixels);

        let cell = &buffer[(1, 0)];
        assert_eq!(cell.symbol(), "▀");
        assert_eq!((cell.fg, cell.bg), (rgb(RED), rgb(BLUE)));
        let cell = &buffer[(2, 0)];
        assert_eq!((cell.fg, cell.bg), (rgb(GREEN), rgb(WHITE)));
        let cell = &buffer[(1, 1)];
        assert_eq!(cell.symbol(), "▀");
        assert_eq!((cell.fg, cell.bg), (rgb(WHITE), Color::Reset));
        assert_eq!(buffer[(0, 0)].symbol(), " ");
        assert_eq!(buffer[(3, 0)].symbol(), " ");
        assert_eq!(buffer[(1, 2)].symbol(), " ");
    }

    #[test]
    fn a_picture_keeps_its_shape_and_fits_the_cells() {
        assert_eq!(fitted(1080, 1350, 100, 40), (64, 80));
        assert_eq!(fitted(1600, 400, 100, 40), (100, 25));
        assert_eq!(fitted(10, 6, 100, 40), (10, 6));
        assert_eq!(fitted(1, 1000, 100, 10), (1, 20));
        assert_eq!(fitted(1080, 1350, 0, 40), (0, 0));
        assert_eq!(fitted(0, 0, 100, 40), (0, 0));
    }

    #[test]
    fn a_smaller_picture_is_the_mean_of_the_larger() {
        let pixels = picture(
            4,
            &[
                &[RED, RED, (0, 0, 0), (0, 0, 0)],
                &[BLUE, BLUE, WHITE, WHITE],
            ],
        );
        let half = pixels.scaled(2, 1);
        assert_eq!((half.width, half.height), (2, 1));
        assert_eq!(half.at(0, 0), (127, 0, 127));
        assert_eq!(half.at(1, 0), (127, 127, 127));
        assert_eq!(pixels.scaled(9, 9), pixels);
    }

    #[test]
    fn what_a_decoder_hands_over_is_read_by_its_samples_a_pixel() {
        let gray = Pixels::of(2, 1, vec![10, 200]).unwrap();
        assert_eq!(gray.at(1, 0), (200, 200, 200));
        let with_alpha = Pixels::of(1, 1, vec![1, 2, 3, 255]).unwrap();
        assert_eq!(with_alpha.at(0, 0), (1, 2, 3));
        assert!(Pixels::of(2, 2, vec![0; 7]).is_none());
        assert!(
            Pixels::of(2, 2, vec![0; 8]).is_none(),
            "two samples a pixel"
        );
        assert!(Pixels::of(0, 2, Vec::new()).is_none());
    }

    #[test]
    fn the_box_names_the_picture_and_its_size() {
        let pixels = picture(2, &[&[RED, GREEN], &[BLUE, WHITE]]);
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();

        terminal
            .draw(|frame| modal(frame, "someone-3.jpg", &pixels, true))
            .unwrap();
        let screen: String = (0..12)
            .map(|y| tui::row_text(&terminal, y) + "\n")
            .collect();
        assert!(screen.contains("someone-3.jpg · 2x2"), "{screen}");
        assert!(screen.contains("any key closes"), "{screen}");
        assert_eq!(screen.matches('▀').count(), 2, "{screen}");
    }

    #[test]
    fn a_terminal_that_does_not_say_truecolor_gets_a_note_and_no_picture() {
        assert_eq!(refusal(true, true, true, Some(Kind::Photo)), None);
        assert_eq!(refusal(true, true, true, None), None);
        let video = refusal(true, true, true, Some(Kind::Video)).unwrap();
        assert!(video.contains("video"), "{video}");
        let plain = refusal(true, false, true, Some(Kind::Photo)).unwrap();
        assert!(plain.contains("colors"), "{plain}");
        let few = refusal(true, true, false, Some(Kind::Photo)).unwrap();
        assert!(few.contains("24-bit"), "{few}");
    }

    #[test]
    fn without_the_feature_p_does_nothing() {
        assert_eq!(refusal(false, true, true, Some(Kind::Photo)), Some(""));
        assert_eq!(refusal(false, false, false, Some(Kind::Video)), Some(""));
        let keys = [help::MOVE, crate::ui::stories::SAVE_KEY, help::QUIT];
        let shown = with_key(&keys);
        if AVAILABLE {
            assert_eq!(shown.len(), 4);
            assert_eq!(shown[2].keys, "p", "after the key that saves");
        } else {
            assert_eq!(shown.len(), 3);
            assert!(shown.iter().all(|key| key.keys != "p"));
            assert_eq!(decode(b"\xff\xd8\xff"), Err(String::new()));
        }
        assert_eq!(action_of(KEY.press), Action::Preview);
    }

    #[cfg(feature = "preview")]
    fn gray_jpeg() -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend([0xff, 0xdb, 0x00, 0x43, 0x00]);
        jpeg.extend([1u8; 64]);
        jpeg.extend([
            0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00,
        ]);
        for class in [0x00, 0x10] {
            jpeg.extend([0xff, 0xc4, 0x00, 0x14, class, 0x01]);
            jpeg.extend([0u8; 15]);
            jpeg.push(0x00);
        }
        jpeg.extend([0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00]);
        jpeg.extend([0x3f, 0xff, 0xd9]);
        jpeg
    }

    #[cfg(feature = "preview")]
    #[test]
    fn a_jpeg_is_decoded_to_its_pixels() {
        let pixels = decode(&gray_jpeg()).unwrap();
        assert_eq!((pixels.width, pixels.height), (8, 8));
        assert_eq!(pixels.rgb.len(), 8 * 8 * 3);
        assert_eq!(pixels.at(0, 0), (128, 128, 128));
        assert_eq!(pixels.at(7, 7), (128, 128, 128));
    }

    #[cfg(feature = "preview")]
    #[test]
    fn a_file_that_is_no_jpeg_is_said_not_drawn() {
        let png = decode(b"\x89PNG\r\n\x1a\n").unwrap_err();
        assert!(
            png.contains("Only a JPEG") && png.contains("a PNG"),
            "{png}"
        );
        let webp = decode(b"RIFF\0\0\0\0WEBPVP8 ").unwrap_err();
        assert!(webp.contains("a WebP"), "{webp}");
        let mut mp4 = vec![0, 0, 0, 0x18];
        mp4.extend_from_slice(b"ftypmp42");
        assert!(decode(&mp4).unwrap_err().contains("a video"));
        assert!(decode(b"").unwrap_err().contains("something else"));
        let cut = decode(&gray_jpeg()[..40]).unwrap_err();
        assert!(cut.starts_with("Could not decode"), "{cut}");
    }

    #[cfg(feature = "preview")]
    #[test]
    fn a_picture_past_the_bounds_is_refused_before_it_is_decoded() {
        let mut huge = vec![0xff, 0xd8, 0xff];
        huge.resize(MAX_BYTES + 1, 0);
        let said = decode(&huge).unwrap_err();
        assert!(said.starts_with("Too large"), "{said}");

        let mut wide = gray_jpeg();
        let frame = wide
            .windows(2)
            .position(|pair| pair == [0xff, 0xc0])
            .unwrap();
        wide[frame + 5..frame + 9].copy_from_slice(&[0x13, 0x88, 0x13, 0x88]);
        let said = decode(&wide).unwrap_err();
        assert!(said.starts_with("Could not decode"), "{said}");
        assert!(said.contains("5000"), "{said}");
    }

    #[test]
    fn moving_the_selection_fetches_nothing_until_it_rests() {
        let mut gallery = Gallery::new();
        let start = Instant::now();
        assert_eq!(gallery.rest_left(start), None, "nothing is wanted");

        gallery.want_at(Some("a"), start);
        assert_eq!(gallery.rest_left(start), Some(REST));
        let later = start + REST / 2;
        assert_eq!(gallery.rest_left(later), Some(REST / 2));
        gallery.want_at(Some("a"), later);
        assert_eq!(gallery.rest_left(later), Some(REST / 2));

        gallery.want_at(Some("b"), later);
        assert_eq!(gallery.rest_left(later), Some(REST), "it starts over");
        assert_eq!(gallery.rest_left(later + REST), Some(Duration::ZERO));
        assert_eq!(gallery.rest_left(later + REST * 3), Some(Duration::ZERO));

        gallery.want_at(None, later);
        assert_eq!(gallery.rest_left(later + REST), None);
    }

    #[test]
    fn moving_on_drops_the_picture_in_flight() {
        let mut gallery = Gallery::new();
        let now = Instant::now();
        gallery.want_at(Some("a"), now);
        gallery.fetching = Some(("a".to_string(), Box::pin(async { None })));
        assert_eq!(gallery.rest_left(now + REST), None, "it is on its way");
        gallery.want_at(Some("a"), now);
        assert!(gallery.fetching.is_some());
        gallery.want_at(Some("b"), now);
        assert!(gallery.fetching.is_none());
    }

    #[test]
    fn a_picture_is_fetched_once_and_the_oldest_are_let_go() {
        let mut gallery = Gallery::new();
        let now = Instant::now();
        gallery.keep("gone".to_string(), None);
        assert!(gallery.get("gone").is_none());
        gallery.want_at(Some("gone"), now);
        assert_eq!(
            gallery.rest_left(now + REST),
            None,
            "an address that failed is not asked for again"
        );

        for n in 0..KEPT {
            gallery.keep(format!("picture {n}"), None);
        }
        assert_eq!(gallery.kept.len(), KEPT);
        assert!(!gallery.kept.contains_key("gone"), "the oldest went");
        assert!(gallery.kept.contains_key("picture 0"));
        gallery.keep("picture 0".to_string(), None);
        assert_eq!(gallery.order.len(), KEPT);
    }

    #[test]
    fn a_small_picture_takes_the_middle_of_its_place() {
        let picture = Pixels::plain(320, 400, (1, 2, 3));
        assert_eq!(picture.rows_in(40, 10), 10);
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        let mut taken = Rect::default();
        terminal
            .draw(|frame| taken = picture.draw_in(frame, Rect::new(0, 1, 40, 10)))
            .unwrap();
        assert_eq!(taken, Rect::new(12, 1, 16, 10));
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(12, 1)].symbol(), "▀");
        assert_eq!(buffer[(12, 1)].fg, Color::Rgb(1, 2, 3));
        assert_eq!(buffer[(11, 1)].symbol(), " ");
        assert_eq!(buffer[(12, 0)].symbol(), " ");
        terminal
            .draw(|frame| taken = picture.draw_in(frame, Rect::new(0, 0, 0, 5)))
            .unwrap();
        assert_eq!((taken.width, taken.height), (0, 0));
    }
}
