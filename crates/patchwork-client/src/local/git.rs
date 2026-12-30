//! Where the open project's git stands: its branch, its root, the files changed in it, and the
//! files each reply in the open chat changed.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use gpui::{App, AppContext as _, Context, Entity, Global};
use patchwork_services::core::orchestration::changes::turn_files::TurnFile;
use patchwork_services::core::projects::FileMedia;
use patchwork_services::core::source_control::FileChange;

/// Most per-path invalidation stamps kept before falling back to a full invalidation.
const MAX_PATH_GENERATIONS: usize = 4096;

/// The state of a reply's files, loaded once for the whole reply. While the files change, as they
/// do all through a turn, the last state shows until the next one loads.
#[derive(Debug, Default)]
pub struct ReplyFiles {
    /// What the reply's turn did to each file; `None` until loaded, and for replies without
    /// snapshots.
    pub turn_files: Option<Vec<TurnFile>>,
    /// The files that no longer exist in the project.
    pub missing: HashSet<String>,
    /// How each file is shown; `None` until loaded.
    pub media: Option<Vec<FileMedia>>,
    /// The paths and the git state it was loaded for, so a change to either loads it again.
    pub loaded_for: (Vec<String>, u64),
    /// Whether a load is under way.
    pub loading: bool,
}

/// The open project's git: what Source Control, the bars and the replies' file lists show.
#[derive(Debug, Default)]
pub struct GitModel {
    /// The branch checked out in the open project's folder, or in the open chat's worktree.
    pub branch: Option<String>,
    /// The `HEAD` commit OID from the last `git status --porcelain=v2 --branch` read.
    pub head_oid: Option<String>,
    /// The upstream ahead/behind summary (`# branch.ab`) from the last git status read.
    pub branch_ab: Option<String>,
    /// The root of the git repository the project is in, when it is in one.
    pub git_root: Option<String>,
    /// Whether `git_root` has completed at least one successful status read.
    pub git_loaded: bool,
    /// Counts each read of git, so a read that finishes after a later one started is dropped.
    pub git_seq: u64,
    /// The files changed in the project.
    pub changes: Vec<FileChange>,
    /// The reply whose "Show changes" was clicked, as its chat and message ids: its files lead
    /// the Changes view.
    pub change_focus: Option<(String, String)>,
    /// Counts each change to the project's files, so the replies' files load again after one.
    pub changes_generation: u64,
    /// The latest generation that invalidated every reply (branch switch, ref move, project switch,
    /// or watcher overflow).
    pub full_invalidation_generation: u64,
    /// The latest generation that invalidated each individual path.
    pub path_generations: HashMap<String, u64>,
    /// When the most recent file-watcher burst landed, used to debounce reply refreshes.
    pub last_burst_at: Option<Instant>,
    /// The `changes_generation` for which a burst-debounce timer is already scheduled.
    pub reply_files_debounce_gen: Option<u64>,
    /// Whether a scrolled-into-view reply already queued a deferred file load.
    pub reply_files_scroll_queued: bool,
    /// The files of each reply in the open chat, by message id.
    pub reply_files: HashMap<String, ReplyFiles>,
}

/// The app's one [`GitModel`].
struct GitGlobal(Entity<GitModel>);

impl Global for GitGlobal {}

impl GitModel {
    /// Makes the app's git model; call once at startup, before any window opens.
    pub(crate) fn init(cx: &mut App) {
        let model = cx.new(|_| Self::default());
        cx.set_global(GitGlobal(model));
    }

    /// The app's git model, to observe.
    #[must_use]
    pub fn entity(cx: &App) -> Entity<Self> {
        cx.global::<GitGlobal>().0.clone()
    }

    /// The app's git model, to read.
    #[must_use]
    pub fn read(cx: &App) -> &Self {
        cx.global::<GitGlobal>().0.read(cx)
    }

    /// Changes the app's git model with `f` and tells its observers.
    pub fn update<R>(cx: &mut App, f: impl FnOnce(&mut Self, &mut Context<Self>) -> R) -> R {
        Self::entity(cx).update(cx, |model, cx| {
            let r = f(model, cx);
            cx.notify();
            r
        })
    }

    /// Marks every cached reply stale immediately (for project switches, worktree switches, or
    /// full git reloads).
    pub fn invalidate_all(&mut self) {
        self.changes_generation += 1;
        self.full_invalidation_generation = self.changes_generation;
        self.path_generations.clear();
        self.last_burst_at = None;
    }

    /// Marks either every reply (`full`) or only replies mentioning `paths` stale after a watcher
    /// burst, recording the burst time so repeated saves debounce cleanly.
    pub fn invalidate_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>, full: bool) {
        self.invalidate_paths_inner(paths, full, Some(Instant::now()));
    }

    /// Marks only replies mentioning `paths` stale immediately, without starting the watcher
    /// burst debounce timer (used by turn-end and window-activation status refreshes).
    pub fn invalidate_paths_now<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) {
        self.invalidate_paths_inner(paths, false, None);
    }

    fn invalidate_paths_inner<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a str>,
        full: bool,
        burst_at: Option<Instant>,
    ) {
        self.changes_generation += 1;
        let generation = self.changes_generation;
        self.last_burst_at = burst_at;
        if full {
            self.full_invalidation_generation = generation;
            self.path_generations.clear();
            return;
        }
        for path in paths {
            self.path_generations.insert(path.to_string(), generation);
            if self.path_generations.len() > MAX_PATH_GENERATIONS {
                self.full_invalidation_generation = generation;
                self.path_generations.clear();
                return;
            }
        }
    }

    /// Whether a previously loaded `ReplyFiles` entry must be refreshed for `files`.
    #[must_use]
    pub fn reply_is_stale(&self, files: &[String], loaded: &ReplyFiles) -> bool {
        if loaded.loading {
            return false;
        }
        let (loaded_paths, loaded_gen) = &loaded.loaded_for;
        if loaded_paths != files {
            return true;
        }
        if *loaded_gen < self.full_invalidation_generation {
            return true;
        }
        files.iter().any(|path| {
            self.path_generations
                .get(path)
                .is_some_and(|&path_gen| path_gen > *loaded_gen)
        })
    }

    /// Whether a reply scrolled into view needs a load now (not already loading or waiting on an
    /// active debounce timer for the current generation).
    #[must_use]
    pub fn reply_needs_scroll_load(&self, message_id: &str, files: &[String]) -> bool {
        if files.is_empty() {
            return false;
        }
        match self.reply_files.get(message_id) {
            None => true,
            Some(loaded) => {
                if !self.reply_is_stale(files, loaded) {
                    return false;
                }
                let waiting_debounce = loaded.loaded_for.0 == files
                    && self.reply_files_debounce_gen == Some(self.changes_generation);
                !waiting_debounce
            }
        }
    }
}
