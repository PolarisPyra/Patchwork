//! A task's worktree as stored, and what the app reads of it: the folder a task works in, the
//! worktree's branch and its state against the project.

use serde::{Deserialize, Serialize};
use crate::core::chats::NOT_FOUND;
use crate::core::source_control::{self, FileChange};
use crate::core::{Core, Error};
use super::home::is_home;
use super::create::build_dir;
use super::git::{NOT_OURS, git, top_and_common};
use super::landed::unshipped_with_base;

/// A task's worktree, as stored under its `app_state` key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    /// The folder the task works in: the worktree's copy of the project's folder.
    pub root: String,
    /// The worktree's top folder, the one removing it removes.
    pub top: String,
    /// The branch the worktree is on.
    pub branch: String,
    /// The branch the project was on when the worktree was made, which merging goes back into.
    /// None for a worktree made from a detached HEAD, or stored before this was kept.
    #[serde(default)]
    pub base: Option<String>,
    /// Whether a cleanup rule removed its folder and kept its branch: the task's next turn makes
    /// it again there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parked: bool,
}

/// What a task's worktree holds that its project doesn't have yet.
#[derive(Debug, Clone)]
pub struct WorktreeState {
    pub worktree: Worktree,
    /// Files changed in the worktree and not committed there yet.
    pub changes: Vec<FileChange>,
    /// Commits on the worktree's branch that neither the project's branch nor the remote's
    /// default branch has.
    pub commits: usize,
    /// Commits on the project's branch that the worktree's branch doesn't have yet.
    pub behind: usize,
    /// What the worktree is on instead of its branch, such as a branch the agent switched to.
    /// Merging and discarding wait until it is switched back.
    pub off_branch: Option<String>,
    /// The branch that already has every file the worktree changed, as the worktree has it, while
    /// the worktree has no commits of its own: cleaning it up loses nothing.
    pub landed_on: Option<String>,
    /// The titles of the other tasks working in the same worktree, forks that share it, whose
    /// work discarding throws away too.
    pub shared_with: Vec<String>,
}

/// A task's worktree against the branch it goes back into, for Source Control to show.
#[derive(Debug, Clone)]
pub struct BranchCompare {
    /// The folder compared: the worktree's copy of the project's folder.
    pub root: String,
    /// The branch it goes back into, as the project has it checked out.
    pub base: String,
    /// The commit the worktree's branch left that branch at, which its diffs start from.
    pub since: String,
    /// The commits the worktree's branch made since.
    pub commits: usize,
    /// The files that differ from that commit, committed or not, named from `root`.
    pub files: Vec<FileChange>,
}

/// What a task's worktree needs from the user, as the sidebar marks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeMark {
    /// It has changes or commits the project doesn't have yet.
    Unmerged,
    /// It is on another branch than its own, so it can't be merged until it is switched back.
    OffBranch,
    /// It has nothing the project doesn't have.
    Clean,
}

/// The `app_state` key of why a task's worktree could not be made.
pub(super) fn failed_key(chat_id: &str) -> String {
    format!("worktree-failed:{chat_id}")
}

/// The `app_state` key a task's worktree is stored under.
pub(in crate::core::worktree) fn key(chat_id: &str) -> String {
    format!("worktree:{chat_id}")
}

/// The `app_state` key that gives a fork's first turn the worktree note, although it carries
/// on its source's session.
pub(super) fn brief_key(chat_id: &str) -> String {
    format!("worktree-brief:{chat_id}")
}

impl Core {
    pub fn has_worktree_record(&self, chat_id: &str) -> bool {
        self.worktree_record(chat_id).is_some()
    }

    /// The worktree task `chat_id` works in, while it is one Patchwork made and its folder is
    /// there.
    #[must_use]
    pub fn chat_worktree(&self, chat_id: &str) -> Option<Worktree> {
        let stored = self.worktree_record(chat_id)?;
        (!stored.parked && self.owns(&stored)).then_some(stored)
    }

    /// Task `chat_id`'s worktree as stored, whether or not its folder is there.
    pub(super) fn worktree_record(&self, chat_id: &str) -> Option<Worktree> {
        serde_json::from_str(&self.store.state(&key(chat_id))?).ok()
    }

    /// Why task `chat_id` has no worktree: the error making it gave.
    #[must_use]
    pub fn worktree_failure(&self, chat_id: &str) -> Option<String> {
        self.store.state(&failed_key(chat_id))
    }

