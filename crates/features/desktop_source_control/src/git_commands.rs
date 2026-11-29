//! Source Control's actions: committing, pushing, staging, discarding, and handing work to an agent.

// Rust guideline compliant 2026-10-09

use patchwork_client::AppState;
use std::sync::Arc;

use gpui::{
    ClickEvent, DismissEvent, Focusable as _, Pixels, Point, PromptLevel, Window, prelude::*, px,
};
use patchwork_client::local::core::source_control::{CommitOptions, PullRequest, RepoAction};

use gpui::component::menu::{PopupMenu, PopupMenuItem};
use patchwork_design_text::base_name;
use crate::host::SourceControlEvent;
use super::git_status::{ChangesView, GitAction, PANE_MIN};

impl ChangesView {
    /// Starts one of the Commit button's actions, after asking what it needs first: which remote
    /// a branch is published to, or whether to give an operation up.
    pub(super) fn start(
        &mut self,
        action: GitAction,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.sync.as_ref();
        match action {
            GitAction::Sync => self.act("Syncing…", RepoAction::Sync, cx),
            GitAction::Continue => self.act("Continuing…", RepoAction::Continue, cx),
            GitAction::Abort => {
                let name = state
                    .and_then(|s| s.operation)
                    .map_or("operation", |o| o.name());
                self.confirm(
                    "Abort",
                    &format!("Give up the {name}? The files go back to how they were before it."),
                    "Abort",
                    |this, cx| this.act("Aborting…", RepoAction::Abort, cx),
                    window,
                    cx,
                );
            }
            GitAction::CommitPush | GitAction::CommitPushPr | GitAction::Push => {
                // A branch never pushed goes to origin, or to the only remote; among others
                // there is no telling which.
                let remotes = state
                    .filter(|s| !s.has_upstream && s.remotes.len() > 1)
                    .map(|s| s.remotes.clone())
                    .filter(|remotes| !remotes.iter().any(|r| r == "origin"))
                    .unwrap_or_default();
                if remotes.is_empty() {
                    return self.run(action, None, CommitOptions::default(), cx);
                }
                let entity = cx.entity().downgrade();
                let items = remotes
                    .into_iter()
                    .map(|remote| {
                        let entity = entity.clone();
                        PopupMenuItem::new(remote.clone()).on_click(move |_, _, cx| {
                            let remote = Some(remote.clone());
                            let _ = entity.update(cx, |this, cx| {
                                this.run(action, remote, CommitOptions::default(), cx);
                            });
                        })
                    })
                    .collect();
                self.open_menu("Publish to", items, at, None, window, cx);
            }
            _ => self.run(action, None, CommitOptions::default(), cx),
        }
    }

