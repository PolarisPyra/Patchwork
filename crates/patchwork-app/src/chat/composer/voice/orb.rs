use std::cell::RefCell;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Corners, Entity, FontWeight,
    MouseButton, Pixels, RenderImage, Role, Window, canvas, div, ease_out_quint, prelude::*, px,
};
use image::{Frame, RgbaImage};
use patchwork_ui::icons::PhosphorIcon;
use patchwork_ui::{Theme, fs_lg, fs_md, fs_sm};

use super::Composer;
use super::engine::Phase;

const ORB_BOX: f32 = 272.;
const TEX_SIZE: u32 = 176;

struct OrbAnim {
    last: Instant,
    time: f32,
    level: f32,
    speed: f32,
    energy: f32,
    scale: f32,
    dim: f32,
    cached: Option<Arc<RenderImage>>,
    cached_phase: Option<Phase>,
    cached_still: bool,
}

impl Default for OrbAnim {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            time: 0.,
            level: 0.,
            speed: 1.05,
            energy: 0.72,
            scale: 1.,
            dim: 0.,
            cached: None,
            cached_phase: None,
            cached_still: false,
        }
    }
}

thread_local! {
    static ORB_ANIM: RefCell<OrbAnim> = RefCell::new(OrbAnim::default());
}

fn phase_targets(phase: Phase) -> (f32, f32, f32, f32) {
    match phase {
        Phase::Speaking => (1.65, 1.00, 1.04, 0.00),
        Phase::Waiting | Phase::Synthesizing => (1.95, 0.85, 0.99, 0.04),
        Phase::Muted => (0.25, 0.25, 0.93, 0.78),
        Phase::Starting | Phase::Downloading | Phase::Preparing => (0.90, 0.55, 0.96, 0.22),
        Phase::Listening => (1.05, 0.72, 1.00, 0.00),
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[inline]
fn spectral(t: f32) -> [f32; 3] {
    [
        0.54 + 0.46 * (TAU * t).cos(),
        0.52 + 0.45 * (TAU * (t + 0.33)).cos(),
        0.58 + 0.42 * (TAU * (t + 0.67)).cos(),
    ]
}

#[inline]
fn rot2(x: f32, y: f32, c: f32, s: f32) -> (f32, f32) {
    (x * c - y * s, x * s + y * c)
}

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn render_orb_frame(time: f32, level: f32, energy: f32, scale: f32, dim: f32) -> Arc<RenderImage> {
    let dim_u = TEX_SIZE;
    let dim_f = dim_u as f32;
    let half = dim_f * 0.5;
    let rad = dim_f * 0.385 * (scale + level * 0.045);
    let inv_rad = 1. / rad.max(1.);
    let aa = 1.6 * inv_rad;

    let t = time * 0.62;
    let yaw = (t * 0.42).sin_cos();
    let pitch = (t * 0.29).sin_cos();
    let band_b = (1.08_f32).sin_cos();
    let band_c = (-1.02_f32).sin_cos();

    let primary_warp = 0.25 + 0.11 * level;
    let detail_warp = 0.11 + 0.05 * level;
    let sharp = 15.5 - 3.2 * level;
    let gain = 0.84 + 0.36 * energy + 0.34 * level;
    let outer_strength = (0.24 + 0.14 * level) * (1. - dim * 0.7);

    let mut raw = vec![0u8; (dim_u * dim_u * 4) as usize];

    for py in 0..dim_u {
        let ny = (py as f32 + 0.5 - half) * inv_rad;
        let ny2 = ny * ny;
        if ny2 > 1.5876 {
            continue;
        }
        let row_offset = (py * dim_u * 4) as usize;
        for px_i in 0..dim_u {
            let nx = (px_i as f32 + 0.5 - half) * inv_rad;
            let r2 = nx * nx + ny2;
            if r2 > 1.5876 {
                continue;
            }
            let r = r2.sqrt();
            let in_sphere = smoothstep(1. + aa, 1. - aa, r);
            let z = (1. - r2.min(1.)).max(0.).sqrt();
            let one_minus_z = (1. - z).max(0.);
            let fresnel = one_minus_z.powf(2.35);
            let rim_sharp = one_minus_z.powf(5.6);

            let (qx1, qz1) = rot2(nx, z, yaw.1, yaw.0);
            let (qy, qz) = rot2(ny, qz1, pitch.1, pitch.0);
            let qx = qx1;

            let wx0 = qx + primary_warp * (qy * 2.25 + t * 0.85).sin();
            let wy0 = qy + primary_warp * (qz * 2.25 - t * 0.72).sin();
            let wz0 = qz + primary_warp * (qx * 2.25 + t * 0.61).sin();

            let wx = wx0 + detail_warp * (wz0 * 3.1 - t * 0.54).cos();
            let wy = wy0 + detail_warp * (wx0 * 3.1 + t * 0.68).cos();
            let wz = wz0 + detail_warp * (wy0 * 3.1 - t * 0.49).cos();

            let d1 = wy + 0.36 * (wx * 2.35 + t * 0.82).sin() + 0.22 * (wz * 2.05 - t * 0.64).cos();
            let ridge1 = (-d1.abs() * sharp).exp();
            let veil1 = (-d1.max(0.) * 3.1).exp() * smoothstep(-0.22, 0.05, d1);

            let (bx, by) = rot2(wx, wy, band_b.1, band_b.0);
            let d2 = by - 0.34 * (bx * 2.45 - t * 0.90).cos() + 0.22 * (wz * 2.25 + t * 0.71).sin();
            let ridge2 = (-d2.abs() * (sharp + 1.)).exp();
            let veil2 = (-(-d2).max(0.) * 3.2).exp() * smoothstep(-0.22, 0.05, -d2);

            let (u_c, v_c) = rot2(wx, wy, band_c.1, band_c.0);
            let d3 =
                u_c + 0.29 * (v_c * 2.30 + t * 0.66).sin() - 0.24 * (wz * 1.95 + t * 0.52).cos();
            let ridge3 = (-d3.abs() * (sharp - 1.)).exp();
            let veil3 = (-d3.max(0.) * 3.6).exp() * smoothstep(-0.20, 0.05, d3);

            let ang = ny.atan2(nx) / TAU;
            let col1 = spectral(0.77 + 0.16 * (wx * 1.4 + t * 0.32).sin());
            let col2 = spectral(0.49 + 0.15 * (wy * 1.5 - t * 0.28).cos());
            let col3 = spectral(0.18 + 0.16 * (wz * 1.6 + t * 0.24).sin());
            let rim_col = spectral(ang + 0.15 * (ang * TAU * 2. + t * 0.55).sin() + t * 0.09);

            let center_blend = smoothstep(0., 0.9, 1. - r * 0.65);
            let depth = 0.82 + 0.18 * z;
            let base_r = mix(0.085, 0.205, center_blend) * depth;
            let base_g = mix(0.060, 0.135, center_blend) * depth;
            let base_b = mix(0.125, 0.220, center_blend) * depth;

            let w1 = veil1 * 0.56 + ridge1 * 1.12;
            let w2 = veil2 * 0.50 + ridge2 * 1.08;
            let w3 = veil3 * 0.34 + ridge3 * 0.72;

            let cross = ridge1 * ridge2 + ridge2 * ridge3 + ridge1 * ridge3;
            let hot = 0.44 * ridge1 + 0.42 * ridge2 + 0.28 * ridge3 + 1.45 * cross;

            let edge_boost = 0.68 + 0.52 * (ridge1 + ridge2 + ridge3);
            let rim_w = fresnel * 0.88 + rim_sharp * 1.55 * edge_boost;
            let rim_hot = rim_sharp * 0.46;

            let mut sr = base_r
                + (col1[0] * w1 + col2[0] * w2 + col3[0] * w3 + hot + rim_col[0] * rim_w + rim_hot)
                    * gain;
            let mut sg = base_g
                + (col1[1] * w1
                    + col2[1] * w2
                    + col3[1] * w3
                    + hot * 0.96
                    + rim_col[1] * rim_w
                    + rim_hot * 0.98)
                    * gain;
            let mut sb_c = base_b
                + (col1[2] * w1
                    + col2[2] * w2
                    + col3[2] * w3
                    + hot
                    + rim_col[2] * rim_w
                    + rim_hot * 0.94)
                    * gain;

            sr = 1. - (-sr * 1.18).exp();
            sg = 1. - (-sg * 1.18).exp();
            sb_c = 1. - (-sb_c * 1.18).exp();

            if dim > 0.001 {
                let luma = (0.299 * sr + 0.587 * sg + 0.114 * sb_c) * 0.68;
                let k = dim * 0.75;
                sr = mix(sr, luma, k);
                sg = mix(sg, luma, k);
                sb_c = mix(sb_c, luma, k);
            }

            let outer_t = ((r - 1.) / 0.22).clamp(0., 1.);
            let outer_glow = (1. - outer_t).max(0.).powf(3.4) * outer_strength;
            let outer_r = mix(rim_col[0], 0.75, 0.18);
            let outer_g = mix(rim_col[1], 0.75, 0.18);
            let outer_b = mix(rim_col[2], 0.75, 0.18);

            let alpha = (in_sphere * (0.95 + 0.05 * fresnel) + (1. - in_sphere) * outer_glow * 0.9)
                .clamp(0., 1.);
            let fr = mix(outer_r, sr, in_sphere).clamp(0., 1.);
            let fg = mix(outer_g, sg, in_sphere).clamp(0., 1.);
            let fb = mix(outer_b, sb_c, in_sphere).clamp(0., 1.);

            let idx = row_offset + (px_i * 4) as usize;
            raw[idx] = (fb * 255. + 0.5) as u8;
            raw[idx + 1] = (fg * 255. + 0.5) as u8;
            raw[idx + 2] = (fr * 255. + 0.5) as u8;
            raw[idx + 3] = (alpha * 255. + 0.5) as u8;
        }
    }

    let buffer = RgbaImage::from_raw(dim_u, dim_u, raw).unwrap_or_else(|| RgbaImage::new(1, 1));
    Arc::new(RenderImage::new(vec![Frame::new(buffer)]))
}

fn paint_orb(
    bounds: Bounds<Pixels>,
    phase: Phase,
    live_level: Option<&Arc<AtomicU32>>,
    window: &mut Window,
    cx: &App,
) {
    let still = cx.reduce_motion();
    if !still {
        window.request_animation_frame();
    }

    let raw_level = live_level.map_or(0., |slot| {
        f32::from_bits(slot.load(Ordering::Relaxed)).clamp(0., 1.)
    });

    let (image, prev) = ORB_ANIM.with(|cell| {
        let mut s = cell.borrow_mut();
        let now = Instant::now();
        let dt = now.duration_since(s.last).as_secs_f32().clamp(0.001, 0.05);
        s.last = now;

        let (tspeed, tenergy, tscale, tdim) = phase_targets(phase);
        if still {
            s.speed = tspeed;
            s.energy = tenergy;
            s.scale = tscale;
            s.dim = tdim;
            s.level = 0.;
            if s.cached_still
                && s.cached_phase == Some(phase)
                && let Some(existing) = s.cached.clone()
            {
                return (existing, None);
            }
        } else {
            let smooth = 1. - (-dt * 4.5).exp();
            s.speed += (tspeed - s.speed) * smooth;
            s.energy += (tenergy - s.energy) * smooth;
            s.scale += (tscale - s.scale) * smooth;
            s.dim += (tdim - s.dim) * smooth;

            let target_level = match phase {
                Phase::Muted => 0.,
                Phase::Waiting | Phase::Synthesizing => {
                    (0.18 + 0.12 * (s.time * 2.8).sin()).clamp(0., 1.)
                }
                Phase::Speaking => {
                    let wave = 0.28 + 0.20 * (s.time * 4.2).sin() + 0.14 * (s.time * 7.3).sin();
                    (raw_level.max(wave * 0.65)).clamp(0., 1.)
                }
                _ => raw_level,
            };
            let rate = if target_level > s.level { 15. } else { 6. };
            s.level += (target_level - s.level) * (1. - (-dt * rate).exp());
            s.time += dt * (s.speed + s.level * 1.15);
        }

        let next = render_orb_frame(s.time, s.level, s.energy, s.scale, s.dim);
        let prev = s.cached.replace(Arc::clone(&next));
        s.cached_phase = Some(phase);
        s.cached_still = still;
        (next, prev)
    });

    if let Some(old) = prev {
        let _ = window.drop_image(old);
    }

    let _ = window.paint_image(bounds, bounds, Corners::all(px(0.)), image, 0, false);
}

pub(crate) fn live_overlay(
    composer: &Entity<Composer>,
    title: String,
    subtitle: Option<String>,
    t: &Theme,
    cx: &App,
) -> Option<AnyElement> {
    let state = composer.read(cx).live_voice_snapshot()?;
    let phase = state.phase;
    let live_level = state.live_level.clone();

    let orb_canvas = canvas(
        |_, _, _| {},
        move |bounds, (), window: &mut Window, cx: &mut App| {
            paint_orb(bounds, phase, live_level.as_ref(), window, cx);
        },
    )
    .size(px(ORB_BOX));

    let orb_composer = composer.clone();
    let orb_interactive = div()
        .id("live-voice-orb")
        .role(Role::Button)
        .aria_label(phase.label())
        .cursor_pointer()
        .size(px(ORB_BOX))
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |_, _, cx| {
            orb_composer.update(cx, Composer::interrupt_or_send_voice);
        })
        .child(orb_canvas);

    let caption_text = if let Some(mb) = state.offer_mb {
        format!("Voice needs a one-time {mb} MB download")
    } else if !state.caption.is_empty() {
        state.caption
    } else if phase == Phase::Listening {
        "Speak naturally".to_owned()
    } else if phase == Phase::Muted {
        "Microphone paused".to_owned()
    } else {
        String::new()
    };

    let controls = if state.offer_mb.is_some() {
        let dismiss_c = composer.clone();
        let download_c = composer.clone();
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                patchwork_ui::button("live-voice-offer-later")
                    .ghost()
                    .label("Not now")
                    .on_click(move |_, _, cx| {
                        dismiss_c.update(cx, Composer::dismiss_voice_offer);
                    }),
            )
            .child(
                patchwork_ui::button("live-voice-offer-download")
                    .primary()
                    .label("Download")
                    .on_click(move |_, window, cx| {
                        download_c.update(cx, |c, cx| c.download_voice(window, cx));
                    }),
            )
            .into_any_element()
    } else {
        let (primary_icon, primary_label, muted_style) = match phase {
            Phase::Speaking | Phase::Synthesizing => {
                (PhosphorIcon::SpeakerSlash, "Interrupt", false)
            }
            Phase::Waiting => (PhosphorIcon::Stop, "Stop response", false),
            Phase::Muted => (PhosphorIcon::Microphone, "Unmute microphone", true),
            _ => (PhosphorIcon::MicrophoneSlash, "Mute microphone", false),
        };
        let primary_c = composer.clone();
        let end_c = composer.clone();
        let primary_fill = if muted_style {
            t.accent.opacity(0.18)
        } else {
            t.bg_panel
        };
        let primary_ink = if muted_style { t.accent } else { t.text };
        let primary_btn = patchwork_ui::button("live-voice-primary")
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(primary_ink)
                    .hover(t.bg_hover)
                    .active(t.bg_hover),
            )
            .size(px(52.))
            .p_0()
            .rounded_full()
            .bg(primary_fill)
            .text_color(primary_ink)
            .accessibility_label(primary_label)
            .tooltip(primary_label)
            .icon(primary_icon)
            .on_click(move |_, _, cx| {
                primary_c.update(cx, Composer::toggle_voice_mute);
            });

        let end_btn = patchwork_ui::button("live-voice-end")
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(t.bg_editor)
                    .hover(t.text.opacity(0.9))
                    .active(t.text.opacity(0.9)),
            )
            .size(px(52.))
            .p_0()
            .rounded_full()
            .bg(t.text)
            .text_color(t.bg_editor)
            .accessibility_label("End live voice")
            .tooltip("End live voice (Esc)")
            .icon(PhosphorIcon::X)
            .on_click(move |_, _, cx| {
                end_c.update(cx, |c, cx| {
                    c.end_voice(cx);
                });
            });

        div()
            .flex()
            .items_center()
            .gap_5()
            .when(!state.installing, |row| row.child(primary_btn))
            .child(end_btn)
            .into_any_element()
    };

    let overlay = div()
        .id("live-voice-overlay")
        .role(Role::Dialog)
        .aria_label("Live voice conversation")
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .bg(t.bg_editor.opacity(0.76))
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        .px_8()
        .py_8()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_0p5()
                .max_w(px(480.))
                .child(
                    div()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text)
                        .truncate()
                        .child(title),
                )
                .when_some(subtitle, |col, sub| {
                    col.child(
                        div()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .truncate()
                            .child(sub),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_4()
                .child(orb_interactive)
                .child(
                    div()
                        .text_size(px(fs_lg()))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text)
                        .child(if state.offer_mb.is_some() {
                            "Voice models needed"
                        } else {
                            phase.label()
                        }),
                )
                .child(
                    div()
                        .h(px(48.))
                        .max_w(px(520.))
                        .flex()
                        .items_start()
                        .justify_center()
                        .text_center()
                        .text_size(px(fs_md()))
                        .text_color(t.text_muted)
                        .line_clamp(2)
                        .child(caption_text),
                ),
        )
        .child(controls)
        .with_animation(
            "live-voice-enter",
            Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
            gpui::Styled::opacity,
        )
        .into_any_element();

    Some(overlay)
}
