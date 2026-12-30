//! The open project: its git state, revealing a chat in the task tree, and adding projects from
//! a folder picked or dropped.

use quilt::overlay::DialogExt as _;
use patchwork_client::GitModel;
use patchwork_client::AppState;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{Entity, Focusable as _, Window, prelude::*, px};
use patchwork_services::core::projects::{Project, ProjectChanged};
use crate::dialogs::add_project::{AddProject, Closed as AddProjectClosed};

use crate::machines::{DevicesView, OpenDevice};
use crate::nav::View;
use crate::source_control::Refresh;
use crate::window::Workspace;

/// Coalesced parameters for a deferred [`Workspace::read_git`] refresh.
pub(crate) struct GitReadRequest {
    /// Ask where the branch stands over the network even when the folder did not change.
    pub(crate) sync: bool,
    /// Skip reading git when the resolved folder is already loaded and watched.
    pub(crate) if_moved: bool,
    /// Force a commit-log refresh even when `(branch, head_oid, branch_ab)` did not change.
    pub(crate) reload_log: bool,
    /// Replies that just finished a turn, whose cached file cards should refresh even when the
    /// repository stays on the same `HEAD`.
    pub(crate) completed_messages: Vec<String>,
    /// Project-relative paths already known to have been touched by a completed reply.
    pub(crate) extra_paths: Vec<String>,
}

impl GitReadRequest {
    fn merge(&mut self, other: Self) {
        self.sync |= other.sync;
        self.if_moved &= other.if_moved;
        self.reload_log |= other.reload_log;
        self.completed_messages.extend(other.completed_messages);
        self.extra_paths.extend(other.extra_paths);
    }
}

enum GitReadOutcome {
    Unchanged,
    Loaded {
        root: String,
        watched: Result<(), patchwork_services::core::Error>,
        status: patchwork_services::core::source_control::GitBranchStatus,
        changes: Option<Vec<patchwork_services::core::source_control::FileChange>>,
    },
}

impl Workspace {
    /// Reads the project's branch and changed files off the main thread, and watches the project
    /// so they stay current whoever changes its files: an agent, an editor, or git in a terminal.
    /// Source Control shows the open task's worktree when it works in one.
    pub fn load_git(&mut self, cx: &mut Context<Self>) {
        self.read_git(true, cx);
    }

    /// Like [`Self::load_git`], but asks where the branch stands (over the network) only when
    /// `sync` is set or Source Control's folder changed, as it does on moving to another task.
    ///
    /// Reads asked for while handling one event run once, after it, with the newest project and
    /// chat; a read already under way is dropped at once, as it was before.
    pub(crate) fn read_git(&mut self, sync: bool, cx: &mut Context<Self>) {
        self.queue_git_read(
            GitReadRequest {
                sync,
                if_moved: false,
                reload_log: true,
                completed_messages: Vec::new(),
                extra_paths: Vec::new(),
            },
            cx,
        );
    }

    /// Switches Source Control only if the newly opened chat resolves to a different folder (such
    /// as its own worktree) or git has not loaded yet; otherwise keeps the live watcher and cache.
    pub(crate) fn read_git_if_moved(&mut self, cx: &mut Context<Self>) {
        self.queue_git_read(
            GitReadRequest {
                sync: false,
                if_moved: true,
                reload_log: false,
                completed_messages: Vec::new(),
                extra_paths: Vec::new(),
            },
            cx,
        );
    }

    /// Re-checks working-tree status after the window regains focus, skipping `git log` and full
    /// reply-file invalidation on local repositories whose branch, `HEAD`, and upstream stayed
    /// unchanged.
    pub(crate) fn read_git_on_focus(&mut self, cx: &mut Context<Self>) {
        self.queue_git_read(
            GitReadRequest {
                sync: false,
                if_moved: false,
                reload_log: false,
                completed_messages: Vec::new(),
                extra_paths: Vec::new(),
            },
            cx,
        );
    }

