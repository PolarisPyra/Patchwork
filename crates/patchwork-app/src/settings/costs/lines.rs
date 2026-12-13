//! Each provider's cost or tokens per period on a line of its own, filled below, so their shapes
//! can be compared.

use gpui::component::chart::AreaChart;
use gpui::{AnyElement, Role, SharedString, div, linear_color_stop, linear_gradient, prelude::*, px};
use patchwork_client::local::core::costs::{CostReport, Tally};
use patchwork_ui::logos::agent_label;
use std::rc::Rc;

use super::chart::{legend, period, scale_top};
use super::rows::{amount, measured, series, value};
use patchwork_ui::{Theme, fs_sm};

/// The chart's height, with its period labels.
const PLOT: f32 = 144.;

/// One period: its label, and each provider's value in it in the order the series are drawn.
type Period = (SharedString, Rc<[Tally]>);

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
    let data: Vec<Period> = report
        .buckets
        .iter()
        .map(|b| {
            let values = drawn
                .iter()
                .map(|p| {
                    b.by_agent
                        .iter()
                        .find(|(agent, _)| *agent == p.agent)
                        .map(|(_, tally)| *tally)
                        .unwrap_or_default()
                })
                .collect();
            (SharedString::from(period(report, b)), values)
        })
        .collect();
    let top = scale_top(
        data.iter()
            .flat_map(|(_, v)| v.iter().map(|tally| value(tally, by_cost)))
            .fold(0., f64::max),
    );
    let mut chart = AreaChart::new(data)
        .id("costs-lines-chart")
        .natural()
        .x(|(label, _): &Period| label.clone())
        .y_domain(0., top)
        .y_axis(true)
        .y_tick_count(3)
        .y_tick_format(move |v| amount(v, by_cost))
        .x_tick_count(n.min(6))
        .grid_dashed(true);
    for (i, p) in drawn.iter().enumerate() {
        let color = series(p.agent, t);
        chart = chart
            .y(move |(_, v): &Period| value(&v[i], by_cost))
            .stroke(color)
            .fill(linear_gradient(
                180.,
                linear_color_stop(color.opacity(0.28), 0.),
                linear_color_stop(color.opacity(0.), 1.),
            ))
            .name(agent_label(p.agent));
    }
    let chart = chart.tooltip_value(move |(_, tallies), i, v| {
        tallies
            .get(i)
            .map_or_else(|| amount(v, by_cost), |tally| measured(tally, by_cost))
            .into()
    });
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
