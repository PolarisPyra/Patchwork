//! The rows of the changed-files list, and the groups they sit in.

use std::path::PathBuf;

use patchwork_ui::text_tooltip;
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::source_control::{DiffSide, FileChange, RepoAction};

use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_md, fs_sm, radius_sm, tabular_figures};
use patchwork_ui::text::{base_name, dir_name};
use gpui::component::Sizable as _;
use gpui::component::button::{Button, ButtonVariants as _};

use gpui::component::menu::{ContextMenuExt as _, PopupMenu};

use patchwork_ui::icons::icon;
use crate::source_control::host::SourceControlEvent;
use super::git_status::ChangesView;
use super::header_menu::{Danger as _, item};

/// The status letter, its name, and its colour.
fn status_of(status: &str, t: &Theme) -> (&'static str, &'static str, gpui::Hsla) {
    match status {
        "added" => ("A", "Added", t.success),
        "deleted" => ("D", "Deleted", t.danger),
        "renamed" => ("R", "Renamed", t.accent_text),
        "untracked" => ("U", "Untracked", t.success),
        "conflicted" => ("!", "Conflict", t.danger),
        _ => ("M", "Modified", t.warning),
    }
}

/// A command on a changed file's row, from its right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowCommand {
    Open,
    AddToDraft,
    AddDiffToDraft,
    Stage,
    Unstage,
    Ignore,
    Discard,
}

impl RowCommand {
    /// The command's name, the same as its button on the row.
    fn label(self) -> &'static str {
        match self {
            RowCommand::Open => "Open changes",
            RowCommand::AddToDraft => "Add file to draft",
            RowCommand::AddDiffToDraft => "Add diff to draft",
            RowCommand::Stage => "Stage changes",
            RowCommand::Unstage => "Unstage changes",
            RowCommand::Ignore => "Add to .gitignore",
            RowCommand::Discard => "Discard changes",
        }
    }

    /// The command's icon, the same as its button on the row.
    fn icon(self) -> Option<IconName> {
        match self {
            RowCommand::Open => None,
            RowCommand::AddToDraft | RowCommand::Stage => Some(IconName::Plus),
            RowCommand::AddDiffToDraft => Some(IconName::ChatText),
            RowCommand::Unstage => Some(IconName::Minus),
            RowCommand::Ignore => Some(IconName::EyeSlash),
            RowCommand::Discard => Some(IconName::Trash),
        }
    }
}

/// The rows of a changed file's right-click menu, `None` for a separator: opening its diff and,
/// when the row offers them, the commands its hover buttons run, with discarding last.
fn row_commands(change: &FileChange, actions: bool, attachable: bool) -> Vec<Option<RowCommand>> {
    let mut rows = vec![Some(RowCommand::Open)];
    rows.push(None);
    if attachable {
        rows.push(Some(RowCommand::AddToDraft));
    }
    rows.push(Some(RowCommand::AddDiffToDraft));
    if actions {
        rows.push(None);
        rows.push(Some(if change.staged {
            RowCommand::Unstage
        } else {
            RowCommand::Stage
        }));
        if change.status == "untracked" {
            rows.push(Some(RowCommand::Ignore));
        }
        rows.push(None);
        rows.push(Some(RowCommand::Discard));
    }
    rows
}

/// A small icon button for a row or group, shown on hover. A file row's commands are in its
/// right-click menu as well.
pub(super) fn row_action(
    id: impl Into<SharedString>,
    label: &str,
    name: IconName,
    group: SharedString,
    t: &Theme,
) -> Button {
    patchwork_ui::button(gpui::ElementId::Name(id.into()))
        .ghost()
        .accessibility_label(label.to_string())
        .tooltip(label.to_string())
        .size_5()
        .p_0()
        .rounded(px(radius_sm()))
        .text_color(t.text_muted)
        .opacity(0.)
        .group_hover(group, |s| s.opacity(1.))
        .focus(|s| s.opacity(1.))
        .child(icon(name, 14.))
}

/// A small text button beside a group's name: "Resolve with agent", "Project".
pub(super) fn group_button(
    id: &'static str,
    label: &'static str,
    lead: AnyElement,
    t: &Theme,
) -> Button {
    patchwork_ui::button(id)
        .ghost()
        .small()
        .accessibility_label(label)
        .h_auto()
        .rounded(px(radius_sm()))
        .px_1p5()
        .py_0p5()
        .text_color(t.text_muted)
        .child(lead)
        .child(div().text_size(px(fs_sm())).child(label))
}

