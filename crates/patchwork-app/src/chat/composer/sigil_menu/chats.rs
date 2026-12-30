use std::sync::Arc;

use patchwork_client::local::core::chats::Chat;
use patchwork_client::local::core::projects::Project;
use patchwork_domain::composer::chat_context_filename;

use super::commands::Item;
use crate::chat::composer::Composer;
use gpui::{App, Context, Window};
use patchwork_ui::chat::sigils::{inserted, named_chats};
use patchwork_ui::text::markdown::chip_spans;
use patchwork_domain::handoff::ChatMention;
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

    /// Takes in the tokens an edit put in whole, such as a paste, as if each had been picked.
    ///
    /// A chat named `# Title` gets its brief, as a pick from the `#` menu does, and an
    /// `@path` of the project's is drawn as its file or folder. Commands, skills and agents
    /// are drawn from their text alone, so they need nothing here.
    /// A paste ending in a sigil's word opens no menu for it; typing on opens it again.
    pub(in crate::chat::composer) fn adopt_inserted(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.editor.read(cx).content.clone();
        let before = std::mem::replace(&mut self.sigil.seen, text.clone());
        let within = inserted(&before, &text);
        let put_in = &text[within.clone()];
        let mut changed = false;
        if put_in.contains('#') {
            let state = AppState::get(cx);
            let open = self.host.chat(cx).map(|c| c.id.clone());
            let (_, named) = chat_items(&state.chats, open.as_deref(), &state.settings.projects);
            let chats: Vec<(String, String)> = named
                .into_iter()
                .map(|(name, id)| (id, name.trim_start_matches('#').to_string()))
                .collect();
            for (name, id) in named_chats(&text, &within, &chats) {
                if self
                    .sigil
                    .picked_chats
                    .iter()
                    .any(|(n, i)| *n == name && *i == id)
                {
                    continue;
                }
                self.sigil.picked_chats.retain(|(n, _)| *n != name);
                self.sigil.picked_chats.push((name, id.clone()));
                self.start_handoff(id, window, cx);
                changed = true;
            }
        }
        if put_in.contains('@')
            && let Some(project) = self.host.project(cx)
            && project.host().is_none()
        {
            let root = std::path::Path::new(&project.path);
            for (range, sigil) in chip_spans(&text) {
                if sigil != '@' || range.start < within.start || range.end > within.end {
                    continue;
                }
                let word = &text[range];
                let path = &word[1..];
                if path.starts_with(['/', '~']) || path.split('/').any(|part| part == "..") {
                    continue;
                }
                let on_disk = root.join(path.trim_end_matches('/'));
                let real = if path.ends_with('/') {
                    on_disk.is_dir()
                } else {
                    on_disk.is_file()
                };
                if real && !self.sigil.picked_files.iter().any(|f| f == word) {
                    self.sigil.picked_files.push(word.to_string());
                    changed = true;
                }
            }
        }
        if changed {
            self.sync_mentions(cx);
        }
        if put_in.chars().nth(1).is_some() {
            self.sigil.closed = true;
        }
    }

    /// The chats the text brings in, by the name written for each, as a draft keeps them.
    pub(crate) fn draft_mentions(&self, cx: &App) -> Vec<ChatMention> {
        let text = &self.editor.read(cx).content;
        self.sigil
            .picked_chats
            .iter()
            .filter(|picked| {
                !patchwork_ui::chat::sigils::referenced_chats(text, std::slice::from_ref(*picked))
                    .is_empty()
            })
            .map(|(name, chat_id)| ChatMention {
                name: name.clone(),
                chat_id: chat_id.clone(),
            })
            .collect()
    }

    /// Takes in the chats a saved draft brings in, so their names show as chips; the box
    /// above the composer then asks for their briefs.
    pub(crate) fn add_mentions(&mut self, mentions: &[ChatMention], cx: &mut Context<Self>) {
        if mentions.is_empty() {
            return;
        }
        for mention in mentions {
            self.sigil
                .picked_chats
                .retain(|(name, _)| *name != mention.name);
            self.sigil
                .picked_chats
                .push((mention.name.clone(), mention.chat_id.clone()));
        }
        self.sync_mentions(cx);
        cx.notify();
    }

    /// The brief of each chat the text still names, as a file to attach. The send waited for
    /// every brief to be written, so each is ready; what the box shows is what is attached.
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
        let mut attached = Vec::new();
        for id in ids {
            let Some(brief) = self.handoff_text(&id, cx) else {
                continue;
            };
            let made = match core.chat_as_held(&id) {
                Some((chat, _)) => core
                    .attach_upload(&context_name(&chat), brief.as_bytes())
                    .map_err(|e| e.to_string()),
                None => Err("Chat not found".to_string()),
            };
            match made {
                Ok(attachment) => attached.push(attachment),
                Err(e) => AppState::set_error(cx, Some(e)),
            }
        }
        attached
    }
}
