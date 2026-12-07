use gpui::component::Selectable as _;
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::tag::Tag;
use gpui::{FontWeight, prelude::*, px};

use crate::{Theme, radius, tabular_figures};

/// An activity bar button named `id`, whose tooltip shows the keys of `action`, which does the
/// same.
pub fn activity_button(
    id: &'static str,
    label: String,
    action: &dyn gpui::Action,
    t: &Theme,
    active: bool,
) -> Button {
    let base = crate::button(id)
        .ghost()
        .tooltip_with_action(id, action, None)
        .accessibility_label(label)
        .selected(active)
        .relative()
        .size_7()
        .p_0()
        .rounded(px(radius()));
    if active {
        base.bg(t.bg_selected).text_color(t.text)
    } else {
        base.text_color(t.text_muted)
    }
}

/// The count pinned to an activity bar cell's bottom-right corner, in at most four characters.
#[must_use]
pub fn activity_count(n: usize, t: &Theme) -> Tag {
    Tag::custom(t.accent, t.text_on_accent, t.bg_app)
        .rounded_full()
        .absolute()
        .right_0p5()
        .bottom(px(-4.))
        .min_w_4()
        .h_4()
        .px_1()
        .py_0()
        .justify_center()
        .text_size(px(9.))
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(14.))
        .font_features(tabular_figures())
        .child(compact_count(n))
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
