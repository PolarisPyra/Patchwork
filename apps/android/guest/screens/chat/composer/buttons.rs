use gpui::{App, Hsla};
use loom_core::{Element, ElementKind};
use patchwork_client::{Features, Session};
use patchwork_ui::{fs_sm, theme};
use crate::shared::{Haptic, agent_kind, haptic, model_name};
use patchwork_domain::provider::{Logo};
use crate::screens::chat::{State, compacting, effort, gate, models, running, talk};
use crate::ui::{Ui as _, color, icon, row, text};

use super::send::{send};
use super::{DISC, QUIET_GLYPH, SEND_GLYPH};

/// The button at the composer's right: send, stop while a turn runs with nothing to send, or
/// nothing to do.
pub(super) fn send_button(state: &State, goal: bool, cx: &App) -> Element {
    let t = theme(cx);
    let has = !state.draft.trim().is_empty() || state.files.iter().any(|f| f.data.is_ok());
    let busy = running(cx);
    let is_compacting = compacting(cx);
    let disc = row()
        .with_key("send")
        .w(DISC)
        .h(DISC)
        .justify("center")
        .radius(DISC / 2.0);
    if state.handoff_held {
        disc.bg(t.bg_selected_muted)
            .press(t.bg_hover)
            .label("Waiting for handoff. Tap to keep editing")
            .with_child(icon("x", SEND_GLYPH, t.text).with_key("send-waiting"))
            .tap(|shell, _| {
                shell.screens.chat.handoff_held = false;
                shell.refresh();
            })
    } else if has {
        disc.bg(t.text)
            .press(t.text_muted)
            .label(if busy {
                "Queue message"
            } else {
                "Send message"
            })
            .with_child(icon("arrow-up", SEND_GLYPH, t.bg_editor).with_key("send-arrow"))
            .tap(send)
    } else if is_compacting {
        disc.bg(t.bg_selected_muted)
            .label("Compacting context. Wait for it to finish")
            .with_child(icon("stop", SEND_GLYPH, t.text_subtle).with_key("stop-square"))
    } else if busy || goal {
        disc.bg(t.text)
            .press(t.text_muted)
            .label(if busy { "Stop" } else { "Stop goal" })
            .with_child(icon("stop", SEND_GLYPH, t.bg_editor).with_key("stop-square"))
            .tap(|shell, cx| {
                if gate(shell, "stop replies", Features::STREAMING, cx) {
                    haptic(Haptic::VirtualKey, cx);
                    Session::stop(cx);
                }
            })
    } else {
        disc.bg(t.bg_selected_muted)
            .label("Send message")
            .with_child(icon("arrow-up", SEND_GLYPH, t.text_subtle).with_key("send-arrow"))
    }
}

pub(super) fn dictate_button(state: &State, cx: &App) -> Element {
    let t = theme(cx);
    let disc = row()
        .with_key("dictate")
        .w(DISC)
        .h(DISC)
        .justify("center")
        .radius(DISC / 2.0);
    if state.dictating() {
        disc.bg(t.accent)
            .press(t.bg_hover)
            .label("Stop dictation")
            .with_child(icon("stop", QUIET_GLYPH, t.bg_editor).with_key("dictate-on"))
            .tap(talk::toggle_dictation)
    } else {
        disc.bg(t.bg_selected_muted)
            .press(t.bg_hover)
            .label("Dictate")
            .with_child(icon("microphone", QUIET_GLYPH, t.text).with_key("dictate-off"))
            .tap(talk::toggle_dictation)
    }
}

/// The add button, which opens the phone's file picker.
pub(super) fn add_button(cx: &App) -> Element {
    let t = theme(cx);
    row()
        .with_key("add")
        .w(DISC)
        .h(DISC)
        .justify("center")
        .radius(DISC / 2.0)
        .bg(t.bg_selected_muted)
        .press(t.bg_hover)
        .label("Add files")
        .with_child(icon("plus", QUIET_GLYPH, t.text))
        .tap(|shell, cx| {
            if gate(shell, "send attachments", Features::ATTACHMENTS, cx) {
                haptic(Haptic::VirtualKey, cx);
                let state = &mut shell.screens.chat;
                state.next_pick_token = state.next_pick_token.wrapping_add(1).max(1);
                let token = state.next_pick_token;
                if state.pending_picks.len() >= 8
                    && let Some(oldest) = state.pending_picks.keys().min().copied()
                {
                    state.pending_picks.remove(&oldest);
                }
                state.pending_picks.insert(token, state.chat.clone());
                loom_android::call("keyboard_hide", "");
                loom_android::call("pick_files", &token.to_string());
            }
        })
}

/// The agent's mark, when the app ships one that draws in its own colors or as an icon.
pub(in crate::screens::chat) fn agent_mark(agent: &str, side: f32, fg: Hsla) -> Option<Element> {
    let kind = agent_kind(agent)?;
    match kind.identity().logo {
        Logo::Icon(name) => Some(icon(name, side, fg)),
        Logo::File { file, .. } => Some(
            Element::new(ElementKind::Image)
                .with_prop("src", format!("svg:logos/{file}"))
                .with_prop("tint", color(fg))
                .w(side)
                .h(side),
        ),
        Logo::ApiProvider => Some(icon("plugs-connected", side, fg)),
    }
}

/// The chip naming the chat's model, which opens the model picker.
pub(super) fn model_chip(cx: &App) -> Option<Element> {
    let t = theme(cx);
    let (_, agent, model) = models::choice(cx)?;
    let name = model_name(&agent, model.as_deref());
    if name.is_empty() {
        return None;
    }
    let mut chip = row()
        .with_key("model")
        .h(DISC)
        .pad_h(10.0)
        .gap(5.0)
        .shrink(1.0)
        .radius(DISC / 2.0)
        .bg(t.bg_selected_muted)
        .press(t.bg_hover)
        .label("Choose model");
    if let Some(mark) = agent_mark(&agent, QUIET_GLYPH, t.text) {
        chip = chip.with_child(mark);
    }
    Some(
        chip.with_child(
            text(name)
                .size(fs_sm())
                .fg(t.text)
                .lines(1)
                .shrink(1.0)
                .max_w(160.0),
        )
        .tap(|shell, cx| {
            haptic(Haptic::VirtualKey, cx);
            models::open(shell, cx);
        }),
    )
}

/// The chip naming the chat's thinking level, which opens the effort picker; none when the
/// model takes no level.
pub(super) fn effort_chip(cx: &App) -> Option<Element> {
    let t = theme(cx);
    if effort::levels(cx).is_empty() {
        return None;
    }
    Some(
        row()
            .with_key("effort")
            .h(DISC)
            .pad_h(10.0)
            .gap(5.0)
            .max_w(120.0)
            .radius(DISC / 2.0)
            .bg(t.bg_selected_muted)
            .press(t.bg_hover)
            .label("Choose effort")
            .with_child(icon("gauge", QUIET_GLYPH, t.text))
            .with_child(
                text(effort::label(cx))
                    .size(fs_sm())
                    .fg(t.text)
                    .lines(1)
                    .shrink(1.0),
            )
            .tap(|shell, cx| {
                if gate(shell, "change effort", Features::EFFORT, cx) {
                    haptic(Haptic::VirtualKey, cx);
                    effort::open(shell, cx);
                }
            }),
    )
}
