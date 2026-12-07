use patchwork_ui::text_tooltip;
use gpui::component::Sizable as _;
use gpui::component::tag::Tag;

use gpui::{Role, SharedString, Stateful, div, prelude::*, px};
use patchwork_client::local::core::merge_queue::MergeStage;
use patchwork_client::local::core::worktree::WorktreeState;

use patchwork_ui::icons::IconName;
use patchwork_ui::fs_xs;
use patchwork_ui::icons::icon;

/// What discarding drops: "3 changed files go back to how the project has them, and 2 unmerged
/// commits are dropped."
pub(super) fn discard_detail(state: &WorktreeState) -> String {
    let files = match state.changes.len() {
        0 => None,
        1 => Some("1 changed file goes back to how the project has it".to_owned()),
        n => Some(format!(
            "{n} changed files go back to how the project has them"
        )),
    };
    let commits = match state.commits {
        0 => None,
        1 => Some("1 unmerged commit is dropped".to_owned()),
        n => Some(format!("{n} unmerged commits are dropped")),
    };
    let parts: Vec<String> = files.into_iter().chain(commits).collect();
    let shared = match state.shared_with.as_slice() {
        [] => String::new(),
        [one] => format!(" \"{one}\" works in this worktree too and loses its changes as well."),
        many => format!(
            " {} other tasks work in this worktree too and lose their changes as well: {}.",
            many.len(),
            many.iter()
                .map(|t| format!("\"{t}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    format!("{}.{shared}", parts.join(", and "))
}

/// Where a queued task stands.
pub(super) fn queue_label(stage: MergeStage) -> String {
    match stage {
        MergeStage::Waiting { ahead: 0 } => "Queued to merge".into(),
        MergeStage::Waiting { ahead } => format!("Queued to merge · {ahead} ahead"),
        MergeStage::Updating => "Bringing in the project…".into(),
        MergeStage::Checking => "Running the project's checks…".into(),
        MergeStage::Merging => "Merging…".into(),
        MergeStage::Returned => "Queued · the agent is fixing it".into(),
    }
}

/// "3 files changed · 1 commit · 2 behind".
pub(super) fn summary(state: &WorktreeState) -> String {
    let mut parts = Vec::new();
    match state.changes.len() {
        0 => {}
        1 => parts.push("1 file changed".to_owned()),
        n => parts.push(format!("{n} files changed")),
    }
    match state.commits {
        0 => {}
        1 => parts.push("1 commit".to_owned()),
        n => parts.push(format!("{n} commits")),
    }
    if state.behind > 0 {
        parts.push(format!("{} behind", state.behind));
    }
    parts.join(" · ")
}

/// One line of the strip's status as a tag: red with a warning for what went wrong, quiet for
/// what went through. A line too long for the strip is cut short, so its owner shows it whole
/// in a tooltip.
pub(super) fn status_tag(text: SharedString, failed: bool) -> Tag {
    if failed {
        Tag::danger()
    } else {
        Tag::secondary()
    }
    .outline()
    .small()
    .min_w_0()
    .gap_1()
    .text_size(px(fs_xs()))
    .when(failed, |tag| {
        tag.child(icon(IconName::Warning, 12.).flex_none())
    })
    .child(div().min_w_0().truncate().child(text))
}

/// The status of a task that was to get a worktree and edits the project's own folder instead.
pub(super) fn no_worktree(error: &str) -> Stateful<gpui::Div> {
    let text: SharedString = format!("No worktree, so this task edits the project: {error}").into();
    div()
        .id("worktree")
        .role(Role::Alert)
        .aria_label(text.clone())
        .flex()
        .min_w_0()
        .items_center()
        .tooltip(text_tooltip(text.clone()))
        .child(status_tag(text, true))
}
