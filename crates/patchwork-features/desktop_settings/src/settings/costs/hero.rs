//! The overview's left side: the range's cost or tokens in full, then each provider's share.

// Rust guideline compliant 2026-11-28

use patchwork_design_theme::logos::agent_label;
use gpui::component::Sizable as _;
use gpui::component::progress::Progress;
use gpui::{Div, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::costs::CostReport;

use super::chart::swatch;
use super::rows::{amount, dollars, grouped, series, value};
use patchwork_design_theme::{Theme, fs_sm, fs_xs, fs_xxl};
use patchwork_design_theme::text::format_tokens;

/// The share `part` is of `whole`, from zero to one; none of nothing.
#[must_use]
fn share(part: f64, whole: f64) -> f64 {
    if whole > 0. {
        (part / whole).clamp(0., 1.)
    } else {
        0.
    }
}

/// A share as the percent a progress bar fills to.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "a percent from zero to a hundred fits an f32"
)]
fn percent(share: f64) -> f32 {
    (share.clamp(0., 1.) * 100.) as f32
}

pub(super) fn hero(report: &CostReport, by_cost: bool, t: &Theme) -> Div {
    let range = &report.in_range;
    let (label, figure, under) = if by_cost {
        (
            "Estimated cost",
            dollars(range.cost()),
            format!("{} tokens", format_tokens(range.tokens())),
        )
    } else {
        (
            "Tokens",
            grouped(range.tokens()),
            format!("{} read from cache", format_tokens(range.cache_read)),
        )
    };
    let whole = value(range, by_cost);
    let providers = report.providers.iter().map(|p| {
        let part = value(&p.in_range, by_cost);
        let share = share(part, whole);
        let name = agent_label(p.agent);
        let color = series(p.agent, t);
        div()
            .id(SharedString::from(format!("cost-provider-{name}")))
            .role(Role::ListItem)
            .aria_label(SharedString::from(format!(
                "{name}: {}, {:.0}%",
                amount(part, by_cost),
                share * 100.
            )))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(fs_sm()))
                    .child(swatch(name, color).flex_1())
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.text_muted)
                            .child(amount(part, by_cost)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w_9()
                            .text_right()
                            .text_color(t.text_subtle)
                            .child(format!("{:.0}%", share * 100.)),
                    ),
            )
            .child(
                Progress::new(SharedString::from(format!("cost-share-{name}")))
                    .value(percent(share))
                    .color(color)
                    .xsmall()
                    .accessibility_label(format!("{name}'s share")),
            )
    });
    div()
        .flex()
        .flex_col()
        .gap_3()
        .w(px(220.))
        .flex_none()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(fs_xxl()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(figure),
                )
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_subtle)
                        .child(under),
                ),
        )
        .child(
            div()
                .id("costs-shares")
                .role(Role::List)
                .aria_label("Share by provider")
                .flex()
                .flex_col()
                .gap_2p5()
                .children(providers),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_its_fraction_of_the_whole() {
        assert!((share(25., 100.) - 0.25).abs() < f64::EPSILON);
        assert!((share(3., 3.) - 1.).abs() < f64::EPSILON);
    }

    #[test]
    fn nothing_out_of_nothing_is_no_share() {
        assert!(share(5., 0.).abs() < f64::EPSILON);
        assert!(share(0., 0.).abs() < f64::EPSILON);
    }

    #[test]
    fn the_bar_fills_to_the_share_in_percent() {
        assert!((percent(0.25) - 25.).abs() < f32::EPSILON);
        assert!((percent(1.5) - 100.).abs() < f32::EPSILON);
        assert!(percent(-1.).abs() < f32::EPSILON);
    }
}