    /// Whether `worktree` is in a worktrees folder of Patchwork's, a project's or the one in the
    /// app's data folder, and its root inside it, so a value changed in the database can't point
    /// a removal or a reset somewhere else.
    pub(super) fn owns(&self, worktree: &Worktree) -> bool {
        let Ok(top) = crate::core::system::files::paths::canonicalize(&worktree.top) else {
            return false;
        };
        let root_inside = crate::core::system::files::paths::canonicalize(&worktree.root)
            .is_ok_and(|r| r.starts_with(&top));
        top.parent()
            .is_some_and(|dir| is_home(dir) || self.is_old_home(dir))
            && root_inside
            && worktree.branch.starts_with("patchwork/")
            && !worktree.branch.contains("..")
    }

    /// Whether the project's tasks edit its own folder rather than a worktree each: worktrees
    /// are turned off, everywhere or for this project.
    #[must_use]
    pub fn edits_in_place(&self, project_id: &str) -> bool {
        let settings = self.store.settings();
        !settings.uses_worktree(project_id)
    }

    /// Sets whether the project's new tasks edit its own folder rather than a worktree each, as
    /// [`Settings::set_edit_in_place`](crate::core::settings::Settings::set_edit_in_place) does.
    /// Tasks that already have a worktree keep it.
    ///
    /// # Errors
    ///
    /// Returns an error when the settings cannot be saved.
    pub fn set_edits_in_place(&self, project_id: &str, in_place: bool) -> Result<(), Error> {
        self.update_settings(|s| s.set_edit_in_place(project_id, in_place))
    }

    /// Whether `path` is a worktree Patchwork made as a project of its own, which needs no
    /// second worktree.
    pub(super) fn is_worktree_project(&self, path: &str) -> bool {
        crate::core::system::files::paths::canonicalize(path)
            .is_ok_and(|path| self.worktree_top_of(&path).is_some())
    }

    /// The folder task `chat_id` works in: its worktree, its project's folder, or its chat's
    /// own folder.
    ///
    /// # Errors
    ///
    /// Returns an error when the task or its project is unknown, and when the task has a
    /// worktree that isn't there now: its work is on its branch, so the project's own folder
    /// doesn't stand in for it, where restoring a checkpoint or discarding a file would change
    /// the user's checkout.
    pub fn chat_root(&self, chat_id: &str) -> Result<String, Error> {
        // Only the parent and the project are needed, which a light chat has too.
        let (parent, project_id) = self
            .store
            .with_chat_as_held(chat_id, |c| {
                (
                    c.parent.as_ref().map(|p| p.chat_id.clone()),
                    c.project_id.clone(),
                )
            })
            .ok_or(NOT_FOUND)?;
        let owner = parent.as_deref().unwrap_or(chat_id);
        if let Some(record) = self.worktree_record(owner) {
            return if record.parked {
                Err(
                    "This task's worktree was cleaned up; send it a message to make it again"
                        .into(),
                )
            } else if self.owns(&record) {
                Ok(record.root)
            } else {
                Err(NOT_OURS.into())
            };
        }
        match &project_id {
            Some(project) => self.project_root(project),
            None => Ok(self.chat_dir(chat_id).to_string_lossy().into_owned()),
        }
    }

    /// The variables the commands run in folder `root` get when it is in a task's worktree of a
    /// Rust project: a Cargo build folder of the worktree's own, outside it, which goes when the
    /// worktree does. None when the user or the project set their own.
    pub(crate) fn worktree_env(&self, root: &str) -> Vec<(&'static str, String)> {
        let Some(top) = crate::core::system::files::paths::canonicalize(root)
            .ok()
            .and_then(|root| self.worktree_top_of(&root))
        else {
            return Vec::new();
        };
        let own = crate::core::system::login_var("CARGO_TARGET_DIR").is_some()
            || ["config.toml", "config"].iter().any(|name| {
                std::fs::read_to_string(top.join(".cargo").join(name))
                    .is_ok_and(|text| text.contains("target-dir"))
            });
        if own || !top.join("Cargo.toml").is_file() {
            return Vec::new();
        }
        build_dir(&top).map_or_else(Vec::new, |target| {
            vec![("CARGO_TARGET_DIR", target.to_string_lossy().into_owned())]
        })
    }

