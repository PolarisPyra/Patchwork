//! Source Control drawn: its panes, with the commit box and the changed files in them.

use quilt::Collapsible;
use std::rc::Rc;

use quilt::split::{Split, ResizableState, ResizeHandleRenderer};
use quilt::ScrollableElement as _;
use gpui::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, Hsla, KeyDownEvent, Role, SharedString,
    Stateful, Window, div, list, prelude::*, px,
};
use patchwork_domain::chats::AccessMode;
use patchwork_client::local::core::source_control::{DiffSide, FileChange};

use super::commit_graph;
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_md, fs_sm, radius_sm, Theme, theme};
use patchwork_ui::icons::icon;
use quilt::button::ButtonVariants as _;
use quilt::Disableable as _;
use quilt::menu::DropdownMenu as _;
use quilt::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};

use super::file_list::{Entry, Group};
use super::header_menu::{REPO_MENU, repo_menu};
use super::git_status::{ChangesView, GRAPH_HEIGHT, PANE_MIN};

/// Changes over Graph, with a Quilt divider between them.
///
/// Graph keeps the height it was dragged to when the view grows or shrinks, and Changes takes
/// the rest. Neither is dragged under [`PANE_MIN`].
fn split(
    state: &Entity<ResizableState>,
    keys: ResizeHandleRenderer,
    changes: impl IntoElement,
    graph: impl IntoElement,
) -> Split {
    Split {
        state: state.clone(),
        leading: false,
        axis: gpui::Axis::Vertical,
        initial: px(GRAPH_HEIGHT),
        limits: px(PANE_MIN)..gpui::Pixels::MAX,
        flexible_min: px(PANE_MIN),
        handle: keys,
        fixed: Some(graph.into_any_element()),
        flexible: changes.into_any_element(),
    }
}

/// The divider with the keyboard's part over it: a splitter the arrow keys move.
///
fn splitter(state: &Entity<ResizableState>, focused: Hsla) -> ResizeHandleRenderer {
    let state = state.clone();
    Rc::new(move |handle, _window, cx| {
        let line = patchwork_ui::divider(handle, state.read(cx).highlighted(), cx);
        let height = graph_height(state.read(cx));
        let state = state.clone();
        let keys = div()
            .id("graph-resize")
            .absolute()
            .left_0()
            .right_0()
            .top(px(-4.))
            .bottom(px(-4.))
            .role(Role::Splitter)
            .aria_orientation(gpui::Orientation::Horizontal)
            .aria_label("Resize graph")
            .aria_numeric_value(f64::from(height))
            .aria_min_numeric_value(f64::from(PANE_MIN))
            .tab_index(0)
            .focus_visible(move |s| s.bg(focused))
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                let step = match e.keystroke.key.as_str() {
                    "up" => 16.,
                    "down" => -16.,
                    _ => return,
                };
                nudge(&state, step, window, cx);
            });
        Some(
            div()
                .flex_none()
                .relative()
                .w_full()
                .h(px(1.))
                .child(line)
                .child(keys)
                .into_any_element(),
        )
    })
}

/// A pane drawn outside the kit's group, under the id the group gives its panel `ix`.
fn lone_pane(ix: usize, open: bool, pane: impl IntoElement) -> Stateful<Div> {
    div()
        .id(ElementId::from(("resizable-panel", ix)))
        .flex()
        .flex_col()
        .min_h_0()
        .map(|d| if open { d.flex_1() } else { d.flex_none() })
        .child(pane)
}

