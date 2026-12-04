// Rust guideline compliant 2026-12-04

use std::fmt::Write as _;
use std::sync::Arc;

use patchwork_client::local::core::chats::{Chat, Role};
use patchwork_client::local::core::projects::Project;

use super::commands::Item;
use crate::composer::Composer;
use gpui::App;
use patchwork_client::AppState;
use patchwork_client::local::core::chats::Attachment;

const CONTEXT_LIMIT: usize = 60_000;

pub(super) fn chat_items(
    chats: &[Arc<Chat>],
    open: Option<&str>,
    projects: &[Project],
) -> (Vec<Item>, Vec<(String, String)>) {
    let mut listed: Vec<&Chat> = chats
        .iter()
        .map(Arc::as_ref)
        .filter(|c| c.archived_at.is_none() && c.parent.is_none() && Some(c.id.as_str()) != open)
        .collect();
    listed.sort_by_key(|c| std::cmp::Reverse(last_active(c)));
    let mut ids = Vec::new();
    let items = listed
        .into_iter()
        .map(|c| {
            let name = format!(
                "#{}",
                patchwork_design_theme::text::display_title(c.title.trim())
            );
            ids.push((name.clone(), c.id.clone()));
            let description = c
                .project_id
                .as_ref()
                .and_then(|id| projects.iter().find(|p| &p.id == id))
                .map_or_else(|| "Chat".to_string(), |p| p.name.clone());
            Item { name, description }
        })
        .collect();
    (items, ids)
}

fn last_active(chat: &Chat) -> u64 {
    chat.messages
        .last()
        .map_or(chat.created_at, |m| m.created_at.max(chat.created_at))
}

pub(crate) fn context_name(chat: &Chat) -> String {
    let title = patchwork_design_theme::text::display_title(chat.title.trim());
    let title = title.replace(['/', '\\'], "-");
    format!(
        "{} chat.md",
        if title.is_empty() { "Untitled" } else { &title }
    )
}

pub(crate) fn context(chat: &Chat, project: Option<&str>) -> String {
    let title = patchwork_design_theme::text::display_title(chat.title.trim());
    let mut head = format!(
        "# Context from the chat \"{title}\"\n\nChat id: {}\nAgent: {}\n",
        chat.id,
        patchwork_design_theme::logos::agent_label(chat.agent)
    );
    if let Some(project) = project {
        let _ = writeln!(head, "Project: {project}");
    }
    let blocks: Vec<String> = chat
        .messages
        .iter()
        .filter(|m| !m.queued && !m.text.trim().is_empty())
        .map(|m| {
            let from = if m.role == Role::User {
                "Person"
            } else {
                "Agent"
            };
            let mut block = format!("\n## {from}\n\n{}\n", m.text.trim());
            if !m.files.is_empty() {
                let _ = writeln!(block, "\nFiles changed: {}", m.files.join(", "));
            }
            block
        })
        .collect();
    let mut budget = CONTEXT_LIMIT.saturating_sub(head.len());
    let mut kept: Vec<&str> = Vec::new();
    let first = blocks.first();
    if let Some(first) = first {
        budget = budget.saturating_sub(first.len());
    }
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

impl Composer {
    pub(in crate::composer) fn chat_context(
        &mut self,
        text: &str,
        cx: &mut App,
    ) -> Vec<Attachment> {
        let picked = std::mem::take(&mut self.sigil.picked_chats);
        self.editor.update(cx, |e, _| e.set_mentions(Vec::new()));
        let ids = patchwork_design_theme::chat::sigils::referenced_chats(text, &picked);
        if ids.is_empty() {
            return Vec::new();
        }
        let core = Arc::clone(AppState::get(cx).core());
        let projects = AppState::get(cx).settings.projects.clone();
        let mut attached = Vec::new();
        for id in ids {
            let made = core.chat(&id).and_then(|chat| {
                let project = chat
                    .project_id
                    .as_ref()
                    .and_then(|p| projects.iter().find(|q| &q.id == p))
                    .map(|p| p.name.as_str());
                core.attach_upload(&context_name(&chat), context(&chat, project).as_bytes())
            });
            match made {
                Ok(attachment) => attached.push(attachment),
                Err(e) => AppState::set_error(cx, Some(e.to_string())),
            }
        }
        attached
    }
}
