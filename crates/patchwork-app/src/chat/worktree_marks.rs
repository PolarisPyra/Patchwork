//! What each task's worktree needs from the user, which the sidebar marks on the task's row.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui::Context;
use patchwork_client::AppState;
use patchwork_client::local::core::chats::{Chat, Role};
use patchwork_client::local::core::settings::Settings;
use patchwork_services::core::worktree::WorktreeMark;
use patchwork_services::platform::now_ms;

use crate::window::Workspace;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChatMarkState {
    project_id: Option<String>,
    parent_id: Option<String>,
    messages: usize,
    busy: bool,
    archived: bool,
    started: bool,
}

/// The chat, worktree-record, and settings snapshot from the last worktree marks check.
#[derive(Debug, Clone)]
pub struct WorktreeMarksKey {
    worktree_state_version: u64,
    uses_worktree_hash: u64,
    worktree_record_ids: HashSet<String>,
    chats: HashMap<String, ChatMarkState>,
    /// The 3-second poll bucket while any worktree-backed chat (or subagent) is busy; `None` when idle.
    busy_bucket: Option<u64>,
}

/// Pending targeted refresh targets accumulated while an off-thread targeted refresh is running.
#[derive(Debug, Default)]
pub struct WorktreeMarksPending {
    in_flight: bool,
    chats: HashSet<String>,
    projects: HashSet<String>,
}

fn uses_worktree_hash(settings: &Settings) -> u64 {
    let mut hasher = DefaultHasher::new();
    for project in &settings.projects {
        (&project.id, settings.uses_worktree(&project.id)).hash(&mut hasher);
    }
    hasher.finish()
}

fn chat_started(
    chat: &Chat,
    has_record: bool,
    marked: &HashMap<String, WorktreeMark>,
    settings: &Settings,
) -> bool {
    if chat.session_id.is_some() {
        return true;
    }
    if has_record {
        return false;
    }
    let relevant = marked.contains_key(&chat.id)
        || chat
            .project_id
            .as_deref()
            .is_some_and(|pid| settings.uses_worktree(pid));
    relevant && chat.messages.iter().any(|m| m.role == Role::Assistant)
}

fn snapshot_chat(
    chat: &Chat,
    has_record: bool,
    marked: &HashMap<String, WorktreeMark>,
    settings: &Settings,
) -> ChatMarkState {
    ChatMarkState {
        project_id: chat.project_id.clone(),
        parent_id: chat.parent.as_ref().map(|p| p.chat_id.clone()),
        messages: chat.messages.len(),
        busy: chat.is_busy(),
        archived: chat.archived_at.is_some(),
        started: chat_started(chat, has_record, marked, settings),
    }
}

fn owner_has_worktree(chat: &Chat, record_ids: &HashSet<String>) -> (bool, bool) {
    let has_record = record_ids.contains(&chat.id);
    let owner_has = has_record
        || chat
            .parent
            .as_ref()
            .is_some_and(|p| record_ids.contains(&p.chat_id));
    (has_record, owner_has)
}

struct DeltaOutcome {
    full_sweep: bool,
    any_chat_changed: bool,
    dirty_chats: HashSet<String>,
    dirty_projects: HashSet<String>,
    busy_bucket: Option<u64>,
}

fn has_deleted_relevant_chat(
    prev: &WorktreeMarksKey,
    chats: &[Arc<Chat>],
    settings: &Settings,
    marked: &HashMap<String, WorktreeMark>,
) -> bool {
    let current_ids: HashSet<&str> = chats.iter().map(|c| c.id.as_str()).collect();
    prev.chats.iter().any(|(id, old)| {
        !current_ids.contains(id.as_str())
            && (prev.worktree_record_ids.contains(id)
                || marked.contains_key(id)
                || old
                    .project_id
                    .as_deref()
                    .is_some_and(|pid| settings.uses_worktree(pid)))
    })
}

