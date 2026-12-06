//! Reading a pairing QR code with the phone's camera, as Discord's app reads the code its
//! desktop app shows, so pairing needs no typing.
//!
//! The app hands in its [`Camera`] with [`set_camera`]. Without one, as on a computer, the
//! pairing screen only has its typed form. The camera puts its latest picture in [`Frames`]; the
//! pairing screen takes it from there, shows it, and reads it with [`read_code`].

// Rust guideline compliant 2026-10-09

use std::sync::{Arc, Mutex};

use gpui::{App, Global, RenderImage};

/// One picture from the camera, turned upright: its brightness, which codes are read from, and
/// its colors, which are shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// How many pixels wide it is.
    pub width: usize,
    /// How many pixels tall it is.
    pub height: usize,
    /// One byte of brightness a pixel, row by row from the top left.
    pub luma: Vec<u8>,
    /// Blue, green, red and alpha for each pixel in the same order, or empty for a gray picture.
    pub color: Vec<[u8; 4]>,
}

impl Picture {
    /// A gray picture `width` by `height` with brightness `luma`.
    #[must_use]
    pub fn gray(width: usize, height: usize, luma: Vec<u8>) -> Self {
        Self {
            width,
            height,
            luma,
            color: Vec::new(),
        }
    }

    /// The picture turned clockwise by `degrees`, a multiple of 90, as a camera's sensor sits
    /// turned in the phone.
    #[must_use]
    pub fn turned(self, degrees: i32) -> Self {
        let (w, h) = (self.width, self.height);
        let (width, height) = if degrees.rem_euclid(180) == 90 {
            (h, w)
        } else {
            (w, h)
        };
        Self {
            width,
            height,
            luma: turn(&self.luma, w, h, degrees),
            color: turn(&self.color, w, h, degrees),
        }
    }

    /// The picture as GPUI draws it: blue, green, red and alpha for each pixel.
    #[must_use]
    pub fn to_image(&self) -> RenderImage {
        let bgra = if self.color.len() == self.luma.len() {
            self.color.as_flattened().to_vec()
        } else {
            self.luma.iter().flat_map(|&v| [v, v, v, 255]).collect()
        };
        let size = |n: usize| u32::try_from(n).unwrap_or(0);
        let buffer = image::RgbaImage::from_raw(size(self.width), size(self.height), bgra)
            .unwrap_or_default();
        RenderImage::new([image::Frame::new(buffer)])
    }
}

/// The `w` by `h` pixels `pixels` turned clockwise by `degrees`. Too few pixels for the size
/// come back as they are.
fn turn<T: Copy>(pixels: &[T], w: usize, h: usize, degrees: i32) -> Vec<T> {
    if pixels.len() != w * h {
        return pixels.to_vec();
    }
    let at = |x: usize, y: usize| pixels[y * w + x];
    match degrees.rem_euclid(360) {
        // Each row of the turned picture is a column of the original, read from the bottom.
        90 => (0..w)
            .flat_map(|y| (0..h).map(move |x| (x, y)))
            .map(|(x, y)| at(y, h - 1 - x))
            .collect(),
        180 => pixels.iter().rev().copied().collect(),
        270 => (0..w)
            .flat_map(|y| (0..h).map(move |x| (x, y)))
            .map(|(x, y)| at(w - 1 - y, x))
            .collect(),
        _ => pixels.to_vec(),
    }
}

/// Where the camera puts its latest picture, for the scanner to take.
pub type Frames = Arc<Mutex<Option<Picture>>>;

/// The phone's back camera, as the app gives it to the pairing screen.
pub trait Camera: Send + Sync {
    /// Whether the app may use the camera.
    fn allowed(&self) -> bool;

    /// Asks the user to let the app use the camera. [`Camera::allowed`] turns true once they do.
    fn ask(&self);

    /// Starts the camera, which puts each picture in `frames` until [`Camera::stop`].
    ///
    /// # Errors
    ///
    /// Returns why when the phone has no camera the app can open.
    fn start(&self, frames: Frames) -> Result<(), String>;

    /// Stops the camera. Does nothing when it is not running.
    fn stop(&self);

    /// How far the running camera zooms, out and in, as ratios of its normal view. None when it
    /// cannot zoom or is not running.
    fn zoom_range(&self) -> Option<(f32, f32)> {
        None
    }

    /// Zooms the running camera to `ratio` of its normal view, within [`Camera::zoom_range`].
    fn set_zoom(&self, ratio: f32) {
        let _ = ratio;
    }
}

/// The camera the app handed in.
struct CameraGlobal(Arc<dyn Camera>);

impl Global for CameraGlobal {}

/// Gives the pairing screen the phone's camera, so it offers to scan the code.
pub fn set_camera(camera: Arc<dyn Camera>, cx: &mut App) {
    cx.set_global(CameraGlobal(camera));
}

/// The camera the app handed in, if any.
pub(crate) fn camera(cx: &App) -> Option<Arc<dyn Camera>> {
    cx.try_global::<CameraGlobal>().map(|c| Arc::clone(&c.0))
}

/// The text of a QR code in `frame`, when one is there and reads.
#[must_use]
pub fn read_code(frame: &Picture) -> Option<String> {
    if frame.luma.len() < frame.width * frame.height {
        return None;
    }
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(frame.width, frame.height, |x, y| {
            frame.luma[y * frame.width + x]
        });
    prepared
        .detect_grids()
        .into_iter()
        .find_map(|grid| grid.decode().ok().map(|(_, text)| text))
}

/// The zoom steps the scanner's buttons go through for a camera that zooms from `least` to
/// `most`: its widest view when wider than normal, then 1×, 1.5×, 2×, 3× and on to its closest.
#[must_use]
pub fn zoom_steps(least: f32, most: f32) -> Vec<f32> {
    const STEPS: [f32; 8] = [1., 1.5, 2., 3., 4., 6., 8., 10.];
    let mut steps: Vec<f32> = std::iter::once(least)
        .chain(STEPS.into_iter().filter(|&s| s > least && s < most))
        .chain(std::iter::once(most))
        .collect();
    steps.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    steps
}

/// The step after `now` in `steps`, closer when `closer` and wider when not; None at the end.
#[must_use]
pub fn next_zoom(steps: &[f32], now: f32, closer: bool) -> Option<f32> {
    if closer {
        steps.iter().copied().find(|&s| s > now + 0.01)
    } else {
        steps.iter().rev().copied().find(|&s| s < now - 0.01)
    }
}

/// A zoom ratio as the camera app writes it: `1×`, `1.5×`, `0.6×`.
#[must_use]
pub fn zoom_label(ratio: f32) -> String {
    let tenths = (ratio * 10.).round() / 10.;
    if tenths.fract() == 0. {
        format!("{tenths:.0}×")
    } else {
        format!("{tenths:.1}×")
    }
}

/// The address and the code in a pairing link, as Settings › Devices draws it:
/// `http://192.168.1.5:7703/pair?code=K7M-QX2` holds `http://192.168.1.5:7703` and `K7M-QX2`.
#[must_use]
pub fn pairing_link(text: &str) -> Option<(String, String)> {
    let (base, query) = text.trim().split_once("/pair?")?;
    let host = base
        .strip_prefix("http://")
        .or_else(|| base.strip_prefix("https://"))?;
    if host.is_empty() || host.contains('/') {
        return None;
    }
    let code = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("code="))?;
    // A code is letters, digits and a dash, so it is never escaped.
    let plain = !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then(|| (base.to_string(), code.to_string()))
}
