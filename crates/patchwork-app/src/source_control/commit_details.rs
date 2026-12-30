//! A commit in the graph: what its menu offers, and its message and files under its row.

use quilt::Sizable as _;
use patchwork_ui::icons::Spinner;
use gpui::{AnyElement, Role, SharedString, WeakEntity, div, prelude::*, px};
use patchwork_client::local::core::source_control::{FileRevision, GitCommit, RepoAction};

use super::header_menu::{Ask, item};
use super::git_status::ChangesView;
use super::host::SourceControlEvent;
use quilt::menu::PopupMenuItem;
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_sm, radius_sm, tabular_figures};

/// How far a commit's details sit in from the graph's edge.
const DETAIL_INSET: f32 = 28.;

/// The rows of a commit's menu: checking it out, branching or tagging there, bringing it onto
/// the branch or taking it back out, moving the branch to it, and copying it.
pub(super) fn commit_items(
    view: &WeakEntity<ChangesView>,
    commit: &GitCommit,
) -> Vec<PopupMenuItem> {
    let hash = commit.hash.clone();
    let act = |label: &str, busy: &'static str, action: RepoAction| {
        item(view, label, move |this, _, cx| {
            this.act(busy, action.clone(), cx);
        })
    };
    let (branch_at, tag_at, reset_at) = (hash.clone(), hash.clone(), hash.clone());
    let (copy_hash, copy_subject) = (hash.clone(), commit.subject.clone());
    vec![
        act(
            "Check out (detached)",
            "Checking out…",
            RepoAction::Checkout {
                name: hash.clone(),
                detached: true,
            },
        ),
        item(view, "New branch here…", move |this, window, cx| {
            let from = Some(branch_at.clone());
            this.ask(Ask::NewBranch { from }, window, cx);
        })
        .icon(IconName::GitBranch),
        item(view, "New tag here…", move |this, window, cx| {
            let at = Some(tag_at.clone());
            this.ask(Ask::Tag { at }, window, cx);
        }),
        PopupMenuItem::separator(),
        act(
            "Cherry-pick",
            "Cherry-picking…",
            RepoAction::CherryPick { hash: hash.clone() },
        ),
        act(
            "Revert",
            "Reverting…",
            RepoAction::Revert { hash: hash.clone() },
        ),
        act(
            "Reset branch here, keeping changes",
            "Resetting…",
            RepoAction::Reset { hash, hard: false },
        ),
        item(
            view,
            "Reset branch here, discarding changes…",
            move |this, window, cx| {
                let hash = reset_at.clone();
                this.confirm(
                    "Reset",
                    "Move the branch to this commit and discard every uncommitted change? \
                         The commits after it leave the branch.",
                    "Reset",
                    move |this, cx| {
                        this.act("Resetting…", RepoAction::Reset { hash, hard: true }, cx);
                    },
                    window,
                    cx,
                );
            },
        )
        .danger(),
        PopupMenuItem::separator(),
        PopupMenuItem::new("Copy hash")
            .on_click(move |_, _, cx| {
                patchwork_clipboard::write_text(copy_hash.clone(), cx);
            })
            .icon(IconName::Copy),
        PopupMenuItem::new("Copy message").on_click(move |_, _, cx| {
            patchwork_clipboard::write_text(copy_subject.clone(), cx);
        }),
    ]
}

impl ChangesView {
    /// Whether the commit's details show under its row.
    #[must_use]
    pub fn detail_open(&self, hash: &str) -> bool {
        self.detail.as_ref().is_some_and(|(open, _)| open == hash)
    }