    /// Re-checks working-tree status after a reply finishes, invalidating only changed/dirty paths
    /// and the completed reply when the repository stayed on the same branch, `HEAD`, and upstream.
    pub(crate) fn read_git_after_turn(
        &mut self,
        message_id: String,
        extra_paths: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.queue_git_read(
            GitReadRequest {
                sync: false,
                if_moved: false,
                reload_log: false,
                completed_messages: vec![message_id],
                extra_paths,
            },
            cx,
        );
    }

    fn queue_git_read(&mut self, req: GitReadRequest, cx: &mut Context<Self>) {
        GitModel::update(cx, |git, _| git.git_seq += 1);
        if let Some(queued) = self.git_read_queued.as_mut() {
            queued.merge(req);
            return;
        }
        self.git_read_queued = Some(req);
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |this, cx| {
                let Some(req) = this.git_read_queued.take() else {
                    return;
                };
                this.start_git_read(req, cx);
            });
        });
    }

    fn start_git_read(&mut self, req: GitReadRequest, cx: &mut Context<Self>) {
        let seq = GitModel::read(cx).git_seq;
        let Some(project) = self.project(cx) else {
            GitModel::update(cx, |git, _| {
                git.branch = None;
                git.head_oid = None;
                git.branch_ab = None;
                git.changes.clear();
                git.git_root = None;
                git.git_loaded = false;
                git.invalidate_all();
            });
            let visible = self.sidebar_view() == Some(View::Changes);
            self.changes_view.update(cx, |v, cx| {
                v.refresh(
                    None,
                    None,
                    Refresh {
                        sync: true,
                        log: true,
                        visible,
                    },
                    cx,
                );
            });
            return;
        };
        let id = project.id.clone();
        let chat = self.chat.as_ref().map(|t| t.id.clone());
        let skip_root = req
            .if_moved
            .then(|| {
                let git = GitModel::read(cx);
                git.git_loaded.then(|| git.git_root.clone()).flatten()
            })
            .flatten();
        let (core, events) = (Arc::clone(&self.core), self.project_events.clone());
        let read = id.clone();
        let skip_check = skip_root.clone();
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                let root = core.source_root(&read, chat.as_deref())?;
                if skip_check.as_deref() == Some(root.as_str())
                    && core.keep_watching_project(&read, &root, seq)
                {
                    return Ok::<_, patchwork_services::core::Error>(GitReadOutcome::Unchanged);
                }
                let watched = core.watch_project(&read, chat.as_deref(), seq, move |changed| {
                    let _ = events.unbounded_send(changed);
                });
                let (status, changes) =
                    patchwork_services::core::source_control::git_changes_with_status(&root);
                let changes = changes
                    .inspect_err(|e| {
                        log::warn!(error:% = e; "could not list the changed files: {{error}}");
                    })
                    .ok();
                Ok::<_, patchwork_services::core::Error>(GitReadOutcome::Loaded {
                    root,
                    watched,
                    status,
                    changes,
                })
            },
            move |this, read, cx| {
                // A newer read, for another task or project, has started since.
                if GitModel::read(cx).git_seq != seq {
                    return;
                }
                let outcome = match read {
                    Ok(outcome) => outcome,
                    Err(e) => {
                        AppState::set_error(
                            cx,
                            Some(format!("Couldn't read the project's changes. {e}")),
                        );
                        return cx.notify();
                    }
                };
                let GitReadOutcome::Loaded {
                    root,
                    watched,
                    status,
                    changes,
                } = outcome
                else {
                    let git = GitModel::read(cx);
                    if git.git_loaded && git.git_root == skip_root {
                        return;
                    }
                    this.read_git(false, cx);
                    return;
                };
                if let Err(e) = watched {
                    AppState::set_error(
                        cx,
                        Some(format!("Couldn't watch the project for changes. {e}")),
                    );
                }
                let mut completed_paths = req.extra_paths;
                if !req.completed_messages.is_empty()
                    && let Some(chat) = this.chat.as_ref()
                {
                    for msg_id in &req.completed_messages {
                        if let Some(msg) = chat.messages.iter().find(|m| m.id == *msg_id) {
                            completed_paths.extend(msg.files.iter().cloned());
                        }
                    }
                }
                let (moved, head_unchanged, loaded) = GitModel::update(cx, |git, _| {
                    let moved = git.git_root.as_ref() != Some(&root);
                    let is_git_repo = status.branch.is_some() || status.head_oid.is_some();
                    let head_unchanged = !moved
                        && git.git_loaded
                        && is_git_repo
                        && status.branch == git.branch
                        && status.head_oid == git.head_oid
                        && status.branch_ab == git.branch_ab;
                    let loaded = changes.is_some();
                    if !req.sync
                        && !req.reload_log
                        && head_unchanged
                        && let Some(files) = changes
                    {
                        let mut touched: std::collections::HashSet<String> =
                            files.iter().map(|c| c.path.clone()).collect();
                        for prev in &git.changes {
                            touched.insert(prev.path.clone());
                        }
                        touched.extend(completed_paths);
                        for msg_id in &req.completed_messages {
                            git.reply_files.remove(msg_id);
                        }
                        if !touched.is_empty() {
                            git.invalidate_paths_now(touched.iter().map(String::as_str));
                        }
                        git.changes = files;
                    } else {
                        match changes {
                            Some(changes) => git.changes = changes,
                            // A failed read keeps the last good list of the same folder, and shows
                            // none of another's.
                            None if moved => git.changes.clear(),
                            None => {}
                        }
                        git.invalidate_all();
                    }
                    git.git_root = Some(root.clone());
                    git.branch = status.branch;
                    git.head_oid = status.head_oid;
                    git.branch_ab = status.branch_ab;
                    git.git_loaded = loaded;
                    (moved, head_unchanged, loaded)
                });
                let log = req.reload_log
                    || moved
                    || !head_unchanged
                    || !loaded
                    || patchwork_services::platform::ssh::is_remote(&root);
                let visible = this.sidebar_view() == Some(View::Changes);
                this.changes_view.update(cx, |v, cx| {
                    v.refresh(
                        Some(id),
                        Some(root),
                        Refresh {
                            sync: req.sync || moved,
                            log,
                            visible,
                        },
                        cx,
                    );
                });
                cx.notify();
            },
        );
    }

    /// Git's state after a settled burst of changes in the watched project.
    pub(crate) fn on_project_changed(&mut self, changed: ProjectChanged, cx: &mut Context<Self>) {
        // A burst from a folder Source Control no longer shows, sent before its watch ended.
        if self.project(cx).map(|p| &p.id) != Some(&changed.project_id)
            || GitModel::read(cx).git_root.as_ref() != Some(&changed.root)
        {
            return;
        }
        if let Some(canvas) = &self.canvas {
            canvas.update(cx, |c, cx| c.on_paths(&changed.paths, cx));
        }
        self.changes_view
            .update(cx, |view, cx| view.invalidate_reviews(&changed.paths, cx));
        let Some(files) = changed.changes else {
            return;
        };
        let (worktree, sync, counted, reload_log) = GitModel::update(cx, |model, _| {
            let had_changes = !model.changes.is_empty();
            let conflicts_changed = model.changes.iter().any(|c| c.status == "conflicted")
                != files.iter().any(|c| c.status == "conflicted");
            let in_git = changed.paths.iter().any(|p| p.starts_with(".git/"));
            // Another tool's `git status` rewrites the index, and that alone changes nothing.
            let refs_moved = changed
                .paths
                .iter()
                .any(|p| p.starts_with(".git/") && p != ".git/index");
            let branch_moved = changed.branch != model.branch;
            let head_moved = changed.head_oid != model.head_oid;
            let ab_moved = changed.branch_ab != model.branch_ab;
            let overflow = changed.paths.is_empty();
            let worktree = branch_moved || head_moved || had_changes == files.is_empty() || in_git;
            // Remote sync / PR status only changes when refs, branch, or conflict state move (or
            // on watcher overflow), not on routine `.git/index` writes or clean/dirty flips.
            let sync = overflow
                || branch_moved
                || head_moved
                || ab_moved
                || refs_moved
                || conflicts_changed;
            let counted = files.len() != model.changes.len();
            // `git log` reads refs and commit history, never working-tree files or `.git/index`;
            // an empty path list means the watcher overflowed and rescanned.
            let reload_log = overflow || branch_moved || head_moved || ab_moved || refs_moved;
            // Replies reread their files only when git refs/branch moved, the watcher overflowed,
            // or a path they reference changed in the watcher burst or status diff.
            let full = branch_moved || head_moved || ab_moved || refs_moved || overflow;
            if full {
                model.invalidate_paths(std::iter::empty(), true);
            } else {
                let mut touched: Vec<String> = changed
                    .paths
                    .iter()
                    .filter(|p| !p.starts_with(".git/"))
                    .cloned()
                    .collect();
                if files != model.changes {
                    let old_by_path: std::collections::HashMap<&str, _> =
                        model.changes.iter().map(|c| (c.path.as_str(), c)).collect();
                    let new_by_path: std::collections::HashMap<&str, _> =
                        files.iter().map(|c| (c.path.as_str(), c)).collect();
                    for (path, change) in &new_by_path {
                        if old_by_path.get(path) != Some(change) {
                            touched.push((*path).to_string());
                        }
                    }
                    for path in old_by_path.keys() {
                        if !new_by_path.contains_key(path) {
                            touched.push((*path).to_string());
                        }
                    }
                }
                if !touched.is_empty() {
                    model.invalidate_paths(touched.iter().map(String::as_str), false);
                }
            }
            model.branch = changed.branch;
            model.head_oid = changed.head_oid;
            model.branch_ab = changed.branch_ab;
            model.git_loaded = true;
            model.changes = files;
            (worktree, sync, counted, reload_log)
        });
        // The composer's worktree status counts the same commits and files, and otherwise reads
        // them only when a message arrives.
        if worktree || counted {
            self.reload_worktree(cx);
        }
        let visible = self.sidebar_view() == Some(View::Changes);
        let (id, root) = (changed.project_id, changed.root);
        self.changes_view.update(cx, |v, cx| {
            v.refresh(
                Some(id),
                Some(root),
                Refresh {
                    sync,
                    log: reload_log,
                    visible,
                },
                cx,
            );
        });
        cx.notify();
    }
}

