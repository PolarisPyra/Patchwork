//! Logo files under `logos/`, and the marks of the API provider presets.
//!
//! The files are served by `crate::Assets`; this draws them.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine;
use gpui::{AnyElement, Image, ImageFormat, IntoElement, Styled, img, px};
use lru::LruCache;
use crate::icons::{IconName, icon, mono_svg};

/// A logo file under `logos/`; a mono one takes the text color.
#[must_use]
pub fn logo_file(file: &str, mono: bool, size: f32) -> AnyElement {
    let path: gpui::SharedString = format!("logos/{file}").into();
    if mono {
        mono_svg(path, size).into_any_element()
    } else {
        img(path).size(px(size)).flex_none().into_any_element()
    }
}

/// An API provider's mark: the picture it was given, else its preset's, else a plug.
pub fn provider_logo(preset: &str, logo: Option<&str>, size: f32) -> AnyElement {
    if let Some(image) = logo.and_then(logo_image) {
        return img(image).size(px(size)).flex_none().into_any_element();
    }
    match preset_logo(preset) {
        Some((file, mono)) => logo_file(file, mono, size),
        None => icon(IconName::PlugsConnected, size).into_any_element(),
    }
}

const LOGO_CACHE_CAP: NonZeroUsize = NonZeroUsize::MIN.saturating_add(63);

fn logo_image(url: &str) -> Option<Arc<Image>> {
    static DECODED: OnceLock<Mutex<LruCache<String, Arc<Image>>>> = OnceLock::new();
    let decoded = DECODED.get_or_init(|| Mutex::new(LruCache::new(LOGO_CACHE_CAP)));
    let mut decoded = decoded.lock().ok()?;
    if let Some(image) = decoded.get(url) {
        return Some(Arc::clone(image));
    }
    let (head, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
    let format = ImageFormat::from_mime_type(head)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let image = Arc::new(Image::from_bytes(format, bytes));
    decoded.put(url.to_string(), Arc::clone(&image));
    Some(image)
}

/// The mark of an API provider preset (`PRESET_LOGOS`).
fn preset_logo(preset: &str) -> Option<(&'static str, bool)> {
    Some(match preset {
        "deepseek" => ("deepseek-color.svg", false),
        "openai" => ("openai.svg", true),
        "gemini" => ("gemini-color.svg", false),
        "xai" => ("grok.svg", true),
        "mistral" => ("mistral-color.svg", false),
        "zai" => ("zai.svg", true),
        "llama" => ("meta-color.svg", false),
        "moonshot" => ("kimi.svg", true),
        "dashscope" => ("qwen-color.svg", false),
        "minimax" => ("minimax-color.svg", false),
        "groq" => ("groq.svg", true),
        "together" => ("together-color.svg", false),
        "fireworks" => ("fireworks-color.svg", false),
        "cerebras" => ("cerebras.svg", true),
        "openrouter" => ("openrouter.svg", true),
        "perplexity" => ("perplexity-color.svg", false),
        "lmstudio" => ("lmstudio.svg", true),
        "strata" => ("strata.svg", true),
        _ => return None,
    })
}
