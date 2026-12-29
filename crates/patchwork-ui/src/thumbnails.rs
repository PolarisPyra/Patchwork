//! Pictures decoded at the size they are drawn at, not the size of their file.
//!
//! A screenshot or wallpaper decoded whole holds width × height × 4 bytes for as long as it is
//! drawn, though it shows as a small tile or behind a window: a 2346 × 1260 screenshot is 11.8 MB
//! for a 260 px tile. [`thumbnail`] decodes a picture off the main thread to cover the box it is
//! drawn in at the window's scale, and the app keeps what it decoded in one cache bounded by
//! [`BUDGET_BYTES`], dropping the least recently drawn first.
//!
//! Decoding holds the whole picture until it is shrunk, so pictures are decoded one at a time:
//! a chat showing several screenshots would otherwise hold all of them whole at once, and the
//! allocator keeps that peak long after the shrunk copies are all that is left.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, EntityId, Global, ImageCacheError, ImageSource, RenderImage, Task, Window};

/// How many bytes of decoded pictures the app keeps; past it, the least recently drawn go.
/// It holds a 2560 × 1440 backdrop (14.7 MB) beside a screen of tiles.
const BUDGET_BYTES: usize = 24 * 1024 * 1024;

/// A window's box is rounded up to a multiple of this many pixels, so resizing the window does
/// not decode its backdrop again at every step of the drag.
const WINDOW_STEP: u32 = 256;

/// The box a picture is drawn in, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// A box of this size.
    Box {
        /// The box's width.
        width: f32,
        /// The box's height.
        height: f32,
    },
    /// The window, for a picture laid behind it.
    Window,
}

/// The picture's width and height as it is drawn, after applying its EXIF orientation.
///
/// # Errors
///
/// Returns an error if `path` is not a plain file, cannot be read, or is in a format this does not
/// decode.
pub fn dimensions(path: &Path) -> Result<(u32, u32), ImageCacheError> {
    let io = |e: std::io::Error| ImageCacheError::Io(Arc::new(e));
    let image_error = |e: image::ImageError| ImageCacheError::Other(Arc::new(e.into()));
    // Opening a named pipe can block forever, so only a plain file is read.
    if !fs::metadata(path).map_err(io)?.is_file() {
        return Err(ImageCacheError::Asset("not a file".into()));
    }
    let file = fs::File::open(path).map_err(io)?;
    let mut decoder = image::ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(io)?
        .into_decoder()
        .map_err(image_error)?;
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    let orientation = image::ImageDecoder::orientation(&mut decoder).map_err(image_error)?;
    Ok(match orientation {
        image::metadata::Orientation::Rotate90
        | image::metadata::Orientation::Rotate270
        | image::metadata::Orientation::Rotate90FlipH
        | image::metadata::Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    })
}

/// The picture at `path`, decoded to cover `fit` at the window's scale and never enlarged.
///
/// A picture that cannot be read, or is in a format this does not decode, such as an SVG, fails
/// to load, so the `img` shows its fallback. An animation shows its first frame.
pub fn thumbnail(path: impl Into<PathBuf>, fit: Fit) -> ImageSource {
    let path: Arc<Path> = Arc::from(path.into());
    ImageSource::Custom(Arc::new(move |window, cx| {
        let scale = window.scale_factor();
        let (width, height) = match fit {
            Fit::Box { width, height } => (width, height),
            Fit::Window => {
                let size = window.viewport_size();
                (size.width.as_f32(), size.height.as_f32())
            }
        };
        let device = |logical: f32| (logical * scale).ceil().max(1.) as u32;
        let (mut width, mut height) = (device(width), device(height));
        if fit == Fit::Window {
            width = width.div_ceil(WINDOW_STEP) * WINDOW_STEP;
            height = height.div_ceil(WINDOW_STEP) * WINDOW_STEP;
        }
        let key = Key {
            path: Arc::clone(&path),
            width,
            height,
        };
        load(&key, window, cx)
    }))
}

/// A picture at one size.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    path: Arc<Path>,
    width: u32,
    height: u32,
}

type Decoded = Result<Arc<RenderImage>, ImageCacheError>;

enum State {
    /// Waiting for its turn to be decoded, or being decoded once `task` is set; the views
    /// drawing it are told when it is done.
    Loading {
        task: Option<Task<()>>,
        views: Vec<EntityId>,
    },
    Done(Decoded),
}

struct Item {
    state: State,
    /// When it was last drawn, by [`Thumbnails::clock`].
    used: u64,
}

/// Every picture decoded by [`thumbnail`], by path and size.
#[derive(Default)]
struct Thumbnails {
    items: HashMap<Key, Item>,
    /// The bytes the decoded pictures hold.
    bytes: usize,
    /// Counts each draw, to find the least recently drawn picture.
    clock: u64,
    /// The pictures waiting to be decoded, in the order they were first drawn.
    queue: VecDeque<Key>,
    /// Whether a picture is being decoded.
    decoding: bool,
}

