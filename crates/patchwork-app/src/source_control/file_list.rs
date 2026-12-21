//! The changed files as a list that draws only the rows in view: a project can have hundreds of
//! changes, and laying every row out again made each redraw of the window slow, a resize most
//! of all.

use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;

use patchwork_ui::icons::Spinner;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use gpui::{AnyElement, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::orchestration::changes::turn_files::TurnFileState;
use patchwork_client::local::core::source_control::{DiffSide, FileChange};

use super::file_groups::{group_button, group_header, row_action};
use super::git_status::ChangesView;
use crate::source_control::host::SourceControlEvent;
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_md, fs_sm, radius_sm, theme};
use patchwork_ui::text::base_name;
use patchwork_ui::icons::icon;

/// A group of changes, which decides the buttons on its header.
#[derive(Clone)]
pub(super) enum Group {
    /// Files with merge conflicts, which the agent can resolve.
    Merge,
    /// The files the open reply changed.
    Reply,
    /// The staged changes, by path, which its header takes back out of the index at once.
    Staged(Vec<String>),
    /// The changes not staged, by path, which its header discards or stages at once.
    Unstaged(Vec<String>),
    /// What the task's branch changed since it left the branch it goes back into, named here,
    /// which its header shows or hides.
    Branch(String),
}

/// One row of the list.
#[derive(Clone)]
pub(super) enum Entry {
    /// The commit box, and the pull request bar under it.
    Top,
    Header {
        title: &'static str,
        count: usize,
        group: Group,
    },
    /// A changed file, and the side of its diff the row opens when it is in both groups.
    Change(FileChange, DiffSide),
    /// A file the task's branch changed, and the commit its diff starts from.
    BranchChange(FileChange, String),
    /// A file the open reply changed that has no change now.
    ReplyFile(String),
    /// The space under the last row.
    End,
}

impl Entry {
    /// What the entry's height depends on, and what tells it from the entry it replaced.
    fn shape(&self, state: &mut DefaultHasher) {
        match self {
            Entry::Top => 0.hash(state),
            Entry::Header { title, count, .. } => (1, title, count).hash(state),
            Entry::Change(c, _) => (2, &c.path, &c.status, c.staged).hash(state),
            Entry::ReplyFile(path) => (3, path).hash(state),
            Entry::End => 4.hash(state),
            Entry::BranchChange(c, _) => (5, &c.path, &c.status).hash(state),
        }
    }
}

impl ChangesView {
    /// Sets the entries the list draws. Once they change, the list measures them again, keeping
    /// its place; the top entry, which grows with the commit message, is measured each time.
    pub(super) fn set_entries(&mut self, entries: Vec<Entry>) {
        let mut state = DefaultHasher::new();
        for entry in &entries {
            entry.shape(&mut state);
        }
        let shape = state.finish();
        if shape != self.list_shape {
            self.list_shape = shape;
            let (old, new) = (self.entries.len(), entries.len());
            if new > old {
                self.list.splice(old..old, new - old);
            } else if new < old {
                self.list.splice(new..old, 0);
            }
            self.list.remeasure();
        } else if matches!(entries.first(), Some(Entry::Top)) {
            self.list.remeasure_items(0..1);
        }
        self.entries = Rc::new(entries);
    }

    /// The entry at `ix`, drawn as wide as the list: the list lays each entry out on its own,
    /// and one left to size itself can grow past the list and be cut off.
    pub(super) fn entry(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .child(self.entry_content(ix, window, cx))
            .into_any_element()
    }

    fn entry_content(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *theme(cx);
        let Some(entry) = self.entries.get(ix).cloned() else {
            return div().into_any_element();
        };
        match entry {
            Entry::Top => div()
                .map(|d| {
                    self.sync_message(window, cx);
                    d
                })
                .flex()
                .flex_col()
                .child(self.commit_box(self.has_changes, &t, cx))
                .children(
                    self.sync
                        .as_ref()
                        .and_then(|s| s.pull_request.clone())
                        .map(|pr| self.pull_request_bar(&pr, &t, cx)),
                )
                .into_any_element(),
            Entry::Header {
                title,
                count,
                group,
            } => group_header(title, count, self.header_actions(&group, cx), &t).into_any_element(),
            Entry::Change(c, side) => div()
                .px_1()
                .child(self.change_row(&c, side, None, self.full_access, &t, cx))
                .into_any_element(),
            Entry::BranchChange(c, since) => div()
                .px_1()
                .child(self.change_row(&c, DiffSide::All, Some(since), true, &t, cx))
                .into_any_element(),
            Entry::ReplyFile(path) => div()
                .px_1()
                .child(self.reply_file(&path, cx))
                .into_any_element(),
            Entry::End => div().h_1().into_any_element(),
        }
    }