/// A group of files under its name, its actions, and a count.
pub(super) fn group_header(
    title: &'static str,
    count: usize,
    actions: Vec<AnyElement>,
    t: &Theme,
) -> Div {
    let name = SharedString::from(format!("group:{title}"));
    div().flex().flex_col().px_1().child(
        div()
            .id(name.clone())
            .group(name)
            .role(Role::Group)
            .aria_label(title)
            .h_6()
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .text_size(px(fs_md()))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .children(actions)
            .child(
                div()
                    .min_w_5()
                    .rounded_full()
                    .bg(t.bg_selected_muted)
                    .px_1p5()
                    .flex()
                    .justify_center()
                    .text_size(px(fs_sm()))
                    .line_height(px(20.))
                    .font_features(tabular_figures())
                    .child(count.to_string()),
            ),
    )
}

impl ChangesView {
    /// One file (`ChangeRow`): its name and folder, the actions shown on hover, its line counts,
    /// and its status letter. Opens its diff, or the `side` of it the row is for when the file is
    /// in both groups, or its diff from commit `since` for a file the task's branch changed.
    pub(super) fn change_row(
        &self,
        c: &FileChange,
        side: DiffSide,
        since: Option<String>,
        full_access: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (letter, label, color) = status_of(&c.status, t);
        let deleted = c.status == "deleted";
        // A file can be both staged and not, so it can be in two groups at once.
        let shown = side;
        let side = match (&since, c.staged) {
            (Some(_), _) => "branch",
            (None, true) => "staged",
            (None, false) => "unstaged",
        };
        // Where it was renamed from, or how it conflicts, said with its status.
        let label = match (&c.renamed_from, &c.conflict) {
            (_, Some(kind)) => format!("Conflict: {kind}"),
            (Some(from), None) => format!("Renamed from {from}"),
            (None, None) => label.to_string(),
        };
        // A file in both groups counts each group's lines.
        let (additions, deletions) = match (shown, c.parts) {
            (DiffSide::Staged, Some((staged, _))) => staged,
            (DiffSide::Unstaged, Some((_, unstaged))) => unstaged,
            _ => (c.additions, c.deletions),
        };
        let untracked = c.status == "untracked";
        let group = SharedString::from(format!("change:{side}:{}", c.path));
        let hover = t.bg_hover;
        let path = c.path.clone();
        let open = path.clone();
        let reviewed = since.is_none() && self.reviewed.contains(&path);
        let review_root = self.root.clone();
        let view = cx.weak_entity();
        // A staged file goes back to its last commit; a change not staged goes back to what is
        // staged, which it keeps.
        let undo: fn(&str, &str) -> Result<(), patchwork_client::local::core::Error> = if c.staged {
            patchwork_client::local::core::source_control::revert_file
        } else {
            patchwork_client::local::core::source_control::discard_unstaged
        };
        let actions = (!full_access).then(|| {
            let (discard, stage, ignore) = (path.clone(), path.clone(), path.clone());
            div()
                .flex()
                .flex_none()
                .child(
                    row_action(
                        format!("discard:{side}:{path}"),
                        "Discard changes",
                        IconName::Trash,
                        group.clone(),
                        t,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.discard(vec![discard.clone()], undo, window, cx);
                    })),
                )
                .when(untracked, |d| {
                    d.child(
                        row_action(
                            format!("ignore:{path}"),
                            "Add to .gitignore",
                            IconName::EyeSlash,
                            group.clone(),
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let path = ignore.clone();
                            this.act("Ignoring…", RepoAction::Ignore { path }, cx);
                        })),
                    )
                })
                .child(if c.staged {
                    row_action(
                        format!("unstage:{path}"),
                        "Unstage changes",
                        IconName::Minus,
                        group.clone(),
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.unstage(vec![stage.clone()], cx);
                    }))
                } else {
                    row_action(
                        format!("stage:{path}"),
                        "Stage changes",
                        IconName::Plus,
                        group.clone(),
                        t,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.stage(vec![stage.clone()], window, cx);
                    }))
                })
        });
        // The hover buttons' commands, for a pointer that rests elsewhere on the row.
        let menu = {
            let view = cx.weak_entity();
            let attachable = !deleted
                && self
                    .root
                    .as_deref()
                    .is_some_and(|r| !patchwork_services::platform::ssh::is_remote(r));
            let rows = row_commands(c, !full_access, attachable);
            let (path, since) = (path.clone(), since.clone());
            move |m: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                let m = if since.is_none() {
                    let target = path.clone();
                    let root = review_root.clone();
                    let action = if reviewed {
                        "Mark file unreviewed"
                    } else {
                        "Mark file reviewed"
                    };
                    m.item(item(&view, action, move |this, _, cx| {
                        if this.root != root {
                            return;
                        }
                        if reviewed {
                            this.reviewed.remove(&target);
                        } else {
                            this.reviewed.insert(target.clone());
                        }
                        cx.notify();
                    }))
                } else {
                    m
                };
                rows.iter().fold(m, |m, row| {
                    let Some(command) = *row else {
                        return m.separator();
                    };
                    let (path, since) = (path.clone(), since.clone());
                    let entry = item(&view, command.label(), move |this, window, cx| {
                        let files = vec![path.clone()];
                        match command {
                            RowCommand::Open => {
                                let path = path.clone();
                                cx.emit(match since.clone() {
                                    Some(since) => {
                                        SourceControlEvent::OpenChangeSince { path, since }
                                    }
                                    None => SourceControlEvent::OpenChange {
                                        path,
                                        side: Some(shown),
                                    },
                                });
                            }
                            RowCommand::AddToDraft => {
                                if let Some(root) = &this.root {
                                    cx.emit(SourceControlEvent::AttachFile(
                                        PathBuf::from(root).join(&path),
                                    ));
                                }
                            }
                            RowCommand::AddDiffToDraft => {
                                cx.emit(SourceControlEvent::AddDiffToDraft {
                                    path: path.clone(),
                                    side: shown,
                                });
                            }
                            RowCommand::Stage => this.stage(files, window, cx),
                            RowCommand::Unstage => this.unstage(files, cx),
                            RowCommand::Ignore => {
                                let path = path.clone();
                                this.act("Ignoring…", RepoAction::Ignore { path }, cx);
                            }
                            RowCommand::Discard => this.discard(files, undo, window, cx),
                        }
                    });
                    let entry = match command.icon() {
                        Some(name) => entry.icon(name),
                        None => entry,
                    };
                    m.item(if command == RowCommand::Discard {
                        entry.danger()
                    } else {
                        entry
                    })
                })
            }
        };
        div()
            .id(group.clone())
            .group(group)
            .h_6()
            .flex()
            .items_center()
            .gap_1p5()
            .rounded(px(radius_sm()))
            .pr_1p5()
            .pl_5()
            .hover(move |s| s.bg(hover))
            .child(
                patchwork_ui::button(SharedString::from(format!("open:{side}:{path}")))
                    .ghost()
                    .accessibility_label(if reviewed {
                        format!("{path}, {label}, reviewed")
                    } else {
                        format!("{path}, {label}")
                    })
                    .h_auto()
                    .p_0()
                    .flex_1()
                    .flex_shrink(1.)
                    .min_w_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .gap_1p5()
                            .text_size(px(fs_md()))
                            .child(
                                div()
                                    .flex_none()
                                    .max_w_full()
                                    .truncate()
                                    .text_color(if deleted { t.text_muted } else { t.text })
                                    .when(deleted, gpui::Styled::line_through)
                                    .child(base_name(&path).to_string()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_subtle)
                                    .child(dir_name(&path).to_string()),
                            ),
                    )
                    .on_click(move |_, _, cx| {
                        let path = open.clone();
                        let event = match since.clone() {
                            Some(since) => SourceControlEvent::OpenChangeSince { path, since },
                            None => SourceControlEvent::OpenChange {
                                path,
                                side: Some(shown),
                            },
                        };
                        let _ = view.update(cx, |_, cx| cx.emit(event));
                    }),
            )
            .when(reviewed, |row| {
                row.child(
                    div()
                        .text_color(t.text_muted)
                        .child(icon(IconName::Check, fs_sm())),
                )
            })
            .children(actions)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_1()
                    .text_size(px(fs_sm()))
                    .font_features(tabular_figures())
                    .child(
                        div()
                            .min_w_7()
                            .flex()
                            .justify_end()
                            .text_color(t.success)
                            .child(format!("+{additions}")),
                    )
                    .child(
                        div()
                            .min_w_7()
                            .flex()
                            .justify_end()
                            .text_color(t.danger)
                            .child(format!("−{deletions}")),
                    ),
            )
            .child(
                div()
                    .id("status")
                    .role(Role::Image)
                    .aria_label(label.clone())
                    .tooltip(text_tooltip(label))
                    .w_3()
                    .flex_none()
                    .flex()
                    .justify_center()
                    .text_size(px(fs_sm()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(letter),
            )
            .context_menu(menu)
            .into_any_element()
    }
}
