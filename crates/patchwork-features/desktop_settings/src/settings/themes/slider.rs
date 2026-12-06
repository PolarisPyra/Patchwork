//! The hue, saturation and lightness sliders of the theme editor, as kit [`Slider`]s that set
//! the color while they move.

// Rust guideline compliant 2026-10-09

use gpui::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui::{App, Div, Entity, Hsla, Subscription, Window, div, hsla, prelude::*};

use crate::settings::SettingsDialog;
use patchwork_design_theme::{Theme as Colors, fs_sm};

/// The three numbers a color is slid by, and what each goes up to.
pub(super) const SLIDES: [(&str, f32); 3] =
    [("Hue", 360.), ("Saturation", 100.), ("Lightness", 100.)];

/// The hue, saturation and lightness of `color` as the sliders show them: degrees and percents.
#[must_use]
pub(super) fn slides_of(color: Hsla) -> [f32; 3] {
    [color.h * 360., color.s * 100., color.l * 100.]
}

/// The opaque color the sliders' `slides` name.
#[must_use]
pub(super) fn color_of([hue, saturation, lightness]: [f32; 3]) -> Hsla {
    hsla(hue / 360., saturation / 100., lightness / 100., 1.)
}

/// The kit states of the three sliders, kept while the editor is open.
pub(super) struct Sliders {
    states: [Entity<SliderState>; 3],
    _changes: [Subscription; 3],
}

impl Sliders {
    /// Makes the three sliders at `slides`; moving one runs `moved` with its index and value.
    pub(super) fn new(
        slides: [f32; 3],
        moved: impl Fn(&mut SettingsDialog, usize, f32, &mut Context<SettingsDialog>) + Clone + 'static,
        cx: &mut Context<SettingsDialog>,
    ) -> Self {
        let states = std::array::from_fn(|n| {
            let (_, max) = SLIDES[n];
            cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(max)
                    .step(1.)
                    .default_value(slides[n])
            })
        });
        let changes = std::array::from_fn(|n| {
            let moved = moved.clone();
            cx.subscribe(&states[n], move |d, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(SliderValue::Single(value)) = event else {
                    return;
                };
                moved(d, n, *value, cx);
            })
        });
        Self {
            states,
            _changes: changes,
        }
    }

    /// Moves the sliders to `slides` where they are elsewhere, as after another color is picked.
    pub(super) fn show(&self, slides: [f32; 3], window: &mut Window, cx: &mut App) {
        for (state, value) in self.states.iter().zip(slides) {
            if state.read(cx).value() != SliderValue::Single(value) {
                state.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
    }

    /// Slider `n`, named `label`, with its value written beside it.
    pub(super) fn slider(&self, n: usize, label: &'static str, value: f32, t: &Colors) -> Div {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .child(
                div().w_40().child(
                    Slider::new(&self.states[n])
                        .cursor_pointer()
                        .accessibility_label(label),
                ),
            )
            .child(
                div()
                    .w_7()
                    .text_size(gpui::px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(format!("{}", value.round())),
            )
    }
}
