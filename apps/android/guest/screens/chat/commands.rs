//! The commands offered while a slash command is typed as the whole draft: `/goal`, which keeps
//! the agent working until a condition is met.

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_domain::goal::goal_unavailable;
use patchwork_domain::provider::DISPLAY_ORDER;
use patchwork_ui::{fs_md, fs_sm, radius_lg, theme};
use crate::shared::{Haptic, TOUCH, haptic};

use super::models;
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, row, text};

const COMMANDS: [(&str, &str); 4] = [
    ("/goal", "Keep working until a condition is met"),
    ("/compact", "Compact the conversation context"),
    ("/new", "Start a new chat"),
    ("/model", "Choose model"),
];

pub(super) fn run_command(shell: &mut Shell, name: &str, cx: &mut Cx<'_>) -> bool {
    match name {
        "/new" | "/clear" => {
            haptic(Haptic::VirtualKey, cx);
            let session = Session::get(cx);
            let (project, folder) = if let Some(chat) = session.chats.open_chat() {
                (chat.project_id.clone(), chat.folder_id.clone())
            } else if let Some(draft) = session.chats.draft.as_ref() {
                (draft.project_id.clone(), draft.folder_id.clone())
            } else {
                (None, None)
            };
            let state = &mut shell.screens.chat;
            state.draft.clear();
            state.seq += 1;
            shell.new_chat(project, folder, false, cx);
            true
        }
        "/model" => {
            haptic(Haptic::VirtualKey, cx);
            let state = &mut shell.screens.chat;
            state.draft.clear();
            state.seq += 1;
            models::open(shell, cx);
            true
        }
        _ => false,
    }
}

/// The commands the draft `draft` could be the start of, when it is one word starting with `/`.
fn offered(draft: &str) -> Vec<(&'static str, &'static str)> {
    let typed = draft.trim_start();
    if !typed.starts_with('/') || typed.contains(char::is_whitespace) {
        return Vec::new();
    }
    let typed = typed.to_lowercase();
    COMMANDS
        .into_iter()
        .filter(|(name, _)| name.starts_with(&typed) && *name != typed)
        .collect()
}

/// The commands the draft could be, over the composer; `None` when no command is being typed.
pub(super) fn menu(shell: &Shell, cx: &App) -> Option<Element> {
    if !crate::shared::prefs::MobilePrefs::get(cx).show_commands {
        return None;
    }
    let offered = offered(&shell.screens.chat.draft);
    if offered.is_empty() {
        return None;
    }
    let t = theme(cx);
    // Goals are off for some agents, and `/goal` says why, as on the desktop.
    let unavailable = models::choice(cx).and_then(|(_, agent, _)| {
        DISPLAY_ORDER
            .into_iter()
            .find(|kind| kind.identity().id == agent)
            .and_then(goal_unavailable)
    });
    let mut rows = col().pad(4.0);
    for (name, about) in offered {
        let about = match unavailable {
            Some(reason) if name == "/goal" => reason,
            _ => about,
        };
        rows = rows.with_child(
            row()
                .with_key(format!("command-{name}"))
                .h(TOUCH)
                .pad_h(12.0)
                .gap(8.0)
                .radius(radius_lg())
                .press(t.bg_hover)
                .label(&format!("{name}, {about}"))
                .with_child(text(name).size(fs_md()).bold().fg(t.text).lines(1))
                .with_child(
                    text(about)
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                        .grow(1.0),
                )
                .tap(move |shell, cx| {
                    if run_command(shell, name, cx) {
                        return;
                    }
                    haptic(Haptic::VirtualKey, cx);
                    let state = &mut shell.screens.chat;
                    state.draft = if name == "/compact" {
                        "/compact".to_string()
                    } else {
                        format!("{name} ")
                    };
                    state.seq += 1;
                    shell.refresh();
                }),
        );
    }
    Some(
        col()
            .with_key("commands")
            .bg(t.bg_panel)
            .radius(radius_lg())
            .clip()
            .with_child(rows),
    )
}
