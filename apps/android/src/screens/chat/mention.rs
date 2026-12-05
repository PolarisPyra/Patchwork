//! Other chats mentioned in the composer with the chats sigil: the chats offered for the word
//! being typed, and what a mentioned chat sends along as context.

// Rust guideline compliant 2026-10-09

use std::cmp::Reverse;
use std::fmt::Write as _;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::chat::sigils::{SigilKind, Sigils, chat_token, referenced_chats};
use patchwork_design_theme::text::display_title;
use patchwork_design_theme::{fs_md, fs_sm, radius_lg, theme};
use patchwork_mobile::shared::{Haptic, TOUCH, agent_name, haptic};
use patchwork_protocol::chats::Chat;
use patchwork_protocol::messages::{Message, Part, Role};

use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, row, scroll, text};

/// The most chats offered at once.
const SHOWN: usize = 30;
/// How many rows the offer shows before it scrolls.
const ROWS_IN_VIEW: f32 = 4.5;
/// The most bytes of a mentioned chat sent along.
const CONTEXT_LIMIT: usize = 60_000;
/// The widest a chat's project name runs in the offer, in dp.
const PROJECT_MAX: f32 = 120.0;

/// A chat offered for the word being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Offered {
    id: String,
    title: String,
    project: String,
}

/// The sigil that mentions a chat.
fn sigil(cx: &App) -> char {
    cx.try_global::<Sigils>()
        .map_or('#', |s| s.of(SigilKind::Chats))
}

/// Where the mention being typed at the end of `text` starts, and the chats it could be.
fn offered(text: &str, cx: &App) -> Option<(usize, Vec<Offered>)> {
    let (start, query) = chat_token(text, sigil(cx))?;
    let session = Session::get(cx);
    let open = session.chats.open.as_deref();
    let mut chats: Vec<&Chat> = session
        .chats
        .list
        .iter()
        .filter(|c| c.archived_at.is_none() && Some(c.id.as_str()) != open)
        .filter(|c| c.title.to_lowercase().contains(&query))
        .collect();
    chats.sort_by_key(|c| Reverse(c.updated_at));
    let chats: Vec<Offered> = chats
        .into_iter()
        .take(SHOWN)
        .map(|c| Offered {
            id: c.id.clone(),
            title: display_title(c.title.trim()),
            project: c
                .project_id
                .as_deref()
                .and_then(|id| session.projects.find(id))
                .map_or_else(|| "Chat".to_string(), |p| p.name.clone()),
        })
        .collect();
    (!chats.is_empty()).then_some((start, chats))
}

/// The chats the mention being typed could be, over the composer; `None` when no mention is
/// being typed.
pub(super) fn menu(shell: &Shell, cx: &App) -> Option<Element> {
    let t = theme(cx);
    let (start, chats) = offered(&shell.screens.chat.draft, cx)?;
    let sigil = sigil(cx);
    let mut rows = col().pad(4.0);
    for (ix, chat) in chats.into_iter().enumerate() {
        let Offered { id, title, project } = chat;
        let name = title.clone();
        rows = rows.with_child(
            row()
                .with_key(format!("mention-{ix}"))
                .h(TOUCH)
                .pad_h(12.0)
                .gap(8.0)
                .radius(radius_lg())
                .press(t.bg_hover)
                .with_child(
                    text(format!("{sigil} {title}"))
                        .size(fs_md())
                        .fg(t.text)
                        .lines(1)
                        .grow(1.0),
                )
                .with_child(
                    text(project)
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                        .max_w(PROJECT_MAX),
                )
                .tap(move |shell, cx| {
                    haptic(Haptic::VirtualKey, cx);
                    pick_chat(shell, start, id.clone(), &name, cx);
                }),
        );
    }
    Some(
        scroll()
            .with_key("mentions")
            .prop("grow", 0.0_f32)
            .max_h(TOUCH * ROWS_IN_VIEW)
            .bg(t.bg_panel)
            .radius(radius_lg())
            .clip()
            .with_child(rows),
    )
}

