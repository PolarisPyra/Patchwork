//! The voice sphere: a glass bubble half full of blue liquid that rolls inside it, which takes
//! the voice button's place while the phone listens.
//!
//! Its frames are drawn off the UI thread, as one loop of [`FRAMES`] pictures exactly as many
//! pixels across as the button is on screen, so nothing scales them and they stay sharp; the
//! screen steps through them, faster while the person speaks.

// Rust guideline compliant 2026-10-09

use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Global, RenderImage};

/// How many frames one turn of the loop has.
pub const FRAMES: usize = 120;
/// How long one turn of the loop lasts at rest, in seconds.
pub const LOOP_SECS: f32 = 4.;
/// How many pieces the drawing is split into, so the phone's cores share it.
const PIECES: usize = 8;

/// The sphere's frames for one size, once drawn.
#[derive(Default)]
struct Frames {
    /// How many pixels across they are, or are being drawn at.
    side: usize,
    ready: Option<Arc<[Arc<RenderImage>]>>,
    cancelled: Option<Arc<AtomicBool>>,
}

impl Global for Frames {}

/// The sphere's frames `side` pixels across, drawn on first use.
///
/// None until they are ready; the windows are refreshed when they are, so a screen asking again
/// finds them. Asking early, before the sphere shows, has them ready by the time it does.
pub fn frames(side: usize, cx: &mut App) -> Option<Arc<[Arc<RenderImage>]>> {
    let state = cx.default_global::<Frames>();
    if state.side == side {
        return state.ready.clone();
    }
    if let Some(cancelled) = state.cancelled.take() {
        cancelled.store(true, Ordering::Relaxed);
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    state.cancelled = Some(Arc::clone(&cancelled));
    state.side = side;
    state.ready = None;
    let pieces: Vec<_> = (0..PIECES)
        .map(|piece| {
            let cancelled = Arc::clone(&cancelled);
            cx.background_executor().spawn(async move {
                (piece..FRAMES)
                    .step_by(PIECES)
                    .take_while(|_| !cancelled.load(Ordering::Relaxed))
                    .map(|i| (i, Arc::new(to_image(i as f32 / FRAMES as f32, side))))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    cx.spawn(async move |cx| {
        let mut drawn = Vec::with_capacity(FRAMES);
        for piece in pieces {
            drawn.extend(piece.await);
        }
        drawn.sort_by_key(|(i, _)| *i);
        let drawn: Arc<[_]> = drawn.into_iter().map(|(_, image)| image).collect();
        cx.update(|cx| {
            let state = cx.global_mut::<Frames>();
            if state
                .cancelled
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &cancelled))
                && !cancelled.load(Ordering::Relaxed)
            {
                state.ready = Some(drawn);
                cx.refresh_windows();
            }
        });
    })
    .detach();
    None
}

/// One frame `side` pixels across as GPUI draws it, blue, green, red and alpha.
fn to_image(phase: f32, side: usize) -> RenderImage {
    let bytes = frame_bytes(phase, side);
    let side = u32::try_from(side).unwrap_or(0);
    let buffer = image::RgbaImage::from_raw(side, side, bytes).unwrap_or_default();
    RenderImage::new([image::Frame::new(buffer)])
}

fn frame_bytes(phase: f32, side: usize) -> Vec<u8> {
    frame_map(phase, side, |[r, g, b, a]| {
        [byte(b), byte(g), byte(r), byte(a)]
    })
    .into_flattened()
}

/// `v`, from 0 to 1, as a byte.
fn byte(v: f32) -> u8 {
    // In range after the clamp, so the cast keeps the value.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let b = (v.clamp(0., 1.) * 255.).round() as u8;
    b
}

type V3 = [f32; 3];

fn mix(a: V3, b: V3, t: f32) -> V3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Lays `color` at opacity `alpha` over `under`, both with straight alpha.
fn over(under: [f32; 4], color: V3, alpha: f32) -> [f32; 4] {
    let alpha = alpha.clamp(0., 1.);
    let a = alpha + under[3] * (1. - alpha);
    if a <= 0. {
        return [0.; 4];
    }
    let blend = |c: f32, u: f32| (c * alpha + u * under[3] * (1. - alpha)) / a;
    [
        blend(color[0], under[0]),
        blend(color[1], under[1]),
        blend(color[2], under[2]),
        a,
    ]
}

/// The liquid's surface at loop position `phase`, from 0 to 1: the way it faces, and how far
/// along that way it lies from the center.
fn surface(phase: f32) -> (V3, f32) {
    let turn = phase * TAU;
    // It turns about the view once a loop and rocks toward and away from the eye twice, so it is
    // seen now as a level edge, now as a face full of blue.
    let tilt = 1.0 + 0.62 * (2. * turn).sin();
    let spin = turn + 0.6 * (turn + 1.3).sin();
    let normal = [tilt.sin() * spin.cos(), tilt.sin() * spin.sin(), tilt.cos()];
    let level = 0.06 * (3. * turn + 0.4).sin();
    (normal, level)
}

/// The film's colors going round: cyan, lilac, pink, peach, mint and back, as a soap bubble's in
/// the reference.
fn iris(h: f32) -> V3 {
    const STOPS: [V3; 5] = [
        [0.45, 0.95, 1.0],
        [0.7, 0.62, 1.0],
        [1.0, 0.6, 0.88],
        [1.0, 0.82, 0.62],
        [0.55, 0.98, 0.8],
    ];
    let h = h.rem_euclid(1.) * STOPS.len() as f32;
    // In range: h is below the number of stops.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0 <= h < 5"
    )]
    let at = h as usize;
    mix(
        STOPS[at % STOPS.len()],
        STOPS[(at + 1) % STOPS.len()],
        smooth(0., 1., h.fract()),
    )
}

/// How far the liquid's ball reaches, as a share of the glass's radius; the gap between them is
/// clear glass, as in the reference.
const INNER: f32 = 0.88;

/// How far a ray at `side` along the surface's normal in the view runs through the liquid
/// between depths `-reach` and `reach`, below a surface facing `nz` toward the eye at `level`.
fn through(side: f32, nz: f32, level: f32, reach: f32) -> f32 {
    if nz.abs() < 1e-4 {
        return if side < level { 2. * reach } else { 0. };
    }
    let at = (level - side) / nz;
    let (lo, hi) = if nz > 0. {
        (-reach, at.min(reach))
    } else {
        (at.max(-reach), reach)
    };
    (hi - lo).max(0.)
}

/// A pseudo-random number from 0 to 1 for `n`.
fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.
}

