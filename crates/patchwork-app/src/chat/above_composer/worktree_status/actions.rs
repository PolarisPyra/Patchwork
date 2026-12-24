use crate::window::Workspace;
use patchwork_client::GitModel;
use std::sync::Arc;

use futures::channel::oneshot;
use gpui::{PromptButton, PromptLevel, Window, prelude::*};

use super::labels::discard_detail;
use super::{QUEUE_POLL, Read, Step, WorktreeStrip, key_of};

impl Workspace {
    /// The folder the open task works in when that is its own worktree.
    pub(crate) fn chat_folder(&self) -> Option<String> {
        let id = &self.chat.as_ref()?.id;
        let strip = self.worktree.as_ref().filter(|s| &s.key.0 == id)?;
        strip.state.as_ref().map(|s| s.worktree.root.clone())
    }

    /// Whether the open task's worktree holds anything yet: files changed there, or commits.
    pub(crate) fn chat_worktree_changed(&self) -> bool {
        let id = self.chat.as_ref().map(|t| &t.id);
        self.worktree
            .as_ref()
            .filter(|s| Some(&s.key.0) == id)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|s| !s.changes.is_empty() || s.commits > 0)
    }

    /// Reads the open task's worktree off the main thread when the task changed since it was
    /// last read.
    pub(crate) fn load_worktree(&mut self, cx: &mut Context<Self>) {
        let Some(key) = key_of(self) else {
            self.park_worktree();
            return;
        };
        if self.worktree.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let same_task = self.worktree.as_ref().is_some_and(|s| s.key.0 == key.0);
        if let Some(strip) = self.worktree.as_mut().filter(|_| same_task) {
            strip.key = key.clone();
        } else {
            self.park_worktree();
            let strip = match self.parked_worktrees.remove(&key.0) {
                Some(parked) => WorktreeStrip {
                    key: key.clone(),
                    read: Read::Done,
                    ..parked
                },
                None => WorktreeStrip {
                    key: key.clone(),
                    state: None,
                    failed: None,
                    busy: None,
                    error: None,
                    conflicted: false,
                    retry: None,
                    note: None,
                    queued: None,
                    open: false,
                    read: Read::Done,
                },
            };
            self.worktree = Some(strip);
        }
        self.follow_merge(cx);
        self.read_worktree(cx);
    }

    /// Reads the open task's worktree off the main thread, one read at a time: a change while
    /// one is under way reads it once more when that one ends.
    fn read_worktree(&mut self, cx: &mut Context<Self>) {
        let Some(strip) = self.worktree.as_mut() else {
            return;
        };
        if strip.read != Read::Done {
            strip.read = Read::Again;
            return;
        }
        strip.read = Read::Reading;
        let id = strip.key.0.clone();
        let core = Arc::clone(&self.core);
        let task = {
            let id = id.clone();
            cx.background_spawn(
                async move { (core.worktree_state(&id), core.worktree_failure(&id)) },
            )
        };
        cx.spawn(async move |this, cx| {
            let (read, failed) = task.await;
            this.update(cx, |this, cx| {
                let Some(strip) = this.worktree.as_mut().filter(|s| s.key.0 == id) else {
                    return;
                };
                let again = std::mem::take(&mut strip.read) == Read::Again;
                let had = strip.state.as_ref().map(|s| s.worktree.root.clone());
                strip.failed = failed;
                match read {
                    Ok(state) => strip.state = state,
                    Err(e) => {
                        log::warn!(error:% = e; "could not read the task's worktree: {{error}}");
                    }
                }
                // Replies' files were read from the project's folder before the worktree was known.
                if strip.state.as_ref().map(|s| s.worktree.root.clone()) != had {
                    GitModel::update(cx, |git, _| git.reply_files.clear());
                    // A task's first turn makes its worktree, which Source Control then shows.
                    this.read_git(false, cx);
                }
                this.sync_panel(cx);
                if again {
                    this.read_worktree(cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Sets the open task's strip aside as another task opens, keeping it while a step runs or
    /// left something to say.
    pub(crate) fn park_worktree(&mut self) {
        let Some(strip) = self.worktree.take() else {
            return;
        };
        if strip.busy.is_some()
            || strip.queued.is_some()
            || strip.error.is_some()
            || strip.note.is_some()
            || strip.conflicted
        {
            self.parked_worktrees.insert(strip.key.0.clone(), strip);
        }
    }

    /// Task `id`'s strip, whether its task is open or was set aside.
    pub(crate) fn strip_for(&mut self, id: &str) -> Option<&mut WorktreeStrip> {
        let ui: &mut crate::chat::ChatUi = self;
        match ui.worktree.as_mut() {
            Some(strip) if strip.key.0 == id => Some(strip),
            _ => ui.parked_worktrees.get_mut(id),
        }
    }

    /// Reads the open task's worktree again, whatever was read before.
    pub(crate) fn reload_worktree(&mut self, cx: &mut Context<Self>) {
        if let Some(strip) = self.worktree.as_mut() {
            strip.key.1 = usize::MAX;
        }
        self.load_worktree(cx);
    }

    /// Runs `step` on the open task's worktree off the main thread, then reads it again.
    pub(crate) fn worktree_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(id) = self.worktree.as_ref().map(|s| s.key.0.clone()) {
            self.worktree_step_on(&id, step, cx);
        }
    }

    /// Runs `step` on task `id`'s worktree, while its strip is still around.
    pub(crate) fn worktree_step_on(&mut self, id: &str, step: Step, cx: &mut Context<Self>) {
        let Some(strip) = self.strip_for(id) else {
            return;
        };
        if strip.busy.is_some() {
            return;
        }
        strip.busy = Some(step.busy());
        strip.error = None;
        strip.note = None;
        strip.retry = None;
        let id = strip.key.0.clone();
        let core = Arc::clone(&self.core);
        let (waiting, waited) = oneshot::channel::<()>();
        let task = {
            let id = id.clone();
            cx.background_spawn(async move {
                step.run(&core, &id, move || {
                    let _ = waiting.send(());
                })
            })
        };
        // A merge held up by another says so until it gets its turn.
        let held_id = id.clone();
        cx.spawn(async move |this, cx| {
            if waited.await.is_err() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(strip) = this.strip_for(&held_id)
                    && strip.busy.is_some()
                {
                    strip.busy = Some("Waiting for another merge…");
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let done = task.await;
            this.update(cx, |this, cx| {
                if let Some(strip) = this.strip_for(&id) {
                    strip.busy = None;
                    match done {
                        Ok(note) => {
                            strip.note = note;
                            strip.conflicted = false;
                        }
                        Err(e) => {
                            strip.retry = e.is_timed_out().then_some(step);
                            let e = e.to_string();
                            strip.conflicted = e.starts_with("Merging would conflict")
                                || e.starts_with("Updating would conflict");
                            strip.error = Some(e);
                        }
                    }
                }
                this.reload_worktree(cx);
                this.reload_worktree_marks(cx);
                this.load_git(cx);
            })
        })
        .detach();
        cx.notify();
    }

    /// Puts the open task in the merge queue, or takes it out.
    pub(crate) fn queue_worktree(&mut self, queue: bool, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let Some(strip) = self.worktree.as_mut() else {
            return;
        };
        let id = strip.key.0.clone();
        if queue {
            strip.note = None;
            strip.conflicted = false;
            strip.retry = None;
            strip.error = core.queue_merge(&id).err().map(|e| e.to_string());
        } else {
            core.leave_merge_queue(&id);
        }
        self.follow_merge(cx);
        cx.notify();
    }

    /// Shows what came of the open task's time in the merge queue, and follows it while it is
    /// queued.
    pub(crate) fn follow_merge(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let Some(strip) = self.worktree.as_mut() else {
            return;
        };
        let id = strip.key.0.clone();
        match core.take_merge_outcome(&id) {
            Some(Ok(into)) => strip.note = Some(format!("Merged into {into}")),
            Some(Err(e)) => strip.error = Some(format!("Not merged: {e}")),
            None => {}
        }
        let followed = strip.queued.is_some();
        strip.queued = core.merge_stage(&id);
        if followed || strip.queued.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(QUEUE_POLL).await;
                let more = this.update(cx, |this, cx| this.merge_moved(&id, cx));
                if !more.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Reads where task `id` stands in the merge queue, and returns whether it still is in it.
    pub(crate) fn merge_moved(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let stage = self.core.merge_stage(id);
        let Some(strip) = self.strip_for(id) else {
            return false;
        };
        if strip.queued != stage {
            strip.queued = stage;
            cx.notify();
        }
        if stage.is_some() {
            return true;
        }
        // One that was set aside shows what came of it when its task opens.
        if self.worktree.as_ref().is_some_and(|s| s.key.0 == id) {
            self.reload_worktree(cx);
        }
        self.reload_worktree_marks(cx);
        self.load_git(cx);
        false
    }

    pub(crate) fn discard_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(strip) = self.worktree.as_ref() else {
            return;
        };
        let Some(state) = strip.state.as_ref() else {
            return;
        };
        // The answer may come after another task opened; it discards this one's or nothing.
        let id = strip.key.0.clone();
        let detail = discard_detail(state);
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard this task's changes?",
            Some(&detail),
            &[PromptButton::ok("Discard"), PromptButton::cancel("Keep")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| this.worktree_step_on(&id, Step::Discard, cx));
        })
        .detach();
    }

    /// Runs the step that ran out of time again.
    pub(crate) fn retry_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.worktree.as_ref().and_then(|s| s.retry) {
            Some(Step::Discard) => self.discard_worktree(window, cx),
            Some(step) => self.worktree_step(step, cx),
            None => {}
        }
    }

    /// Asks the task to bring in the project's branch and resolve what conflicts.
    pub(crate) fn resolve_worktree(&mut self, cx: &mut Context<Self>) {
        let into = GitModel::read(cx)
            .branch
            .clone()
            .unwrap_or_else(|| "the project's branch".into());
        if let Some(strip) = self.worktree.as_mut() {
            strip.conflicted = false;
            strip.error = None;
        }
        self.send(
            format!("Merge {into} into this branch, resolve the conflicts, and commit the result."),
            Vec::new(),
            None,
            None,
            cx,
        );
    }
}
