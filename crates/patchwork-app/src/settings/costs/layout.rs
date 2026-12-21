//! The Costs pane drawn.

use quilt::Sizable as _;
use patchwork_ui::icons::Spinner;
use patchwork_ui::logos::agent_label;
use gpui::{AnyElement, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::costs::{CostFilter, CostRange, Tally};

use super::chart::chart;
use super::hero::hero;
use super::lines::lines;
use super::rows::{
    Cell, chat_row, dollars, grouped, measured, kinds, pick_row, provider_row, sources, strip,
};
use super::report::CostMetric;
use crate::settings::SettingsDialog;
use crate::settings::controls::{empty, list_box, section_heading, segmented};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_sm, radius_lg, radius_sm, tabular_figures, theme};
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::text::format_tokens;
use patchwork_ui::icons::icon;

pub fn render(d: &mut SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    d.load_costs(cx);
    let t = *theme(cx);
    let Some(report) = d.costs.report.clone() else {
        return div()
            .id("costs-loading")
            .role(Role::Status)
            .aria_label("Adding up costs")
            .flex()
            .items_center()
            .gap_2()
            .py_2p5()
            .text_color(t.text_muted)
            .child(Spinner::new().with_size(gpui::px(14.)).color(t.text_muted))
            .child("Adding up costs")
            .into_any_element();
    };
    let ranges: Vec<(CostRange, &str)> = CostRange::ALL.iter().map(|r| (*r, r.label())).collect();
    let picker = segmented(
        "costs-range",
        "Range",
        d.costs.range,
        &ranges,
        &t,
        SettingsDialog::set_cost_range,
        cx,
    );
    let metric = segmented(
        "costs-metric",
        "Measure",
        d.costs.metric,
        &[(CostMetric::Cost, "Cost"), (CostMetric::Tokens, "Tokens")],
        &t,
        SettingsDialog::set_cost_metric,
        cx,
    );
    let export = patchwork_ui::button("costs-export")
        .accessibility_label("Export CSV")
        .flex_none()
        .h_6()
        .px_2p5()
        .rounded(px(radius_sm()))
        .bg(gpui::transparent_black())
        .text_color(t.text_muted)
        .on_click(cx.listener(|d, _, _, cx| d.export_costs(cx)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_sm()))
                .child(icon(IconName::Export, 14.))
                .child("Export CSV"),
        );
    let clear = d.costs.filter.as_ref().map(|f| {
        let name = match f {
            CostFilter::Provider(agent) => agent_label(*agent).to_string(),
            CostFilter::Model(agent, model) => format!(
                "{} · {}",
                model.as_deref().unwrap_or("Default model"),
                agent_label(*agent)
            ),
            CostFilter::Project(name) => name.clone().unwrap_or_else(|| "No project".into()),
        };
        patchwork_ui::button("costs-filter")
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(t.text)
                    .hover(t.bg_hover)
                    .active(t.bg_hover),
            )
            .accessibility_label(format!("Clear filter: {name}"))
            .flex_none()
            .min_w_0()
            .h_6()
            .px_2p5()
            .rounded(px(radius_sm()))
            .bg(t.bg_selected)
            .on_click(cx.listener(|d, _, _, cx| d.toggle_cost_filter(None, cx)))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(fs_sm()))
                    .child(div().min_w_0().truncate().child(name))
                    .child(icon(IconName::X, 11.)),
            )
    });
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        // The pane starts here, without a row's own space above it.
        .pt_3()
        .pb_1()
        .child(metric)
        .child(picker)
        .children(clear)
        .child(div().ml_auto().child(export));
    if report.all.replies == 0 {
        return empty("No replies with token counts yet", &t).into_any_element();
    }
    let range = &report.in_range;
    let by_cost = d.costs.metric == CostMetric::Cost;
    let overview = div()
        .id("costs-overview")
        .role(Role::Group)
        .aria_label("Overview")
        .flex()
        .flex_wrap()
        .gap_6()
        .p_4()
        .rounded(px(radius_lg()))
        .border_1()
        .border_color(t.border)
        .child(hero(&report, by_cost, &t))
        .when(
            !by_cost || range.unpriced == 0 || range.unpriced < range.tokens(),
            |view| view.child(chart(&report, d.costs.bar, by_cost, &t, cx)),
        );
    // A period's figure in the metric picked, with the other one under it.
    let cell = |label: &'static str, tally: &Tally| {
        let tokens = format!("{} tokens", format_tokens(tally.tokens()));
        let (value, detail) = if by_cost {
            (measured(tally, true), tokens)
        } else {
            (tokens, measured(tally, true))
        };
        Cell {
            label,
            value,
            detail,
        }
    };
    let per_reply = if by_cost && range.unpriced == 0 {
        format!(
            "{} per reply",
            dollars(range.cost() / range.replies.max(1) as f64)
        )
    } else {
        format!(
            "{} tokens per reply",
            format_tokens(range.tokens() / range.replies.max(1))
        )
    };
    let summary = strip(
        "costs-summary",
        "Summary",
        vec![
            cell("Today", &report.today),
            cell("This month", &report.month),
            cell("All time", &report.all),
            Cell {
                label: "Saved by cache",
                value: if range.unpriced_read > 0 {
                    "Incomplete".into()
                } else {
                    dollars(range.cache_saved)
                },
                detail: format!("{:.0}% of input cached", range.cache_share() * 100.),
            },
            Cell {
                label: "Replies",
                value: grouped(range.replies),
                detail: per_reply,
            },
        ],
        &t,
    );
    let chats: Vec<AnyElement> = report
        .chats
        .iter()
        .enumerate()
        .map(|(ix, c)| chat_row((ix, report.chats.len()), c, range, &t, cx))
        .collect();
    let on = d.costs.filter.as_ref();
    let providers: Vec<AnyElement> = report
        .providers
        .iter()
        .enumerate()
        .map(|(ix, p)| provider_row((ix, report.providers.len()), p, range, on, &t, cx))
        .collect();
    let models: Vec<AnyElement> = report
        .models
        .iter()
        .enumerate()
        .map(|(ix, m)| {
            let model = m.model.as_deref().unwrap_or("Default model");
            pick_row(
                (ix, report.models.len()),
                format!("{model} · {}", agent_label(m.agent)),
                &m.tally,
                range,
                (CostFilter::Model(m.agent, m.model.clone()), on),
                &t,
                cx,
            )
        })
        .collect();
    let projects: Vec<AnyElement> = report
        .projects
        .iter()
        .enumerate()
        .map(|(ix, p)| {
            let name = p.name.clone().unwrap_or_else(|| "No project".into());
            pick_row(
                (ix, report.projects.len()),
                name,
                &p.tally,
                range,
                (CostFilter::Project(p.name.clone()), on),
                &t,
                cx,
            )
        })
        .collect();
    let list = |rows: Vec<AnyElement>, id: &'static str, label: &'static str| {
        list_box(rows, &t)
            .id(id)
            .role(Role::List)
            .aria_label(SharedString::from(label))
    };
    // 16 above a heading and 8 below it, as in the other panes, with the column's 8 gap.
    let heading = |text: &'static str| section_heading(text, false, &t).mt_2().mb(px(0.));
    div()
        .flex()
        .flex_col()
        .gap_2()
        // Costs and token counts line up in columns and change with the range picked.
        .font_features(tabular_figures())
        .child(header)
        .when(range.unpriced > 0, |d| {
            let missing = grouped(range.unpriced);
            let message = if range.unpriced == range.tokens() {
                format!("No price is available for any of the {missing} tokens in this range.")
            } else {
                format!("{missing} tokens have no price. Charts exclude their cost. A plus sign marks partial estimates.")
            };
            d.child(div().text_color(t.text_muted).text_size(px(fs_sm())).child(message))
        })
        .child(overview)
        .child(summary)
        .children(lines(&report, by_cost, &t))
        .child(heading("Tokens"))
        .child(kinds(range, &t))
        .when(range.subagent_tokens > 0, |d| {
            d.child(heading("By source")).child(sources(range, &t))
        })
        .when(!chats.is_empty(), |d| {
            d.child(heading("Most expensive chats")).child(list(
                chats,
                "costs-chats",
                "Most expensive chats",
            ))
        })
        .child(heading("By provider"))
        .child(list(providers, "costs-providers", "Cost by provider"))
        .child(heading("By model"))
        .child(list(models, "costs-models", "Cost by model"))
        .child(heading("By project"))
        .child(list(projects, "costs-projects", "Cost by project"))
        .into_any_element()
}
