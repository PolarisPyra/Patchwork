//! Settings → Worktrees: whether tasks get worktrees at all and in which projects, whether a fork
//! gets one of its own, what cleaning up keeps, and the button that deletes stale task worktrees
//! now.

use gpui::component::button::ButtonVariants as _;
use patchwork_services::core::worktree::CleanupCandidate;
use patchwork_ui::switch;
use gpui::component::Disableable as _;
use std::sync::Arc;

use gpui::{AnyElement, Div, Role, Stateful, Window, div, prelude::*, px};
use patchwork_client::local::core::settings::KeepWorktrees;

use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, switch_row, token_row};
use patchwork_ui::{Theme, fs_sm, theme};

/// What a project's worktree's folder is kept for, and their names.
const KEEPS: [(KeepWorktrees, &str); 3] = [
    (KeepWorktrees::Uncommitted, "Uncommitted changes"),
    (KeepWorktrees::Tracked, "Tracked changes"),
    (KeepWorktrees::AnyFiles, "Any local files"),
];

/// The pane's own state: the task open behind Settings, whose worktree is never stale, whether
/// stale worktrees are being deleted, and how many the last run deleted.
#[derive(Default)]
pub struct WorktreesState {
    open: Option<String>,
    running: bool,
    done: Option<String>,
    preview: Vec<CleanupCandidate>,
}

impl SettingsDialog {
    /// Keeps the worktree of `chat`, the task open behind Settings, when stale ones are deleted.
    pub fn set_open_chat(&mut self, chat: Option<String>) {
        self.worktrees.open = chat;
    }