/// `text` with the mention from byte `start` on put in place by chat title `title`.
fn mentioned(text: &str, start: usize, title: &str) -> (String, String) {
    let before = text.get(..start).unwrap_or(text);
    let name = format!("# {title}");
    (format!("{before}{name} "), name)
}

/// Puts chat `id`, titled `title`, in place of the mention typed from byte `start` on.
fn pick_chat(shell: &mut Shell, start: usize, id: String, title: &str, cx: &mut Cx<'_>) {
    let state = &mut shell.screens.chat;
    let (next, name) = mentioned(&state.draft, start, title);
    state.draft = next;
    state.seq += 1;
    state.picked_chats.retain(|(n, _)| *n != name);
    state.picked_chats.push((name, id.clone()));
    Session::prefetch(id, cx);
    shell.refresh();
}

/// The chats `text` mentions, each as a file of its messages to send along.
pub(super) fn chat_context(
    text: &str,
    picked: &[(String, String)],
    cx: &App,
) -> Vec<(String, Vec<u8>)> {
    let session = Session::get(cx);
    referenced_chats(text, picked)
        .into_iter()
        .filter_map(|id| {
            let chat = session.chats.find(&id)?;
            let project = chat
                .project_id
                .as_deref()
                .and_then(|p| session.projects.find(p))
                .map(|p| p.name.as_str());
            let body = context(chat, project, session.messages.kept(&id));
            Some((context_name(chat), body.into_bytes()))
        })
        .collect()
}

/// The name of the file chat `chat` is sent along as.
pub(super) fn context_name(chat: &Chat) -> String {
    let title = display_title(chat.title.trim()).replace(['/', '\\'], "-");
    format!(
        "{} chat.md",
        if title.is_empty() { "Untitled" } else { &title }
    )
}

/// Chat `chat` as Markdown, its first message and as many of its last as fit.
fn context(chat: &Chat, project: Option<&str>, messages: Option<&[Message]>) -> String {
    let title = display_title(chat.title.trim());
    let mut head = format!(
        "# Context from the chat \"{title}\"\n\nChat id: {}\nAgent: {}\n",
        chat.id,
        agent_name(&chat.agent)
    );
    if let Some(project) = project {
        let _ = writeln!(head, "Project: {project}");
    }
    let Some(messages) = messages else {
        head.push_str(
            "\nIts messages were not loaded yet; read_chat with this chat id reads them.\n",
        );
        return head;
    };
    let blocks: Vec<String> = messages
        .iter()
        .filter_map(|m| {
            let text: Vec<&str> = m
                .parts
                .iter()
                .filter_map(|p| match p {
                    Part::Text { text } => Some(text.trim()),
                    _ => None,
                })
                .filter(|t| !t.is_empty())
                .collect();
            if text.is_empty() {
                return None;
            }
            let from = if m.role == Role::User {
                "Person"
            } else {
                "Agent"
            };
            let mut block = format!("\n## {from}\n\n{}\n", text.join("\n\n"));
            if !m.files.is_empty() {
                let _ = writeln!(block, "\nFiles changed: {}", m.files.join(", "));
            }
            Some(block)
        })
        .collect();
    let mut budget = CONTEXT_LIMIT.saturating_sub(head.len());
    let first = blocks.first();
    if let Some(first) = first {
        budget = budget.saturating_sub(first.len());
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut skipped = false;
    for block in blocks.iter().skip(1).rev() {
        if block.len() > budget {
            skipped = true;
            break;
        }
        budget -= block.len();
        kept.push(block);
    }
    let mut out = head;
    if let Some(first) = first {
        out.push_str(first);
    }
    if skipped {
        out.push_str("\n(Earlier messages left out.)\n");
    }
    for block in kept.into_iter().rev() {
        out.push_str(block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_chat_takes_the_place_of_the_mention() {
        let (next, name) = mentioned("Look at #fix", 8, "Fix the build");
        assert_eq!(next, "Look at # Fix the build ");
        assert_eq!(name, "# Fix the build");
    }
}
