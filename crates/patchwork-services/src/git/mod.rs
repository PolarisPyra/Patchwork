//! Git repository operations, hunk staging, conflict resolution, and askpass helpers.
//!
//! All functions in this crate are blocking and operate on local or SSH-remote project paths
//! through `crate::platform`.

mod conflicts;
mod repo;
mod hunks;
mod model;

pub(crate) use repo::diagnostics::CommandLog;
pub(crate) use repo::{LOCAL_LIMIT, git_command, long_paths_env};

#[doc(inline)]
pub use conflicts::{conflicts_in, resolve_conflict};
#[doc(inline)]
pub use repo::{
    ASKPASS_ENV, CheckState, CredentialKind, CredentialRequest, GitBranchStatus, abort_operation,
    accept_file, add_remote, answer_askpass, base_ref, branch_summary, changes_since, check_state,
    checkout, cherry_pick, commit, commit_detail, commit_file_diff, committed_since,
    committed_since_known_head, continue_operation, create_branch, create_pull_request, create_tag,
    delete_branch, delete_tag, diff_since, discard_unstaged, fetch, fetch_base_ref, fetch_remote,
    file_log, gh, git as run_git, git_blame, git_branch, git_branches, git_changes,
    git_changes_with_branch, git_changes_with_status, git_file_diff, git_stdin as run_git_stdin,
    search_log, git_stashes, git_sync_state, git_sync_state_with, has_conflict_markers, ignore,
    landed, list_files, merge, own_commands, pr_merged, pr_merged_cached, pull,
    pull_request_checks, pull_request_view, push, push_tags, rebase, remove_remote, rename_branch,
    reset_to, revert_commit, revert_file, run_askpass, set_credential_prompter,
    set_relay_endpoint_provider, set_upstream, stage_for_commit, staged_summary, stash, snapshot,
    stash_apply, stash_drop, sync, truncated, unattended_ssh, undo_commit, unstage_all,
    unstage_file, warning_message,
};
#[doc(inline)]
pub use hunks::{apply_hunk, staged_hunks, staged_hunks_in_diff};
#[doc(inline)]
pub use model::{
    BlameRange, CommitDetail, CommitOptions, CommitReply, Conflict, DiffSide, FileChange,
    FileRevision, GitBranch, GitCommit, GitRef, GitStash, GitSyncState, HunkAction, Operation,
    PullRequest, RepoAction, Take,
};
