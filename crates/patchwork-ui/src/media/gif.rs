//! Off-thread animated GIF decoding powered by the `gif` crate with bounded GPU-atlas caching.
//!
//! Unlike [`crate::thumbnails::thumbnail`], which decodes only frame 0, [`animated_gif`] composites
//! every frame according to its GIF disposal method, downscales oversized frames to the requested
//! box in device pixels, and builds a multi-frame GPUI [`RenderImage`] so `img(...).id(...)`
//! animates natively while respecting window focus and Reduce Motion.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, EntityId, Global, ImageCacheError, ImageFrame, ImageSource, RenderImage, Task, Window};

/// Total decoded bytes kept across all cached animated GIFs.
const BUDGET_BYTES: usize = 32 * 1024 * 1024;
/// Per-GIF decoded byte budget so a giant recording never exhausts GPU atlas memory.
const MAX_GIF_BYTES: usize = 12 * 1024 * 1024;
/// Hard ceiling on frames retained in one cached GIF.
const MAX_GIF_FRAMES: usize = 300;
/// Minimum normalized GIF delay (100 ms when the file encodes 0 or 10 ms, matching browsers).
const DEFAULT_FRAME_DELAY: Duration = Duration::from_millis(100);

/// Returns an [`ImageSource`] that decodes the animated GIF at `path` off the main thread,
/// bounded to `max_width` × `max_height` logical pixels at the window's scale factor.
#[must_use]
pub fn animated_gif(path: impl Into<PathBuf>, max_width: f32, max_height: f32) -> ImageSource {
    let path: Arc<Path> = Arc::from(path.into());
    ImageSource::Custom(Arc::new(move |window, cx| {
        let scale = window.scale_factor();
        let width = (max_width * scale).ceil().max(1.) as u32;
        let height = (max_height * scale).ceil().max(1.) as u32;
        let key = Key {
            path: Arc::clone(&path),
            width,
            height,
        };
        load(&key, window, cx)
    }))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    path: Arc<Path>,
    width: u32,
    height: u32,
}

type Decoded = Result<Arc<RenderImage>, ImageCacheError>;

enum State {
    Loading {
        task: Option<Task<()>>,
        views: Vec<EntityId>,
    },
    Done {
        result: Decoded,
        bytes: usize,
    },
}

struct Item {
    state: State,
    used: u64,
}

#[derive(Default)]
struct GifCache {
    items: HashMap<Key, Item>,
    bytes: usize,
    clock: u64,
    queue: VecDeque<Key>,
    decoding: bool,
}

impl Global for GifCache {}

fn load(key: &Key, window: &mut Window, cx: &mut App) -> Option<Decoded> {
    let view = window.current_view();
    if !cx.default_global::<GifCache>().items.contains_key(key) {
        let state = State::Loading {
            task: None,
            views: Vec::new(),
        };
        let cache = cx.global_mut::<GifCache>();
        cache.items.insert(key.clone(), Item { state, used: 0 });
        cache.queue.push_back(key.clone());
        decode_next(cx);
    }
    let cache = cx.global_mut::<GifCache>();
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
        State::Done { result, .. } => Some(result.clone()),
    }
}

fn decode_next(cx: &mut App) {
    let cache = cx.global_mut::<GifCache>();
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
                cx.global_mut::<GifCache>().decoding = false;
                finish(&key, decoded, cx);
                decode_next(cx);
            });
        }
    });
    if let Some(Item {
        state: State::Loading { task: slot, .. },
        ..
    }) = cx.global_mut::<GifCache>().items.get_mut(&key)
    {
        *slot = Some(task);
    } else {
        task.detach();
    }
}

fn image_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .filter_map(|i| image.as_bytes(i).map(<[u8]>::len))
        .sum()
}

fn finish(key: &Key, decoded: Decoded, cx: &mut App) {
    let cache = cx.global_mut::<GifCache>();
    let Some(item) = cache.items.get_mut(key) else {
        return;
    };
    let bytes = decoded.as_ref().map_or(0, |img| image_bytes(img));
    cache.bytes += bytes;
    let views = match std::mem::replace(
        &mut item.state,
        State::Done {
            result: decoded,
            bytes,
        },
    ) {
        State::Loading { views, .. } => views,
        State::Done { .. } => Vec::new(),
    };
    let mut dropped = Vec::new();
    while cache.bytes > BUDGET_BYTES {
        let oldest = cache
            .items
            .iter()
            .filter(|(k, item)| *k != key && matches!(item.state, State::Done { .. }))
            .min_by_key(|(_, item)| item.used)
            .map(|(k, _)| k.clone());
        let Some(oldest) = oldest else {
            break;
        };
        if let Some(Item {
            state: State::Done { result, bytes },
            ..
        }) = cache.items.remove(&oldest)
        {
            cache.bytes = cache.bytes.saturating_sub(bytes);
            if let Ok(image) = result {
                dropped.push(image);
            }
        }
    }
    for image in dropped {
        cx.drop_image(image, None);
    }
    for view in views {
        cx.notify(view);
    }
}