    fn preview_cleanup(&mut self, cx: &mut Context<Self>) {
        if self.worktrees.running {
            return;
        }
        self.worktrees.running = true;
        self.worktrees.done = None;
        self.worktrees.preview.clear();
        let core = Arc::clone(&self.core);
        let open = self.worktrees.open.clone();
        let keep = self.settings.worktrees.cleanup.keep;
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.preview_worktree_cleanup(open.as_deref()),
            move |d, items, cx| {
                d.worktrees.running = false;
                if keep == d.settings.worktrees.cleanup.keep {
                    if items.is_empty() {
                        d.worktrees.done = Some("No eligible folders".into());
                    }
                    d.worktrees.preview = items;
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    fn confirm_cleanup(&mut self, cx: &mut Context<Self>) {
        if self.worktrees.running || self.worktrees.preview.is_empty() {
            return;
        }
        let items = std::mem::take(&mut self.worktrees.preview);
        let count = items.len();
        self.worktrees.running = true;
        let core = Arc::clone(&self.core);
        let open = self.worktrees.open.clone();
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.clean_reviewed_worktrees(open.as_deref(), &items),
            move |d, removed, cx| {
                d.worktrees.running = false;
                d.worktrees.done = Some(format!("Removed {removed} of {count}"));
                cx.notify();
            },
        );
        cx.notify();
    }
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let worktrees = d.settings.worktrees.clone();
    let on = !worktrees.disabled;
    let use_row = switch_row(
        "worktrees-on",
        "Allow worktrees in selected projects",
        on,
        |d, on, cx| d.update(|s| s.worktrees.disabled = !on, cx),
        cx,
    );
    let fork_row = switch_row(
        "worktrees-fork",
        "Fork into a new worktree",
        worktrees.fork_into_new,
        |d, on, cx| d.update(|s| s.worktrees.fork_into_new = on, cx),
        cx,
    );
    let deleted = switch_row(
        "worktrees-deleted",
        "Delete with deleted tasks",
        worktrees.cleanup.with_deleted_tasks,
        |d, on, cx| d.update(|s| s.worktrees.cleanup.with_deleted_tasks = on, cx),
        cx,
    );
    let projects = project_rows(d, &t, cx);
    let stale = stale_row(&t, d, cx);
    let keep = keep_row(worktrees.cleanup.keep, &t, d, window, cx);
    div()
        .flex()
        .flex_col()
        .child(Section::new("Worktrees").child(use_row).child(fork_row))
        .when(!projects.is_empty(), |d| {
            d.child(Section::new("Worktrees by project").children(projects))
        })
        .child(
            Section::new("Cleanup")
                .child(deleted)
                .child(keep)
                .child(stale),
        )
        .when(!d.worktrees.preview.is_empty(), |page| {
            page.child(cleanup_preview(d, &t, cx))
        })
        .into_any_element()
}

fn cleanup_preview(d: &SettingsDialog, t: &Theme, cx: &mut Context<SettingsDialog>) -> Section {
    let label = match d.worktrees.preview.len() {
        1 => "Remove 1 folder".to_owned(),
        n => format!("Remove {n} folders"),
    };
    let cancel = patchwork_ui::button("cancel-cleanup")
        .ghost()
        .label("Cancel")
        .on_click(cx.listener(|d, _, _, cx| {
            d.worktrees.preview.clear();
            cx.notify();
        }));
    let confirm = patchwork_ui::action_button("confirm-cleanup")
        .danger()
        .label(label)
        .on_click(cx.listener(|d, _, _, cx| d.confirm_cleanup(cx)));
    let rows = d
        .worktrees
        .preview
        .iter()
        .enumerate()
        .map(|(i, candidate)| {
            let owners = if candidate.tasks.is_empty() {
                "Deleted task".to_owned()
            } else {
                candidate.tasks.join(", ")
            };
            div()
                .flex()
                .items_center()
                .gap_2()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(format!("{} · {owners}", candidate.worktree.branch))
                        .child(
                            div()
                                .text_color(t.text_muted)
                                .child(candidate.worktree.top.clone()),
                        ),
                )
                .child(
                    patchwork_ui::button(("keep-folder", i))
                        .ghost()
                        .label("Keep")
                        .accessibility_label(format!("Keep {}", candidate.worktree.top))
                        .on_click(cx.listener(move |d, _, _, cx| {
                            if i < d.worktrees.preview.len() {
                                d.worktrees.preview.remove(i);
                            }
                            cx.notify();
                        })),
                )
        });
    let warning =
        "Tasks keep their branches. For deleted tasks, cleanup can also remove merged branches.";
    Section::new("Folders to remove")
        .bare()
        .children(rows)
        .child(div().py_2().child(warning))
        .when(
            d.settings.worktrees.cleanup.keep == KeepWorktrees::Tracked,
            |section| {
                section.child(
                    div()
                        .py_2()
                        .child("Untracked and ignored files may be lost."),
                )
            },
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(cancel)
                .child(confirm),
        )
}

/// A switch for each project on this computer: whether its new tasks get a worktree each or edit
/// its folder. Tasks that already started keep where they work.
fn project_rows(
    d: &SettingsDialog,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> Vec<Stateful<Div>> {
    d.settings
        .projects
        .iter()
        .filter(|p| !patchwork_services::platform::ssh::is_remote(&p.path))
        .map(|p| {
            let on = d.settings.uses_worktree(&p.id);
            let id = p.id.clone();
            token_row(p.name.clone(), t).child(
                switch(format!("worktrees-project-{}", p.id), p.name.clone(), on, t).on_click(
                    cx.listener(move |d, _, _, cx| {
                        let id = id.clone();
                        d.update(move |s| s.set_edit_in_place(&id, on), cx);
                    }),
                ),
            )
        })
        .collect()
}

/// The row whose button deletes stale worktrees, with how many it deleted last.
fn stale_row(t: &Theme, d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> Stateful<Div> {
    let title = "Stale worktrees";
    let running = d.worktrees.running;
    let done = d.worktrees.done.clone();
    token_row(title, t)
        .children(done.map(|text| {
            div()
                .id("worktrees-stale-done")
                .role(Role::Status)
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(text)
        }))
        .child(
            patchwork_ui::action_button("worktrees-stale")
                .disabled(running)
                .accessibility_label("Preview worktree cleanup")
                .loading(running)
                .label("Preview cleanup")
                .when(!running, |b| {
                    b.on_click(cx.listener(|d, _, _, cx| d.preview_cleanup(cx)))
                }),
        )
}

/// The row whose dropdown picks what keeps a worktree's folder.
fn keep_row(
    keep: KeepWorktrees,
    t: &Theme,
    d: &SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Stateful<Div> {
    let name = "Keep when";
    let current = KEEPS
        .iter()
        .find(|(k, _)| *k == keep)
        .map_or("", |(_, label)| label);
    let options = KEEPS.iter().map(|&(k, label)| (k, label.into())).collect();
    let set = |d: &mut SettingsDialog, k, cx: &mut Context<SettingsDialog>| {
        d.worktrees.preview.clear();
        d.worktrees.done = None;
        d.update(|s| s.worktrees.cleanup.keep = k, cx);
    };
    token_row(name, t).child(d.select(
        "worktrees-keep",
        name,
        current,
        options,
        &keep,
        set,
        window,
        cx,
    ))
}