impl Workspace {
    /// Makes `id` the project new tasks go in, updating `AppState` immediately and persisting
    /// off the UI thread with single-flight coalescing so rapid switches never write out of order.
    pub(crate) fn remember_project(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if AppState::get(cx).settings.window.active_project_id == id {
            return;
        }
        self.active_project_save.seq = self.active_project_save.seq.wrapping_add(1);
        let seq = self.active_project_save.seq;
        AppState::update(cx, |s| s.set_pending_active_project(seq, id.clone()));
        if self.active_project_save.saving {
            self.active_project_save.queued = Some((seq, id));
            return;
        }
        self.active_project_save.saving = true;
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let mut next = (seq, id);
            loop {
                let (save_seq, save_id) = next;
                let core_save = Arc::clone(&core);
                let result = cx
                    .background_spawn(async move {
                        core_save.update_settings(|s| s.window.active_project_id = save_id)
                    })
                    .await;
                if let Err(e) = result {
                    log::warn!(error:% = e; "could not record the active project: {{error}}");
                }
                let followup = this.update(cx, |this, cx| {
                    if let Some(queued) = this.active_project_save.queued.take() {
                        Some(queued)
                    } else {
                        this.active_project_save.saving = false;
                        AppState::update(cx, |s| s.finish_pending_active_project(save_seq));
                        None
                    }
                });
                match followup {
                    Ok(Some(more)) => next = more,
                    Ok(None) | Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// Opens the project's newest chat, or an empty one in it when it has none.
    pub fn select_project(&mut self, id: &str, cx: &mut Context<Self>) {
        self.remember_project(Some(id.to_string()), cx);
        let first = AppState::get(cx)
            .chats
            .iter()
            .find(|t| {
                t.project_id.as_deref() == Some(id) && t.archived_at.is_none() && t.parent.is_none()
            })
            .map(|t| t.id.clone());
        if let Some(chat) = first {
            self.open_chat(&chat, cx);
        } else {
            // No chat opens to read the project's branch and changes, so they are read here.
            self.new_chat(cx);
            self.load_git(cx);
        }
    }

    /// Shows the chat in the task list, opening its project and folder, and opens it.
    pub(crate) fn reveal_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        self.view = Some(View::Tasks);
        self.sidebar.update(cx, |s, cx| s.expand_to(id, cx));
        self.open_chat(id, cx);
    }

    /// Opens the dialog that picks a folder to add as a project, on the machine picked in the
    /// toolbar.
    pub fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.read(cx).add_project.is_none() {
            let host = AppState::get(cx).settings.window.default_machine.clone();
            self.open_folder_on(host, window, cx);
        }
    }

    /// Opens that dialog on `host`. On this computer (`host` none) the system's own folder
    /// picker opens instead, where a new folder can be made too.
    pub(crate) fn open_folder_on(
        &mut self,
        host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if host.is_none() {
            patchwork_ui::tasks::pick_paths(
                cx,
                gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: true,
                    prompt: Some("Add project".into()),
                },
                |this, paths, cx| this.add_dropped_folders(&paths, cx),
            );
            return;
        }
        if let Some(dialog) = self.dialogs.read(cx).add_project.clone() {
            dialog.update(cx, |d, cx| d.open_machine(host, cx));
            return;
        }
        let return_focus = window.focused(cx);
        let core = Arc::clone(&self.core);
        let dialog = cx.new(|cx| AddProject::new(core, host, window, cx));
        // Whether the dialog holding it is still open, so closing from inside closes it too.
        let kit_open = Rc::new(std::cell::Cell::new(true));
        let (card, closed_by_kit) = (dialog.clone(), Rc::clone(&kit_open));
        window.open_dialog(cx, move |d, _, _| {
            let (card, closed_by_kit) = (card.clone(), Rc::clone(&closed_by_kit));
            d.title(patchwork_ui::dialog_title("Add a project"))
                .w(px(560.))
                .child(card.clone())
                .on_close(move |_, _, cx| {
                    closed_by_kit.set(false);
                    card.update(cx, |_, cx| cx.emit(AddProjectClosed(None)));
                })
        });
        let focus = dialog.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.subscribe_in(
            &dialog,
            window,
            move |this, _, closed: &AddProjectClosed, window, cx| {
                if kit_open.replace(false) {
                    window.close_dialog(cx);
                }
                this.dialogs_mut(cx, |d| d.add_project = None);
                match &return_focus {
                    Some(focus) => window.focus(focus, cx),
                    None => window.focus(&this.focus, cx),
                }
                if let Some(project) = &closed.0 {
                    this.project_added(project, cx);
                }
                cx.notify();
            },
        )
        .detach();
        self.dialogs_mut(cx, |d| d.add_project = Some(dialog));
        cx.notify();
    }

