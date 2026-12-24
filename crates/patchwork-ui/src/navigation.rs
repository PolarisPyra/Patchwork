use quilt::Selectable as _;
use quilt::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use quilt::Tag;
use gpui::{FontWeight, div, prelude::*, px};

use crate::{Theme, font_ui, fs_xs, radius, tabular_figures};

/// An activity bar button named `id`.
pub fn activity_button(
    id: &'static str,
    label: String,
    t: &Theme,
    active: bool,
    cx: &gpui::App,
) -> Button {
    let rest = if active { t.text } else { t.text_muted };
    crate::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rest)
                .hover_foreground(t.text),
        )
        .accessibility_label(label)
        .selected(active)
        .relative()
        .size_7()
        .p_0()
        .rounded(px(radius()))
}

/// The count pinned to an activity bar cell's bottom-right corner, in at most four characters.
#[must_use]
pub fn activity_count(n: usize, t: &Theme, cx: &gpui::App) -> Tag {
    let size = px(fs_xs());
    // A circle a little taller than the digits, inside its 1px ring.
    let round = (fs_xs() + 7.).round();
    let line = px(round - 2.);
    // A line box centers the font's ascent and descent, which leaves digits, all cap height and
    // no descent, sitting high. This moves the digits' own middle to the circle's middle.
    let font = gpui::Font {
        weight: FontWeight::BOLD,
        ..gpui::font(font_ui())
    };
    let text = cx.text_system();
    let id = text.resolve_font(&font);
    // Text paints its baseline at (line + ascent - descent) / 2 from the top. Font metrics give
    // the descent below the baseline as a negative number, so take its size.
    let ascent = text.ascent(id, size);
    let descent = text.descent(id, size).abs();
    let middle = (line + ascent - descent) / 2. - text.cap_height(id, size) / 2.;
    let nudge = (line / 2. - middle).round();
    Tag::custom(t.accent, t.text_on_accent, t.bg_app)
        .rounded_full()
        .absolute()
        .right_0p5()
        .bottom(px(-5.))
        .min_w(px(round))
        .h(px(round))
        .px_1()
        .py_0()
        .justify_center()
        .text_size(size)
        .font_weight(FontWeight::BOLD)
        .line_height(line)
        .font_features(tabular_figures())
        .child(
            div()
                .relative()
                .top(nudge)
                .line_height(line)
                .child(compact_count(n)),
        )
}

/// A count in at most four characters: `238`, `1.2k`, `12k`, `999k`, then `1M+`.
fn compact_count(n: usize) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 if n % 1_000 >= 100 => format!("{}.{}k", n / 1_000, n % 1_000 / 100),
        1_000..1_000_000 => format!("{}k", n / 1_000),
        _ => "1M+".into(),
    }
}