    /// What task `chat_id`'s worktree holds that its project doesn't have yet. None for a task
    /// without one.
    ///
    /// # Errors
    ///
    /// Returns an error when git can't read the worktree or the project.
    pub fn worktree_state(&self, chat_id: &str) -> Result<Option<WorktreeState>, Error> {
        let Some(worktree) = self.chat_worktree(chat_id) else {
            return Ok(None);
        };
        let (branch, changes) = source_control::git_changes_with_branch(&worktree.root);
        let changes = changes?;
        let off_branch = match branch.as_deref() {
            Some("HEAD") => Some("a detached HEAD".to_owned()),
            Some(name) if name != worktree.branch => Some(name.to_owned()),
            _ => None,
        };
        let project_id = self
            .store
            .with_chat_as_held(chat_id, |c| c.project_id.clone())
            .flatten()
            .ok_or(NOT_FOUND)?;
        let project_root = self.project_root(&project_id)?;
        let rev = git(
            &project_root,
            &["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"],
        )?;
        let mut lines = rev.lines().map(str::trim);
        let head = lines.next().unwrap_or_default();
        let project_branch = lines
            .next()
            .map(|line| line.strip_prefix("refs/heads/").unwrap_or(line))
            .filter(|line| !line.is_empty());
        let (commits, base_ref) = unshipped_with_base(&worktree, head)?;
        let ahead = format!("HEAD..{head}");
        let behind = git(&worktree.top, &["rev-list", "--count", &ahead])?
            .trim()
            .parse()
            .unwrap_or(0);
        let landed_on = if commits == 0 && off_branch.is_none() && !changes.is_empty() {
            // Only reuse `changes` when it already covers the entire worktree top, not a monorepo subdir.
            let top_changes = (worktree.root == worktree.top).then_some(changes.as_slice());
            Self::landed_on_with(
                &worktree,
                project_branch,
                head,
                base_ref.as_deref(),
                top_changes,
            )?
            .map(|(name, _)| name)
        } else {
            None
        };
        let shared_with = self
            .sharers(&worktree.top)
            .into_iter()
            .filter(|id| id != chat_id)
            .filter_map(|id| self.store.with_chat_as_held(&id, |t| t.title.clone()))
            .collect();
        Ok(Some(WorktreeState {
            worktree,
            changes,
            commits,
            behind,
            off_branch,
            landed_on,
            shared_with,
        }))
    }

    /// Everything task `chat_id`'s worktree changed since its branch left the project's
    /// branch, commits included. None for a task without one.
    ///
    /// # Errors
    ///
    /// Returns an error when git can't read the worktree or the project.
    pub fn branch_compare(&self, chat_id: &str) -> Result<Option<BranchCompare>, Error> {
        let Some(worktree) = self.chat_worktree(chat_id) else {
            return Ok(None);
        };
        let project_id = self
            .store
            .with_chat_as_held(chat_id, |c| c.project_id.clone())
            .flatten()
            .ok_or(NOT_FOUND)?;
        let project = self.project_root(&project_id)?;
        let rev = git(
            &project,
            &["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"],
        )?;
        let mut lines = rev.lines().map(str::trim);
        let head = lines.next().unwrap_or_default();
        let base = lines
            .next()
            .and_then(|sym| sym.strip_prefix("refs/heads/"))
            .filter(|name| !name.is_empty())
            .unwrap_or("HEAD")
            .to_owned();
        let since = git(&worktree.top, &["merge-base", "HEAD", head])?
            .trim()
            .to_owned();
        let commits = git(
            &worktree.top,
            &["rev-list", "--count", &format!("{since}..HEAD")],
        )?
        .trim()
        .parse()
        .unwrap_or(0);
        let files = source_control::changes_since(&worktree.root, &since)?;
        Ok(Some(BranchCompare {
            root: worktree.root,
            base,
            since,
            commits,
            files,
        }))
    }

    /// The top folder of the repository task `chat_id`'s project is in.
    pub(super) fn project_top(&self, chat_id: &str) -> Result<String, Error> {
        let project_id = self
            .store
            .with_chat_as_held(chat_id, |c| c.project_id.clone())
            .flatten()
            .ok_or(NOT_FOUND)?;
        let project = self.project_root(&project_id)?;
        Ok(git(&project, &["rev-parse", "--show-toplevel"])?
            .trim()
            .to_owned())
    }

    /// The top folder and absolute common git directory of task `chat_id`'s project repository.
    pub(super) fn project_top_and_common(&self, chat_id: &str) -> Result<(String, String), Error> {
        let project_id = self
            .store
            .with_chat_as_held(chat_id, |c| c.project_id.clone())
            .flatten()
            .ok_or(NOT_FOUND)?;
        let project = self.project_root(&project_id)?;
        top_and_common(&project)
    }
}
