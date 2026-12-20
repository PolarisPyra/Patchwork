use std::borrow::Cow;
use std::sync::Arc;

use patchwork_client::local::core::chats::{Chat, Role};
use patchwork_client::local::core::projects::Project;
use patchwork_domain::composer::{
    ChatContextHeader, ChatContextMessage, chat_context_filename, format_chat_context,
};

use super::commands::Item;
use crate::chat::composer::Composer;
use gpui::App;
use patchwork_client::AppState;
use patchwork_client::local::core::chats::Attachment;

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
            let name = format!("#{}", patchwork_ui::text::display_title(c.title.trim()));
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
    chat_context_filename(&patchwork_ui::text::display_title(chat.title.trim()))
}

pub(crate) fn context(chat: &Chat, project: Option<&str>) -> String {
    let title = patchwork_ui::text::display_title(chat.title.trim());
    let agent_label = patchwork_ui::logos::agent_label(chat.agent);
    let messages: Vec<ChatContextMessage<'_>> = chat
        .messages
        .iter()
        .filter(|m| !m.queued && !m.text.trim().is_empty())
        .map(|m| ChatContextMessage {
            from_user: m.role == Role::User,
            text: Cow::Borrowed(m.text.trim()),
            files: &m.files,
        })
        .collect();
    format_chat_context(
        &ChatContextHeader {
            id: &chat.id,
            title: &title,
            agent_label,
            project,
        },
        Some(&messages),
    )
}

impl Composer {
    /// Tells the editor the chats and files named in the text, which it draws as chips.
    pub(in crate::chat::composer) fn sync_mentions(&mut self, cx: &mut App) {
        let mentions = self
            .sigil
            .picked_chats
            .iter()
            .map(|(n, _)| n.clone())
            .chain(self.sigil.picked_files.iter().cloned())
            .chain(
                self.attachments
                    .iter()
                    .filter(|a| self.inline.contains(&a.path))
                    .filter_map(patchwork_domain::composer::attachment_mention),
            )
            .collect();
        self.editor.update(cx, |e, _| e.set_mentions(mentions));
    }

    pub(in crate::chat::composer) fn chat_context(
        &mut self,
        text: &str,
        cx: &mut App,
    ) -> Vec<Attachment> {
        let picked = std::mem::take(&mut self.sigil.picked_chats);
        self.sigil.picked_files.clear();
        self.editor.update(cx, |e, _| e.set_mentions(Vec::new()));
        let ids = patchwork_ui::chat::sigils::referenced_chats(text, &picked);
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
