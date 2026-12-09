//! The sheet that picks how hard the chat's model thinks: Auto, then each level the model takes,
//! the chat's own with a check.

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, Session};
use patchwork_ui::text::effort_label;
use patchwork_ui::{fs_lg, fs_md, radius_lg, theme};

use super::models;
use crate::shared::{Haptic, ModelTarget, agent_kind, haptic};
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, icon, row, scroll, text};

use super::{Sheet, close_sheet, gate};

/// The height of a level's row.
const ROW: f32 = 48.0;
/// The tallest the list of levels grows before it scrolls, in dp.
const LIST_MOST: f32 = 360.0;

/// The chat the sheet picks for, and its thinking level now, a draft's following its model's
/// default until one is picked; `None` with no chat open or drafted.
fn choice(cx: &App) -> Option<(ModelTarget, Option<String>)> {
    let session = Session::get(cx);
    if let Some(chat) = session.chats.open_chat() {
        return Some((ModelTarget::Chat(chat.id.clone()), chat.effort.clone()));
    }
    let draft = session.chats.draft.as_ref()?;
    let effort = draft.effort.clone().or_else(|| {
        let (_, agent, model) = models::choice(cx)?;
        saved(&agent, model.as_deref(), cx)
    });
    Some((ModelTarget::Draft, effort))
}

/// The thinking level saved as model `model`'s default on agent `agent`.
fn saved(agent: &str, model: Option<&str>, cx: &App) -> Option<String> {
    Session::get(cx)
        .agents
        .default_effort(agent, model)
        .map(String::from)
}

/// The levels the chat's model takes: its own, as the Patchwork lists them, else its agent's.
pub(super) fn levels(cx: &App) -> Vec<String> {
    let Some((_, agent, model)) = models::choice(cx) else {
        return Vec::new();
    };
    let listed = Session::get(cx)
        .agents
        .models(&agent)
        .and_then(|list| list.iter().find(|m| m.id == model))
        .and_then(|m| m.efforts.clone());
    listed.unwrap_or_else(|| {
        agent_kind(&agent)
            .map(|kind| kind.efforts().iter().map(|e| (*e).to_string()).collect())
            .unwrap_or_default()
    })
}

/// The chat's thinking level as the chip shows it, "Auto" when it follows the model's default.
pub(super) fn label(cx: &App) -> String {
    choice(cx)
        .and_then(|(_, effort)| effort)
        .map_or_else(|| "Auto".into(), |effort| effort_label(&effort))
}

/// Raises the sheet.
pub(super) fn open(shell: &mut Shell, cx: &mut Cx<'_>) {
    let Some((_, agent, _)) = models::choice(cx) else {
        return;
    };
    loom_android::call("keyboard_hide", "");
    Session::refresh_models(agent, cx);
    shell.screens.chat.closing = false;
    shell.screens.chat.sheet = Some(Sheet::Effort);
    shell.refresh();
}

/// Picks thinking level `effort` for the chat, `None` for Auto, and puts the sheet away.
fn pick(shell: &mut Shell, effort: Option<String>, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    match choice(cx).map(|(target, _)| target) {
        Some(ModelTarget::Draft) => Session::pick_draft_effort(effort, cx),
        Some(ModelTarget::Chat(id)) => Session::set_chat_effort(id, effort, cx),
        None => {}
    }
    close_sheet(shell);
}

/// Saves `effort` as model `model`'s default on agent `agent`, or forgets it when `None`, and
/// puts the sheet away.
fn keep(shell: &mut Shell, agent: String, model: String, effort: Option<String>, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    Session::set_default_effort(agent, model, effort, cx);
    close_sheet(shell);
}

/// Level `effort`'s row, `None` for Auto, with a check when the chat thinks at it and a note
/// when it is the model's default.
fn level_row(effort: Option<String>, chosen: bool, default: bool, cx: &App) -> Element {
    let t = theme(cx);
    let name = effort
        .as_deref()
        .map_or_else(|| "Auto".into(), effort_label);
    let label = if chosen {
        format!("{name}, selected")
    } else {
        name.clone()
    };
    let mut line = row()
        .with_key(format!("effort-{}", effort.clone().unwrap_or_default()))
        .h(ROW)
        .pad_h(20.0)
        .gap(12.0)
        .press(t.bg_hover)
        .label(&label)
        .with_child(text(name).size(fs_md()).fg(t.text).lines(1).grow(1.0));
    if default {
        line = line.with_child(
            text("Model default")
                .size(fs_md())
                .fg(t.text_muted)
                .lines(1),
        );
    }
    if chosen {
        line = line.with_child(icon("check", 20.0, t.text));
    }
    line.tap(move |shell, cx| pick(shell, effort.clone(), cx))
}

/// The sheet's rows: its title, then Auto and each level.
pub(super) fn rows(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let Some((_, current)) = choice(cx) else {
        return Vec::new();
    };
    let Some((_, agent, model)) = models::choice(cx) else {
        return Vec::new();
    };
    let saved = saved(&agent, model.as_deref(), cx);
    let mut list = col().with_child(level_row(None, current.is_none(), false, cx));
    for level in levels(cx) {
        let on = current.as_deref() == Some(level.as_str());
        let default = saved.as_deref() == Some(level.as_str());
        list = list.with_child(level_row(Some(level), on, default, cx));
    }
    if let Some(model) = model {
        let action = if current.is_none() || saved == current {
            saved.is_some().then_some(("Clear model default", None))
        } else {
            Some(("Make model default", current))
        };
        if let Some((name, level)) = action {
            list = list.with_child(
                row()
                    .with_key("effort-keep")
                    .h(ROW)
                    .pad_h(20.0)
                    .press(t.bg_hover)
                    .label(name)
                    .with_child(text(name).size(fs_md()).fg(t.text).lines(1).grow(1.0))
                    .tap(move |shell, cx| {
                        if gate(shell, "save a default effort", Features::EFFORT, cx) {
                            keep(shell, agent.clone(), model.clone(), level.clone(), cx);
                        }
                    }),
            );
        }
    }
    vec![
        text("Effort")
            .with_key("effort-title")
            .size(fs_lg())
            .bold()
            .fg(t.text)
            .pad_h(20.0)
            .pad_v(8.0),
        scroll()
            .with_key("effort-levels")
            .prop("grow", 0.0_f32)
            .max_h(LIST_MOST)
            .radius(radius_lg())
            .with_child(list),
    ]
}