/// Where in a pixel its samples fall, a rotated grid, so edges come out sharp without stair
/// steps.
const SAMPLES: [(f32, f32); 4] = [
    (-0.375, -0.125),
    (0.125, -0.375),
    (0.375, 0.125),
    (-0.125, 0.375),
];

/// Frame at loop position `phase`, from 0 to 1, `side` by `side` pixels, row by row from the top
/// left, as red, green, blue and alpha from 0 to 1.
#[must_use]
pub fn frame(phase: f32, side: usize) -> Vec<[f32; 4]> {
    frame_map(phase, side, |pixel| pixel)
}

fn frame_map<T>(phase: f32, side: usize, mut convert: impl FnMut([f32; 4]) -> T) -> Vec<T> {
    let half = side as f32 / 2.;
    let unit = half - 0.5;
    let look = Look::at(phase, 1. / unit);
    let mut out = Vec::with_capacity(side * side);
    for row in 0..side {
        let ys = SAMPLES.map(|(_, dy)| (half - row as f32 - 0.5 - dy) / unit);
        for col in 0..side {
            let mut sum = [0.; 4];
            for ((dx, _), y) in SAMPLES.into_iter().zip(ys) {
                let x = (col as f32 + 0.5 + dx - half) / unit;
                let paint = look.pixel(x, y);
                // Summed premultiplied, so the clear outside does not darken the edge.
                let a = paint[3];
                sum = [
                    sum[0] + paint[0] * a,
                    sum[1] + paint[1] * a,
                    sum[2] + paint[2] * a,
                    sum[3] + a,
                ];
            }
            out.push(convert(if sum[3] > 0. {
                [
                    sum[0] / sum[3],
                    sum[1] / sum[3],
                    sum[2] / sum[3],
                    sum[3] / SAMPLES.len() as f32,
                ]
            } else {
                [0.; 4]
            }));
        }
    }
    out
}

