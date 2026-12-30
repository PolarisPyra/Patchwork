//! Messages sent while the agent was busy, waiting for its turn to end.
//!
//! The agent has not seen them
//! yet, so each can be taken back to edit or dropped, steer the running turn, or be sent on.
//! Also what is written and attached in the composer, kept apart for each chat.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{App, Task, prelude::*};
use patchwork_client::AppState;
use patchwork_client::local::core::Core;
use patchwork_client::local::core::chats::{Attachment, Message};
use patchwork_domain::handoff::ChatMention;

use crate::window::Workspace;

type Draft = (String, Vec<Attachment>);
/// A draft's text and the chats it brings in, as they are saved.
type Written = (String, Vec<ChatMention>);

const SAVE_AFTER: Duration = Duration::from_millis(400);

fn unblank(text: &str) -> &str {
    if text.trim().is_empty() { "" } else { text }
}

/// Latest-write-wins pending SQLite draft updates waiting for the background writer.
#[derive(Default)]
struct PendingDraftWrites {
    attachments: HashMap<String, Vec<Attachment>>,
    texts: HashMap<String, Written>,
}

impl PendingDraftWrites {
    fn is_empty(&self) -> bool {
        self.attachments.is_empty() && self.texts.is_empty()
    }
}

/// One serialized batch of draft writes flushed off the UI thread.
pub(crate) struct DraftFlush {
    core: Arc<Core>,
    write_lock: Arc<Mutex<()>>,
    attachments: Vec<(String, Vec<Attachment>)>,
    texts: Vec<(String, Written)>,
    wait_inflight: bool,
}

impl DraftFlush {
    pub(crate) fn is_empty(&self) -> bool {
        !self.wait_inflight && self.attachments.is_empty() && self.texts.is_empty()
    }

    pub(crate) fn run(self) {
        if self.is_empty() {
            return;
        }
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (id, next) in self.attachments {
            if let Err(e) = self.core.set_chat_draft_attachments(&id, &next) {
                log::warn!(id:%, error:% = e; "could not save draft attachments for {{id}}: {{error}}");
            }
        }
        for (id, written) in self.texts {
            if let Err(e) = self.core.set_chat_draft(&id, &written.0, &written.1) {
                log::warn!(chat:% = id, error:% = e; "could not save the draft of {{chat}}: {{error}}");
            }
        }
    }
}

#[derive(Default)]
pub struct ChatDrafts {
    shown: Option<String>,
    kept: HashMap<Option<String>, (patchwork_ui::editor::EditorDraft, Vec<Attachment>)>,
    kept_version: u64,
    /// The chats each kept draft brings in, by chat id; the open chat's are the composer's.
    mentions: HashMap<String, Vec<ChatMention>>,
    synced: HashMap<String, Written>,
    synced_attachments: HashMap<String, Vec<Attachment>>,
    echoes: Vec<(String, Written)>,
    saving: Option<Task<()>>,
    pending_writes: PendingDraftWrites,
    writing: Option<Task<()>>,
    write_lock: Arc<Mutex<()>>,
}

impl ChatDrafts {
    pub(crate) fn kept_version(&self) -> u64 {
        self.kept_version
    }

    fn insert_kept(
        &mut self,
        key: Option<String>,
        value: (patchwork_ui::editor::EditorDraft, Vec<Attachment>),
    ) {
        self.kept.insert(key, value);
        self.kept_version = self.kept_version.wrapping_add(1);
    }

    fn remove_kept(
        &mut self,
        key: Option<&str>,
    ) -> Option<(patchwork_ui::editor::EditorDraft, Vec<Attachment>)> {
        let removed = self.kept.remove(&key.map(str::to_owned));
        if removed.is_some() {
            self.kept_version = self.kept_version.wrapping_add(1);
        }
        removed
    }

    pub(crate) fn has_draft(&self, chat_id: &str) -> bool {
        self.kept
            .get(&Some(chat_id.to_owned()))
            .is_some_and(|(draft, atts)| !atts.is_empty() || !draft.text().trim().is_empty())
    }
}

