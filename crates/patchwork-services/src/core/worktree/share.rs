//! The tasks that share one worktree: a task and its forks, and whether any of them is working.

use std::collections::{HashMap, HashSet};

use crate::core::{Core, Error};
use super::state::{Worktree, brief_key, key};

/// Parsed `worktree:*` records and an index from worktree `top` path to all sharing task ids.
pub(super) struct WorktreeSnapshot {
    pub(super) records: Vec<(String, Worktree)>,
    pub(super) by_top: HashMap<String, Vec<String>>,
}

impl Core {
    /// Every stored task worktree record as `(chat_id, worktree)`, read under one store lock.
    pub(super) fn worktree_records(&self) -> Vec<(String, Worktree)> {
        self.store
            .state_entries("worktree:")
            .into_iter()
            .filter_map(|(record, stored)| {
                let id = record.strip_prefix("worktree:")?;
                let stored: Worktree = serde_json::from_str(&stored).ok()?;
                Some((id.to_owned(), stored))
            })
            .collect()
    }

    /// Every stored task worktree record plus an index from worktree `top` path to all sharing
    /// task ids, parsed once per sweep.
    pub(super) fn worktree_records_by_top(&self) -> WorktreeSnapshot {
        let records = self.worktree_records();
        let mut by_top: HashMap<String, Vec<String>> = HashMap::new();
        for (id, worktree) in &records {
            by_top
                .entry(worktree.top.clone())
                .or_default()
                .push(id.clone());
        }
        WorktreeSnapshot { records, by_top }
    }

    /// The tasks whose records name the worktree at `top`, by id: a task and the forks that
    /// share its worktree.
    pub(super) fn sharers(&self, top: &str) -> Vec<String> {
        self.store
            .state_entries("worktree:")
            .into_iter()
            .filter_map(|(record, stored)| {
                let id = record.strip_prefix("worktree:")?;
                let stored: Worktree = serde_json::from_str(&stored).ok()?;
                (stored.top == top).then(|| id.to_owned())
            })
            .collect()
    }

    /// The task the sidebar marks a shared worktree on: among `sharers` still in the store, the
    /// one made first, preferring unarchived tasks while there are any.
    pub(super) fn mark_owner_among(&self, sharers: &[String]) -> Option<String> {
        sharers
            .iter()
            .filter_map(|id| {
                self.store.with_chat_as_held(id, |t| {
                    ((t.archived_at.is_some(), t.created_at), t.id.clone())
                })
            })
            .min_by_key(|(key, _)| *key)
            .map(|(_, id)| id)
    }

    /// Like [`Self::mark_owner_among`], returning `None` when every sharing task is archived so
    /// sidebar mark sweeps skip archived-only worktrees.
    pub(super) fn unarchived_mark_owner_among(&self, sharers: &[String]) -> Option<String> {
        sharers
            .iter()
            .filter_map(|id| {
                self.store.with_chat_as_held(id, |t| {
                    t.archived_at
                        .is_none()
                        .then(|| (t.created_at, t.id.clone()))
                })?
            })
            .min_by_key(|(created_at, _)| *created_at)
            .map(|(_, id)| id)
    }

    /// Chat ids (and parent chat ids of subagents) currently running, starting, or holding a live
    /// background task. Collected without cloning `Chat`s or calling into the runner under the
    /// store lock.
    pub(super) fn busy_worktree_chat_ids(&self) -> HashSet<String> {
        let entries: Vec<(String, Option<String>, bool)> = self.store.with_chats(|chats| {
            chats
                .iter()
                .map(|held| {
                    let live_background = held
                        .messages
                        .iter()
                        .any(|m| m.background.iter().any(|task| task.status.is_live()));
                    (
                        held.id.clone(),
                        held.parent.as_ref().map(|p| p.chat_id.clone()),
                        live_background,
                    )
                })
                .collect()
        });
        let mut busy = HashSet::new();
        for (id, parent, live_background) in entries {
            if live_background || self.runner.is_running(&id) || self.runner.is_starting(&id) {
                busy.insert(id);
                if let Some(parent_id) = parent {
                    busy.insert(parent_id);
                }
            }
        }
        busy
    }

