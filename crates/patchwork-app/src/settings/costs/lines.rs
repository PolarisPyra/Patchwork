//! Each provider's cost or tokens per period on a line of its own, filled below, so their shapes
//! can be compared.

use quilt::chart::{area_chart, Series, Period};
use gpui::{AnyElement, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::costs::{CostReport};
use patchwork_ui::logos::agent_label;

use super::chart::{legend, period, scale_top};
use super::rows::{amount, measured, series, value};
use patchwork_ui::{Theme, fs_sm};

/// The chart's height, with its period labels.
const PLOT: f32 = 144.;

pub(super) fn lines(report: &CostReport, by_cost: bool, t: &Theme) -> Option<AnyElement> {
    let n = report.buckets.len();
    if report.providers.len() < 2
        || n < 2
        || (by_cost
            && report.in_range.unpriced > 0
            && report.in_range.unpriced == report.in_range.tokens())
    {
        return None;
    }
    // The first provider is drawn last, on top.
    let drawn: Vec<_> = report.providers.iter().rev().collect();
    let mut curves: Vec<_> = drawn
        .iter()
        .map(|p| Series {
            color: series(p.agent, t),
            values: Vec::with_capacity(n),
        })
        .collect();
    let mut peak = 0_f64;
    let periods = report
        .buckets
        .iter()
        .map(|b| {
            let label = period(report, b);
            let mut tooltip = label.clone();
            for (curve, p) in curves.iter_mut().zip(&drawn) {
                let tally = b
                    .by_agent
                    .iter()
                    .find(|(agent, _)| *agent == p.agent)
                    .map(|(_, t)| *t)
                    .unwrap_or_default();
                let v = value(&tally, by_cost);
                peak = peak.max(v);
                curve.values.push(v);
                tooltip.push('\n');
                tooltip.push_str(agent_label(p.agent));
                tooltip.push_str("  ");
                tooltip.push_str(&measured(&tally, by_cost));
            }
            Period {
                label: label.into(),
                tooltip,
            }
        })
        .collect();
    let top = scale_top(peak);
    let chart = area_chart(
        curves,
        periods,
        top,
        [top, top / 2., 0.].map(|v| amount(v, by_cost)),
        t,
    );
    let spoken: Vec<String> = report
        .providers
        .iter()
        .map(|p| {
            format!(
                "{} {}",
                agent_label(p.agent),
                measured(&p.in_range, by_cost)
            )
        })
        .collect();
    let what = if by_cost { "Cost" } else { "Tokens" };
    let title = format!("{what} by provider");
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded(px(patchwork_ui::radius_lg()))
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(fs_sm()))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(title.clone()),
                    )
                    .children(legend("costs-lines-legend", report, t)),
            )
            .child(
                div()
                    .id("costs-lines")
                    .role(Role::Image)
                    .aria_label(SharedString::from(format!(
                        "{title}: {}",
                        spoken.join(", ")
                    )))
                    .w_full()
                    .h(px(PLOT))
                    .child(chart),
            )
            .into_any_element(),
    )
}