    /// Asks before something that cannot be taken back, then does it.
    pub(super) fn confirm(
        &mut self,
        title: &str,
        detail: &str,
        yes: &str,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = window.prompt(
            PromptLevel::Warning,
            title,
            Some(detail),
            &[yes, "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, then);
            }
        })
        .detach();
    }

    /// Runs one of the Commit button's actions, step by step, off the main thread. A push goes
    /// to `remote` when the branch has none yet, and a commit is made with `options`.
    pub(super) fn run(
        &mut self,
        action: GitAction,
        remote: Option<String>,
        options: CommitOptions,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.result = None;
        if action == GitAction::ViewPr {
            if let Some(pr) = self.sync.as_ref().and_then(|s| s.pull_request.as_ref()) {
                cx.open_url(&pr.url);
            }
            return;
        }
        let (Some(core), Some(id)) = (self.core(cx), self.project_id.clone()) else {
            return;
        };
        let chat = self.chat_id(cx);
        let shown = self.root.clone();
        let message = self.message_text(cx);
        let commit = matches!(
            action,
            GitAction::Commit | GitAction::CommitPush | GitAction::CommitPushPr
        );
        let push = matches!(
            action,
            GitAction::CommitPush | GitAction::CommitPushPr | GitAction::Push
        );
        let pr = matches!(action, GitAction::CommitPushPr | GitAction::OpenPr);
        let pull = action == GitAction::Pull;
        self.busy = Some(
            if pull {
                "Pulling…"
            } else if !commit {
                if push {
                    "Pushing…"
                } else {
                    "Opening pull request…"
                }
            } else if message.trim().is_empty() {
                "Writing message…"
            } else {
                "Committing…"
            }
            .into(),
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut done: Option<(String, Option<PullRequest>)> = None;
            let mut failed = None;
            if pull {
                let (core, id, chat) = (Arc::clone(&core), id.clone(), chat.clone());
                match cx
                    .background_spawn(async move { core.pull_changes(&id, chat.as_deref()) })
                    .await
                {
                    Ok(from) => done = Some((format!("Pulled from {from}"), None)),
                    Err(e) => failed = Some(e),
                }
            }
            if commit {
                let (core, id, chat) = (Arc::clone(&core), id.clone(), chat.clone());
                match cx
                    .background_spawn(async move {
                        core.commit_changes(&id, chat.as_deref(), &message, options)
                    })
                    .await
                {
                    Ok((hash, subject)) => {
                        done = Some((format!("Committed {hash}: {subject}"), None));
                        let _ = this.update(cx, |this, cx| {
                            // The folder showing now may not be the one that was committed.
                            if let Some(root) = &shown {
                                this.drafts.remove(root);
                            }
                            if this.root == shown {
                                this.message_next = Some(String::new());
                                cx.notify();
                            }
                        });
                    }
                    Err(e) => failed = Some(e),
                }
            }
            if failed.is_none() && push {
                let _ = this.update(cx, |this, cx| {
                    if this.root == shown {
                        this.busy = Some("Pushing…".into());
                        cx.notify();
                    }
                });
                let (core, id, chat) = (Arc::clone(&core), id.clone(), chat.clone());
                match cx
                    .background_spawn(async move {
                        let root = core.source_root(&id, chat.as_deref())?;
                        patchwork_client::local::core::source_control::push(
                            &root,
                            remote.as_deref(),
                            false,
                        )
                    })
                    .await
                {
                    Ok(to) => done = Some((format!("Pushed to {to}"), None)),
                    Err(e) => failed = Some(e),
                }
            }
            if failed.is_none() && pr {
                let _ = this.update(cx, |this, cx| {
                    if this.root == shown {
                        this.busy = Some("Opening pull request…".into());
                        cx.notify();
                    }
                });
                let (core, id) = (Arc::clone(&core), id.clone());
                match cx
                    .background_spawn(async move { core.open_pull_request(&id, chat.as_deref()) })
                    .await
                {
                    Ok(pr) => done = Some((format!("Pull request #{}", pr.number), Some(pr))),
                    Err(e) => failed = Some(e),
                }
            }
            let _ = this.update(cx, |this, cx| {
                // Another task's folder shows its own state; this one's result is not its.
                if this.root == shown {
                    // What finished before a failure still shows, above the error.
                    this.set_result(done, cx);
                    this.error = failed.map(|e| e.to_string());
                    this.busy = None;
                }
                this.refresh_all(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The open chat or task: its model writes a message when no title model is set, and its
    /// worktree, when it has one, is the folder Source Control works in.
    pub(super) fn chat_id(&self, cx: &Context<Self>) -> Option<String> {
        self.host.open_chat(cx).map(|t| t.id.clone())
    }

    pub(super) fn write_message(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core(cx), self.project_id.clone()) else {
            return;
        };
        let chat = self.chat_id(cx);
        self.error = None;
        self.busy = Some("Writing message…".into());
        cx.notify();
        let shown = self.root.clone();
        let task =
            cx.background_spawn(async move { core.write_commit_message(&id, chat.as_deref()) });
        cx.spawn(async move |this, cx| {
            let written = task.await;
            this.update(cx, |this, cx| {
                let here = this.root == shown;
                match written {
                    Ok(text) => {
                        // The folder showing now may not be the one the message is for.
                        if here {
                            this.message_next = Some(text.clone());
                        }
                        if let Some(root) = shown {
                            this.drafts.insert(root, text);
                        }
                    }
                    Err(e) if here => this.error = Some(e.to_string()),
                    Err(_) => {}
                }
                if here {
                    this.busy = None;
                }
                this.refresh_all(cx);
                cx.notify();
            })
        })
        .detach();
    }

    /// Runs `step` on each file in turn, off the main thread, then reads the changes again.
    fn each_file(
        &mut self,
        files: Vec<String>,
        step: fn(&str, &str) -> Result<(), patchwork_client::local::core::Error>,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(id)) = (self.core(cx), self.project_id.clone()) else {
            return;
        };
        let chat = self.chat_id(cx);
        self.error = None;
        let shown = self.root.clone();
        patchwork_design_tasks::off_thread(
            cx,
            move || {
                let root = core.source_root(&id, chat.as_deref())?;
                for file in &files {
                    step(&root, file)?;
                }
                Ok::<_, patchwork_client::local::core::Error>(())
            },
            move |this, done, cx| {
                if this.root == shown {
                    this.error = done.err().map(|e| e.to_string());
                }
                cx.emit(SourceControlEvent::LoadGit);
                cx.notify();
            },
        );
    }

    /// Stages the files. One that was in conflict and still has conflict markers is asked about
    /// first, since staging it says the conflict is resolved.
    pub(super) fn stage(
        &mut self,
        files: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stage = patchwork_client::local::core::source_control::accept_file;
        let conflicted: Vec<String> = {
            let changes = self.host.changes(cx);
            let in_conflict = |file: &&String| {
                changes
                    .iter()
                    .any(|c| &c.path == *file && c.status == "conflicted")
            };
            files.iter().filter(in_conflict).cloned().collect()
        };
        let Some(root) = self.root.clone().filter(|_| !conflicted.is_empty()) else {
            return self.each_file(files, stage, cx);
        };
        let check = cx.background_spawn(async move {
            conflicted
                .into_iter()
                .filter(|file| {
                    patchwork_client::local::core::source_control::has_conflict_markers(&root, file)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let marked = check.await;
            if !marked.is_empty() {
                let what = match marked.as_slice() {
                    [one] => format!("{} still has", base_name(one)),
                    many => format!("{} files still have", many.len()),
                };
                let Ok(answer) = this.update_in(cx, |_, window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        "Stage",
                        Some(&format!("{what} conflict markers. Stage anyway?")),
                        &["Stage", "Cancel"],
                        cx,
                    )
                }) else {
                    return;
                };
                if answer.await != Ok(0) {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| this.each_file(files, stage, cx));
        })
        .detach();
    }

    /// Takes the files back out of the index, keeping their changes.
    pub(super) fn unstage(&mut self, files: Vec<String>, cx: &mut Context<Self>) {
        self.each_file(
            files,
            patchwork_client::local::core::source_control::unstage_file,
            cx,
        );
    }

    /// Discards the files with `step` after one confirmation.
    pub(super) fn discard(
        &mut self,
        files: Vec<String>,
        step: fn(&str, &str) -> Result<(), patchwork_client::local::core::Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if files.is_empty() {
            return;
        }
        let what = match files.as_slice() {
            [one] => base_name(one).to_string(),
            many => format!("{} files", many.len()),
        };
        // A new file has no earlier version to go back to: it is moved to the Trash.
        let changes = self.host.changes(cx);
        let all_new = files.iter().all(|file| {
            changes
                .iter()
                .any(|c| &c.path == file && c.status == "untracked")
        });
        // An SSH host has no Trash to move them to.
        let remote = self
            .host
            .git_root(cx)
            .is_some_and(patchwork_platform::ssh::is_remote);
        let (title, detail, yes) = if all_new && remote {
            ("Delete", format!("Delete {what} for good?"), "Delete")
        } else if all_new {
            (
                "Move to Trash",
                format!("Move {what} to the Trash?"),
                "Move to Trash",
            )
        } else {
            ("Discard", format!("Discard changes to {what}?"), "Discard")
        };
        self.confirm(
            title,
            &detail,
            yes,
            move |this, cx| this.each_file(files, step, cx),
            window,
            cx,
        );
    }

    /// Starts a task whose agent resolves the conflicts, given both sides of each.
    pub(super) fn resolve_with_agent(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core(cx), self.project_id.clone()) else {
            return;
        };
        self.error = None;
        self.resolving = true;
        cx.notify();
        let shown = self.root.clone();
        let chat = self.chat_id(cx);
        patchwork_design_tasks::off_thread(
            cx,
            move || core.conflict_prompt(&id, chat.as_deref()),
            move |this, prompt, cx| {
                this.resolving = false;
                match prompt {
                    // The task would start in the folder showing now, with another's conflicts.
                    Ok(_) if this.root != shown => {}
                    Ok(text) => {
                        cx.emit(SourceControlEvent::StartTask {
                            title: "Resolve merge conflicts".to_string(),
                            text,
                        });
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            },
        );
    }

    /// Sends the pull request's failures and comments to the chat that made the branch's newest
    /// commit, or starts a task with them when none did.
    pub(super) fn send_feedback(&mut self, number: u32, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core(cx), self.project_id.clone()) else {
            return;
        };
        self.pr_error = None;
        self.pr_busy = true;
        cx.notify();
        let shown = self.root.clone();
        let chat = self.chat_id(cx);
        let task =
            cx.background_spawn(async move { core.pull_request_feedback(&id, chat.as_deref()) });
        cx.spawn(async move |this, cx| {
            let feedback = task.await;
            this.update(cx, |this, cx| {
                this.pr_busy = false;
                match feedback {
                    // The task would start in the folder showing now, with another's feedback.
                    Ok(_) if this.root != shown => {}
                    Ok((chat, prompt)) => {
                        let live = chat.filter(|id| {
                            AppState::get(cx)
                                .chats
                                .iter()
                                .any(|t| &t.id == id && t.archived_at.is_none())
                        });
                        cx.emit(match live {
                            Some(chat) => SourceControlEvent::SendTo { chat, prompt },
                            None => SourceControlEvent::StartTask {
                                title: format!("Pull request #{number} feedback"),
                                text: prompt,
                            },
                        });
                    }
                    Err(e) => this.pr_error = Some(e.to_string()),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Takes a reply's changes back out of the files after asking; the commit stays.
    pub fn undo_reply(
        &mut self,
        chat_id: String,
        message_id: String,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.undo_error = None;
        let what = if prompt.is_empty() {
            "this reply".to_string()
        } else {
            prompt
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            "Undo reply",
            Some(&format!(
                "Take the changes of “{what}” back out of your files? The commit stays, and the undo shows as uncommitted changes."
            )),
            &["Undo reply", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let Ok(Some(core)) = this.update(cx, |this, cx| this.core(cx)) else {
                return;
            };
            let undone = cx
                .background_spawn(async move { core.undo_reply(&chat_id, &message_id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.undo_error = undone.err().map(|e| e.to_string());
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens a menu at `at`; `commit` names the commit an undo menu is for.
    pub fn open_menu(
        &mut self,
        _label: &str,
        items: Vec<PopupMenuItem>,
        at: Point<Pixels>,
        commit: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            items.into_iter().fold(
                menu.min_w(px(180.)).max_h(px(420.)).scrollable(true),
                PopupMenu::item,
            )
        });
        window.focus(&menu.focus_handle(cx), cx);
        cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
            // The press that closed it, so the trigger under it does not open it again.
            this.dismissed = Some(window.mouse_position());
            // A row of this menu may have opened another in its place by now.
            if this.menu.as_ref().is_some_and(|(open, ..)| open == menu) {
                this.menu = None;
            }
            cx.notify();
        })
        .detach();
        self.menu = Some((menu, at, commit));
        cx.notify();
    }

    /// Whether a click on a trigger is the same press that just closed its menu.
    pub fn just_dismissed(&mut self, e: &ClickEvent) -> bool {
        matches!(e, ClickEvent::Mouse(click) if self.dismissed.take() == Some(click.down.position))
    }

    #[must_use]
    pub fn menu_for(&self, commit: &str) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|(_, _, c)| c.as_deref() == Some(commit))
    }

    pub(super) fn set_graph_height(&mut self, height: f32, total: f32) {
        self.graph_height = height.min(total - PANE_MIN).max(PANE_MIN).round();
    }
}
