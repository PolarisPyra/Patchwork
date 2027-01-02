//! The sheet that picks the agent and model a chat runs on: the agents across its top, and the
//! models of the one in view below, the chat's own with a check.

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use crate::shared::prefs::MobilePrefs;
use patchwork_ui::{fs_lg, fs_md, fs_sm, radius_lg, theme};
use crate::shared::{Haptic, ModelTarget, agent_kind, agent_name, haptic};
use patchwork_protocol::app::ModelInfo;

use super::{Sheet, close_sheet};
use super::composer::agent_mark;
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, icon, row, scroll, spacer, text};

/// The height of a model's row.
const ROW: f32 = 48.0;
/// The width of an agent's tile.
const TILE: f32 = 88.0;
/// The height of an agent's tile.
const TILE_TALL: f32 = 72.0;
/// The side of an agent's logo on its tile.
const LOGO: f32 = 24.0;
/// The tallest the list of models grows before it scrolls, in dp.
const LIST_MOST: f32 = 360.0;

/// The chat the sheet picks for, its agent and model now; `None` with no chat open or drafted.
pub(super) fn choice(cx: &App) -> Option<(ModelTarget, String, Option<String>)> {
    let session = Session::get(cx);
    if let Some(chat) = session.chats.open_chat() {
        return Some((
            ModelTarget::Chat(chat.id.clone()),
            chat.agent.clone(),
            chat.model.clone().filter(|m| !m.is_empty()),
        ));
    }
    let draft = session.chats.draft.as_ref()?;
    if let Some(agent) = draft.agent.clone() {
        return Some((
            ModelTarget::Draft,
            agent,
            draft.model.clone().filter(|m| !m.is_empty()),
        ));
    }
    let agent = session.agents.fallback()?.to_owned();
    let model = MobilePrefs::get(cx)
        .chats
        .models
        .get(&agent)
        .filter(|m| !m.is_empty())
        .cloned()
        .or_else(|| {
            session
                .agents
                .default_model(&agent)
                .filter(|m| !m.is_empty())
                .map(str::to_owned)
        });
    Some((ModelTarget::Draft, agent, model))
}

/// Ensures the active chat or draft agent's models are loaded so effort levels can render before
/// the user opens the model picker. When `retry_unpopulated` is true, also refreshes a catalog
/// that only contains the synthetic `"Default"` entry or retries a previous transient failure.
pub(super) fn ensure_loaded(cx: &mut App, retry_unpopulated: bool) {
    let Some((_, agent, _)) = choice(cx) else {
        return;
    };
    let (online, should_refresh) = {
        let session = Session::get(cx);
        let agents = &session.agents;
        let refresh = retry_unpopulated
            && !agents.has_model_catalog(&agent)
            && !agents.loading.contains(&agent)
            && !agents.unlisted.contains(&agent);
        (session.connection.is_online(), refresh)
    };
    if !online {
        return;
    }
    if should_refresh {
        Session::refresh_models(agent, cx);
    } else {
        Session::ensure_models(agent, cx);
    }
}

/// Shows agent `agent`'s models in the sheet, loading them when they are not yet.
fn browse(shell: &mut Shell, agent: String, cx: &mut Cx<'_>) {
    Session::load_models(agent.clone(), cx);
    shell.screens.chat.sheet = Some(Sheet::Models {
        agent,
        legacy: false,
    });
    shell.refresh();
}

/// Raises the sheet on the chat's own agent.
pub(super) fn open(shell: &mut Shell, cx: &mut Cx<'_>) {
    let Some((_, agent, _)) = choice(cx) else {
        return;
    };
    loom_android::call("keyboard_hide", "");
    Session::load_agents(cx);
    shell.screens.chat.closing = false;
    browse(shell, agent, cx);
}

/// Picks model `model` of agent `agent` for the chat, and puts the sheet away.
fn pick(shell: &mut Shell, agent: String, model: Option<String>, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    match choice(cx).map(|(target, _, _)| target) {
        Some(ModelTarget::Draft) => {
            let effort = MobilePrefs::get(cx).chats.effort(&agent, model.as_deref());
            Session::pick_draft_model(agent, model, cx);
            Session::pick_draft_effort(effort, cx);
        }
        Some(ModelTarget::Chat(id)) => Session::set_chat_model(id, agent, model, cx),
        None => {}
    }
    close_sheet(shell);
}

/// The models to list for agent `id`: the loaded ones, or the default alone when the Patchwork
/// can't list them; `None` while they are on their way.
fn listed(id: &str, cx: &App) -> Option<Vec<ModelInfo>> {
    let agents = &Session::get(cx).agents;
    if let Some(models) = agents.models(id) {
        return Some(models.to_vec());
    }
    (!agents.loading.contains(id)).then(|| {
        vec![ModelInfo {
            id: None,
            label: "Default".into(),
            legacy: false,
            efforts: None,
            default_effort: None,
        }]
    })
}

/// The agents to show, `known` with `picked` first when it is missing.
fn agent_ids(known: Vec<String>, picked: &str) -> Vec<String> {
    let mut ids = known;
    if !ids.iter().any(|id| id == picked) {
        ids.insert(0, picked.to_string());
    }
    ids
}

/// Agent `id`'s name.
fn display_name(id: &str) -> String {
    agent_kind(id).map_or_else(|| agent_name(id), |kind| kind.identity().name.to_string())
}

