use snob_engine::platform::system::sync;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use base64::Engine;
use ratatui::layout::Rect;
use ratatui::style::Color;

use crate::ui::preview::Pixels;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Blocks,
    Sixel,
    Kitty,
    Iterm,
}

fn protocol_of(var: impl Fn(&str) -> Option<String>) -> Protocol {
    if let Some(asked) = var("SNOB_IMAGES") {
        return match asked.to_ascii_lowercase().as_str() {
            "kitty" => Protocol::Kitty,
            "iterm" => Protocol::Iterm,
            "sixel" => Protocol::Sixel,
            _ => Protocol::Blocks,
        };
    }
    if var("TMUX").is_some() || var("STY").is_some() {
        return Protocol::Blocks;
    }
    let program = var("TERM_PROGRAM").unwrap_or_default();
    let term = var("TERM").unwrap_or_default();
    let is = |name: &str| program.eq_ignore_ascii_case(name);
    if var("KITTY_WINDOW_ID").is_some() || term == "xterm-kitty" || is("ghostty") {
        Protocol::Kitty
    } else if is("iTerm.app") || is("WezTerm") {
        Protocol::Iterm
    } else if var("WT_SESSION").is_some() || term.starts_with("foot") {
        Protocol::Sixel
    } else {
        Protocol::Blocks
    }
}

pub fn protocol() -> Protocol {
    if cfg!(test) {
        return Protocol::Blocks;
    }
    static HERE: OnceLock<Protocol> = OnceLock::new();
    *HERE.get_or_init(|| protocol_of(|name| std::env::var(name).ok()))
}

const CELL: (usize, usize) = (10, 20);

fn cell_pixels() -> (usize, usize) {
    static CELLS: OnceLock<(usize, usize)> = OnceLock::new();
    *CELLS.get_or_init(|| {
        if std::env::var_os("WT_SESSION").is_some() {
            return CELL;
        }
        match crossterm::terminal::window_size() {
            Ok(size) if size.width > 0 && size.height > 0 && size.columns > 0 && size.rows > 0 => (
                usize::from(size.width / size.columns).max(1),
                usize::from(size.height / size.rows).max(1),
            ),
            _ => CELL,
        }
    })
}

#[derive(Debug, Clone)]
pub struct Placement {
    area: Rect,
    picture: Pixels,
}

impl Placement {
    fn key(&self) -> (Rect, u64) {
        (self.area, self.picture.id())
    }
}

static PLACED: Mutex<Vec<Placement>> = Mutex::new(Vec::new());

fn placed() -> std::sync::MutexGuard<'static, Vec<Placement>> {
    sync::lock(&PLACED)
}

pub fn place(area: Rect, picture: &Pixels) {
    if area.width > 0 && area.height > 0 {
        placed().push(Placement {
            area,
            picture: picture.clone(),
        });
    }
}

pub fn hide() {
    placed().clear();
}

pub fn under(picture: &Pixels) -> Color {
    let [red, green, blue, ..] = picture.id().to_le_bytes();
    Color::Rgb(red, green, blue)
}

const ENCODED: usize = 6;

const SENT: usize = 32;

pub struct Painter {
    protocol: Protocol,
    shown: Vec<(Rect, u64)>,
    encoded: VecDeque<((u64, u16, u16), Vec<u8>)>,
    sent: Vec<u32>,
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

impl Painter {
    pub fn new() -> Self {
        Self::speaking(protocol())
    }

    fn speaking(protocol: Protocol) -> Self {
        Self {
            protocol,
            shown: Vec::new(),
            encoded: VecDeque::new(),
            sent: Vec::new(),
        }
    }

    pub fn after_frame(&mut self, wrote: bool, out: &mut Vec<u8>) {
        if self.protocol == Protocol::Blocks {
            return;
        }
        let placed = std::mem::take(&mut *placed());
        self.paint(&placed, wrote, out);
    }

