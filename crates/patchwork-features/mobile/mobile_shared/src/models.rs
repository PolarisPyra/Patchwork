//! The sheet that picks the agent and model a chat runs on: the agents across its top, each with
//! its mark, and the models of the one in view below, the chat's own with a check.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use gpui::component::list::ListItem;
use gpui::component::{h_flex, v_flex};
use gpui::{
    AnyElement, Context, FontWeight, ScrollHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};
use patchwork_client::Session;
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm};
use patchwork_protocol::app::ModelInfo;

use crate::overlay::Overlay;
use crate::sheet_drag::{Redraw, SheetDrag};
use crate::{CONTROL_RADIUS, agent_kind, agent_mark, agent_name, lit};

/// The corners of the sheet's top edge.
const SHEET_RADIUS: f32 = 24.;
/// The height of a model's row.
const ROW: f32 = 48.;
/// The width of an agent's tile.
const TILE: f32 = 72.;
/// The size of an agent's mark in its tile.
const TILE_MARK: f32 = 28.;
/// The room the sheet leaves above it at its tallest.
const TOP_ROOM: f32 = 48.;
/// The width and height of the bar that shows the sheet can be dragged.
const GRABBER: (f32, f32) = (36., 5.);

/// Which chat the sheet picks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelTarget {
    /// The chat being drafted, which its first message makes.
    Draft,
    /// A chat the Patchwork has, by its id.
    Chat(String),
}

/// What the sheet holds while it is up.
#[derive(Debug, Clone)]
pub(crate) struct ModelSheet {
    pub(crate) target: ModelTarget,
    /// The agent whose models are in view.
    pub(crate) agent: String,
    /// The agent and model the chat runs on now.
    pub(crate) picked: (String, Option<String>),
    /// Whether only the chat's own agent can be picked, as once its first turn ran.
    pub(crate) locked: bool,
    /// Whether the agent's legacy models are in view, on their own page.
    pub(crate) legacy_open: bool,
}

impl ModelSheet {
    /// Picks `model` of the agent in view for the sheet's chat.
    fn pick(&self, model: Option<String>, cx: &mut gpui::App) {
        let agent = self.agent.clone();
        match &self.target {
            ModelTarget::Draft => Session::pick_draft_model(agent, model, cx),
            ModelTarget::Chat(id) => Session::set_chat_model(id.clone(), agent, model, cx),
        }
    }
}

/// The models each agent offered on the computer the dev build was built on, by agent id.
static BAKED: LazyLock<HashMap<String, Vec<ModelInfo>>> = LazyLock::new(|| {
    option_env!("PATCHWORK_ANDROID_MODELS")
        .filter(|_| crate::DEV_BUILD)
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default()
});

/// Agent `id`'s models as the dev build was built with them, when the Patchwork could not list
/// them.
fn baked(id: &str, cx: &gpui::App) -> Option<Vec<ModelInfo>> {
    if !Session::get(cx).agents.unlisted.contains(id) {
        return None;
    }
    BAKED.get(id).filter(|models| !models.is_empty()).cloned()
}

/// The models to list for agent `id`: the loaded ones, the dev build's own when the Patchwork
/// cannot list them, or the default alone. None while they are on their way.
fn listed(id: &str, cx: &gpui::App) -> Option<Vec<ModelInfo>> {
    let agents = &Session::get(cx).agents;
    if let Some(models) = agents.models(id) {
        return Some(models.to_vec());
    }
    if let Some(models) = baked(id, cx) {
        return Some(models);
    }
    (!agents.loading.contains(id)).then(|| {
        vec![ModelInfo {
            id: None,
            label: "Default".into(),
            legacy: false,
        }]
    })
}

/// The ids of the agents to show: the Patchwork's, with the picked one first when it is missing.
fn agent_ids(sheet: &ModelSheet, cx: &gpui::App) -> Vec<String> {
    let mut ids: Vec<String> = Session::get(cx)
        .agents
        .list
        .iter()
        .map(|agent| agent.id.clone())
        .collect();
    if !ids.contains(&sheet.picked.0) {
        ids.insert(0, sheet.picked.0.clone());
    }
    ids
}