fn decode(key: &Key) -> Decoded {
    let io = |e: std::io::Error| ImageCacheError::Io(Arc::new(e));
    let other = |msg: String| ImageCacheError::Asset(msg.into());
    if !fs::metadata(&key.path).map_err(io)?.is_file() {
        return Err(ImageCacheError::Asset("not a file".into()));
    }
    let file = fs::File::open(&key.path).map_err(io)?;
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(BufReader::new(file))
        .map_err(|e| other(e.to_string()))?;

    let screen_w = u32::from(decoder.width()).max(1);
    let screen_h = u32::from(decoder.height()).max(1);
    let scale = (key.width as f32 / screen_w as f32)
        .min(key.height as f32 / screen_h as f32)
        .min(1.);
    let out_w = ((screen_w as f32 * scale).round() as u32).max(1);
    let out_h = ((screen_h as f32 * scale).round() as u32).max(1);
    let frame_bytes = (out_w as usize)
        .saturating_mul(out_h as usize)
        .saturating_mul(4)
        .max(4);
    let max_frames = (MAX_GIF_BYTES / frame_bytes).clamp(1, MAX_GIF_FRAMES);

    let canvas_len = (screen_w as usize)
        .saturating_mul(screen_h as usize)
        .saturating_mul(4);
    let mut canvas = vec![0u8; canvas_len];
    let mut previous = Vec::new();
    let mut frames: Vec<ImageFrame> = Vec::new();
    let mut pending_delay = Duration::ZERO;

    while let Some(frame) = decoder
        .read_next_frame()
        .map_err(|e| other(e.to_string()))?
    {
        if frame.dispose == gif::DisposalMethod::Previous {
            previous.clear();
            previous.extend_from_slice(&canvas);
        }

        blend_frame(&mut canvas, screen_w as usize, screen_h as usize, frame);

        let delay = if frame.delay < 2 {
            DEFAULT_FRAME_DELAY
        } else {
            Duration::from_millis(u64::from(frame.delay) * 10)
        };

        if frames.len() < max_frames {
            let bgra = canvas_to_bgra(&canvas, screen_w, screen_h, out_w, out_h);
            let gpui_frame = ImageFrame::from_bgra(out_w, out_h, bgra, delay + pending_delay)
                .map_err(|e| other(e.to_string()))?;
            frames.push(gpui_frame);
            pending_delay = Duration::ZERO;
        } else {
            pending_delay += delay;
        }

        match frame.dispose {
            gif::DisposalMethod::Background => {
                clear_rect(&mut canvas, screen_w as usize, screen_h as usize, frame);
            }
            gif::DisposalMethod::Previous => {
                canvas.copy_from_slice(&previous);
            }
            gif::DisposalMethod::Any | gif::DisposalMethod::Keep => {}
        }
    }

    if frames.is_empty() {
        return Err(ImageCacheError::Asset("empty gif".into()));
    }
    Ok(Arc::new(RenderImage::from_frames(frames)))
}

fn blend_frame(canvas: &mut [u8], screen_w: usize, screen_h: usize, frame: &gif::Frame<'_>) {
    let left = usize::from(frame.left);
    let top = usize::from(frame.top);
    let fw = usize::from(frame.width);
    let fh = usize::from(frame.height);
    let src = frame.buffer.as_ref();
    for y in 0..fh {
        let dy = top + y;
        if dy >= screen_h {
            break;
        }
        for x in 0..fw {
            let dx = left + x;
            if dx >= screen_w {
                break;
            }
            let si = (y * fw + x) * 4;
            if si + 3 >= src.len() {
                break;
            }
            let alpha = src[si + 3];
            if alpha == 0 {
                continue;
            }
            let di = (dy * screen_w + dx) * 4;
            if alpha == 255 {
                canvas[di..di + 4].copy_from_slice(&src[si..si + 4]);
            } else {
                let inv = 255 - u16::from(alpha);
                let a = u16::from(alpha);
                canvas[di] = ((u16::from(src[si]) * a + u16::from(canvas[di]) * inv) / 255) as u8;
                canvas[di + 1] =
                    ((u16::from(src[si + 1]) * a + u16::from(canvas[di + 1]) * inv) / 255) as u8;
                canvas[di + 2] =
                    ((u16::from(src[si + 2]) * a + u16::from(canvas[di + 2]) * inv) / 255) as u8;
                canvas[di + 3] = 255;
            }
        }
    }
}

fn clear_rect(canvas: &mut [u8], screen_w: usize, screen_h: usize, frame: &gif::Frame<'_>) {
    let left = usize::from(frame.left);
    let top = usize::from(frame.top);
    let fw = usize::from(frame.width);
    let fh = usize::from(frame.height);
    for y in 0..fh {
        let dy = top + y;
        if dy >= screen_h {
            break;
        }
        let x_end = (left + fw).min(screen_w);
        if left < x_end {
            let start = (dy * screen_w + left) * 4;
            let end = (dy * screen_w + x_end) * 4;
            canvas[start..end].fill(0);
        }
    }
}

fn canvas_to_bgra(canvas: &[u8], src_w: u32, src_h: u32, out_w: u32, out_h: u32) -> Vec<u8> {
    let mut rgba = if src_w == out_w && src_h == out_h {
        canvas.to_vec()
    } else if let Some(buf) = image::RgbaImage::from_raw(src_w, src_h, canvas.to_vec()) {
        image::imageops::resize(&buf, out_w, out_h, image::imageops::FilterType::Triangle)
            .into_raw()
    } else {
        canvas.to_vec()
    };
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    rgba
}