fn classify_delta(
    prev: &WorktreeMarksKey,
    chats: &[Arc<Chat>],
    settings: &Settings,
    marked: &HashMap<String, WorktreeMark>,
) -> DeltaOutcome {
    let record_ids = &prev.worktree_record_ids;
    let mut full_sweep = false;
    let mut any_chat_changed = chats.len() != prev.chats.len();
    let mut dirty_chats = HashSet::new();
    let mut dirty_projects = HashSet::new();
    let mut finished_non_worktree_projects: Vec<String> = Vec::new();
    let mut projects_with_worktrees: HashSet<&str> = HashSet::new();
    let mut busy_worktree_owners: Vec<String> = Vec::new();
    let mut matched_prev = 0usize;

    for chat in chats {
        let (has_record, owner_has_record) = owner_has_worktree(chat, record_ids);
        let owner_id = chat
            .parent
            .as_ref()
            .map_or(chat.id.as_str(), |p| p.chat_id.as_str());
        let is_busy = chat.is_busy();
        let archived = chat.archived_at.is_some();

        if has_record
            && !archived
            && let Some(pid) = chat.project_id.as_deref()
        {
            projects_with_worktrees.insert(pid);
        }
        if owner_has_record && is_busy {
            busy_worktree_owners.push(owner_id.to_owned());
        }

        let Some(old) = prev.chats.get(&chat.id) else {
            any_chat_changed = true;
            if has_record
                || marked.contains_key(&chat.id)
                || chat
                    .project_id
                    .as_deref()
                    .is_some_and(|pid| settings.uses_worktree(pid))
            {
                full_sweep = true;
            } else if owner_has_record {
                dirty_chats.insert(owner_id.to_owned());
            }
            continue;
        };
        matched_prev += 1;

        let parent_id = chat.parent.as_ref().map(|p| p.chat_id.as_str());
        let structural_changed = old.archived != archived
            || old.project_id != chat.project_id
            || old.parent_id.as_deref() != parent_id;
        let started = chat_started(chat, has_record, marked, settings);
        let started_changed = old.started != started;
        let activity_changed = old.messages != chat.messages.len() || old.busy != is_busy;

        if structural_changed || started_changed || activity_changed {
            any_chat_changed = true;
        }
        if full_sweep {
            continue;
        }
        if structural_changed {
            let relevant = has_record
                || marked.contains_key(&chat.id)
                || chat
                    .project_id
                    .as_deref()
                    .is_some_and(|pid| settings.uses_worktree(pid))
                || old
                    .project_id
                    .as_deref()
                    .is_some_and(|pid| settings.uses_worktree(pid));
            if relevant {
                full_sweep = true;
                continue;
            }
        }
        if started_changed && !has_record {
            full_sweep = true;
            continue;
        }
        if activity_changed {
            if owner_has_record {
                dirty_chats.insert(owner_id.to_owned());
            } else if old.busy
                && !is_busy
                && let Some(pid) = chat.project_id.as_deref()
            {
                finished_non_worktree_projects.push(pid.to_owned());
            }
        }
    }

    if !full_sweep && matched_prev != prev.chats.len() {
        any_chat_changed = true;
        if has_deleted_relevant_chat(prev, chats, settings, marked) {
            full_sweep = true;
        }
    }

    let busy_bucket = (!busy_worktree_owners.is_empty()).then(|| now_ms() / 3000);
    if !full_sweep {
        for pid in finished_non_worktree_projects {
            if projects_with_worktrees.contains(pid.as_str()) {
                dirty_projects.insert(pid);
            }
        }
        if busy_bucket.is_some() && prev.busy_bucket != busy_bucket {
            dirty_chats.extend(busy_worktree_owners);
        }
    }

    DeltaOutcome {
        full_sweep,
        any_chat_changed,
        dirty_chats,
        dirty_projects,
        busy_bucket,
    }
}

