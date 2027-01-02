//! What Source Control holds, and reading it: the changed files, the branch and its history.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Entity, SharedString, Window, prelude::*};
use patchwork_client::AppState;
use std::rc::Rc;
use patchwork_client::local::core::worktree::BranchCompare;
use patchwork_client::local::core::source_control::{
    CommitDetail, CommitOptions, GitCommit, GitSyncState, Operation, PullRequest,
};

use patchwork_ui::editor::{InputEvent, TextArea};
use quilt::split::ResizableState;
use crate::source_control::host::{SourceControlEvent, SourceControlHost};
use super::header_menu::Asking;

/// The Graph's height while Changes is open too, and the least either pane is dragged to.
pub(super) const GRAPH_HEIGHT: f32 = 260.;
pub(super) const PANE_MIN: f32 = 88.;
/// How long a finished action's note stays.
const RESULT_FOR: Duration = Duration::from_secs(10);
/// Commits read per page.
const PAGE: usize = 50;

/// What a Source Control refresh should read, and whether the view is currently shown.
#[derive(Debug, Clone, Copy)]
pub struct Refresh {
    /// Whether to also read branch sync and remote state (which may query `gh`).
    pub sync: bool,
    /// Whether commit history or refs may have moved and `git log` should run again.
    pub log: bool,
    /// Whether Source Control is currently visible in the sidebar.
    pub visible: bool,
}

/// What the Commit button and its menu offer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GitAction {
    Commit,
    CommitPush,
    CommitPushPr,
    Pull,
    Push,
    OpenPr,
    ViewPr,
    Sync,
    /// Goes on with the rebase, merge, cherry-pick or revert that stopped, or gives it up.
    Continue,
    Abort,
}

impl GitAction {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Commit => "Commit",
            Self::CommitPush => "Commit & push",
            Self::CommitPushPr => "Commit, push & open pull request",
            Self::Pull => "Pull",
            Self::Push => "Push",
            Self::OpenPr => "Open pull request",
            Self::ViewPr => "View pull request",
            Self::Sync => "Sync",
            Self::Continue => "Continue",
            Self::Abort => "Abort",
        }
    }
}

/// A stopped operation's name as a button says it.
pub(super) fn operation_title(operation: Operation) -> &'static str {
    match operation {
        Operation::Rebase => "Rebase",
        Operation::Merge => "Merge",
        Operation::CherryPick => "Cherry-pick",
        Operation::Revert => "Revert",
    }
}