impl Workspace {
    /// The open chat's queued messages, oldest first.
    pub(crate) fn queued(&self) -> Vec<&Message> {
        self.chat
            .as_ref()
            .map(|t| {
                t.messages
                    .iter()
                    .filter(|m| m.queued)
                    .map(Arc::as_ref)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The composer's draft. The composer's own handlers defer what leads here: it cannot be
    /// read or changed from inside one of them.
    pub(crate) fn composer_draft(&self, cx: &App) -> Draft {
        self.composer.read(cx).draft(cx)
    }

    pub(crate) fn set_composer_draft(&self, draft: Draft, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |c, cx| c.set_draft(&draft.0, draft.1, cx));
    }

    pub(crate) fn restore_chat_drafts(&mut self) {
        let mut mentions = self.core.chat_draft_mentions_all();
        let mut attachments = self.core.chat_draft_attachments_all();
        let drafts = self.core.chat_drafts();
        let mut ids: Vec<String> = drafts.keys().cloned().collect();
        for id in attachments.keys() {
            if !drafts.contains_key(id) {
                ids.push(id.clone());
            }
        }
        for id in ids {
            let text = drafts.get(&id).cloned().unwrap_or_default();
            let atts: Vec<Attachment> = attachments
                .remove(&id)
                .unwrap_or_default()
                .into_iter()
                .filter(|a| std::path::Path::new(&a.path).exists())
                .collect();
            if text.trim().is_empty() && atts.is_empty() {
                continue;
            }
            self.chat_drafts.insert_kept(
                Some(id.clone()),
                (
                    patchwork_ui::editor::EditorDraft::from_text(text.clone()),
                    atts.clone(),
                ),
            );
            let brought = mentions.remove(&id).unwrap_or_default();
            if !brought.is_empty() {
                self.chat_drafts
                    .mentions
                    .insert(id.clone(), brought.clone());
            }
            if !text.trim().is_empty() {
                self.chat_drafts.synced.insert(id.clone(), (text, brought));
            }
            if !atts.is_empty() {
                self.chat_drafts.synced_attachments.insert(id, atts);
            }
        }
    }

    /// Saves the drafts a moment after the composer last changed.
    pub(crate) fn queue_draft_save(&mut self, cx: &mut Context<Self>) {
        self.chat_drafts.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, Self::save_chat_drafts);
        }));
    }

    /// Captures each changed chat draft into the latest-write-wins pending queue without touching
    /// SQLite on the UI thread.
    fn stage_chat_drafts(&mut self, cx: &App) {
        let mut texts: HashMap<String, Written> = HashMap::new();
        let mut atts: HashMap<String, Vec<Attachment>> = HashMap::new();
        for (key, (draft, files)) in &self.chat_drafts.kept {
            if let Some(id) = key {
                if !draft.text().trim().is_empty() {
                    let brought = self
                        .chat_drafts
                        .mentions
                        .get(id)
                        .cloned()
                        .unwrap_or_default();
                    texts.insert(id.clone(), (draft.text().to_owned(), brought));
                }
                if !files.is_empty() {
                    atts.insert(id.clone(), files.clone());
                }
            }
        }
        if let Some(open_id) = self.chat.as_ref().map(|c| &c.id) {
            let (text, files) = self.composer_draft(cx);
            if text.trim().is_empty() {
                texts.remove(open_id);
            } else {
                let brought = self.composer.read(cx).draft_mentions(cx);
                texts.insert(open_id.clone(), (text, brought));
            }
            if files.is_empty() {
                atts.remove(open_id);
            } else {
                atts.insert(open_id.clone(), files);
            }
        }
        let mut att_ids: Vec<String> = atts.keys().cloned().collect();
        att_ids.extend(
            self.chat_drafts
                .synced_attachments
                .keys()
                .filter(|id| !atts.contains_key(*id))
                .cloned(),
        );
        for id in att_ids {
            let next = atts.remove(&id).unwrap_or_default();
            if self
                .chat_drafts
                .synced_attachments
                .get(&id)
                .map(Vec::as_slice)
                .unwrap_or_default()
                == next.as_slice()
            {
                continue;
            }
            if next.is_empty() {
                self.chat_drafts.synced_attachments.remove(&id);
            } else {
                self.chat_drafts
                    .synced_attachments
                    .insert(id.clone(), next.clone());
            }
            self.chat_drafts.pending_writes.attachments.insert(id, next);
        }
        let mut ids: Vec<String> = texts.keys().cloned().collect();
        ids.extend(
            self.chat_drafts
                .synced
                .keys()
                .filter(|id| !texts.contains_key(*id))
                .cloned(),
        );
        for id in ids {
            let written = texts.remove(&id).unwrap_or_default();
            if self
                .chat_drafts
                .synced
                .get(&id)
                .cloned()
                .unwrap_or_default()
                == written
            {
                continue;
            }
            if let Some(superseded) = self
                .chat_drafts
                .pending_writes
                .texts
                .insert(id.clone(), written.clone())
                && let Some(at) = self
                    .chat_drafts
                    .echoes
                    .iter()
                    .position(|(eid, w)| eid == &id && w == &superseded)
            {
                self.chat_drafts.echoes.remove(at);
            }
            // Record the echo before the background task writes so a fast `DraftChanged` event
            // cannot race ahead of the task's completion callback.
            self.chat_drafts.echoes.push((id.clone(), written.clone()));
            if written.0.is_empty() {
                self.chat_drafts.synced.remove(&id);
            } else {
                self.chat_drafts.synced.insert(id, written);
            }
        }
    }

    /// Saves each chat's draft text, attachments, and the chats it brings in, that changed since
    /// it was last saved or heard, serialized off the UI thread.
    pub(crate) fn save_chat_drafts(&mut self, cx: &mut Context<Self>) {
        self.stage_chat_drafts(cx);
        self.pump_draft_writes(cx);
    }

    /// Captures any pending or unsaved drafts for a synchronous flush during app shutdown.
    pub(crate) fn take_quit_draft_flush(&mut self, cx: &App) -> DraftFlush {
        self.chat_drafts.saving = None;
        let wait_inflight = self.chat_drafts.writing.take().is_some();
        self.stage_chat_drafts(cx);
        let pending = std::mem::take(&mut self.chat_drafts.pending_writes);
        DraftFlush {
            core: Arc::clone(&self.core),
            write_lock: Arc::clone(&self.chat_drafts.write_lock),
            attachments: pending.attachments.into_iter().collect(),
            texts: pending.texts.into_iter().collect(),
            wait_inflight,
        }
    }

    /// Dispatches the next queued draft write batch on a background worker, keeping at most one
    /// write batch in flight at a time so writes stay ordered per chat.
    fn pump_draft_writes(&mut self, cx: &mut Context<Self>) {
        if self.chat_drafts.writing.is_some() || self.chat_drafts.pending_writes.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.chat_drafts.pending_writes);
        let attachments: Vec<(String, Vec<Attachment>)> = pending.attachments.into_iter().collect();
        let texts: Vec<(String, Written)> = pending.texts.into_iter().collect();
        let core = Arc::clone(&self.core);
        let write_lock = Arc::clone(&self.chat_drafts.write_lock);
        let task = cx.background_spawn(async move {
            let _guard = write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut failed_attachments = Vec::new();
            for (id, next) in attachments {
                if let Err(e) = core.set_chat_draft_attachments(&id, &next) {
                    log::warn!(id:%, error:% = e; "could not save draft attachments for {{id}}: {{error}}");
                    failed_attachments.push((id, next));
                }
            }
            let mut text_outcomes = Vec::with_capacity(texts.len());
            for (id, written) in texts {
                let outcome = match core.set_chat_draft(&id, &written.0, &written.1) {
                    Ok(changed) => Ok(changed),
                    Err(e) => {
                        log::warn!(chat:% = id, error:% = e; "could not save the draft of {{chat}}: {{error}}");
                        Err(())
                    }
                };
                text_outcomes.push((id, written, outcome));
            }
            (failed_attachments, text_outcomes)
        });
        self.chat_drafts.writing = Some(cx.spawn(async move |this, cx| {
            let (failed_attachments, text_outcomes) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.chat_drafts.writing = None;
                for (id, failed) in failed_attachments {
                    let unchanged = this
                        .chat_drafts
                        .synced_attachments
                        .get(&id)
                        .map(Vec::as_slice)
                        .unwrap_or_default()
                        == failed.as_slice();
                    if unchanged {
                        this.chat_drafts.synced_attachments.remove(&id);
                    }
                }
                for (id, written, outcome) in text_outcomes {
                    if !matches!(outcome, Ok(true))
                        && let Some(at) = this
                            .chat_drafts
                            .echoes
                            .iter()
                            .position(|(eid, w)| eid == &id && w == &written)
                    {
                        this.chat_drafts.echoes.remove(at);
                    }
                    if outcome.is_err()
                        && this
                            .chat_drafts
                            .synced
                            .get(&id)
                            .cloned()
                            .unwrap_or_default()
                            == written
                    {
                        this.chat_drafts.synced.remove(&id);
                    }
                }
                this.pump_draft_writes(cx);
            });
        }));
    }

    /// Takes in a draft another device wrote, with the chats it brings in, unless this window
    /// changed it since they last agreed.
    pub(crate) fn take_remote_draft(
        &mut self,
        chat_id: &str,
        text: &str,
        mentions: &[ChatMention],
        cx: &mut Context<Self>,
    ) {
        let drafts = &mut self.chat_drafts;
        if let Some(at) = drafts
            .echoes
            .iter()
            .position(|(id, (sent, brought))| id == chat_id && sent == text && brought == mentions)
        {
            drafts.echoes.remove(at);
            return;
        }
        let synced = drafts
            .synced
            .get(chat_id)
            .map(|(text, _)| text.clone())
            .unwrap_or_default();
        if self.chat.as_ref().is_some_and(|c| c.id == chat_id) {
            let (now, atts) = self.composer_draft(cx);
            if unblank(&now) != synced {
                return;
            }
            self.set_composer_draft((text.to_owned(), atts), cx);
            self.composer
                .update(cx, |c, cx| c.add_mentions(mentions, cx));
        } else {
            let key = Some(chat_id.to_owned());
            let agreed = self
                .chat_drafts
                .kept
                .get(&key)
                .map_or("", |(draft, _)| unblank(draft.text()))
                == synced;
            if !agreed {
                return;
            }
            let atts = self
                .chat_drafts
                .remove_kept(Some(chat_id))
                .map(|(_, atts)| atts)
                .unwrap_or_default();
            if !text.trim().is_empty() || !atts.is_empty() {
                self.chat_drafts.insert_kept(
                    key,
                    (
                        patchwork_ui::editor::EditorDraft::from_text(text.to_owned()),
                        atts,
                    ),
                );
            }
            if mentions.is_empty() {
                self.chat_drafts.mentions.remove(chat_id);
            } else {
                self.chat_drafts
                    .mentions
                    .insert(chat_id.to_owned(), mentions.to_vec());
            }
        }
        if text.is_empty() {
            self.chat_drafts.synced.remove(chat_id);
        } else {
            self.chat_drafts
                .synced
                .insert(chat_id.to_owned(), (text.to_owned(), mentions.to_vec()));
        }
        cx.notify();
    }

    pub(crate) fn has_chat_draft(&self, chat_id: &str, cx: &App) -> bool {
        if self.chat.as_ref().is_some_and(|c| c.id == chat_id) {
            return self.composer.read(cx).has_draft(cx);
        }
        self.chat_drafts.has_draft(chat_id)
    }

    pub(crate) fn keep_chat_draft(&mut self, chat_id: &str, text: &str) {
        self.chat_drafts.mentions.remove(chat_id);
        self.chat_drafts.insert_kept(
            Some(chat_id.to_owned()),
            (
                patchwork_ui::editor::EditorDraft::from_text(text.to_owned()),
                Vec::new(),
            ),
        );
    }

    pub(crate) fn sync_chat_draft(&mut self, cx: &mut Context<Self>) {
        let open = |w: &Self| w.chat.as_ref().map(|t| t.id.clone());
        if self.chat_drafts.shown == open(self) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                let now = open(this);
                if this.chat_drafts.shown == now {
                    return;
                }
                let next = this
                    .chat_drafts
                    .remove_kept(now.as_deref())
                    .unwrap_or_default();
                let leaving = this.composer.read(cx).draft_mentions(cx);
                let chat_agent = this.chat.as_ref().map(|chat| chat.agent);
                let project_agent = if chat_agent.is_none() {
                    this.project(cx)
                        .and_then(|project| this.core.project_granular(&project.id))
                        .map(|project| project.main.agent)
                } else {
                    None
                };
                let left = this.composer.update(cx, |c, cx| {
                    c.swap_draft(next, chat_agent, project_agent, cx)
                });
                if let Some(id) = this.chat_drafts.shown.clone() {
                    if leaving.is_empty() {
                        this.chat_drafts.mentions.remove(&id);
                    } else {
                        this.chat_drafts.mentions.insert(id, leaving);
                    }
                }
                if let Some(brought) = now
                    .as_ref()
                    .and_then(|id| this.chat_drafts.mentions.get(id))
                {
                    let brought = brought.clone();
                    this.composer
                        .update(cx, |c, cx| c.add_mentions(&brought, cx));
                }
                let was = std::mem::replace(&mut this.chat_drafts.shown, now);
                if !left.0.is_empty() || !left.1.is_empty() {
                    this.chat_drafts.insert_kept(was, left);
                } else {
                    this.chat_drafts.remove_kept(was.as_deref());
                }
                this.save_chat_drafts(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes a queued message back from the agent's queue.
    pub(crate) fn remove_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref() else {
            return;
        };
        let chat_id = chat.id.clone();
        let open_id = chat_id.clone();
        let pulled = chat
            .messages
            .iter()
            .find(|m| m.queued && m.id == id)
            .map(|m| (m.text.clone(), m.attachments.clone()));
        let id = id.to_string();
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.remove_queued(&chat_id, &id),
            move |this, result, cx| match result {
                Ok(()) => {
                    if let Some((text, mut attachments)) = pulled
                        && this.chat.as_ref().is_some_and(|t| t.id == open_id)
                    {
                        let (mut existing, existing_att) = this.composer_draft(cx);
                        let merged = if existing.trim().is_empty() {
                            text
                        } else if text.trim().is_empty() {
                            existing
                        } else {
                            existing.push('\n');
                            existing.push_str(&text);
                            existing
                        };
                        let mut all_att = existing_att;
                        all_att.append(&mut attachments);
                        this.set_composer_draft((merged, all_att), cx);
                    }
                    this.reload(cx);
                }
                Err(e) => {
                    AppState::set_error(cx, Some(e.to_string()));
                    this.reload(cx);
                }
            },
        );
    }

    pub(crate) fn steer_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        // Nothing reaches the agent while it compacts.
        let Some(chat) = self
            .chat
            .as_ref()
            .filter(|t| t.is_replying() && !t.is_compacting())
        else {
            return;
        };
        let (core, chat, id) = (Arc::clone(&self.core), chat.id.clone(), id.to_string());
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.chats().steer(&chat, &id),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }

    /// Ctrl+Enter in the composer steers with the first queued message.
    pub(crate) fn steer_first_queued(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.queued().first().map(|m| m.id.clone()) else {
            return;
        };
        self.steer_queued(&id, cx);
    }

    /// Sends the queue on once no turn runs.
    pub(crate) fn resume_queued(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self
            .chat
            .as_ref()
            .filter(|t| !t.is_replying() && !t.is_compacting())
        else {
            return;
        };
        let (core, chat) = (Arc::clone(&self.core), chat.id.clone());
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.resume_queued(&chat),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }
}