impl Global for Thumbnails {}

/// The picture for `key`, or `None` while it is decoded; the view drawing it is drawn again
/// once it is.
fn load(key: &Key, window: &mut Window, cx: &mut App) -> Option<Decoded> {
    let view = window.current_view();
    if !cx.default_global::<Thumbnails>().items.contains_key(key) {
        let state = State::Loading {
            task: None,
            views: Vec::new(),
        };
        let cache = cx.global_mut::<Thumbnails>();
        cache.items.insert(key.clone(), Item { state, used: 0 });
        cache.queue.push_back(key.clone());
        decode_next(cx);
    }
    let cache = cx.global_mut::<Thumbnails>();
    cache.clock += 1;
    let item = cache.items.get_mut(key)?;
    item.used = cache.clock;
    match &mut item.state {
        State::Loading { views, .. } => {
            if !views.contains(&view) {
                views.push(view);
            }
            None
        }
        State::Done(decoded) => Some(decoded.clone()),
    }
}

/// Starts decoding the next picture in the queue, unless one is being decoded.
fn decode_next(cx: &mut App) {
    let cache = cx.global_mut::<Thumbnails>();
    if cache.decoding {
        return;
    }
    let Some(key) = cache.queue.pop_front() else {
        return;
    };
    cache.decoding = true;
    let task = cx.spawn({
        let key = key.clone();
        async move |cx| {
            let decoding = key.clone();
            let decoded = cx
                .background_executor()
                .spawn(async move { decode(&decoding) })
                .await;
            cx.update(|cx| {
                cx.global_mut::<Thumbnails>().decoding = false;
                finish(&key, decoded, cx);
                decode_next(cx);
            });
        }
    });
    if let Some(Item {
        state: State::Loading { task: slot, .. },
        ..
    }) = cx.global_mut::<Thumbnails>().items.get_mut(&key)
    {
        *slot = Some(task);
    } else {
        task.detach();
    }
}

/// Keeps the picture decoded for `key`, tells the views waiting on it, and drops the least
/// recently drawn pictures past the budget.
fn finish(key: &Key, decoded: Decoded, cx: &mut App) {
    let cache = cx.global_mut::<Thumbnails>();
    let Some(item) = cache.items.get_mut(key) else {
        return;
    };
    if let Ok(image) = &decoded {
        cache.bytes += image.as_bytes(0).map_or(0, <[u8]>::len);
    }
    let views = match std::mem::replace(&mut item.state, State::Done(decoded)) {
        State::Loading { views, .. } => views,
        State::Done(_) => Vec::new(),
    };
    let mut dropped = Vec::new();
    while cache.bytes > BUDGET_BYTES {
        let oldest = cache
            .items
            .iter()
            .filter(|(k, item)| *k != key && matches!(item.state, State::Done(_)))
            .min_by_key(|(_, item)| item.used)
            .map(|(k, _)| k.clone());
        let Some(oldest) = oldest else {
            break;
        };
        if let Some(Item {
            state: State::Done(Ok(image)),
            ..
        }) = cache.items.remove(&oldest)
        {
            cache.bytes = cache
                .bytes
                .saturating_sub(image.as_bytes(0).map_or(0, <[u8]>::len));
            dropped.push(image);
        }
    }
    for image in dropped {
        cx.drop_image(image, None);
    }
    for view in views {
        cx.notify(view);
    }
}

/// Decodes the picture for `key`, shrunk to cover its box when it is larger.
fn decode(key: &Key) -> Decoded {
    let io = |e: std::io::Error| ImageCacheError::Io(Arc::new(e));
    let image_error = |e: image::ImageError| ImageCacheError::Other(Arc::new(e.into()));
    // Opening a named pipe can block forever, so only a plain file is read.
    if !fs::metadata(&key.path).map_err(io)?.is_file() {
        return Err(ImageCacheError::Asset("not a file".into()));
    }
    let file = fs::File::open(&key.path).map_err(io)?;
    let mut decoder = image::ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(io)?
        .into_decoder()
        .map_err(image_error)?;
    let orientation = image::ImageDecoder::orientation(&mut decoder).map_err(image_error)?;
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(image_error)?;
    image.apply_orientation(orientation);
    let (width, height) = (image.width().max(1), image.height().max(1));
    let scale = (key.width as f32 / width as f32).max(key.height as f32 / height as f32);
    if scale < 1. {
        let shrink = |side: u32| ((side as f32 * scale).round() as u32).max(1);
        image = image.thumbnail_exact(shrink(width), shrink(height));
    }
    let mut data = image.into_rgba8();
    // The renderer takes BGRA.
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(data)])))
}