    fn paint(&mut self, placed: &[Placement], wrote: bool, out: &mut Vec<u8>) {
        let keys: Vec<(Rect, u64)> = placed.iter().map(Placement::key).collect();
        let same = keys == self.shown;
        match self.protocol {
            Protocol::Blocks => {}
            Protocol::Kitty if same => {}
            Protocol::Kitty => {
                out.extend_from_slice(b"\x1b7\x1b_Ga=d,d=a,q=2\x1b\\");
                if self.sent.len() > SENT {
                    out.extend_from_slice(KITTY_FORGET);
                    self.sent.clear();
                }
                for placement in placed {
                    let number = kitty_number(&placement.picture);
                    move_to(placement.area, out);
                    if !self.sent.contains(&number) {
                        kitty_send(&placement.picture, placement.area, number, out);
                        self.sent.push(number);
                        KITTY_HOLDS.store(true, Ordering::Relaxed);
                    }
                    out.extend_from_slice(
                        format!(
                            "\x1b_Ga=p,i={number},c={},r={},C=1,q=2\x1b\\",
                            placement.area.width, placement.area.height
                        )
                        .as_bytes(),
                    );
                }
                out.extend_from_slice(b"\x1b8");
            }
            Protocol::Sixel | Protocol::Iterm if same && !wrote => {}
            Protocol::Sixel | Protocol::Iterm => {
                if !placed.is_empty() {
                    out.extend_from_slice(b"\x1b7");
                    for placement in placed {
                        move_to(placement.area, out);
                        out.extend_from_slice(self.encoded(placement));
                    }
                    out.extend_from_slice(b"\x1b8");
                }
            }
        }
        self.shown = keys;
    }

    pub fn after_anything_else(&mut self, out: &mut Vec<u8>) {
        if self.protocol == Protocol::Kitty && !(self.shown.is_empty() && self.sent.is_empty()) {
            out.extend_from_slice(KITTY_FORGET);
            self.sent.clear();
            KITTY_HOLDS.store(false, Ordering::Relaxed);
        }
        self.shown.clear();
    }

    fn encoded(&mut self, placement: &Placement) -> &[u8] {
        let Rect { width, height, .. } = placement.area;
        let key = (placement.picture.id(), width, height);
        if let Some(at) = self.encoded.iter().position(|(kept, _)| *kept == key) {
            return &self.encoded[at].1;
        }
        let bytes = match self.protocol {
            Protocol::Sixel => {
                let (across, down) = cell_pixels();
                sixel(
                    &placement
                        .picture
                        .sized(usize::from(width) * across, usize::from(height) * down),
                )
            }
            _ => iterm(
                &for_cells(&placement.picture, placement.area),
                placement.area,
            ),
        };
        if self.encoded.len() >= ENCODED {
            self.encoded.pop_front();
        }
        self.encoded.push_back((key, bytes));
        &self.encoded[self.encoded.len() - 1].1
    }
}

pub const KITTY_FORGET: &[u8] = b"\x1b_Ga=d,d=A,q=2\x1b\\";

static KITTY_HOLDS: AtomicBool = AtomicBool::new(false);

pub fn on_the_way_out() -> Option<&'static [u8]> {
    KITTY_HOLDS
        .swap(false, Ordering::Relaxed)
        .then_some(KITTY_FORGET)
}

fn move_to(area: Rect, out: &mut Vec<u8>) {
    out.extend_from_slice(format!("\x1b[{};{}H", area.y + 1, area.x + 1).as_bytes());
}

fn for_cells(picture: &Pixels, area: Rect) -> Pixels {
    let width = (usize::from(area.width) * CELL.0 * 2).min(picture.width());
    let height = (usize::from(area.height) * CELL.1 * 2).min(picture.height());
    picture.sized(width, height)
}

fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn kitty_number(picture: &Pixels) -> u32 {
    ((picture.id() >> 32) as u32 ^ picture.id() as u32).max(1)
}

fn kitty_send(picture: &Pixels, area: Rect, number: u32, out: &mut Vec<u8>) {
    let picture = for_cells(picture, area);
    let data = base64(picture.rgb());
    let mut chunks = data.as_bytes().chunks(4096).peekable();
    let mut first = true;
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        if first {
            out.extend_from_slice(
                format!(
                    "\x1b_Ga=t,f=24,s={},v={},i={number},q=2,m={more};",
                    picture.width(),
                    picture.height()
                )
                .as_bytes(),
            );
            first = false;
        } else {
            out.extend_from_slice(format!("\x1b_Gm={more};").as_bytes());
        }
        out.extend_from_slice(chunk);
        out.extend_from_slice(b"\x1b\\");
    }
}