    /// Gives fork `to` the worktree of task `from`, so it works in the same folder, on the same
    /// branch. Nothing happens when `from` has no worktree.
    fn share_worktree(&self, from: &str, to: &str) -> Result<(), Error> {
        let Some(stored) = self.store.state(&key(from)) else {
            return Ok(());
        };
        self.store.set_state(&key(to), &stored)
    }

    /// Gives fork `fork_id` of task `source_id`, in project `project_id`, the worktree it works
    /// in: the source's, shared, or with `new`, one of its own from the source's. `new` None
    /// follows the project's setting. A worktree of its own that can't be made leaves it sharing.
    /// Its first message then says where it works.
    pub(crate) fn give_fork_worktree(
        &self,
        source_id: &str,
        fork_id: &str,
        project_id: Option<&str>,
        new: Option<bool>,
    ) -> Result<(), Error> {
        let Some(source) = self.worktree_record(source_id) else {
            return Ok(());
        };
        let new = new.unwrap_or_else(|| {
            project_id.is_some_and(|id| !self.edits_in_place(id))
                && self.store.settings().worktrees.fork_into_new
        });
        let own = new
            && !source.parked
            && self.owns(&source)
            && match self.fork_worktree(fork_id, &source) {
                Ok(_) => true,
                Err(e) => {
                    log::warn!(error:% = e; "could not make a fork its own worktree, so it shares its source's: {{error}}");
                    false
                }
            };
        if !own {
            self.share_worktree(source_id, fork_id)?;
        }
        self.store.set_state(&brief_key(fork_id), "1")
    }

    /// Whether task `chat_id` or one of its subagents, which work in its worktree, is running,
    /// or still has a background command or task it started running.
    /// A fork sharing the worktree counts as the task.
    pub(in crate::core::worktree) fn busy(&self, chat_id: &str) -> bool {
        let (ids, live_background) = self.worktree_chat_activity(chat_id);
        live_background
            || ids
                .iter()
                .any(|id| self.runner.is_running(id) || self.runner.is_starting(id))
    }

    /// Whether an agent is up in task `chat_id`'s worktree, replying or idle: the task's, a
    /// sharing fork's, or one of their subagents'. A message to an idle agent goes on in the
    /// folder it started in, so the folder stays while it is up.
    pub(super) fn agent_up(&self, chat_id: &str) -> bool {
        let (ids, _) = self.worktree_chat_activity(chat_id);
        ids.iter().any(|id| self.runner.has_agent(id))
    }

    /// The ids of tasks working in task `chat_id`'s worktree (it, forks sharing the worktree, and
    /// their subagents), plus whether any of them still has a live background task. Collected
    /// without cloning `Chat`s or calling into the runner under the store lock.
    fn worktree_chat_activity(&self, chat_id: &str) -> (Vec<String>, bool) {
        let sharing = self.sharing(chat_id);
        self.store.with_chats(|chats| {
            let mut ids = Vec::with_capacity(sharing.len());
            let mut live_background = false;
            for held in chats {
                let in_worktree = sharing.iter().any(|id| id == &held.id)
                    || held
                        .parent
                        .as_ref()
                        .is_some_and(|p| sharing.iter().any(|id| id == &p.chat_id));
                if in_worktree {
                    if !live_background
                        && held
                            .messages
                            .iter()
                            .any(|m| m.background.iter().any(|task| task.status.is_live()))
                    {
                        live_background = true;
                    }
                    ids.push(held.id.clone());
                }
            }
            (ids, live_background)
        })
    }

    /// The tasks working in task `chat_id`'s worktree, it among them: it and the forks sharing
    /// the worktree. Only it when it has none.
    pub(super) fn sharing(&self, chat_id: &str) -> Vec<String> {
        let mut ids = self
            .worktree_record(chat_id)
            .map(|w| self.sharers(&w.top))
            .unwrap_or_default();
        if !ids.iter().any(|id| id == chat_id) {
            ids.push(chat_id.to_owned());
        }
        ids
    }

    /// Whether a task other than `chat_id`, still there, shares the worktree at `top`.
    pub(super) fn shared_with_others(&self, top: &str, chat_id: &str) -> bool {
        self.sharers(top)
            .iter()
            .any(|id| id != chat_id && self.store.has_chat(id))
    }
}