/// The big button's action and label (None leaves it disabled), and the menu's actions.
pub(super) fn git_actions(
    state: Option<&GitSyncState>,
    has_changes: bool,
) -> ((Option<GitAction>, String), Vec<GitAction>) {
    let commit = || "Commit".to_string();
    // A stopped operation is finished or given up before anything else; a rebase has no branch
    // checked out meanwhile.
    if let Some(operation) = state.and_then(|s| s.operation) {
        let mut menu = Vec::new();
        if has_changes {
            menu.push(GitAction::Commit);
        }
        menu.push(GitAction::Abort);
        let label = format!("Continue {}", operation_title(operation));
        return ((Some(GitAction::Continue), label), menu);
    }
    let Some(state) = state.filter(|s| s.branch.is_some()) else {
        return (
            (has_changes.then_some(GitAction::Commit), commit()),
            Vec::new(),
        );
    };
    let on_default = state.branch == state.default_branch;
    let pr = state.pull_request.as_ref();
    // A merged branch has nothing to open a pull request for, or to publish again.
    let can_pr = state.has_remote
        && !on_default
        && !state.merged
        && state.default_branch.is_some()
        && pr.is_none();
    let can_push = state.has_remote
        && if state.has_upstream {
            state.ahead > 0
        } else {
            !state.merged
        };
    // Git pulls onto uncommitted changes unless the pull would overwrite one of them.
    let can_pull = state.has_upstream && state.behind > 0;
    let can_sync = can_pull && state.ahead > 0;
    let mut menu = Vec::new();
    if has_changes {
        menu.push(GitAction::Commit);
        if state.has_remote {
            menu.push(GitAction::CommitPush);
        }
        if can_pr {
            menu.push(GitAction::CommitPushPr);
        }
    }
    if can_pull {
        menu.push(GitAction::Pull);
    }
    if can_push {
        menu.push(GitAction::Push);
    }
    if can_sync {
        menu.push(GitAction::Sync);
    }
    if can_pr && state.has_upstream && !has_changes {
        menu.push(GitAction::OpenPr);
    }
    if pr.is_some() {
        menu.push(GitAction::ViewPr);
    }
    let primary = if has_changes {
        (Some(GitAction::Commit), commit())
    } else if can_sync {
        let label = format!("Sync ↓{} ↑{}", state.behind, state.ahead);
        (Some(GitAction::Sync), label)
    } else if can_pull {
        // A push would be refused until the upstream's commits are in.
        (Some(GitAction::Pull), format!("Pull ↓{}", state.behind))
    } else if can_push && !state.has_upstream {
        (Some(GitAction::Push), "Publish branch".into())
    } else if can_push {
        (Some(GitAction::Push), format!("Push ↑{}", state.ahead))
    } else if can_pr && state.has_upstream {
        (Some(GitAction::OpenPr), "Open pull request".into())
    } else if let Some(pr) = pr {
        (
            Some(GitAction::ViewPr),
            format!("View pull request #{}", pr.number),
        )
    } else {
        (None, commit())
    };
    (primary, menu)
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate piece of view state"
)]
/// Source Control: the commit box, the changed files and the commit graph of the open project.
pub struct ChangesView {
    pub(super) host: Rc<dyn SourceControlHost>,
    pub(super) project_id: Option<String>,
    /// The folder shown: the open task's worktree, or the project's folder.
    pub(super) root: Option<String>,
    pub(super) sync: Option<GitSyncState>,
    pub commits: Vec<GitCommit>,
    /// Incremented whenever `commits` changes so cached graph rows rebuild once per load/append.
    pub(super) commits_rev: u64,
    /// Virtualized commit history list, keeping measured row heights across scrolls and detail toggles.
    pub(super) graph_list: patchwork_ui::MeasuredList,
    /// Cached theme-independent graph layout rows, keyed by `(commits_rev, searching)`.
    pub(super) graph_rows: Vec<super::commit_graph::GraphRow>,
    pub(super) graph_cache_key: Option<(u64, bool)>,
    pub(super) log_search: Entity<TextArea>,
    log_seq: u64,
    pages: usize,
    pub more: bool,
    pub log_error: Option<String>,
    /// Whether the history of the folder shown has been read once, so an empty one means no
    /// commits rather than none read yet.
    pub(super) log_loaded: bool,
    /// Whether a full `load_log` refresh is currently in flight.
    log_in_flight: bool,
    /// Whether an incremental `load_more` page fetch is currently in flight.
    loading_more: bool,
    pub(super) changes_open: bool,
    pub(super) graph_open: bool,
    /// The sizes of Changes and Graph while both are open, which the divider between them drags.
    pub(super) split: Entity<ResizableState>,
    pub(super) message: Entity<TextArea>,
    /// Text the message takes on its next draw, set where no window is at hand.
    pub(super) message_next: Option<String>,
    /// The hint drawn over the empty message, wrapped to the box (the kit's placeholder keeps to one line).
    pub(super) message_hint: SharedString,
    /// Unsent commit messages by folder.
    pub(super) drafts: HashMap<String, String>,
    pub(super) busy: Option<String>,
    pub(super) result: Option<(String, Option<PullRequest>)>,
    /// Counts results, so an old one's timer leaves a newer one alone.
    result_seq: usize,
    pub(super) error: Option<String>,
    pub(super) resolving: bool,
    pub(super) pr_busy: bool,
    pub(super) pr_error: Option<String>,
    pub undo_error: Option<String>,
    pub(super) reviewed: HashSet<String>,
    /// The reply files that no longer exist.
    pub(super) missing: HashSet<String>,
    /// The menu that is open, by its key: the repository's, or a commit's actions or undo.
    pub(super) menu_open: Option<String>,
    /// The commit row currently under the pointer, so its trailing ref swaps for row actions.
    pub(super) hovered_commit: Option<String>,
    /// The changed files, as the list that draws the ones in view, the entries it draws, and
    /// what their heights last depended on.
    /// The changes, with every entry's height on record for the scrollbar.
    pub(super) list: patchwork_ui::MeasuredList,
    pub(super) entries: std::rc::Rc<Vec<super::file_list::Entry>>,
    pub(super) list_shape: u64,
    /// What the entries are drawn with: whether the chat may act unasked, so rows need no
    /// buttons, and whether there is anything to commit.
    pub(super) full_access: bool,
    pub(super) has_changes: bool,
    /// The name or message a repository action waits for.
    pub(super) asking: Option<Asking>,
    /// The message git prepared that was last put in the box, so it is put there once.
    prefilled: Option<String>,
    /// The commit whose message and files show under its row, once they are read.
    pub(super) detail: Option<(String, Option<Result<CommitDetail, String>>)>,
    /// The open task's worktree against the branch it goes back into, and whether its files
    /// show.
    pub(super) compare: Option<BranchCompare>,
    pub(super) compare_open: bool,
    /// Background loads deferred while Source Control is hidden, flushed on its next render.
    pending_sync: bool,
    pending_log: bool,
    pending_compare: bool,
    pending_missing: bool,
    /// Set by explicit Refresh / mutating actions so the next remote sync bypasses the PR cache.
    force_pr_refresh: bool,
}