fn iterm(picture: &Pixels, area: Rect) -> Vec<u8> {
    let file = bmp(picture);
    let mut out = format!(
        "\x1b]1337;File=inline=1;size={};width={};height={};preserveAspectRatio=0:",
        file.len(),
        area.width,
        area.height
    )
    .into_bytes();
    out.extend_from_slice(base64(&file).as_bytes());
    out.push(0x07);
    out
}

fn bmp(picture: &Pixels) -> Vec<u8> {
    let (width, height) = (picture.width(), picture.height());
    let row = (width * 3).div_ceil(4) * 4;
    let size = 54 + row * height;
    let mut file = Vec::with_capacity(size);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&(size as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&54u32.to_le_bytes());
    file.extend_from_slice(&40u32.to_le_bytes());
    file.extend_from_slice(&(width as i32).to_le_bytes());
    file.extend_from_slice(&(height as i32).to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&24u16.to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&((row * height) as u32).to_le_bytes());
    file.extend_from_slice(&2835u32.to_le_bytes());
    file.extend_from_slice(&2835u32.to_le_bytes());
    file.extend_from_slice(&[0; 8]);
    for y in (0..height).rev() {
        let line = &picture.rgb()[y * width * 3..(y + 1) * width * 3];
        for pixel in line.as_chunks::<3>().0 {
            file.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
        file.resize(file.len() + row - width * 3, 0);
    }
    file
}

const COLORS: usize = 255;

fn quantized(picture: &Pixels) -> (Vec<[u8; 3]>, Vec<u8>) {
    let rgb = picture.rgb();
    let bin = |red: u8, green: u8, blue: u8| {
        (usize::from(red >> 3) << 10) | (usize::from(green >> 3) << 5) | usize::from(blue >> 3)
    };
    let mut counts = vec![0u32; 1 << 15];
    let mut sums = vec![[0u64; 3]; 1 << 15];
    for pixel in rgb.as_chunks::<3>().0 {
        let at = bin(pixel[0], pixel[1], pixel[2]);
        counts[at] += 1;
        for channel in 0..3 {
            sums[at][channel] += u64::from(pixel[channel]);
        }
    }
    let channels = |at: usize| [(at >> 10) & 31, (at >> 5) & 31, at & 31];
    let mut boxes: Vec<Vec<usize>> = vec![(0..1 << 15).filter(|at| counts[*at] > 0).collect()];
    while boxes.len() < COLORS {
        let spread = |colors: &Vec<usize>| {
            (0..3)
                .map(|channel| {
                    let values = colors.iter().map(|at| channels(*at)[channel]);
                    let (low, high) = values.fold((31, 0), |(low, high), value| {
                        (low.min(value), high.max(value))
                    });
                    (high.saturating_sub(low), channel)
                })
                .max()
                .unwrap_or((0, 0))
        };
        let Some((at, (_, channel))) = boxes
            .iter()
            .enumerate()
            .filter(|(_, colors)| colors.len() > 1)
            .map(|(at, colors)| (at, spread(colors)))
            .max_by_key(|(_, (wide, _))| *wide)
        else {
            break;
        };
        let mut colors = std::mem::take(&mut boxes[at]);
        colors.sort_unstable_by_key(|color| channels(*color)[channel]);
        let half = colors
            .iter()
            .map(|color| u64::from(counts[*color]))
            .sum::<u64>()
            / 2;
        let mut seen = 0u64;
        let cut = colors
            .iter()
            .position(|color| {
                seen += u64::from(counts[*color]);
                seen > half
            })
            .unwrap_or(0)
            .clamp(1, colors.len() - 1);
        let upper = colors.split_off(cut);
        boxes[at] = colors;
        boxes.push(upper);
    }
    let palette: Vec<[u8; 3]> = boxes
        .iter()
        .map(|colors| {
            let mut sum = [0u64; 3];
            let mut pixels = 0u64;
            for color in colors {
                for channel in 0..3 {
                    sum[channel] += sums[*color][channel];
                }
                pixels += u64::from(counts[*color]);
            }
            sum.map(|channel| (channel / pixels.max(1)) as u8)
        })
        .collect();

    let mut nearest = vec![u8::MAX; 1 << 15];
    let (width, height) = (picture.width(), picture.height());
    let mut pixels = Vec::with_capacity(width * height);
    let mut owed = vec![[0i32; 3]; width + 2];
    let mut owed_below = vec![[0i32; 3]; width + 2];
    for y in 0..height {
        for x in 0..width {
            let at = (y * width + x) * 3;
            let mut wanted = [0i32; 3];
            for channel in 0..3 {
                wanted[channel] =
                    (i32::from(rgb[at + channel]) + owed[x + 1][channel] / 16).clamp(0, 255);
            }
            let slot = bin(wanted[0] as u8, wanted[1] as u8, wanted[2] as u8);
            if nearest[slot] == u8::MAX {
                nearest[slot] = palette
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, color)| {
                        (0..3)
                            .map(|channel| (i32::from(color[channel]) - wanted[channel]).pow(2))
                            .sum::<i32>()
                    })
                    .map_or(0, |(index, _)| index as u8);
            }
            let chosen = nearest[slot];
            pixels.push(chosen);
            for channel in 0..3 {
                let error = wanted[channel] - i32::from(palette[usize::from(chosen)][channel]);
                owed[x + 2][channel] += error * 7;
                owed_below[x][channel] += error * 3;
                owed_below[x + 1][channel] += error * 5;
                owed_below[x + 2][channel] += error;
            }
        }
        std::mem::swap(&mut owed, &mut owed_below);
        owed_below.fill([0; 3]);
    }
    (palette, pixels)
}

