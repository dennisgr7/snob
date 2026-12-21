use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use std::time::Instant;

use gpui_kit::{App, Asset, ElementId, Img, ImgResourceLoader, RenderImage, Resource, Window, img};

use crate::state::pictures::Drawn;

thread_local! {
    static DRAWN: RefCell<Drawn> = RefCell::default();
    static SCALED: RefCell<HashMap<PathBuf, Vec<u32>>> = RefCell::default();
}

struct Scaled;

impl Asset for Scaled {
    type Source = (PathBuf, u32);
    type Output = Option<Arc<RenderImage>>;

    fn load(
        (path, at_most): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        cx.background_executor()
            .spawn(async move { decoded(&path, at_most) })
    }
}

fn decoded(file: &Path, at_most: u32) -> Option<Arc<RenderImage>> {
    let picture = image::load_from_memory(&std::fs::read(file).ok()?).ok()?;
    let picture = if at_most > 0 && picture.width().max(picture.height()) > at_most {
        picture.thumbnail(at_most, at_most)
    } else {
        picture
    };
    let mut rgba = picture.into_rgba8();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    crate::player::render_image(rgba.width(), rgba.height(), rgba.into_raw())
}

pub fn arriving(
    key: impl Into<ElementId>,
    ready: bool,
    look: &crate::ui::look::Look,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let came = window.use_keyed_state(key, cx, |_, _| ready.then_some(None::<Instant>));
    let since = came.update(cx, |came, _| {
        if ready && came.is_none() {
            *came = Some(Some(Instant::now()));
        }
        *came
    });
    match since {
        None => 0.0,
        Some(None) => 1.0,
        Some(Some(since)) => {
            let lasts = look
                .moved(crate::theme::motion::PICTURE_ARRIVES, 0.0, 1.0)
                .lasts;
            crate::ui::shell::eased(since, lasts, window)
        }
    }
}

pub fn saw(path: &Path) {
    DRAWN.with(|drawn| drawn.borrow_mut().saw(path));
}

pub fn of(path: &Path) -> Img {
    saw(path);
    img(path.to_path_buf())
}

pub fn scaled(
    path: &Path,
    at_most: u32,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    saw(path);
    SCALED.with(|scaled| {
        let mut scaled = scaled.borrow_mut();
        let sizes = scaled.entry(path.to_path_buf()).or_default();
        if !sizes.contains(&at_most) {
            sizes.push(at_most);
        }
    });
    window
        .use_asset::<Scaled>(&(path.to_path_buf(), at_most), cx)
        .flatten()
}

#[cfg(feature = "testing")]
pub fn is_decoded(path: &Path, cx: &App) -> bool {
    let resource = Resource::from(path.to_path_buf());
    if cx.has_asset::<ImgResourceLoader>(&resource) {
        return true;
    }
    SCALED.with(|scaled| {
        scaled.borrow().get(path).is_some_and(|sizes| {
            sizes
                .iter()
                .any(|&at_most| cx.has_asset::<Scaled>(&(path.to_path_buf(), at_most)))
        })
    })
}

#[cfg(not(feature = "testing"))]
pub fn waiting(_: &mut App) -> usize {
    0
}

#[cfg(feature = "testing")]
pub fn waiting(cx: &mut App) -> usize {
    let shown = DRAWN.with(|drawn| drawn.borrow().shown());
    shown.iter().filter(|path| !arrived(path, cx)).count()
}

#[cfg(feature = "testing")]
fn arrived(path: &Path, cx: &mut App) -> bool {
    let resource = Resource::from(path.to_path_buf());
    let whole = !cx.has_asset::<ImgResourceLoader>(&resource)
        || cx.fetch_asset::<ImgResourceLoader>(&resource).is_some();
    let sizes = SCALED.with(|scaled| scaled.borrow().get(path).cloned().unwrap_or_default());
    whole
        && sizes.into_iter().all(|at_most| {
            let key = (path.to_path_buf(), at_most);
            !cx.has_asset::<Scaled>(&key) || cx.fetch_asset::<Scaled>(&key).is_some()
        })
}

pub fn release(path: &Path, window: &mut Window, cx: &mut App) {
    let resource = Resource::from(path.to_path_buf());
    if let Some(Ok(image)) = window.get_asset::<ImgResourceLoader>(&resource, cx) {
        cx.drop_image(image, Some(window));
    }
    cx.remove_asset::<ImgResourceLoader>(&resource);
}

pub fn turn(cx: &mut App) {
    DRAWN.with(|drawn| drawn.borrow_mut().turn());
    cx.refresh_windows();
}

pub fn let_go(kept: impl Fn(&Path) -> bool, window: &mut Window, cx: &mut App) -> usize {
    let gone = DRAWN.with(|drawn| drawn.borrow_mut().gone());
    let mut went = 0;
    for path in gone {
        if kept(&path) {
            continue;
        }
        release(&path, window, cx);
        let sizes = SCALED.with(|scaled| scaled.borrow_mut().remove(&path));
        if let Some(sizes) = sizes {
            for at_most in sizes {
                let key = (path.clone(), at_most);
                if let Some(Some(image)) = window.get_asset::<Scaled>(&key, cx) {
                    cx.drop_image(image, Some(window));
                }
                cx.remove_asset::<Scaled>(&key);
            }
        }
        went += 1;
    }
    went
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_shrinks_large_pictures_and_leaves_small_ones_alone() {
        let dir = std::env::temp_dir().join(format!("snob-pictures-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let large = dir.join("large.png");
        let small = dir.join("small.png");
        image::RgbImage::new(600, 300)
            .save_with_format(&large, image::ImageFormat::Png)
            .unwrap();
        image::RgbImage::new(96, 96)
            .save_with_format(&small, image::ImageFormat::Png)
            .unwrap();

        let shrunk = decoded(&large, 200).unwrap();
        assert_eq!(shrunk.size(0).width.0, 200);
        assert_eq!(shrunk.size(0).height.0, 100);

        let kept = decoded(&small, 200).unwrap();
        assert_eq!(kept.size(0).width.0, 96);
        assert_eq!(kept.size(0).height.0, 96);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
