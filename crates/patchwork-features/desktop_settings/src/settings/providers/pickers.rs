//! The vision and default model pickers, and the preset grid.

// Rust guideline compliant 2026-10-09

use patchwork_design_theme::logos::{AGENT_KINDS, agent_label, api_provider_name};
use gpui::{AnyElement, Div, Stateful, Window, div, prelude::*, px};
use patchwork_model::provider::{AgentKind, ModelOption};
use gpui::component::menu::PopupMenuItem;
use patchwork_client::local::core::settings::VisionModel;
use crate::settings::SettingsDialog;
use crate::settings::controls::{choice, menu_of, submenu, tile, tile_grid};
use patchwork_design_theme::select_box;
use gpui::component::menu::DropdownMenu as _;
use patchwork_design_theme::theme;
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::logos::provider_logo;
use super::catalog::VISION_AGENTS;
use super::form;

/// The vision choice that sends a message's images to the chat's own model.
const OWN_MODEL: &str = "The chat's own model";

impl SettingsDialog {
    /// The model that reads a message's images for an API chat. The first choice sends the
    /// images to the chat's own model; then each signed-in agent that can read them has a submenu
    /// of its models, and each API provider one of its own.
    pub(super) fn vision_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let (current, _) = self.vision_menu(None, cx);
        let current = current.unwrap_or_else(|| OWN_MODEL.to_string());
        select_box("vision-model", "Vision model", current, &t)
            .w(px(200.))
            .dropdown_menu(menu_of(cx, |d, window, cx| {
                d.vision_menu(Some(window), cx).1
            }))
            .into_any_element()
    }

    /// The name of the vision model picked, and the rows of its menu once there is a `window` to
    /// build the submenus in.
    fn vision_menu(
        &self,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> (Option<String>, Vec<PopupMenuItem>) {
        let vision = self.settings.vision.clone();
        let this = cx.entity().downgrade();
        let is_picked = |kind: AgentKind, model: &str| {
            vision
                .as_ref()
                .is_some_and(|v| v.agent == kind && v.model == model)
        };
        let row = |kind: AgentKind, model: String, name: String| {
            let checked = is_picked(kind, &model);
            choice(this.clone(), name, checked, move |d, cx| {
                let pick = VisionModel {
                    agent: kind,
                    model: model.clone(),
                };
                d.update(|s| s.vision = Some(pick), cx);
            })
        };
        let mut current = None;
        let mut groups: Vec<PopupMenuItem> = Vec::new();
        let mut api: Vec<(String, Vec<PopupMenuItem>)> = Vec::new();
        for kind in AGENT_KINDS
            .into_iter()
            .filter(|k| VISION_AGENTS.contains(k) && self.vision_ready(*k))
        {
            let mut listed: Vec<&ModelOption> = self
                .providers
                .models
                .get(&kind)
                .into_iter()
                .flatten()
                .filter(|m| m.id.is_some())
                .collect();
            // A saved model that is no longer listed still shows as picked.
            let saved = vision
                .as_ref()
                .filter(|v| {
                    v.agent == kind && !listed.iter().any(|m| m.id.as_ref() == Some(&v.model))
                })
                .map(|v| ModelOption::listed(v.model.clone(), v.model.clone()));
            listed.extend(saved.as_ref());
            if let Some(m) = listed
                .iter()
                .find(|m| m.id.as_deref().is_some_and(|id| is_picked(kind, id)))
            {
                let place = match kind {
                    AgentKind::Api => m.id.as_deref().and_then(api_provider_name),
                    _ => Some(agent_label(kind).to_string()),
                };
                current = Some(
                    place.map_or_else(|| m.label.clone(), |place| format!("{place} · {}", m.label)),
                );
            }
            if kind == AgentKind::Api {
                for m in listed {
                    let Some(id) = m.id.clone() else { continue };
                    let provider = api_provider_name(&id).unwrap_or_else(|| "API".into());
                    let item = row(kind, id, m.label.clone());
                    match api.iter_mut().find(|(name, _)| *name == provider) {
                        Some((_, items)) => items.push(item),
                        None => api.push((provider, vec![item])),
                    }
                }
                continue;
            }
            let (own, older): (Vec<&ModelOption>, Vec<&ModelOption>) =
                listed.into_iter().partition(|m| !m.is_legacy);
            // Antigravity's orchestrators and other vendors' models each sit in a submenu, as in
            // the composer's model menu.
            let (own, rest): (Vec<&ModelOption>, Vec<&ModelOption>) = own
                .into_iter()
                .partition(|m| kind != AgentKind::Antigravity || m.label.starts_with("Gemini"));
            let (orchestrators, other): (Vec<&ModelOption>, Vec<&ModelOption>) = rest
                .into_iter()
                .partition(|m| m.label.starts_with("Orchestrator"));
            let rows = |models: Vec<&ModelOption>| -> Vec<PopupMenuItem> {
                models
                    .into_iter()
                    .filter_map(|m| Some(row(kind, m.id.clone()?, m.label.clone())))
                    .collect()
            };
            let mut items = rows(own);
            for (label, icon, models) in [
                ("Orchestrator", IconName::Robot, orchestrators),
                ("Other models", IconName::Brain, other),
                ("Older models", IconName::Clock, older),
            ] {
                let models = rows(models);
                if let (false, Some(window)) = (models.is_empty(), window.as_deref_mut()) {
                    if !items.is_empty() {
                        items.push(PopupMenuItem::separator());
                    }
                    items.push(submenu(label, Some(icon), models, window, cx));
                }
            }
            if let (false, Some(window)) = (items.is_empty(), window.as_deref_mut()) {
                groups.push(submenu(agent_label(kind), None, items, window, cx));
            }
        }
        for (provider, items) in api {
            if let Some(window) = window.as_deref_mut() {
                groups.push(submenu(provider, None, items, window, cx));
            }
        }
        let own = choice(this, OWN_MODEL, vision.is_none(), |d, cx| {
            d.update(|s| s.vision = None, cx);
        });
        let separator = (!groups.is_empty()).then(PopupMenuItem::separator);
        let items = std::iter::once(own)
            .chain(separator)
            .chain(groups)
            .collect();
        (current, items)
    }

    /// Whether `kind` can describe images now: connected, and signed in once its CLI is read.
    fn vision_ready(&self, kind: AgentKind) -> bool {
        self.settings.agents.contains(&kind)
            && (kind == AgentKind::Api
                || !matches!(self.providers.status.get(&kind), Some(Some(s)) if !s.signed_in))
    }

    /// Which connected agent a new task starts with: the first of `agents`.
    pub(in crate::settings) fn default_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let connected = self.settings.agents.clone();
        let current = connected.first().map_or("", |k| agent_label(*k));
        let options = AGENT_KINDS
            .into_iter()
            .filter(|k| connected.contains(k))
            .map(|kind| (Some(kind), agent_label(kind).into()))
            .collect();
        let set = |d: &mut Self, kind: Option<AgentKind>, cx: &mut Context<Self>| {
            let Some(kind) = kind else { return };
            d.update(
                |s| {
                    s.agents.retain(|k| *k != kind);
                    s.agents.insert(0, kind);
                },
                cx,
            );
        };
        self.select(
            "default-agent",
            "Default agent",
            current,
            options,
            &connected.first().copied(),
            set,
            window,
            cx,
        )
        .w(px(200.))
        .into_any_element()
    }

    /// The presets to start a provider from, then Add a server for any other address.
    pub(super) fn preset_grid(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = *theme(cx);
        let tiles: Vec<_> = form::PRESETS
            .iter()
            .map(|&(id, name, base_url, models)| {
                tile(format!("preset-{id}"), format!("Add {name}"))
                    .border_color(t.border)
                    .bg(t.bg_panel)
                    .text_color(t.text)
                    .child(provider_logo(id, None, 22.))
                    .child(div().max_w_full().truncate().child(name))
                    .on_click(cx.listener(move |d, _, window, cx| {
                        d.open_form(form::blank(id, name, base_url, models), false, window, cx);
                    }))
            })
            .collect();
        tile_grid("Add a provider").children(tiles).child(
            tile("preset-custom", "Add a server")
                .border_dashed()
                .border_color(t.border_strong)
                .text_color(t.text_muted)
                .child(icon(IconName::Plus, 22.))
                .child(div().max_w_full().truncate().child("Add a server"))
                .on_click(cx.listener(|d, _, window, cx| {
                    d.open_form(form::blank("custom", "", "", &[]), false, window, cx);
                })),
        )
    }
}