impl Workspace {
    /// Reads what each task's worktree needs from the user off the main thread, when a relevant
    /// task or worktree record changed since they were last read.
    pub(crate) fn load_worktree_marks(&mut self, cx: &mut Context<Self>) {
        let worktree_state_version = self.core.worktree_state_version();
        let state = AppState::get(cx);
        let settings_hash = uses_worktree_hash(&state.settings);

        let needs_full = match &self.worktree_marks_key {
            None => true,
            Some(prev) => {
                prev.worktree_state_version != worktree_state_version
                    || prev.uses_worktree_hash != settings_hash
            }
        };

        if !needs_full && let Some(prev) = &self.worktree_marks_key {
            let delta = classify_delta(prev, &state.chats, &state.settings, &self.worktree_marks);
            if !delta.full_sweep {
                let updated_chats = delta.any_chat_changed.then(|| {
                    state
                        .chats
                        .iter()
                        .map(|chat| {
                            let has_record = prev.worktree_record_ids.contains(&chat.id);
                            (
                                chat.id.clone(),
                                snapshot_chat(
                                    chat,
                                    has_record,
                                    &self.worktree_marks,
                                    &state.settings,
                                ),
                            )
                        })
                        .collect::<HashMap<_, _>>()
                });
                if let Some(prev) = &mut self.worktree_marks_key {
                    prev.busy_bucket = delta.busy_bucket;
                    if let Some(chats) = updated_chats {
                        prev.chats = chats;
                    }
                }
                if !delta.dirty_chats.is_empty() || !delta.dirty_projects.is_empty() {
                    self.enqueue_targeted_worktree_marks(
                        delta.dirty_chats,
                        delta.dirty_projects,
                        cx,
                    );
                }
                return;
            }
        }

        let record_ids = self.core.worktree_record_chat_ids();
        let mut any_worktree_busy = false;
        let chats = state
            .chats
            .iter()
            .map(|chat| {
                let (has_record, owner_has_record) = owner_has_worktree(chat, &record_ids);
                any_worktree_busy |= owner_has_record && chat.is_busy();
                (
                    chat.id.clone(),
                    snapshot_chat(chat, has_record, &self.worktree_marks, &state.settings),
                )
            })
            .collect();
        self.worktree_marks_key = Some(WorktreeMarksKey {
            worktree_state_version,
            uses_worktree_hash: settings_hash,
            worktree_record_ids: record_ids,
            chats,
            busy_bucket: any_worktree_busy.then(|| now_ms() / 3000),
        });
        self.worktree_marks_pending.chats.clear();
        self.worktree_marks_pending.projects.clear();
        self.worktree_marks_full_gen = self.worktree_marks_full_gen.wrapping_add(1);
        let full_gen = self.worktree_marks_full_gen;
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.worktree_marks(),
            move |this, marks, cx| {
                if this.worktree_marks_full_gen != full_gen {
                    return;
                }
                if this.worktree_marks != marks {
                    this.worktree_marks = marks;
                    this.worktree_marks_version = this.worktree_marks_version.wrapping_add(1);
                    cx.notify();
                }
            },
        );
    }

    fn enqueue_targeted_worktree_marks(
        &mut self,
        dirty_chats: HashSet<String>,
        dirty_projects: HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        self.worktree_marks_pending.chats.extend(dirty_chats);
        self.worktree_marks_pending.projects.extend(dirty_projects);
        if !self.worktree_marks_pending.in_flight {
            self.flush_targeted_worktree_marks(cx);
        }
    }

    fn flush_targeted_worktree_marks(&mut self, cx: &mut Context<Self>) {
        if self.worktree_marks_pending.chats.is_empty()
            && self.worktree_marks_pending.projects.is_empty()
        {
            return;
        }
        let target_chats = std::mem::take(&mut self.worktree_marks_pending.chats);
        let target_projects = std::mem::take(&mut self.worktree_marks_pending.projects);
        self.worktree_marks_pending.in_flight = true;
        let full_gen = self.worktree_marks_full_gen;
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.worktree_marks_for_targets(&target_chats, &target_projects),
            move |this, updates, cx| {
                this.worktree_marks_pending.in_flight = false;
                if this.worktree_marks_full_gen == full_gen {
                    let mut changed = false;
                    for (owner, mark) in updates {
                        match mark {
                            Some(mark) => {
                                if this.worktree_marks.insert(owner, mark) != Some(mark) {
                                    changed = true;
                                }
                            }
                            None => {
                                if this.worktree_marks.remove(&owner).is_some() {
                                    changed = true;
                                }
                            }
                        }
                    }
                    if changed {
                        this.worktree_marks_version = this.worktree_marks_version.wrapping_add(1);
                        cx.notify();
                    }
                }
                this.flush_targeted_worktree_marks(cx);
            },
        );
    }

    /// Reads the worktree marks again, whatever was read before.
    pub(crate) fn reload_worktree_marks(&mut self, cx: &mut Context<Self>) {
        self.worktree_marks_key = None;
        self.load_worktree_marks(cx);
    }
}
