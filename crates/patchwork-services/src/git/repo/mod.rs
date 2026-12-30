//! Git reads and writes for a project folder. All functions are blocking.

mod askpass;
mod branches;
mod changes;
mod commits;
pub(super) mod diagnostics;
mod compare;
mod file_history;
mod operation;
mod remote;
mod run;
mod stash;
mod sync;

#[doc(inline)]
pub use askpass::{
    ASKPASS_ENV, CredentialKind, CredentialRequest, answer_askpass, run_askpass,
    set_credential_prompter, set_relay_endpoint_provider,
};
#[doc(inline)]
pub use branches::{
    add_remote, checkout, create_branch, create_tag, delete_branch, delete_tag, git_branches,
    remove_remote, rename_branch, set_upstream,
};
#[doc(inline)]
pub use changes::{
    GitBranchStatus, accept_file, discard_unstaged, git_changes, git_changes_with_branch,
    git_changes_with_status, git_file_diff, has_conflict_markers, ignore, list_files, revert_file,
    unstage_all, unstage_file,
};
#[doc(inline)]
pub use commits::{
    commit, commit_detail, committed_since, committed_since_known_head, search_log,
    stage_for_commit, staged_summary, truncated,
};
#[doc(inline)]
pub use compare::{changes_since, diff_since};
#[doc(inline)]
pub use file_history::{commit_file_diff, file_log, git_blame};
#[doc(inline)]
pub use operation::{
    abort_operation, cherry_pick, continue_operation, merge, rebase, reset_to, revert_commit,
    undo_commit,
};
#[doc(inline)]
pub use remote::{
    CheckState, base_ref, branch_summary, check_state, create_pull_request, fetch_base_ref,
    fetch_remote, gh, git_sync_state, git_sync_state_with, landed, pr_merged, pr_merged_cached,
    pull_request_checks, pull_request_view, unattended_ssh,
};
#[doc(inline)]
pub use run::{git, git_branch, git_stdin, own_commands, warning_message};
pub(crate) use run::{LOCAL_LIMIT, git_command, has_head, is_untracked, long_paths_env};
#[doc(inline)]
pub use stash::{git_stashes, snapshot, stash, stash_apply, stash_drop};
#[doc(inline)]
pub use sync::{fetch, pull, push, push_tags, sync};
