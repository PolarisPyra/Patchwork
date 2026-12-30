//! Source Control: the project's git repository and the agents that work in it.
//!
//! Low-level git operations, hunk staging, and conflict resolution live in
//! `crate::git`. This module adds `Core`-aware orchestration on top: committing,
//! pushing, opening pull requests, chat/reply commit attribution, and agent review/conflict
//! prompts.

mod actions;
mod commits;
mod prompts;
mod write;

#[doc(inline)]
pub use crate::git::{
    ASKPASS_ENV, BlameRange, CommitDetail, CommitOptions, CommitReply, Conflict, CredentialKind,
    CredentialRequest, DiffSide, FileChange, FileRevision, GitBranch, GitBranchStatus, GitCommit,
    GitRef, GitStash, GitSyncState, HunkAction, Operation, PullRequest, RepoAction, Take,
    abort_operation, accept_file, add_remote, changes_since, checkout, cherry_pick, commit,
    commit_detail, commit_file_diff, conflicts_in, continue_operation, create_branch, create_tag,
    delete_branch, delete_tag, diff_since, discard_unstaged, fetch, fetch_remote, file_log,
    git_blame, git_branch, git_branches, git_changes, git_changes_with_branch,
    git_changes_with_status, git_file_diff, git_stashes, git_sync_state, git_sync_state_with,
    has_conflict_markers, list_files, merge, pull, push, push_tags, rebase, remove_remote,
    rename_branch, reset_to, resolve_conflict, revert_commit, revert_file, run_askpass,
    set_upstream, snapshot, stash, stash_apply, stash_drop, sync, undo_commit, unstage_all,
    unstage_file,
};
pub(crate) use crate::git::{
    CheckState, answer_askpass, base_ref, branch_summary, check_state, committed_since,
    committed_since_known_head, create_pull_request, fetch_base_ref, gh, ignore, landed,
    own_commands, pr_merged, pr_merged_cached, pull_request_checks, pull_request_view, run_git,
    run_git_stdin, set_credential_prompter, set_relay_endpoint_provider, stage_for_commit,
    staged_summary, truncated, unattended_ssh,
};

use crate::core::Error;
use crate::core::chats::TurnTrees;

/// Stages, unstages, or discards the change of the file's diff whose text is `hunk`.
///
/// # Errors
///
/// Returns an error when the file's diff cannot be read, the change is no longer in it, the
/// change is not staged and cannot be unstaged, or `git apply` refuses it.
pub fn apply_hunk(
    root: &str,
    rel: &str,
    turn: Option<&TurnTrees>,
    hunk: &str,
    action: HunkAction,
) -> Result<(), Error> {
    crate::git::apply_hunk(
        root,
        rel,
        turn.map(|t| (t.before.as_str(), t.after.as_str())),
        hunk,
        action,
    )
}

/// Which changes in an already-computed repo-root-relative `diff` are staged, in its order.
///
/// # Errors
///
/// Returns an error when the repository's top-level folder cannot be found or git cannot check
/// the file's status.
pub fn staged_hunks_in_diff(root: &str, rel: &str, diff: &str) -> Result<Vec<bool>, Error> {
    crate::git::staged_hunks_in_diff(root, rel, diff)
}

/// Which changes of the file's diff are staged, in its order.
///
/// # Errors
///
/// Returns an error when the repository's top-level folder cannot be found or the file's diff
/// cannot be read.
pub fn staged_hunks(root: &str, rel: &str, turn: Option<&TurnTrees>) -> Result<Vec<bool>, Error> {
    crate::git::staged_hunks(
        root,
        rel,
        turn.map(|t| (t.before.as_str(), t.after.as_str())),
    )
}
