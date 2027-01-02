//! Settings → MCP drawn.

use std::collections::BTreeMap;
use gpui::{AnyElement, Window, div, prelude::*, px};
use patchwork_client::local::core::mcp::ToolInfo;
use crate::settings::SettingsDialog;
use crate::settings::controls::{
    FieldKind, Section, alert, empty, empty_action, list_box, search_box, success_alert,
    warning_alert,
};
use crate::settings::extensions::filter_select;
use patchwork_ui::icons::IconName;
use patchwork_ui::{loading_row, theme};

use patchwork_ui::icons::icon;
use super::form::Draft;
use super::rows::server_row;
use super::servers::{Card, Client, merge, order};
use super::detail;
use super::form;

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    if !std::mem::replace(&mut d.mcp.asked, true) {
        d.reload_mcp(cx);
    }
    let t = *theme(cx);
    let error = d
        .mcp
        .error
        .clone()
        .map(|e| alert("mcp-error", e).pt_0().pb_3());
    let notice = d
        .mcp
        .notice
        .clone()
        .map(|n| success_alert("mcp-notice", n).pt_0().pb_3());
    // Only a placeholder until the servers are listed.
    let Some(servers) = &d.mcp.servers else {
        return div()
            .children(error)
            .child(Section::new("MCP servers").child(loading_row("Reading MCP servers…", &t)))
            .into_any_element();
    };
    if d.mcp.editing.is_some() {
        return form::render(d, window, cx);
    }
    let mut cards = merge(servers, &d.mcp.clis);
    let app_icon = crate::settings::general::app_icon(&d.settings);
    // Tools API turns would get; past the budget, the last ones are left out.
    let on_count: usize = cards
        .iter()
        .filter(|c| c.own.as_ref().is_some_and(|o| o.status == "ready"))
        .map(|c| c.on_tools().len())
        .sum();
    let budget = d.mcp.budget.unwrap_or(usize::MAX);
    let over = on_count > budget;
    order(&mut cards);

    if let Some(card) = d
        .mcp
        .open_id
        .as_ref()
        .and_then(|id| cards.iter().find(|c| &c.id == id))
        .cloned()
    {
        return div()
            .flex()
            .flex_col()
            .children(notice)
            .child(detail::render(d, &card, &app_icon, window, cx))
            .into_any_element();
    }

    let filter = d.mcp.filter;
    let typed = d.mcp.query.clone();
    let query = typed.trim().to_lowercase();
    let matches = |c: &Card| -> Vec<ToolInfo> {
        if query.is_empty() {
            return Vec::new();
        }
        c.tools
            .iter()
            .filter(|t| {
                format!("{} {}", t.name, t.description)
                    .to_lowercase()
                    .contains(&query)
            })
            .cloned()
            .collect()
    };
    // Servers waiting on a sign-in get a list of their own above the rest, whatever the search.
    let waiting: Vec<(&Card, Vec<ToolInfo>)> = cards
        .iter()
        .filter(|c| c.sign_in_needed())
        .map(|c| (c, Vec::new()))
        .collect();
    let shown: Vec<(&Card, Vec<ToolInfo>)> = cards
        .iter()
        .filter(|c| !c.sign_in_needed())
        .filter(|c| filter.is_none_or(|f| c.uses.iter().any(|u| u.client == f)))
        .map(|c| (c, matches(c)))
        .filter(|(c, m)| {
            query.is_empty()
                || !m.is_empty()
                || [c.name.as_str(), c.target.as_str(), c.status]
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
                || c.uses.iter().any(|u| {
                    [
                        u.client.label(),
                        u.file.as_str(),
                        u.status,
                        u.scope.as_deref().unwrap_or_default(),
                        u.error.as_deref().unwrap_or_default(),
                    ]
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
                })
        })
        .collect();

    let search = d.field(
        "mcp-search",
        "Search MCP servers",
        &typed,
        "Search",
        FieldKind {
            live: true,
            search: true,
            ..Default::default()
        },
        |d, text, cx| {
            d.mcp.query = text;
            cx.notify();
        },
        window,
        cx,
    );
    let mut clients = vec![Client::Patchwork];
    for group in &d.mcp.clis {
        let client = Client::Provider(group.agent);
        if !clients.contains(&client) {
            clients.push(client);
        }
    }
    if let Some(active) = filter
        && !clients.contains(&active)
    {
        clients.push(active);
    }
    let mut options = vec![(None, "All", cards.len())];
    for client in clients {
        let count = cards
            .iter()
            .filter(|c| c.uses.iter().any(|u| u.client == client))
            .count();
        options.push((Some(client), client.label(), count));
    }
    let picker = filter_select(
        d,
        "mcp-filter",
        "Show servers for",
        options,
        &filter,
        |d, chosen, cx| {
            d.mcp.filter = chosen;
            cx.notify();
        },
        window,
        cx,
    );
    let tools = div()
        .flex()
        .flex_wrap()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(picker)
        .child(
            search_box(search)
                .min_w(px(120.))
                .w(px(208.))
                .max_w_full()
                .flex_shrink(1.),
        )
        .child(
            patchwork_ui::button("mcp-add")
                .accessibility_label("Add server")
                .px_2p5()
                .gap_1p5()
                .child(icon(IconName::Plus, 13.))
                .child("Add server")
                .on_click(
                    cx.listener(|d, _, window, cx| d.open_mcp_form(Draft::default(), window, cx)),
                ),
        );

    let warning = over.then(|| {
        warning_alert(
            "mcp-over-budget",
            format!(
                "{} of {on_count} tools are left out of API chats, which carry {budget}. Turn some off on a server's page; external CLIs are not affected.",
                on_count - budget
            ),
        )
        .pt_0()
        .mb_3()
    });
    let signing = d.mcp.signing_in.clone();
    let draw = |cards: &[(&Card, Vec<ToolInfo>)], cx: &mut Context<SettingsDialog>| {
        cards
            .iter()
            .enumerate()
            .map(|(ix, (c, m))| {
                let m: Vec<_> = m.iter().collect();
                let at = (ix, cards.len());
                server_row(at, c, &m, (over, signing.as_ref()), &app_icon, &t, cx)
            })
            .collect::<Vec<AnyElement>>()
    };
    let sign_in = (!waiting.is_empty()).then(|| {
        Section::new("Sign-in needed")
            .bare()
            .child(list_box(draw(&waiting, cx), &t))
    });
    let rows = draw(&shown, cx);
    let list = if rows.is_empty() && !waiting.is_empty() && query.is_empty() {
        None
    } else if rows.is_empty() && query.is_empty() {
        // The empty list offers the header's Add server again, as the step that fills it.
        Some(empty_action(
            "No servers",
            patchwork_ui::action_button("mcp-add-empty")
                .label("Add server")
                .on_click(
                    cx.listener(|d, _, window, cx| d.open_mcp_form(Draft::default(), window, cx)),
                ),
            &t,
        ))
    } else if rows.is_empty() {
        Some(empty(format!("Nothing matches “{}”", typed.trim()), &t))
    } else {
        Some(list_box(rows, &t))
    };
    div()
        .flex()
        .flex_col()
        .children(error)
        .children(notice)
        .children(sign_in)
        .child(
            Section::new("MCP servers")
                .action(tools)
                .bare()
                .children(warning)
                .children(list),
        )
        .child(crate::settings::controls::share_with_clis(d, cx))
        .into_any_element()
}

/// `KEY=value` lines for environment variables, `Name: value` lines for headers, with a stored
/// value shown as `STORED`.
pub(super) fn pairs_text(pairs: &BTreeMap<String, String>, sep: &str) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}{sep}{}", if v.is_empty() { form::STORED } else { v }))
        .collect::<Vec<_>>()
        .join("\n")
}