impl ChangesView {
    /// A collapsible part of the view: its header, and its body when open.
    fn pane(
        &self,
        title: &'static str,
        open: bool,
        body: AnyElement,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let caret = if open {
            IconName::CaretDown
        } else {
            IconName::CaretRight
        };
        div()
            .id(title)
            .role(Role::Region)
            .aria_label(title)
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(title == "Graph", |d| d.border_t_1().border_color(t.border))
            .map(|d| if open { d.flex_1() } else { d.flex_none() })
            .child(
                Collapsible::new()
                    .open(open)
                    .min_w_0()
                    .min_h_0()
                    .when(open, Styled::flex_1)
                    .child(
                        div()
                            .h_6()
                            .flex_none()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .pr_2()
                            .child(
                                patchwork_ui::button(SharedString::from(format!("pane:{title}")))
                                    .ghost()
                                    .accessibility_label(title)
                                    .h_auto()
                                    .flex_1()
                                    .flex_shrink(1.)
                                    .min_w_0()
                                    .px_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .aria_expanded(open)
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_size(px(fs_sm()))
                                            .child(icon(caret, 12.).flex_none())
                                            .child(div().min_w_0().truncate().child(title))
                                            .when(
                                                title == "Changes" && !self.reviewed.is_empty(),
                                                |row| {
                                                    row.child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_color(t.text_muted)
                                                            .child(format!(
                                                                "{} of {} reviewed",
                                                                self.reviewed.len(),
                                                                self.host.changes(cx).len()
                                                            )),
                                                    )
                                                },
                                            ),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if title == "Graph" {
                                            this.graph_open = !this.graph_open;
                                        } else {
                                            this.changes_open = !this.changes_open;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .content(body),
            )
    }
}

impl Render for ChangesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.flush_pending(cx);
        let t = *theme(cx);
        let has_project = self.host.has_project(cx);

        let changes_body = if self.changes_open {
            let changes = self.host.changes(cx).to_vec();
            let full_access = self
                .host
                .open_chat(cx)
                .is_some_and(|th| th.access_mode == AccessMode::FullAccess);
            let replies = self.host.reply_files(cx);
            let has_changes = !changes.is_empty();

            let conflicted: Vec<&FileChange> = changes
                .iter()
                .filter(|c| c.status == "conflicted")
                .collect();
            let pinned: Vec<&FileChange> = changes
                .iter()
                .filter(|c| replies.contains(&c.path) && c.status != "conflicted")
                .collect();
            let rest: Vec<&FileChange> = changes
                .iter()
                .filter(|c| !replies.contains(&c.path) && c.status != "conflicted")
                .collect();
            // A file in both groups opens the side of its diff its row is for.
            let staged: Vec<(FileChange, DiffSide)> = rest
                .iter()
                .filter(|c| c.staged)
                .map(|c| {
                    let side = match c.worktree {
                        Some(_) => DiffSide::Staged,
                        None => DiffSide::All,
                    };
                    let change = FileChange {
                        worktree: None,
                        ..(*c).clone()
                    };
                    (change, side)
                })
                .collect();
            // A staged file changed again since is in both groups, here with the change not staged.
            let unstaged: Vec<(FileChange, DiffSide)> = rest
                .iter()
                .filter_map(|c| match &c.worktree {
                    _ if !c.staged => Some(((*c).clone(), DiffSide::All)),
                    Some(worktree) => {
                        let change = FileChange {
                            status: worktree.clone(),
                            staged: false,
                            worktree: None,
                            ..(*c).clone()
                        };
                        Some((change, DiffSide::Unstaged))
                    }
                    None => None,
                })
                .collect();

            let mut entries = Vec::new();
            if has_project {
                entries.push(Entry::Top);
            }
            if !conflicted.is_empty() {
                entries.push(Entry::Header {
                    title: "Merge changes",
                    count: conflicted.len(),
                    group: Group::Merge,
                });
                entries.extend(
                    conflicted
                        .iter()
                        .map(|c| Entry::Change((*c).clone(), DiffSide::All)),
                );
            }
            if !replies.is_empty() {
                entries.push(Entry::Header {
                    title: "From this reply",
                    count: replies.len(),
                    group: Group::Reply,
                });
                entries.extend(
                    pinned
                        .iter()
                        .map(|c| Entry::Change((*c).clone(), DiffSide::All)),
                );
                entries.extend(
                    replies
                        .iter()
                        .filter(|p| !changes.iter().any(|c| &c.path == *p))
                        .map(|p| Entry::ReplyFile(p.clone())),
                );
            }
            if !staged.is_empty() {
                entries.push(Entry::Header {
                    title: "Staged changes",
                    count: staged.len(),
                    group: Group::Staged(staged.iter().map(|(c, _)| c.path.clone()).collect()),
                });
                entries.extend(staged.into_iter().map(|(c, side)| Entry::Change(c, side)));
            }
            if !unstaged.is_empty() {
                entries.push(Entry::Header {
                    title: "Changes",
                    count: unstaged.len(),
                    group: Group::Unstaged(unstaged.iter().map(|(c, _)| c.path.clone()).collect()),
                });
                entries.extend(unstaged.into_iter().map(|(c, side)| Entry::Change(c, side)));
            }
            // Until the branch has commits, its changes are the ones above.
            if let Some(compare) = self
                .compare
                .as_ref()
                .filter(|c| c.commits > 0 && !c.files.is_empty())
            {
                entries.push(Entry::Header {
                    title: "Branch changes",
                    count: compare.files.len(),
                    group: Group::Branch(compare.base.clone()),
                });
                if self.compare_open {
                    entries.extend(
                        compare
                            .files
                            .iter()
                            .map(|c| Entry::BranchChange(c.clone(), compare.since.clone())),
                    );
                }
            }
            entries.push(Entry::End);
            self.full_access = full_access;
            self.has_changes = has_changes;
            self.set_entries(entries);

            let entry: patchwork_ui::RenderRow = std::rc::Rc::new(
                cx.processor(|this, ix: usize, window, cx| this.entry(ix, window, cx)),
            );
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div().size_full().min_w_0().pr_2().child(
                        list(self.list.state().clone(), {
                            let entry = std::rc::Rc::clone(&entry);
                            move |ix, window, cx| entry(ix, window, cx)
                        })
                        .size_full(),
                    ),
                )
                // The entries out of view are measured a few each frame, so the scrollbar shows
                // the list's real length without laying every entry out at once.
                .child(self.list.measurer(entry))
                .vertical_scrollbar(&self.list)
                .into_any_element()
        } else {
            gpui::Empty.into_any_element()
        };
        let graph_body = if self.graph_open {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .when(has_project, |pane| {
                    pane.child(
                        div().px_2().py_1().flex_none().min_w_0().child(
                            patchwork_ui::editor::Input::new(&self.log_search)
                                .cleanable(true)
                                .aria_label("Search commit messages or use author:name"),
                        ),
                    )
                })
                .child(if has_project {
                    commit_graph::section(self, &t, cx)
                } else {
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(
                            Empty::new().p_4().header(
                                EmptyHeader::new()
                                    .title(EmptyTitle::new().child("No project open"))
                                    .description(
                                        EmptyDescription::new()
                                            .child("Open a project to see its history"),
                                    ),
                            ),
                        )
                        .into_any_element()
                })
                .into_any_element()
        } else {
            gpui::Empty.into_any_element()
        };

