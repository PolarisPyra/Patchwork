//! The cards that show how text reads in Settings → Interface: each size of a chat's text, and
//! whether anything moves.

// Rust guideline compliant 2026-10-09

use gpui::{AnyElement, Div, FontWeight, SharedString, div, prelude::*, px};
use patchwork_model::themes::TextSize;

use super::cards::{Extras, card, grid};
use crate::settings::SettingsDialog;
use crate::settings::controls::{switch_row};
use patchwork_design_theme::{fs_md, Theme as Colors, theme};

const SIZES: [(TextSize, &str); 3] = [
    (TextSize::Small, "Small"),
    (TextSize::Medium, "Medium"),
    (TextSize::Large, "Large"),
];

/// A grid of cards under its name, as one row of a section's card.
pub(super) fn titled(title: &'static str, cards: AnyElement, t: &Colors) -> AnyElement {
    div()
        .px_4()
        .pt_3()
        .child(div().text_size(px(fs_md())).text_color(t.text).child(title))
        .child(cards)
        .into_any_element()
}

/// The picture on a card that shows text: `sample` in `font` at `scale` of the medium size.
fn text_swatch(font: SharedString, scale: f32, sample: &'static str, t: &Colors) -> Div {
    div()
        .bg(t.bg_editor)
        .px_2p5()
        .flex()
        .flex_col()
        .justify_center()
        .font_family(font)
        .child(
            div()
                .text_size(px(20. * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child("Aa"),
        )
        .child(
            div()
                .truncate()
                .text_size(px(13. * scale))
                .text_color(t.text_muted)
                .child(sample),
        )
}

/// How large the app's text is.
pub(super) fn text_size_cards(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let t = *theme(cx);
    let font = patchwork_design_theme::font_ui();
    let cards = SIZES
        .into_iter()
        .map(|(size, name)| {
            card(
                format!("text-size-{name}"),
                name,
                text_swatch(font.clone(), size.scale(), "The quick brown fox", &t),
                d.settings.text_size == size,
                Extras {
                    notes: &[],
                    tools: Vec::new(),
                },
                move |d, cx| d.update(|s| s.text_size = size, cx),
                cx,
            )
        })
        .collect();
    let cards = grid("text-size", "Text size", cards, None);
    titled("Text size", cards, &t)
}

/// Whether animations and the Orchestrator's backdrop hold still.
pub(super) fn motion_row(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    switch_row(
        "reduce-motion",
        "Reduce motion",
        d.settings.reduce_motion,
        |d, on, cx| d.update(|s| s.reduce_motion = on, cx),
        cx,
    )
    .into_any_element()
}

/// The switch that has text fields blink their cursor.
pub(super) fn blink_row(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    switch_row(
        "cursor-blink",
        "Blinking cursor",
        d.settings.cursor_blink,
        |d, on, cx| d.update(|s| s.cursor_blink = on, cx),
        cx,
    )
    .into_any_element()
}
