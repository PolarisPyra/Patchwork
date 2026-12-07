//! The commands offered while a slash command is typed as the whole draft: `/goal`, which keeps
//! the agent working until a condition is met.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::{fs_md, fs_sm, radius_lg, theme};
use patchwork_mobile::shared::{Haptic, TOUCH, haptic};

use super::models;
use crate::shell::Shell;
use crate::ui::{Ui as _, col, row, text};

const COMMANDS: [(&str, &str); 5] = [
    ("/goal", "Keep working until a condition is met"),
    ("/compact", "Compact the conversation context"),
    ("/new", "Start a new chat"),
    ("/clear", "Start a fresh chat"),
    ("/model", "Choose model"),
];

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
    let offered = offered(&shell.screens.chat.draft);
    if offered.is_empty() {
        return None;
    }
    let t = theme(cx);
    let mut rows = col().pad(4.0);
    for (name, about) in offered {
        rows = rows.with_child(
            row()
                .with_key(format!("command-{name}"))
                .h(TOUCH)
                .pad_h(12.0)
                .gap(8.0)
                .radius(radius_lg())
                .press(t.bg_hover)
                .label(name)
                .with_child(text(name).size(fs_md()).bold().fg(t.text).lines(1))
                .with_child(
                    text(about)
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                        .grow(1.0),
                )
                .tap(move |shell, cx| {
                    haptic(Haptic::VirtualKey, cx);
                    match name {
                        "/new" | "/clear" => {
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
                        }
                        "/model" => {
                            let state = &mut shell.screens.chat;
                            state.draft.clear();
                            state.seq += 1;
                            models::open(shell, cx);
                        }
                        "/compact" => {
                            let state = &mut shell.screens.chat;
                            state.draft = "/compact".to_string();
                            state.seq += 1;
                            shell.refresh();
                        }
                        _ => {
                            let state = &mut shell.screens.chat;
                            state.draft = format!("{name} ");
                            state.seq += 1;
                            shell.refresh();
                        }
                    }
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