    /// The Devices view, made and hooked up the first time it is shown.
    pub fn devices_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DevicesView> {
        if let Some(view) = &self.devices_view {
            return view.clone();
        }
        let view = cx.new(DevicesView::new);
        // The toolbar's machine button shows what the view learns about each machine.
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&view, window, |this, _, open: &OpenDevice, window, cx| {
            this.open_folder_on(open.0.clone(), window, cx);
        })
        .detach();
        self.devices_view = Some(view.clone());
        view
    }

    /// Adds the folders dropped on the sidebar as projects, off the main thread, and opens the
    /// last one added.
    pub fn add_dropped_folders(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let paths = paths.to_vec();
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                paths
                    .iter()
                    .map(|path| core.add_project(&path.to_string_lossy()))
                    .collect::<Vec<_>>()
            },
            move |this, added, cx| {
                for result in added {
                    match result {
                        Ok(project) => this.project_added(&project, cx),
                        Err(e) => {
                            AppState::set_error(cx, Some(format!("Couldn't add the project. {e}")));
                        }
                    }
                }
                cx.notify();
            },
        );
    }

    fn project_added(&mut self, project: &Project, cx: &mut Context<Self>) {
        // A new project starts closed like the rest of the list; one already there keeps its
        // state.
        self.sidebar
            .update(cx, |s, cx| s.project_added(&project.id, cx));
        AppState::update(cx, AppState::reload_settings);
        self.select_project(&project.id, cx);
    }
}