/// What stays the same across one frame.
struct Look {
    normal: V3,
    level: f32,
    turn: f32,
    glitter: f32,
    /// One pixel, in the sphere's units.
    px: f32,
    /// Where the pink glow in the liquid stands.
    glow: (f32, f32),
}

impl Look {
    fn at(phase: f32, px: f32) -> Self {
        let (normal, level) = surface(phase);
        let turn = phase * TAU;
        // The liquid glitters while its surface faces the eye, as in a turn of the reference.
        let glitter = smooth(0.55, 0.8, normal[2]) * smooth(0.2, 0.9, (turn + 2.).cos());
        let glow = (
            0.32 * (turn + 2.2).cos() - 0.1,
            -0.25 + 0.2 * (turn * 2. + 0.5).sin(),
        );
        Self {
            normal,
            level,
            turn,
            glitter,
            px,
            glow,
        }
    }

    /// The sphere's color at `(x, y)`, the glass being the unit circle, with `y` up and the eye
    /// toward `z`.
    fn pixel(&self, x: f32, y: f32) -> [f32; 4] {
        let r2 = x * x + y * y;
        if r2 >= 1. {
            return [0.; 4];
        }
        let radius = r2.sqrt();
        let front = (1. - r2).sqrt();
        let angle = y.atan2(x) / TAU;
        let turn = self.turn;
        let [nx, ny, nz] = self.normal;

        // The glass, milky so the bubble reads on any page, with a soap film drifting over it.
        let swirl = 0.22 * (x * 2.3 + turn).sin() + 0.18 * (y * 2.9 - turn).cos();
        let film = iris(angle + turn / TAU + swirl);
        let mut paint = [0.93, 0.95, 1., 0.92];
        let haze = 0.14 + 0.12 * (x * 1.7 - y * 1.3 + turn).sin();
        paint = over(paint, film, haze);

        // The liquid: the lower part of a ball just inside the glass, deep blue where the eye
        // looks through much of it and cyan where little, with a sharp surface.
        let inner2 = INNER * INNER;
        if r2 < inner2 {
            let reach = (inner2 - r2).sqrt();
            let side = nx * x + ny * y;
            let depth = through(side, nz, self.level, reach);
            if depth > 0. {
                let mut color = mix([0.3, 0.88, 1.], [0.08, 0.36, 1.], smooth(0.0, 0.5, depth));
                color = mix(color, [0.06, 0.16, 0.92], smooth(0.7, 1.7, depth));
                // Light through the ball's lower edge, cyan turning green.
                let rim = smooth(0.62, 1., radius / INNER);
                let tint = mix([0.25, 0.95, 1.], [0.35, 1., 0.75], smooth(-0.3, 0.6, x));
                color = mix(color, tint, rim * 0.7);
                // A warm pink glow deep in the liquid, as in the reference.
                let (gx, gy) = self.glow;
                let pink = (-((x - gx).powi(2) + (y - gy).powi(2)) / 0.05).exp();
                color = mix(
                    color,
                    [1., 0.42, 0.78],
                    0.75 * pink * smooth(0.1, 0.5, depth),
                );
                paint = over(paint, color, 0.97 * (1. - (-7. * depth).exp()));
                // Points of light glitter in it while its surface faces the eye.
                let above = side + nz * reach - self.level > 0.;
                if self.glitter > 0. && above {
                    let cell = |v: f32| ((v + 1.) * 60.).floor() as u32;
                    let star = hash(cell(x) * 211 + cell(y) * 7 + 1);
                    if star > 1. - 0.09 {
                        // Gathered toward the middle, as a cloud, not spread evenly.
                        let gather = (-r2 / 0.25).exp();
                        if star > 1. - 0.09 * gather {
                            let blink = 0.5 + 0.5 * (turn * 11. + star * TAU * 5.).sin();
                            let hue = mix([1.; 3], [1., 0.75, 0.9], hash(cell(x) + cell(y) * 97));
                            paint = over(paint, hue, self.glitter * blink);
                        }
                    }
                }
            }
            // The surface's edge, where it meets the ball, a fine bright line: clear in front,
            // fainter behind.
            for (sign, strength) in [(1., 0.85), (-1., 0.45)] {
                let f = side + sign * nz * reach - self.level;
                let gx = nx - sign * nz * x / reach.max(1e-3);
                let gy = ny - sign * nz * y / reach.max(1e-3);
                let distance = f.abs() / (gx * gx + gy * gy).sqrt().max(1e-3);
                let line = (-(distance / (1.1 * self.px)).powi(2)).exp();
                paint = over(paint, [0.92, 0.97, 1.], strength * line);
            }
            // The ball's own outline, a faint blue line.
            let ball = (-((radius - INNER) / (1.2 * self.px)).powi(2)).exp();
            paint = over(paint, [0.55, 0.75, 1.], 0.35 * ball);
        }

        // The front of the glass: the film again, strongest toward the edge.
        let fresnel = (1. - front).powf(2.2);
        paint = over(paint, film, 0.75 * fresnel);
        // The glass's thickness: a white line inside the edge and a fine blue-grey one at it.
        let ring = (-((radius - 0.95) / (2.5 * self.px)).powi(2)).exp();
        paint = over(paint, [1.; 3], 0.7 * ring);
        let edge = (-((radius - 0.995) / (1.2 * self.px)).powi(2)).exp();
        paint = over(paint, [0.6, 0.72, 0.86], 0.7 * edge);
        // Window light: a soft spot top left and a thin arc at the bottom right.
        let spot = (-((x + 0.42).powi(2) + (y - 0.46).powi(2)) / 0.015).exp();
        paint = over(paint, [1.; 3], 0.8 * spot);
        let arc = (-((radius - 0.86) / (2. * self.px)).powi(2)).exp()
            * smooth(0.2, 0.8, x * 0.5 - y * 0.8);
        paint = over(paint, [1.; 3], 0.6 * arc);
        paint
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::{FRAMES, Frames, byte, frame, frame_bytes, frames};

    #[gpui::test]
    fn changing_size_cancels_old_generations(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert!(frames(4, cx).is_none());
            let first = cx.global::<Frames>().cancelled.clone().unwrap();
            assert!(frames(6, cx).is_none());
            assert!(first.load(Ordering::Relaxed));
            let second = cx.global::<Frames>().cancelled.clone().unwrap();
            assert!(frames(4, cx).is_none());
            assert!(second.load(Ordering::Relaxed));
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let images = frames(4, cx).unwrap();
            assert_eq!(images.len(), FRAMES);
        });
    }

    const SIDE: usize = 64;

    #[test]
    fn byte_frames_match_float_frame_conversion() {
        for phase in [0., 0.25, 0.5, 0.75] {
            let expected: Vec<_> = frame(phase, SIDE)
                .into_iter()
                .flat_map(|[r, g, b, a]| [byte(b), byte(g), byte(r), byte(a)])
                .collect();
            assert_eq!(frame_bytes(phase, SIDE), expected);
        }
    }

    #[test]
    fn the_outside_of_the_sphere_is_clear_and_its_middle_is_not() {
        let f = frame(0., SIDE);
        assert_eq!(f.len(), SIDE * SIDE);
        assert_eq!(f[0][3], 0.);
        assert!(f[SIDE * (SIDE / 2) + SIDE / 2][3] > 0.05);
    }

    #[test]
    fn the_loop_ends_where_it_starts() {
        let (first, last) = (frame(0., SIDE), frame(1., SIDE));
        let most = first
            .iter()
            .zip(&last)
            .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
            .fold(0., f32::max);
        assert!(most < 0.02, "{most}");
    }

    /// Writes a sheet of frames, `$SPHERE_SIDE` pixels across, to `$SPHERE_SHEET` as raw RGBA,
    /// for a person to look at.
    #[test]
    #[ignore = "writes a picture for a person to look at"]
    fn write_a_sheet() {
        let Ok(path) = std::env::var("SPHERE_SHEET") else {
            return;
        };
        let side = std::env::var("SPHERE_SIDE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(112);
        let mut bytes = Vec::new();
        for i in 0..12 {
            for p in frame(i as f32 / 12., side) {
                bytes.extend(p.map(|v| (v.clamp(0., 1.) * 255.) as u8));
            }
        }
        std::fs::write(path, bytes).unwrap();
    }
}