impl std::fmt::Debug for ChangesView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangesView")
            .field("project_id", &self.project_id)
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl ChangesView {
    /// What the commit message holds, or the text it takes on its next draw.
    pub(super) fn message_text(&self, cx: &App) -> String {
        self.message_next
            .clone()
            .unwrap_or_else(|| self.message.read(cx).value().to_string())
    }

    /// Gives the commit message the text set since its last draw.
    pub(super) fn sync_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.message_next.take() {
            self.message
                .update(cx, |m, cx| m.set_value(text, window, cx));
        }
    }

    /// The view, reading the window it is drawn in through `host`.
    pub fn new(host: Rc<dyn SourceControlHost>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let log_search =
            cx.new(|cx| TextArea::input(cx).placeholder("Search commits or author:name"));
        cx.subscribe(&log_search, |this, _, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            this.pages = 1;
            this.reset_commits();
            this.log_error = None;
            this.log_loaded = false;
            this.log_in_flight = false;
            this.loading_more = false;
            this.log_seq += 1;
            let seq = this.log_seq;
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if seq == this.log_seq {
                        this.load_log(cx);
                    }
                });
            })
            .detach();
        })
        .detach();
        let message = cx.new(|cx| TextArea::multi_line(cx).auto_grow(3, 10));
        cx.subscribe(&message, |this, area, event: &InputEvent, cx| match event {
            // Enter makes a new line; Ctrl+Enter commits.
            InputEvent::PressEnter {
                secondary: true, ..
            } => {
                if this.has_changes(cx) && this.busy.is_none() {
                    this.run(GitAction::Commit, None, CommitOptions::default(), cx);
                }
            }
            InputEvent::Change => {
                if let Some(id) = &this.root {
                    this.drafts
                        .insert(id.clone(), area.read(cx).value().to_string());
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {}
        })
        .detach();
        Self {
            host,
            project_id: None,
            root: None,
            sync: None,
            commits: Vec::new(),
            commits_rev: 0,
            graph_list: patchwork_ui::MeasuredList::new(gpui::px(200.)),
            graph_rows: Vec::new(),
            graph_cache_key: None,
            log_seq: 0,
            log_search,
            pages: 1,
            more: false,
            log_error: None,
            log_loaded: false,
            log_in_flight: false,
            loading_more: false,
            changes_open: true,
            graph_open: true,
            split: cx.new(|_| ResizableState::default()),
            message,
            message_next: None,
            message_hint: "Message (Ctrl+Enter to commit)".into(),
            drafts: HashMap::new(),
            busy: None,
            result: None,
            result_seq: 0,
            error: None,
            resolving: false,
            pr_busy: false,
            pr_error: None,
            undo_error: None,
            reviewed: HashSet::new(),
            missing: HashSet::new(),
            menu_open: None,
            hovered_commit: None,
            list: patchwork_ui::MeasuredList::new(gpui::px(200.)),
            entries: std::rc::Rc::new(Vec::new()),
            list_shape: 0,
            full_access: false,
            has_changes: false,
            asking: None,
            prefilled: None,
            detail: None,
            compare: None,
            compare_open: false,
            pending_sync: false,
            pending_log: false,
            pending_compare: false,
            pending_missing: false,
            force_pr_refresh: false,
        }
    }

    pub(super) fn core(&self, cx: &Context<Self>) -> Arc<patchwork_client::local::core::Core> {
        Arc::clone(AppState::get(cx).core())
    }

    fn has_changes(&self, cx: &Context<Self>) -> bool {
        !self.host.changes(cx).is_empty()
    }

    pub(crate) fn invalidate_reviews(&mut self, paths: &[String], cx: &mut Context<Self>) {
        let count = self.reviewed.len();
        if count == 0 {
            return;
        }
        if paths.is_empty() {
            self.reviewed.clear();
        }
        for path in paths {
            if path == ".git/HEAD" || path.starts_with(".git/refs/heads/") {
                self.reviewed.clear();
                break;
            }
            if path == ".git/index" {
                for file in self.host.changes(cx).iter().filter(|file| file.staged) {
                    self.reviewed.remove(&file.path);
                }
            }
            self.reviewed.remove(path);
        }
        if self.reviewed.len() != count {
            cx.notify();
        }
    }

    fn clear_pending(&mut self) {
        self.pending_sync = false;
        self.pending_log = false;
        self.pending_compare = false;
        self.pending_missing = false;
    }

    pub(super) fn reset_commits(&mut self) {
        let old_count = self.commits.len() + usize::from(self.more);
        self.commits.clear();
        self.more = false;
        self.hovered_commit = None;
        self.commits_rev = self.commits_rev.wrapping_add(1);
        self.graph_rows.clear();
        self.graph_cache_key = None;
        if old_count > 0 {
            self.graph_list.splice(0..old_count, 0);
        }
    }

    pub(super) fn replace_commits(&mut self, commits: Vec<GitCommit>, more: bool) {
        let old_count = self.commits.len() + usize::from(self.more);
        self.commits = commits;
        self.more = more;
        self.commits_rev = self.commits_rev.wrapping_add(1);
        self.graph_cache_key = None;
        let new_count = self.commits.len() + usize::from(self.more);
        if new_count > old_count {
            self.graph_list
                .splice(old_count..old_count, new_count - old_count);
        } else if new_count < old_count {
            self.graph_list.splice(new_count..old_count, 0);
        }
        self.graph_list.remeasure();
    }

    pub(super) fn append_commits(&mut self, list: Vec<GitCommit>, more: bool) {
        let old_commits = self.commits.len();
        let old_count = old_commits + usize::from(self.more);
        let seen: HashSet<String> = self.commits.iter().map(|c| c.hash.clone()).collect();
        self.commits
            .extend(list.into_iter().filter(|c| !seen.contains(&c.hash)));
        self.more = more;
        self.commits_rev = self.commits_rev.wrapping_add(1);
        self.graph_cache_key = None;
        let new_count = self.commits.len() + usize::from(self.more);
        self.graph_list
            .splice(old_commits..old_count, new_count - old_commits);
    }

    /// Starts any background git loads deferred while Source Control was hidden.
    pub(super) fn flush_pending(&mut self, cx: &mut Context<Self>) {
        if self.project_id.is_none() {
            self.clear_pending();
            return;
        }
        if std::mem::take(&mut self.pending_sync) {
            self.load_sync(cx);
        }
        if std::mem::take(&mut self.pending_log) {
            self.load_log(cx);
        }
        if std::mem::take(&mut self.pending_compare) {
            self.load_compare(cx);
        }
        if std::mem::take(&mut self.pending_missing) {
            self.load_missing(cx);
        }
    }

    /// Reads git's state again for `project`, shown at `root`: history when refs or history may
    /// have moved, and where the branch stands (which asks `gh` over the network) when `sync` is
    /// set or the folder changed. While Source Control is hidden, the background loads wait until
    /// it renders again.
    pub fn refresh(
        &mut self,
        project: Option<String>,
        root: Option<String>,
        refresh: Refresh,
        cx: &mut Context<Self>,
    ) {
        let switched = root != self.root;
        if !switched && !self.reviewed.is_empty() {
            let current: HashSet<_> = self
                .host
                .changes(cx)
                .iter()
                .map(|file| file.path.as_str())
                .collect();
            self.reviewed.retain(|path| current.contains(path.as_str()));
        }
        if switched {
            self.reviewed.clear();
            self.pages = 1;
            self.log_seq += 1;
            self.sync = None;
            self.reset_commits();
            self.log_error = None;
            self.log_loaded = false;
            self.log_in_flight = false;
            self.loading_more = false;
            self.error = None;
            self.result = None;
            self.busy = None;
            self.pr_error = None;
            self.missing.clear();
            self.asking = None;
            self.prefilled = None;
            self.detail = None;
            self.compare = None;
            self.force_pr_refresh = false;
            let draft = root
                .as_ref()
                .and_then(|r| self.drafts.get(r).cloned())
                .unwrap_or_default();
            self.message_next = Some(draft);
            self.root = root;
        }
        self.project_id = project;
        if self.project_id.is_none() {
            self.clear_pending();
            return cx.notify();
        }
        self.pending_sync |= refresh.sync || switched;
        self.pending_log |= switched || !self.log_loaded || refresh.log;
        self.pending_compare = true;
        self.pending_missing = true;
        if !refresh.visible {
            return;
        }
        // The workspace calls this while it is being updated, so the loads, which read it, wait
        // for that to end.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                this.flush_pending(cx);
            });
        })
        .detach();
    }

    pub(super) fn load_sync(&mut self, cx: &mut Context<Self>) {
        // A folder just opened shows where its branch stands before the remote is asked.
        self.read_sync(self.sync.is_some(), cx);
    }

    /// Reads where the branch stands, after fetching its remote when `fetch` is set.
    fn read_sync(&mut self, fetch: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let force_pr = fetch && std::mem::take(&mut self.force_pr_refresh);
        let task = cx.background_spawn(async move {
            if fetch {
                let _ = patchwork_client::local::core::source_control::fetch_remote(&root);
            }
            let state = patchwork_client::local::core::source_control::git_sync_state_with(
                &root, fetch, force_pr,
            );
            (root, state)
        });
        cx.spawn(async move |this, cx| {
            let (root, mut state) = task.await;
            this.update(cx, |this, cx| {
                if Some(&root) != this.root.as_ref() {
                    return;
                }
                if !fetch
                    && let Some(prev) = this.sync.as_ref()
                    && prev.branch == state.branch
                {
                    state.pull_request.clone_from(&prev.pull_request);
                }
                let has_remote = state.has_remote;
                let needs_pr = state.has_upstream
                    && state.branch.is_some()
                    && state.default_branch.as_deref() != state.branch.as_deref()
                    && !state.merged;
                this.apply_sync_state(state, cx);
                if !fetch {
                    if has_remote {
                        this.follow_up_sync(needs_pr, cx);
                    } else {
                        this.force_pr_refresh = false;
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Follow-up remote fetch after an initial local `read_sync(false)`. Skips the redundant
    /// second `git_sync_state_with` pass when the fetch was throttled/skipped and no PR lookup is
    /// needed.
    fn follow_up_sync(&mut self, needs_pr: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let force_pr = std::mem::take(&mut self.force_pr_refresh);
        let task = cx.background_spawn(async move {
            let did_fetch = patchwork_client::local::core::source_control::fetch_remote(&root);
            let state = (did_fetch || needs_pr).then(|| {
                patchwork_client::local::core::source_control::git_sync_state_with(
                    &root, true, force_pr,
                )
            });
            (root, state)
        });
        cx.spawn(async move |this, cx| {
            let (root, state) = task.await;
            let Some(state) = state else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if Some(&root) != this.root.as_ref() {
                    return;
                }
                this.apply_sync_state(state, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_sync_state(
        &mut self,
        state: patchwork_client::local::core::source_control::GitSyncState,
        cx: &mut Context<Self>,
    ) {
        let branch = state.branch.clone();
        // A merge or a revert leaves its message ready; it is offered once.
        let prepared = state.prepared_message.clone();
        if prepared != self.prefilled {
            if let Some(text) = prepared.as_deref()
                && self.message_text(cx).trim().is_empty()
            {
                self.message_next = Some(text.to_owned());
            }
            self.prefilled = prepared;
        }
        self.sync = Some(state);
        self.message_hint = match branch {
            Some(b) => format!("Message (Ctrl+Enter to commit on \"{b}\")"),
            None => "Message (Ctrl+Enter to commit)".into(),
        }
        .into();
    }

    pub(super) fn load_log(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(root)) = (self.project_id.clone(), self.root.clone()) else {
            // Nothing to read, so nothing is on its way.
            self.log_loaded = true;
            self.log_in_flight = false;
            self.loading_more = false;
            return;
        };
        let core = self.core(cx);
        self.log_seq += 1;
        let seq = self.log_seq;
        self.log_in_flight = true;
        self.loading_more = false;
        let query = self.log_search.read(cx).value().trim().to_owned();
        let limit = PAGE * self.pages;
        let chat = self.chat_id(cx);
        let task = cx.background_spawn(async move {
            let log = core.search_git_log(&id, chat.as_deref(), 0, limit, &query);
            (root, log)
        });
        cx.spawn(async move |this, cx| {
            let (root, log) = task.await;
            this.update(cx, |this, cx| {
                // Another folder, or a longer page, was asked for since.
                if Some(&root) != this.root.as_ref() || seq != this.log_seq {
                    return;
                }
                this.log_in_flight = false;
                match log {
                    Ok(list) => {
                        let more = list.len() == limit;
                        this.replace_commits(list, more);
                        this.log_error = None;
                    }
                    Err(e) => this.log_error = Some(e.to_string()),
                }
                this.log_loaded = true;
                cx.notify();
            })
        })
        .detach();
    }

    /// Reads what the open task's worktree changed since its branch left the project's branch,
    /// when Source Control shows that worktree.
    fn load_compare(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let core = self.core(cx);
        let Some(chat) = self.chat_id(cx) else {
            self.compare = None;
            return;
        };
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.branch_compare(&chat),
            move |this, compare, cx| {
                // Another folder was opened since.
                if this.root.as_ref() != Some(&root) {
                    return;
                }
                this.compare = match compare {
                    Ok(compare) => compare.filter(|c| c.root == root),
                    Err(e) => {
                        log::warn!(error:% = e; "could not compare the task's branch: {{error}}");
                        None
                    }
                };
                cx.notify();
            },
        );
    }

    /// Which of the focused reply's files are gone from the folder its task works in
    /// (`useMissingFiles`).
    fn load_missing(&mut self, cx: &mut Context<Self>) {
        let core = self.core(cx);
        let files = self.host.reply_files(cx);
        let focus = self.host.change_focus(cx);
        let Some((chat, _)) = focus.clone() else {
            self.missing.clear();
            return;
        };
        if files.is_empty() {
            self.missing.clear();
            return;
        }
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                let root = core.chat_root(&chat)?;
                Ok::<_, patchwork_client::local::core::Error>(
                    patchwork_client::local::core::projects::missing_files(&root, &files),
                )
            },
            move |this, missing, cx| {
                // Another reply may have been focused since.
                let current = this.host.change_focus(cx);
                if current != focus {
                    return;
                }
                match missing {
                    Ok(missing) => this.missing = missing.into_iter().collect(),
                    Err(e) => {
                        log::warn!(error:% = e; "could not tell which files are gone: {{error}}");
                        this.missing.clear();
                    }
                }
                cx.notify();
            },
        );
    }

    pub fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading_more || self.log_in_flight || !self.more {
            return;
        }
        let (Some(id), Some(root)) = (self.project_id.clone(), self.root.clone()) else {
            return;
        };
        let core = self.core(cx);
        let seq = self.log_seq;
        let skip = self.commits.len();
        let query = self.log_search.read(cx).value().trim().to_owned();
        let chat = self.chat_id(cx);
        self.loading_more = true;
        let task = cx.background_spawn(async move {
            let log = core.search_git_log(&id, chat.as_deref(), skip, PAGE, &query);
            (root, log)
        });
        cx.spawn(async move |this, cx| {
            let (root, log) = task.await;
            this.update(cx, |this, cx| {
                if Some(&root) != this.root.as_ref() || seq != this.log_seq {
                    return;
                }
                this.loading_more = false;
                match log {
                    Ok(list) => {
                        let more = list.len() == PAGE;
                        this.pages += 1;
                        this.append_commits(list, more);
                        this.log_error = None;
                    }
                    Err(e) => this.log_error = Some(e.to_string()),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Reads the changes and the branch again, as the header's Refresh does.
    pub(super) fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.force_pr_refresh = true;
        cx.emit(SourceControlEvent::LoadGit);
    }

    pub(super) fn set_result(
        &mut self,
        result: Option<(String, Option<PullRequest>)>,
        cx: &mut Context<Self>,
    ) {
        self.result = result;
        self.result_seq += 1;
        let seq = self.result_seq;
        patchwork_ui::tasks::after(cx, RESULT_FOR, move |this, cx| {
            if this.result_seq == seq {
                this.result = None;
                cx.notify();
            }
        });
    }
}