/// The sheet, risen from the bottom edge over `safe_bottom` dp of system bar, and kept
/// `safe_top` dp clear of the top edge.
#[expect(
    clippy::too_many_arguments,
    reason = "the sheet reads the overlay's whole frame"
)]
pub(crate) fn card(
    sheet: &ModelSheet,
    safe_top: f32,
    safe_bottom: f32,
    viewport: f32,
    drag: &SheetDrag,
    scroll: &ScrollHandle,
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> gpui::Div {
    let this = cx.weak_entity();
    let changed: Redraw = Rc::new(move |_, cx| {
        let _ = this.update(cx, |_, cx| cx.notify());
    });
    let rows = if sheet.legacy_open {
        legacy_rows(sheet, t, cx)
    } else {
        model_rows(sheet, t, cx)
    };
    let top = if sheet.legacy_open {
        h_flex()
            .id("overlay.models.back")
            .mx_3()
            .mb_1()
            .h(px(ROW))
            .px_2()
            .gap_2()
            .rounded(px(CONTROL_RADIUS))
            .active(|d| d.bg(lit(t)))
            .debug_selector(|| "overlay.models.back".into())
            .child(icon(IconName::CaretLeft, 20.).text_color(t.text))
            .child(
                div()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.text)
                    .child("Legacy models"),
            )
            .on_click(cx.listener(|this, _, _, cx| this.leave_legacy(cx)))
            .into_any_element()
    } else {
        let tiles = agent_ids(sheet, cx)
            .into_iter()
            .enumerate()
            .map(|(ix, id)| tile(sheet, ix, id, t, cx))
            .collect::<Vec<_>>();
        v_flex()
            .child(
                div()
                    .px_5()
                    .pb_2()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.text)
                    .child("Model"),
            )
            .child(
                h_flex()
                    .id("overlay.models.agents")
                    .w_full()
                    .px_3()
                    .gap_1()
                    .overflow_x_scroll()
                    .children(tiles),
            )
            .into_any_element()
    };
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .justify_end()
        .child(
            v_flex()
                .id("overlay.models")
                .occlude()
                .relative()
                .w_full()
                .max_h(px((viewport - safe_top - TOP_ROOM).max(ROW * 4.)))
                .min_h(px(drag.tallest()))
                .rounded_tl(px(SHEET_RADIUS))
                .rounded_tr(px(SHEET_RADIUS))
                .bg(t.bg_elevated)
                .shadow_lg()
                .pt_2()
                .pb(px(safe_bottom + 12.))
                .child(drag.listener(Some(scroll.clone()), changed))
                .child(
                    div().w_full().flex().justify_center().pb_2().child(
                        div()
                            .w(px(GRABBER.0))
                            .h(px(GRABBER.1))
                            .rounded_full()
                            .bg(t.border),
                    ),
                )
                .child(top)
                .child(
                    v_flex()
                        .id("overlay.models.list")
                        .w_full()
                        .flex_shrink_0()
                        .min_h_0()
                        .max_h(px((viewport * 0.5).max(ROW * 3.)))
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .px_3()
                        .pt_1()
                        .children(rows),
                ),
        )
}

/// Agent `id`'s tile: its mark over its name, tinted while its models are in view.
fn tile(
    sheet: &ModelSheet,
    ix: usize,
    id: String,
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> AnyElement {
    let browsing = sheet.agent == id;
    let open = !sheet.locked || sheet.picked.0 == id;
    let mark = agent_mark(&id, None, TILE_MARK)
        .unwrap_or_else(|| icon(IconName::Robot, TILE_MARK).into_any_element());
    let name: SharedString = agent_kind(&id)
        .map_or_else(|| agent_name(&id), |kind| kind.identity().name.to_string())
        .into();
    div()
        .id(("overlay.models.agent", ix))
        .flex_none()
        .w(px(TILE))
        .py_1p5()
        .rounded(px(CONTROL_RADIUS + 4.))
        .flex()
        .flex_col()
        .items_center()
        .gap_1p5()
        .when(browsing, |d| d.bg(lit(t)))
        .when(!open, |d| d.opacity(0.35))
        .debug_selector(move || format!("overlay.models.agent.{ix}"))
        .child(
            div()
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text)
                .child(mark),
        )
        .child(
            div()
                .w_full()
                .px_1()
                .truncate()
                .text_center()
                .text_size(px(fs_sm()))
                .text_color(if browsing { t.text } else { t.text_muted })
                .child(name),
        )
        .when(open && !browsing, |d| {
            d.on_click(cx.listener(move |this, _, _, cx| {
                this.browse(id.clone(), cx);
            }))
        })
        .into_any_element()
}