/// The agents across the top, the one in view tinted.
fn tiles(browsing: &str, picked: &str, cx: &App) -> Element {
    let t = theme(cx);
    let known = Session::get(cx)
        .agents
        .list
        .iter()
        .map(|agent| agent.id.clone())
        .collect();
    let mut strip = row().gap(4.0);
    for id in agent_ids(known, picked) {
        let here = id == browsing;
        let fg = if here { t.text } else { t.text_muted };
        let mark = agent_mark(&id, LOGO, fg).unwrap_or_else(|| col().w(LOGO).h(LOGO));
        let mut tile = col()
            .with_key(format!("agent-{id}"))
            .w(TILE)
            .h(TILE_TALL)
            .justify("center")
            .align("center")
            .gap(6.0)
            .pad_h(8.0)
            .radius(radius_lg())
            .label(&if here {
                format!("{}, selected", display_name(&id))
            } else {
                display_name(&id)
            })
            .with_child(mark)
            .with_child(
                text(display_name(&id))
                    .size(fs_sm())
                    .fg(fg)
                    .lines(1)
                    .prop("text_align", "center"),
            );
        if here {
            tile = tile.bg(t.bg_selected_muted);
        } else {
            tile = tile
                .press(t.bg_hover)
                .tap(move |shell, cx| browse(shell, id.clone(), cx));
        }
        strip = strip.with_child(tile);
    }
    scroll()
        .with_key("agents")
        .prop("axis", "horizontal")
        .prop("grow", 0.0_f32)
        .fill_w()
        .pad_h(12.0)
        .with_child(strip)
}

/// Model `model`'s row, with a check when the chat runs on it.
fn model_row(agent: &str, model: ModelInfo, chosen: bool, cx: &App) -> Element {
    let t = theme(cx);
    let key = model.id.clone().unwrap_or_default();
    let (agent, id) = (agent.to_string(), model.id);
    let label = if chosen {
        format!("{}, selected", model.label)
    } else {
        model.label.clone()
    };
    let mut line = row()
        .with_key(format!("model-{key}"))
        .h(ROW)
        .pad_h(20.0)
        .gap(12.0)
        .press(t.bg_hover)
        .label(&label)
        .with_child(
            text(model.label)
                .size(fs_md())
                .fg(t.text)
                .lines(1)
                .grow(1.0),
        );
    if chosen {
        line = line.with_child(icon("check", 20.0, t.text));
    }
    line.tap(move |shell, cx| pick(shell, agent.clone(), id.clone(), cx))
}

/// The sheet's rows for agent `agent`: its models, or its legacy ones on their own page when
/// `legacy`.
pub(super) fn rows(agent: &str, legacy: bool, cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let Some((_, picked_agent, picked_model)) = choice(cx) else {
        return Vec::new();
    };
    let chosen = |model: &ModelInfo| picked_agent == agent && picked_model == model.id;
    let mut out = Vec::new();
    let mut list = col();
    if legacy {
        let back = agent.to_string();
        out.push(
            row()
                .with_key("legacy-back")
                .h(ROW)
                .pad_h(12.0)
                .gap(8.0)
                .press(t.bg_hover)
                .label("Back to models")
                .with_child(icon("caret-left", 20.0, t.text))
                .with_child(text("Legacy models").size(fs_lg()).bold().fg(t.text))
                .tap(move |shell, _| {
                    shell.screens.chat.sheet = Some(Sheet::Models {
                        agent: back.clone(),
                        legacy: false,
                    });
                    shell.refresh();
                }),
        );
        for model in listed(agent, cx)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.legacy)
        {
            let on = chosen(&model);
            list = list.with_child(model_row(agent, model, on, cx));
        }
    } else {
        out.push(
            text("Model")
                .with_key("models-title")
                .size(fs_lg())
                .bold()
                .fg(t.text)
                .pad_h(20.0)
                .pad_v(8.0),
        );
        out.push(tiles(agent, &picked_agent, cx));
        match listed(agent, cx) {
            None => {
                list = list.with_child(
                    text("Loading models")
                        .size(fs_md())
                        .fg(t.text_muted)
                        .pad_h(20.0)
                        .pad_v(14.0),
                );
            }
            Some(models) => {
                let (current, old): (Vec<_>, Vec<_>) = models.into_iter().partition(|m| !m.legacy);
                for model in current {
                    let on = chosen(&model);
                    list = list.with_child(model_row(agent, model, on, cx));
                }
                if Session::get(cx).agents.unlisted.contains(agent) {
                    list = list.with_child(
                        text("Update Patchwork on your computer to list this agent's models")
                            .size(fs_sm())
                            .fg(t.text_muted)
                            .pad_h(20.0)
                            .pad_v(8.0),
                    );
                }
                if !old.is_empty() {
                    let shown = old
                        .iter()
                        .find(|m| chosen(m))
                        .map_or_else(|| old.len().to_string(), |m| m.label.clone());
                    let folder = agent.to_string();
                    list = list.with_child(
                        row()
                            .with_key("legacy")
                            .h(ROW)
                            .pad_h(20.0)
                            .gap(8.0)
                            .press(t.bg_hover)
                            .label("Show legacy models")
                            .with_child(text("Legacy models").size(fs_md()).fg(t.text))
                            .with_child(spacer())
                            .with_child(text(shown).size(fs_md()).fg(t.text_muted).lines(1))
                            .with_child(icon("caret-right", 18.0, t.text_muted))
                            .tap(move |shell, _| {
                                shell.screens.chat.sheet = Some(Sheet::Models {
                                    agent: folder.clone(),
                                    legacy: true,
                                });
                                shell.refresh();
                            }),
                    );
                }
            }
        }
    }
    out.push(
        scroll()
            .with_key(format!("models-{agent}-{legacy}"))
            .prop("grow", 0.0_f32)
            .max_h(LIST_MOST)
            .radius(radius_lg())
            .with_child(list),
    );
    out
}