        let both_open = self.changes_open && self.graph_open;
        let changes_pane = self.pane("Changes", self.changes_open, changes_body, &t, cx);
        let graph_pane = self.pane("Graph", self.graph_open, graph_body, &t, cx);
        let panes = if both_open {
            let keys = splitter(&self.split, t.accent.opacity(0.4));
            split(&self.split, keys, changes_pane, graph_pane).into_any_element()
        } else {
            // One pane takes the room, so nothing is resized. The panes keep the ids the kit
            // gives its panels, so what they hold (the Graph's scroll) survives the switch.
            div()
                .id("panes")
                .size_full()
                .flex()
                .flex_col()
                .child(lone_pane(0, self.changes_open, changes_pane))
                .child(lone_pane(1, self.graph_open, graph_pane))
                .into_any_element()
        };

        let repo_open = self.menu_for(REPO_MENU);
        let view = cx.entity().downgrade();
        let on_open = view.clone();
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .mt_1p5()
                    .h_8()
                    .flex_none()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .px_3()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().flex_1().min_w_0().truncate().child("Source control"))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .child(
                                patchwork_ui::button("refresh-changes")
                                    .ghost()
                                    .accessibility_label("Refresh")
                                    .size_7()
                                    .p_0()
                                    .rounded(px(radius_sm()))
                                    .text_color(t.text_muted)
                                    .child(icon(IconName::ArrowsClockwise, 18.).mt(px(1.)))
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh_all(cx))),
                            )
                            .when(has_project, |d| {
                                d.child(
                                    patchwork_ui::button("repository-actions")
                                        .ghost()
                                        .accessibility_label("Repository actions")
                                        .size_7()
                                        .p_0()
                                        .rounded(px(radius_sm()))
                                        .text_color(t.text_muted)
                                        .aria_expanded(repo_open)
                                        .disabled(self.busy.is_some())
                                        .child(icon(IconName::DotsThree, 18.))
                                        .dropdown_menu_with_anchor(
                                            gpui::Anchor::TopRight,
                                            move |m, window, cx| repo_menu(&view, m, window, cx),
                                        )
                                        .on_open_change(move |open, _, cx| {
                                            let _ = on_open.update(cx, |this, cx| {
                                                this.set_menu_open(REPO_MENU, *open, cx);
                                            });
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(panes),
            )
            .into_any_element()
    }
}

/// The Graph's height in `state`, or the one it starts at until the panes are measured.
fn graph_height(state: &ResizableState) -> f32 {
    f32::from(state.extent(px(GRAPH_HEIGHT)))
}

/// Makes the Graph in `state` `step` taller, as far as the panes' least heights allow.
fn nudge(state: &Entity<ResizableState>, step: f32, _window: &mut Window, cx: &mut App) {
    state.update(cx, |state, cx| {
        let height = px(graph_height(state) + step);
        state.resize(height, cx);
    });
}