/// The rows of the models of the agent in view, current ones first, then the legacy ones.
fn model_rows(sheet: &ModelSheet, t: &Theme, cx: &mut Context<'_, Overlay>) -> Vec<AnyElement> {
    let Some(models) = listed(&sheet.agent, cx) else {
        return vec![
            div()
                .h(px(ROW))
                .px_3()
                .flex()
                .items_center()
                .text_size(px(fs_md()))
                .text_color(t.text_muted)
                .child("Loading models")
                .into_any_element(),
        ];
    };
    let (current, legacy): (Vec<_>, Vec<_>) = models.into_iter().partition(|m| !m.legacy);
    let mut rows: Vec<AnyElement> = current
        .into_iter()
        .enumerate()
        .map(|(ix, model)| row(sheet, ix, model, t, cx))
        .collect();
    if Session::get(cx).agents.unlisted.contains(&sheet.agent) && baked(&sheet.agent, cx).is_none()
    {
        rows.push(
            div()
                .px_3()
                .pt_2()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("Update Patchwork on your computer to list this agent's models")
                .into_any_element(),
        );
    }
    if !legacy.is_empty() {
        rows.push(legacy_folder(sheet, &legacy, t, cx));
    }
    rows
}

/// The row that opens the agent's legacy models, naming the chat's own when it is one of them.
fn legacy_folder(
    sheet: &ModelSheet,
    legacy: &[ModelInfo],
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> AnyElement {
    let chosen = legacy
        .iter()
        .find(|model| sheet.picked.0 == sheet.agent && sheet.picked.1 == model.id)
        .map_or_else(|| legacy.len().to_string(), |model| model.label.clone());
    ListItem::new("overlay.models.legacy")
        .h(px(ROW))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child("Legacy models"),
                )
                .child(
                    div()
                        .text_size(px(fs_md()))
                        .text_color(t.text_muted)
                        .child(chosen),
                )
                .child(icon(IconName::CaretRight, 18.).text_color(t.text_muted)),
        )
        .on_click(cx.listener(|this, _, _, cx| this.open_legacy(cx)))
        .into_any_element()
}

/// The rows of the agent in view's legacy models, on their own page.
fn legacy_rows(sheet: &ModelSheet, t: &Theme, cx: &mut Context<'_, Overlay>) -> Vec<AnyElement> {
    listed(&sheet.agent, cx)
        .unwrap_or_default()
        .into_iter()
        .filter(|model| model.legacy)
        .enumerate()
        .map(|(ix, model)| row(sheet, ix, model, t, cx))
        .collect()
}

/// One model's row, with a check when the chat runs on it.
fn row(
    sheet: &ModelSheet,
    ix: usize,
    model: ModelInfo,
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> AnyElement {
    let chosen = sheet.picked.0 == sheet.agent && sheet.picked.1 == model.id;
    let id = model.id.clone();
    ListItem::new(("overlay.models.model", ix))
        .h(px(ROW))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(model.label),
                )
                .when(chosen, |row| {
                    row.child(icon(IconName::Check, 20.).text_color(t.text))
                }),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            let sheet = this.models.clone();
            if let Some(sheet) = sheet {
                sheet.pick(id.clone(), cx);
            }
            if let Some(shown) = this.models.as_mut() {
                shown.picked = (shown.agent.clone(), id.clone());
            }
            this.put_away(window, cx);
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_on_an_agent_the_patchwork_no_longer_lists_still_shows_it() {
        let sheet = ModelSheet {
            target: ModelTarget::Draft,
            agent: "gone".into(),
            picked: ("gone".into(), None),
            locked: false,
            legacy_open: false,
        };
        let cx = gpui::TestAppContext::single();
        cx.update(|cx| {
            Session::init(cx);
            assert_eq!(agent_ids(&sheet, cx), vec!["gone".to_string()]);
            assert_eq!(
                listed("gone", cx),
                Some(vec![ModelInfo {
                    id: None,
                    label: "Default".into(),
                    legacy: false,
                }])
            );
        });
    }
}
