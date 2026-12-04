//! Turning a camera's YUV picture into the scanner's: its brightness, and its colors as BGRA.

// Rust guideline compliant 2026-10-09

use std::ptr;

use ndk_sys as sys;
use patchwork_mobile_pairing::scan::Picture;

/// One plane of a YUV picture: its bytes, and the steps between its rows and its pixels.
struct Plane<'a> {
    data: &'a [u8],
    row: usize,
    pixel: usize,
}

impl Plane<'_> {
    /// Plane `index` of `image`, checked to hold `rows` rows of `across` pixels.
    ///
    /// # Safety
    ///
    /// `image` must be a live image; the plane borrows from it and must not outlive it.
    unsafe fn of<'a>(
        image: *mut sys::AImage,
        index: i32,
        across: usize,
        rows: usize,
    ) -> Option<Plane<'a>> {
        let (mut row, mut pixel, mut length) = (0, 0, 0);
        let mut data = ptr::null_mut();
        // SAFETY: the caller hands a live image; each call writes only its out pointers.
        let read = unsafe {
            [
                sys::AImage_getPlaneRowStride(image, index, &raw mut row),
                sys::AImage_getPlanePixelStride(image, index, &raw mut pixel),
                sys::AImage_getPlaneData(image, index, &raw mut data, &raw mut length),
            ]
        };
        if read.iter().any(|&s| s != sys::media_status_t::AMEDIA_OK) || data.is_null() {
            return None;
        }
        let (row, pixel) = (usize::try_from(row).ok()?, usize::try_from(pixel).ok()?);
        let length = usize::try_from(length).ok()?;
        // The last byte read is the last pixel of the last row.
        let last = (rows.checked_sub(1)? * row) + (across.checked_sub(1)? * pixel);
        if pixel == 0 || last >= length {
            return None;
        }
        // SAFETY: the plane holds `length` bytes while the image lives, checked above to cover
        // every pixel read.
        let data = unsafe { std::slice::from_raw_parts(data, length) };
        Some(Plane { data, row, pixel })
    }

    /// The byte of the pixel at `x`, `y`.
    fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.row + x * self.pixel]
    }
}

/// A YUV picture's brightness, and its colors as blue, green, red and alpha.
///
/// # Safety
///
/// `image` must be a live YUV 4:2:0 image.
pub(super) unsafe fn picture(image: *mut sys::AImage) -> Option<Picture> {
    let (mut width, mut height) = (0, 0);
    // SAFETY: the caller hands a live image; each call writes only its out pointer.
    let read = unsafe {
        [
            sys::AImage_getWidth(image, &raw mut width),
            sys::AImage_getHeight(image, &raw mut height),
        ]
    };
    if read.iter().any(|&s| s != sys::media_status_t::AMEDIA_OK) {
        return None;
    }
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    let (half_w, half_h) = (width.div_ceil(2), height.div_ceil(2));
    // SAFETY: the planes are read before the caller deletes the image.
    let (y, u, v) = unsafe {
        (
            Plane::of(image, 0, width, height)?,
            Plane::of(image, 1, half_w, half_h)?,
            Plane::of(image, 2, half_w, half_h)?,
        )
    };
    let mut luma = Vec::with_capacity(width * height);
    let mut color = Vec::with_capacity(width * height);
    for row in 0..height {
        for column in 0..width {
            let bright = y.at(column, row);
            luma.push(bright);
            color.push(bgra(
                bright,
                u.at(column / 2, row / 2),
                v.at(column / 2, row / 2),
            ));
        }
    }
    Some(Picture {
        width,
        height,
        luma,
        color,
    })
}

/// A camera pixel's brightness and color differences as blue, green, red and alpha, by the
/// full-range BT.601 formula cameras use, in fixed point.
pub(super) fn bgra(y: u8, u: u8, v: u8) -> [u8; 4] {
    let (y, u, v) = (i32::from(y), i32::from(u) - 128, i32::from(v) - 128);
    let clamp = |n: i32| u8::try_from(n.clamp(0, 255)).unwrap_or(u8::MAX);
    [
        clamp(y + ((454 * u) >> 8)),
        clamp(y - ((88 * u + 183 * v) >> 8)),
        clamp(y + ((359 * v) >> 8)),
        255,
    ]
}
