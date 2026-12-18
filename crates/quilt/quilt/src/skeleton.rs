//! A pulsing placeholder in the shape of content that is still loading.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, IntoElement, RenderOnce, StyleRefinement, Styled, Window,
    bounce, div, ease_in_out,
};
use quilt_swatch::theme;

use crate::StyledExt as _;

/// How long one pulse takes, out and back, as gpui-component had it.
const PULSE: Duration = Duration::from_secs(2);
/// How far the pulse fades the placeholder at its faintest: to half.
const PULSE_DEPTH: f32 = 0.5;
/// How much of the placeholder's color a secondary one shows.
const SECONDARY_ALPHA: f32 = 0.5;

/// A skeleton loading placeholder: a full-width bar one unit tall unless styled otherwise.
#[derive(IntoElement, Debug)]
pub struct Skeleton {
    style: StyleRefinement,
    secondary: bool,
}

impl Skeleton {
    /// A placeholder in the hover color.
    #[must_use]
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            secondary: false,
        }
    }

    /// Draws the placeholder fainter, for a line under the first.
    #[must_use]
    pub fn secondary(mut self) -> Self {
        self.secondary = true;
        self
    }
}

impl Default for Skeleton {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for Skeleton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The placeholder's opacity at `delta` through the pulse, given the opacity its caller set.
fn pulse_opacity(base: f32, delta: f32) -> f32 {
    base * (1.0 - delta * PULSE_DEPTH)
}

impl RenderOnce for Skeleton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = theme(cx).bg_hover;
        // The pulse owns the animation, not the element's whole opacity: a caller that dims a
        // placeholder keeps that factor, the way nested element opacity composes.
        let base_opacity = self.style.opacity.unwrap_or(1.);
        div()
            .w_full()
            .h_4()
            .bg(if self.secondary {
                color.opacity(SECONDARY_ALPHA)
            } else {
                color
            })
            .refine_style(&self.style)
            .with_animation(
                "skeleton",
                Animation::new(PULSE)
                    .repeat()
                    .with_easing(bounce(ease_in_out)),
                move |this, delta| this.opacity(pulse_opacity(base_opacity, delta)),
            )
    }
}