    /// Shows the commit's message and files under its row, or hides them again.
    pub fn toggle_detail(&mut self, hash: &str, cx: &mut Context<Self>) {
        let prev_ix = self
            .detail
            .as_ref()
            .and_then(|(open, _)| self.commits.iter().position(|c| c.hash == *open));
        let target_ix = self.commits.iter().position(|c| c.hash == hash);
        if self.detail_open(hash) {
            self.detail = None;
            if let Some(ix) = target_ix {
                self.graph_list.remeasure_items(ix..ix + 1);
            }
            return cx.notify();
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let hash = hash.to_string();
        self.detail = Some((hash.clone(), None));
        if let Some(ix) = prev_ix {
            self.graph_list.remeasure_items(ix..ix + 1);
        }
        if let Some(ix) = target_ix {
            self.graph_list.remeasure_items(ix..ix + 1);
        }
        cx.notify();
        let wanted = hash.clone();
        let read = cx.background_spawn(async move {
            patchwork_client::local::core::source_control::commit_detail(&root, &wanted)
        });
        cx.spawn(async move |this, cx| {
            let detail = read.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                // Another commit may have been opened since.
                if let Some((open, slot)) = &mut this.detail
                    && *open == hash
                {
                    *slot = Some(detail);
                    if let Some(ix) = this.commits.iter().position(|c| c.hash == hash) {
                        this.graph_list.remeasure_items(ix..ix + 1);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The open commit's message, its author's address, and the files it changed.
    #[must_use]
    pub fn detail_view(
        &self,
        commit: &GitCommit,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let hash = commit.hash.as_str();
        let (_, detail) = self.detail.as_ref().filter(|(open, _)| open == hash)?;
        let frame = div()
            .id(SharedString::from(format!("detail:{hash}")))
            .flex()
            .flex_col()
            .gap_0p5()
            .pl(px(DETAIL_INSET))
            .pr_2()
            .pb_1()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted);
        let view = match detail {
            None => frame
                .role(Role::Status)
                .aria_label("Reading the commit")
                .child(Spinner::new().with_size(gpui::px(12.)).color(t.text_subtle)),
            Some(Err(e)) => frame
                .role(Role::Alert)
                .text_color(t.danger)
                .child(e.clone()),
            Some(Ok(detail)) => frame
                .role(Role::Group)
                .aria_label("Commit details")
                .when(!detail.body.trim().is_empty(), |d| {
                    d.child(
                        div()
                            .text_color(t.text)
                            .child(detail.body.trim().to_string()),
                    )
                })
                .child(div().truncate().child(detail.email.clone()))
                .child(
                    div()
                        .id("files")
                        .role(Role::List)
                        .aria_label("Changed files")
                        .flex()
                        .flex_col()
                        // The line counts line up down the list.
                        .font_features(tabular_figures())
                        .children(detail.files.iter().map(|file| {
                            let path = file.path.clone();
                            let revision = FileRevision {
                                hash: commit.hash.clone(),
                                author: commit.author.clone(),
                                time: commit.time,
                                subject: commit.subject.clone(),
                                path: file.path.clone(),
                            };
                            div()
                                .id(SharedString::from(format!("file:{hash}:{}", file.path)))
                                .role(Role::ListItem)
                                .aria_label(format!(
                                    "{}, {}, {} added, {} deleted",
                                    file.path, file.status, file.additions, file.deletions
                                ))
                                .flex()
                                .gap_1p5()
                                .px_1()
                                .rounded(px(radius_sm()))
                                .cursor_pointer()
                                .hover(|d| d.bg(t.bg_hover).text_color(t.text))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(SourceControlEvent::OpenCommitFile {
                                        path: path.clone(),
                                        revision: revision.clone(),
                                    });
                                }))
                                .child(div().flex_1().min_w_0().truncate().child(file.path.clone()))
                                .child(
                                    div()
                                        .flex_none()
                                        .min_w_7()
                                        .flex()
                                        .justify_end()
                                        .text_color(t.success)
                                        .child(format!("+{}", file.additions)),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .min_w_7()
                                        .flex()
                                        .justify_end()
                                        .text_color(t.danger)
                                        .child(format!("−{}", file.deletions)),
                                )
                        })),
                ),
        };
        Some(view.into_any_element())
    }
}
