//! The invented stories tray and home feed a test build answers with: the
//! scripted backend's, and the engine backend's when told `--feed-fixtures`,
//! so the harness pictures Home's feed before the engine reads one. **Every
//! account, caption and count is made up**, and every picture is a gradient
//! drawn here ([`draw`]).
//!
//! The moments are around [`AT`], the one the harness fixes its clock to, so
//! "2 h" stays "2 h" in every picture.

use std::path::{Path, PathBuf};

use snob_core::{Epoch, Pk};

use super::{FeedPost, Tray, TrayEntry};
use crate::backend::{Tile, TileKind};
use crate::state::flow::Named;

/// The moment the invented feed is told against (`scenarios::FIXED_NOW`).
pub const AT: i64 = 1_790_010_000;

/// How many pages the feed has, and how many posts each.
pub const PAGES: u32 = 3;
pub const PER_PAGE: usize = 4;

/// The accounts of the tray, in its order: the first four have stories not
/// seen yet.
const TRAY: [(u64, &str, bool, i64); 7] = [
    (9101, "user1", false, 1_800),
    (9102, "user2", false, 3_600),
    (9103, "user3", false, 5_400),
    (9104, "user4", false, 9_000),
    (9105, "user5", true, 14_400),
    (9106, "user6", true, 30_000),
    (9107, "user7", true, 60_000),
];

/// The posts of the feed, newest first: owner, kind, size, caption, likes,
/// comments, liked, how long ago.
#[allow(clippy::type_complexity)]
const POSTS: [(
    usize,
    TileKind,
    (u32, u32),
    &str,
    Option<u64>,
    u64,
    bool,
    i64,
); 12] = [
    (
        2,
        TileKind::Photo,
        (1080, 1350),
        "Night drive, again.",
        Some(1_208),
        48,
        false,
        7_200,
    ),
    (
        0,
        TileKind::Carousel(3),
        (1080, 1080),
        "Weekend in the hills.",
        Some(342),
        12,
        true,
        18_000,
    ),
    (
        4,
        TileKind::Video,
        (1080, 1350),
        "First snow on the street.",
        Some(96),
        4,
        false,
        28_000,
    ),
    (
        1,
        TileKind::Photo,
        (1080, 566),
        "The long table.",
        None,
        9,
        false,
        40_000,
    ),
    (
        3,
        TileKind::Reel,
        (1080, 1920),
        "Ten seconds of rain.",
        Some(5_310),
        201,
        false,
        52_000,
    ),
    (
        5,
        TileKind::Photo,
        (1080, 1350),
        "Fresh paint.",
        Some(77),
        3,
        false,
        70_000,
    ),
    (
        6,
        TileKind::Carousel(5),
        (1080, 1350),
        "Five rooms, one light.",
        Some(2_045),
        88,
        false,
        90_000,
    ),
    (
        2,
        TileKind::Photo,
        (1080, 1080),
        "Same corner, new season.",
        Some(611),
        20,
        true,
        120_000,
    ),
    (
        0,
        TileKind::Video,
        (1080, 1350),
        "Tide coming in.",
        Some(158),
        7,
        false,
        150_000,
    ),
    (
        1,
        TileKind::Photo,
        (1080, 1350),
        "Bread, finally.",
        Some(39),
        2,
        false,
        200_000,
    ),
    (
        3,
        TileKind::Photo,
        (1080, 1080),
        "Out of the window.",
        Some(902),
        31,
        false,
        260_000,
    ),
    (
        4,
        TileKind::Carousel(2),
        (1080, 1350),
        "Two of everything.",
        Some(264),
        15,
        false,
        320_000,
    ),
];

fn named(pk: u64, username: &str) -> Named {
    Named {
        pk: Pk::new(pk),
        username: Some(username.to_string()),
    }
}

fn account_picture(dir: Option<&Path>, pk: u64) -> Option<PathBuf> {
    dir.map(|dir| dir.join(format!("account-{pk}.png")))
}

fn post_picture(dir: Option<&Path>, code: &str) -> Option<PathBuf> {
    dir.map(|dir| dir.join(format!("post-{code}.png")))
}