    /// The buttons on a group's header.
    fn header_actions(&self, group: &Group, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = *theme(cx);
        match group {
            Group::Branch(base) => {
                let open = self.compare_open;
                vec![
                    patchwork_ui::button("branch-compare")
                        .ghost()
                        .small()
                        .min_w_0()
                        .flex_shrink(1.)
                        .accessibility_label(format!("Changes since {base}"))
                        .aria_expanded(open)
                        .h_auto()
                        .rounded(px(radius_sm()))
                        .px_1p5()
                        .py_0p5()
                        .text_color(t.text_muted)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(fs_sm()))
                                .child(base.clone()),
                        )
                        .child(
                            icon(
                                if open {
                                    IconName::CaretDown
                                } else {
                                    IconName::CaretRight
                                },
                                12.,
                            )
                            .flex_none(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.compare_open = !this.compare_open;
                            cx.notify();
                        }))
                        .into_any_element(),
                ]
            }
            Group::Merge => {
                let lead = if self.resolving {
                    Spinner::new()
                        .with_size(gpui::px(12.))
                        .color(t.text_subtle)
                        .into_any_element()
                } else {
                    icon(IconName::Sparkle, 14.).into_any_element()
                };
                vec![
                    group_button("resolve", "Resolve with agent", lead, &t)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.resolving {
                                this.resolve_with_agent(cx);
                            }
                        }))
                        .into_any_element(),
                ]
            }
            Group::Reply => vec![
                group_button(
                    "back-to-project",
                    "Project",
                    icon(IconName::ArrowLeft, 14.).into_any_element(),
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.emit(SourceControlEvent::ClearChangeFocus);
                    this.missing.clear();
                }))
                .into_any_element(),
            ],
            Group::Staged(_) | Group::Unstaged(_) if self.full_access => Vec::new(),
            Group::Staged(paths) => {
                let paths = paths.clone();
                vec![
                    row_action(
                        "unstage-all",
                        "Unstage all changes",
                        IconName::Minus,
                        SharedString::from("group:Staged Changes"),
                        &t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.unstage(paths.clone(), cx)))
                    .into_any_element(),
                ]
            }
            Group::Unstaged(paths) => {
                let name = SharedString::from("group:Changes");
                let (discard, stage) = (paths.clone(), paths.clone());
                vec![
                    row_action(
                        "discard-all",
                        "Discard all changes",
                        IconName::Trash,
                        name.clone(),
                        &t,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.discard(
                            discard.clone(),
                            patchwork_client::local::core::source_control::discard_unstaged,
                            window,
                            cx,
                        );
                    }))
                    .into_any_element(),
                    row_action("stage-all", "Stage all changes", IconName::Plus, name, &t)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.stage(stage.clone(), window, cx);
                        }))
                        .into_any_element(),
                ]
            }
        }
    }

    /// A file the open reply changed that has no change now: committed, deleted, or changed back
    /// since, as its turn's snapshots tell when it has them.
    fn reply_file(&self, path: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let missing = self.missing.contains(path);
        let state = self.host.turn_file_state(path, cx);
        let note = match state {
            _ if missing => "Deleted",
            Some(TurnFileState::Committed) => "Committed",
            Some(TurnFileState::Reverted) => "Reverted",
            Some(TurnFileState::Deleted) => "Deleted",
            _ => "No changes",
        };
        let open = path.to_string();
        let view = cx.weak_entity();
        patchwork_ui::button(SharedString::from(format!("reply-file:{path}")))
            .ghost()
            .accessibility_label(path.to_string())
            .w_full()
            .min_w_0()
            .flex_shrink(1.)
            .h_6()
            .rounded(px(radius_sm()))
            .pr_1p5()
            .pl_5()
            .text_color(t.text_muted)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(fs_md()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(missing, gpui::Styled::line_through)
                            .child(base_name(path).to_string()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_subtle)
                            .child(note),
                    ),
            )
            .on_click(move |_, _, cx| {
                let path = open.clone();
                let _ = view.update(cx, |_, cx| {
                    cx.emit(SourceControlEvent::OpenChange { path, side: None });
                });
            })
            .into_any_element()
    }
}
