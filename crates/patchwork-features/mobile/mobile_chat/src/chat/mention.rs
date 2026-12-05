// Rust guideline compliant 2026-12-04

use std::cmp::Reverse;
use std::fmt::Write as _;

use gpui::component::{h_flex, v_flex};
use gpui::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use patchwork_client::Session;
use patchwork_design_theme::chat::sigils::{SigilKind, Sigils, chat_token, referenced_chats};
use patchwork_design_theme::text::display_title;
use patchwork_design_theme::{Theme, fs_md, fs_sm};
use patchwork_mobile_shared::{Haptic, PRESSED, TOUCH, agent_name, haptic};
use patchwork_protocol::chats::Chat;
use patchwork_protocol::messages::{Message, Part, Role};

use super::ChatScreen;

const SHOWN: usize = 30;
const ROWS_IN_VIEW: f32 = 4.5;
const CONTEXT_LIMIT: usize = 60_000;

struct Offered {
    id: String,
    title: String,
    project: String,
}

fn offered(text: &str, cx: &App) -> Option<(usize, char, Vec<Offered>)> {
    let sigil = cx
        .try_global::<Sigils>()
        .map_or('#', |s| s.of(SigilKind::Chats));
    let (start, query) = chat_token(text, sigil)?;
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
    (!chats.is_empty()).then_some((start, sigil, chats))
}

impl ChatScreen {
    pub(super) fn chat_menu(
        &self,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> Option<impl IntoElement> {
        let text = self.draft.read(cx).value().to_string();
        let (start, sigil, chats) = offered(&text, cx)?;
        let press = t.text.opacity(PRESSED);
        let rows = chats.into_iter().enumerate().map(|(ix, chat)| {
            let Offered { id, title, project } = chat;
            let name = title.clone();
            h_flex()
                .id(("composer.chat", ix))
                .w_full()
                .min_w_0()
                .h(px(TOUCH))
                .px_3()
                .gap_2()
                .rounded(px(10.))
                .active(move |s| s.bg(press))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(format!("{sigil} {title}")),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(120.))
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(project),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    haptic(Haptic::VirtualKey, cx);
                    this.pick_chat(start, id.clone(), &name, window, cx);
                }))
        });
        Some(
            v_flex()
                .id("composer.chats")
                .mb_2()
                .p_1()
                .max_h(px(TOUCH * ROWS_IN_VIEW))
                .overflow_y_scroll()
                .rounded(px(14.))
                .bg(t.bg_tint())
                .children(rows),
        )
    }

    fn pick_chat(
        &mut self,
        start: usize,
        id: String,
        title: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let text = self.draft.read(cx).value().to_string();
        let before = text.get(..start).unwrap_or(&text);
        let name = format!("# {title}");
        let next = format!("{before}{name} ");
        self.draft
            .update(cx, |draft, cx| draft.set_value(next, window, cx));
        self.picked_chats.retain(|(n, _)| *n != name);
        self.picked_chats.push((name, id.clone()));
        Session::prefetch(id, cx);
        cx.notify();
    }

    pub(super) fn chat_context(&self, text: &str, cx: &App) -> Vec<(String, Vec<u8>)> {
        let session = Session::get(cx);
        referenced_chats(text, &self.picked_chats)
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
}

pub(super) fn context_name(chat: &Chat) -> String {
    let title = display_title(chat.title.trim()).replace(['/', '\\'], "-");
    format!(
        "{} chat.md",
        if title.is_empty() { "Untitled" } else { &title }
    )
}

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