/// The tray, its pictures in `dir` when one was drawn ([`draw`]).
pub fn tray(dir: Option<&Path>) -> Tray {
    Tray {
        entries: TRAY
            .iter()
            .map(|(pk, username, seen, ago)| TrayEntry {
                owner: named(*pk, username),
                picture: account_picture(dir, *pk),
                picture_at: None,
                seen: *seen,
                latest_at: Some(Epoch::new(AT - ago)),
            })
            .collect(),
    }
}

/// The code of the `n`th post of the feed.
pub fn code(n: usize) -> String {
    format!("FeedPost{n:02}")
}

/// The posts of page `page` of the feed, the first being 1, and whether one
/// follows it.
pub fn page(page: u32, dir: Option<&Path>) -> (Vec<FeedPost>, bool) {
    let from = (page.max(1) as usize - 1) * PER_PAGE;
    let posts = POSTS
        .iter()
        .enumerate()
        .skip(from)
        .take(PER_PAGE)
        .map(
            |(n, (owner, kind, size, caption, likes, comments, liked, ago))| {
                let (pk, username, ..) = TRAY[*owner];
                let code = code(n);
                FeedPost {
                    tile: Tile {
                        thumb: post_picture(dir, &code),
                        code,
                        kind: *kind,
                        caption: Some((*caption).to_string()),
                        owner: Some(username.to_string()),
                        taken_at: Some(Epoch::new(AT - ago)),
                        likes: *likes,
                        comments: Some(*comments),
                        plays: None,
                        pinned: false,
                        ai_label: None,
                    },
                    owner: named(pk, username),
                    owner_picture: account_picture(dir, pk),
                    size: Some(*size),
                    liked: Some(*liked),
                    likes_hidden: likes.is_none(),
                }
            },
        )
        .collect();
    (posts, page < PAGES)
}

/// Draws every picture the invented feed names into `dir`: a soft gradient of
/// colors of its own for each account and each post.
pub fn draw(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (pk, ..) in TRAY {
        gradient(pk, (160, 160), &dir.join(format!("account-{pk}.png")))?;
    }
    for (n, (_, _, size, ..)) in POSTS.iter().enumerate() {
        let fit = 720.0 / size.0 as f32;
        let shape = (720, ((size.1 as f32 * fit).round() as u32).max(1));
        gradient(
            n as u64 + 17,
            shape,
            &dir.join(format!("post-{}.png", code(n))),
        )?;
    }
    Ok(())
}

/// A diagonal blend of two colors chosen by `seed`, `size` wide and tall.
fn gradient(seed: u64, size: (u32, u32), to: &Path) -> std::io::Result<()> {
    const COLORS: [[f32; 3]; 8] = [
        [246., 160., 90.],
        [226., 84., 122.],
        [74., 163., 232.],
        [63., 193., 176.],
        [122., 139., 234.],
        [208., 111., 157.],
        [70., 196., 154.],
        [42., 59., 92.],
    ];
    let from = COLORS[(seed % 8) as usize];
    let to_color = COLORS[((seed * 3 + 1) % 8) as usize];
    let (wide, tall) = (size.0.max(1), size.1.max(1));
    let picture = image::RgbImage::from_fn(wide, tall, |x, y| {
        let along = (x as f32 / wide as f32 + y as f32 / tall as f32) / 2.0;
        image::Rgb([0, 1, 2].map(|at| (from[at] + (to_color[at] - from[at]) * along) as u8))
    });
    // The tray and the feed draw at once: each picture is written aside and
    // moved in whole, so neither the other draw nor the app reads half of one.
    static DRAWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if to.exists() {
        return Ok(());
    }
    let n = DRAWN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let aside = to.with_extension(format!("{n}.part"));
    picture
        .save_with_format(&aside, image::ImageFormat::Png)
        .map_err(std::io::Error::other)?;
    match std::fs::rename(&aside, to) {
        Err(_) if to.exists() => std::fs::remove_file(&aside),
        moved => moved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_has_its_pages_and_the_tray_its_unseen_first() {
        let (first, more) = page(1, None);
        assert_eq!(first.len(), PER_PAGE);
        assert!(more);
        let (last, more) = page(PAGES, None);
        assert_eq!(last.len(), PER_PAGE);
        assert!(!more);
        let tray = tray(None);
        assert!(tray.entries.iter().take(4).all(|entry| !entry.seen));
        assert!(tray.entries.iter().skip(4).all(|entry| entry.seen));
    }
}