fn sixel(picture: &Pixels) -> Vec<u8> {
    let (palette, pixels) = quantized(picture);
    let (width, height) = (picture.width(), picture.height());
    let mut out = format!("\x1bP9;1;0q\"1;1;{width};{height}").into_bytes();
    for (register, [red, green, blue]) in palette.iter().enumerate() {
        let percent = |value: u8| (u32::from(value) * 100 + 127) / 255;
        out.extend_from_slice(
            format!(
                "#{register};2;{};{};{}",
                percent(*red),
                percent(*green),
                percent(*blue)
            )
            .as_bytes(),
        );
    }
    let mut columns = vec![0u8; palette.len() * width];
    let mut used = vec![false; palette.len()];
    for band in 0..height.div_ceil(6) {
        columns.fill(0);
        used.fill(false);
        for row in 0..6 {
            let y = band * 6 + row;
            if y >= height {
                break;
            }
            for x in 0..width {
                let color = usize::from(pixels[y * width + x]);
                columns[color * width + x] |= 1 << row;
                used[color] = true;
            }
        }
        let mut first = true;
        for (color, _) in used.iter().enumerate().filter(|(_, used)| **used) {
            if !first {
                out.push(b'$');
            }
            first = false;
            out.extend_from_slice(format!("#{color}").as_bytes());
            let line = &columns[color * width..(color + 1) * width];
            let mut x = 0;
            while x < width {
                let run = line[x..]
                    .iter()
                    .take_while(|bits| **bits == line[x])
                    .count();
                let character = 63 + line[x];
                if run > 3 {
                    out.extend_from_slice(format!("!{run}").as_bytes());
                    out.push(character);
                } else {
                    out.extend(std::iter::repeat_n(character, run));
                }
                x += run;
            }
        }
        out.push(b'-');
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            set.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn the_protocol_is_the_one_the_terminal_is_known_to_speak() {
        let of = |set: &[(&str, &str)]| protocol_of(env(set));
        assert_eq!(of(&[]), Protocol::Blocks);
        assert_eq!(of(&[("TERM", "xterm-256color")]), Protocol::Blocks);
        assert_eq!(of(&[("TERM_PROGRAM", "Apple_Terminal")]), Protocol::Blocks);
        assert_eq!(of(&[("TERM_PROGRAM", "vscode")]), Protocol::Blocks);
        assert_eq!(of(&[("KITTY_WINDOW_ID", "1")]), Protocol::Kitty);
        assert_eq!(of(&[("TERM", "xterm-kitty")]), Protocol::Kitty);
        assert_eq!(of(&[("TERM_PROGRAM", "ghostty")]), Protocol::Kitty);
        assert_eq!(of(&[("TERM_PROGRAM", "iTerm.app")]), Protocol::Iterm);
        assert_eq!(of(&[("TERM_PROGRAM", "WezTerm")]), Protocol::Iterm);
        assert_eq!(of(&[("WT_SESSION", "0a1b")]), Protocol::Sixel);
        assert_eq!(of(&[("TERM", "foot")]), Protocol::Sixel);
        assert_eq!(
            of(&[("WT_SESSION", "0a1b"), ("TMUX", "/tmp/tmux-1/default")]),
            Protocol::Blocks
        );
        assert_eq!(
            of(&[("KITTY_WINDOW_ID", "1"), ("STY", "1.pts-0.host")]),
            Protocol::Blocks
        );
        assert_eq!(
            of(&[("WT_SESSION", "0a1b"), ("SNOB_IMAGES", "blocks")]),
            Protocol::Blocks
        );
        assert_eq!(of(&[("SNOB_IMAGES", "KITTY")]), Protocol::Kitty);
        assert_eq!(of(&[("SNOB_IMAGES", "iterm")]), Protocol::Iterm);
        assert_eq!(
            of(&[("SNOB_IMAGES", "sixel"), ("TMUX", "x")]),
            Protocol::Sixel
        );
        assert_eq!(of(&[("SNOB_IMAGES", "nonsense")]), Protocol::Blocks);
    }

    fn placement(x: u16, picture: &Pixels) -> Placement {
        Placement {
            area: Rect::new(x, 2, 4, 2),
            picture: picture.clone(),
        }
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    #[test]
    fn a_picture_in_the_cells_follows_the_frames_that_write_cells() {
        let red = Pixels::plain(8, 8, (255, 0, 0));
        let mut painter = Painter::speaking(Protocol::Sixel);
        let mut out = Vec::new();
        painter.paint(&[placement(3, &red)], true, &mut out);
        let sent = text(&out);
        assert!(sent.starts_with("\x1b7\x1b[3;4H\x1bP9;1;0q"), "{sent:?}");
        assert!(sent.ends_with("\x1b\\\x1b8"), "{sent:?}");

        out.clear();
        painter.paint(&[placement(3, &red)], false, &mut out);
        assert!(out.is_empty(), "nothing was written over it");
        painter.paint(&[placement(3, &red)], true, &mut out);
        assert_eq!(text(&out), sent, "the same bytes, kept and sent again");

        out.clear();
        painter.paint(&[], true, &mut out);
        assert!(out.is_empty(), "{:?}", text(&out));
        painter.paint(&[placement(3, &red)], false, &mut out);
        assert_eq!(text(&out), sent);
    }

    #[test]
    fn kitty_is_sent_a_picture_once_and_places_it_by_number() {
        let red = Pixels::plain(8, 8, (255, 0, 0));
        let blue = Pixels::plain(8, 8, (0, 0, 255));
        let mut painter = Painter::speaking(Protocol::Kitty);
        let mut out = Vec::new();
        painter.paint(&[placement(0, &red)], true, &mut out);
        let first = text(&out);
        let number = kitty_number(&red);
        assert!(first.contains("\x1b_Ga=d,d=a,q=2\x1b\\"), "{first:?}");
        assert!(
            first.contains(&format!("a=t,f=24,s=8,v=8,i={number},q=2,m=0;")),
            "{first:?}"
        );
        assert!(
            first.contains(&format!("a=p,i={number},c=4,r=2,C=1,q=2")),
            "{first:?}"
        );

        out.clear();
        painter.paint(&[placement(0, &red)], true, &mut out);
        assert!(out.is_empty(), "text does not erase it: {:?}", text(&out));

        painter.paint(&[placement(0, &red), placement(9, &blue)], false, &mut out);
        let second = text(&out);
        assert_eq!(second.matches("a=t,").count(), 1, "only the new one");
        assert_eq!(second.matches("a=p,").count(), 2, "{second:?}");

        out.clear();
        painter.paint(&[], false, &mut out);
        assert!(text(&out).contains("a=d,d=a"), "{:?}", text(&out));
        out.clear();
        painter.after_anything_else(&mut out);
        assert_eq!(out, KITTY_FORGET);
    }

    #[test]
    fn a_large_picture_goes_to_kitty_in_pieces() {
        let picture = Pixels::plain(64, 64, (1, 2, 3));
        let mut out = Vec::new();
        kitty_send(&picture, Rect::new(0, 0, 40, 20), 7, &mut out);
        let sent = text(&out);
        assert_eq!(sent.matches("\x1b_G").count(), 4, "{}", sent.len());
        assert_eq!(sent.matches("m=1;").count(), 3);
        assert!(sent.contains("\x1b_Gm=0;"));
        for piece in sent.split("\x1b\\").filter(|piece| !piece.is_empty()) {
            let data = piece.split_once(';').unwrap().1;
            assert!(data.len() <= 4096, "{}", data.len());
        }
    }

    #[test]
    fn an_inline_image_carries_a_bmp_of_the_picture() {
        let picture = Pixels::plain(3, 2, (10, 20, 30));
        let sent = text(&iterm(&picture, Rect::new(0, 0, 6, 3)));
        assert!(sent.starts_with("\x1b]1337;File=inline=1;size=78;width=6;height=3;"));
        assert!(sent.ends_with('\x07'));

        let file = bmp(&picture);
        assert_eq!(file.len(), 54 + 2 * 12);
        assert_eq!(&file[..2], b"BM");
        assert_eq!(file[18..22], 3i32.to_le_bytes());
        assert_eq!(file[22..26], 2i32.to_le_bytes());
        assert_eq!(file[28..30], 24u16.to_le_bytes());
        assert_eq!(&file[54..57], [30, 20, 10], "blue first");
        assert_eq!(&file[63..66], [0, 0, 0], "the padding");
    }

    #[test]
    fn a_picture_of_few_colors_keeps_its_colors() {
        let mut rgb = Vec::new();
        for y in 0..12 {
            for x in 0..12 {
                rgb.extend(if (x + y) % 2 == 0 {
                    [255u8, 0, 0]
                } else {
                    [0u8, 0, 255]
                });
            }
        }
        let picture = Pixels::plain(12, 12, (0, 0, 0)).with(rgb);
        let (palette, pixels) = quantized(&picture);
        assert_eq!(palette.len(), 2);
        assert_eq!(pixels.len(), 144);
        let color = |at: usize| palette[usize::from(pixels[at])];
        assert!(color(0)[0] >= 248 && color(0)[2] <= 7, "{:?}", color(0));
        assert!(color(1)[2] >= 248 && color(1)[0] <= 7, "{:?}", color(1));
        assert_ne!(pixels[0], pixels[1]);
        assert_eq!(pixels[0], pixels[2]);
    }

    #[test]
    fn a_picture_of_many_colors_is_drawn_in_the_registers_there_are() {
        let mut rgb = Vec::new();
        for y in 0..64u32 {
            for x in 0..64u32 {
                rgb.extend([(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8]);
            }
        }
        let picture = Pixels::plain(64, 64, (0, 0, 0)).with(rgb);
        let (palette, pixels) = quantized(&picture);
        assert_eq!(palette.len(), COLORS);
        assert!(pixels.iter().all(|pixel| usize::from(*pixel) < COLORS));
    }

    #[test]
    fn a_sixel_says_the_size_the_colors_and_the_rows() {
        let picture = Pixels::plain(5, 8, (255, 0, 0));
        let sent = text(&sixel(&picture));
        assert!(sent.starts_with("\x1bP9;1;0q\"1;1;5;8"), "{sent:?}");
        assert!(sent.ends_with("-\x1b\\"), "{sent:?}");
        let color = sent.split('#').nth(1).unwrap();
        assert!(
            color.starts_with("0;2;") && color.ends_with(";0;0"),
            "{color:?}"
        );
        assert!(sent.contains("#0!5~-"), "{sent:?}");
        assert!(sent.contains("#0!5B-"), "{sent:?}");
    }
}
