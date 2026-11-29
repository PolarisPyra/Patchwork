//! Source Control drawn: its panes, with the commit box and the changed files in them.

// Rust guideline compliant 2026-11-29

use patchwork_client::AppState;
use gpui::component::collapsible::Collapsible;
use std::rc::Rc;

use gpui::base::ResizeHandleRenderer;
use gpui::component::resizable::{
    ResizablePanelGroup, ResizableState, resizable_panel, resize_handle_appearance, v_resizable,
};
use gpui::component::scroll::ScrollableElement as _;
use gpui::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, Hsla, KeyDownEvent, Pixels, Role,
    SharedString, Stateful, Window, div, list, prelude::*, px,
};
use patchwork_model::chats::AccessMode;
use patchwork_client::local::core::source_control::{DiffSide, FileChange};

use super::commit_graph;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_md, fs_sm, radius_sm, Theme, theme};
use patchwork_design_icons::icon;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::menu::DropdownMenu as _;
use gpui::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};

use super::file_list::{Entry, Group};
use super::header_menu::{REPO_MENU, repo_menu};
use super::git_status::{ChangesView, GRAPH_HEIGHT, PANE_MIN};

/// Changes over Graph, with the kit's divider between them.
///
/// Graph keeps the height it was dragged to when the view grows or shrinks, and Changes takes
/// the rest. Neither is dragged under [`PANE_MIN`].
fn split(
    state: &Entity<ResizableState>,
    keys: ResizeHandleRenderer,
    changes: impl IntoElement,
    graph: impl IntoElement,
) -> ResizablePanelGroup {
    let range = px(PANE_MIN)..Pixels::MAX;
    v_resizable("panes")
        .with_state(state)
        .with_handle_appearance(keys)
        .child(
            resizable_panel()
                .size_range(range.clone())
                .flex_col()
                .child(changes.into_any_element()),
        )
        .child(
            resizable_panel()
                .size(px(GRAPH_HEIGHT))
                .size_range(range)
                .fixed()
                .flex_col()
                .child(graph.into_any_element()),
        )
}

/// The kit's divider with the keyboard's part over it: a splitter the arrow keys move.
///
/// The kit's group gives its divider the pointer alone. What it draws there is the caller's,
/// so the layer that takes focus and the keys is drawn with it, over the same band.
fn splitter(state: &Entity<ResizableState>, focused: Hsla) -> ResizeHandleRenderer {
    let kit = resize_handle_appearance();
    let state = state.clone();
    Rc::new(move |handle, window, cx| {
        let line = kit(handle, window, cx)?;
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
            .min_h_0()
            .when(title == "Graph", |d| d.border_t_1().border_color(t.border))
            .map(|d| if open { d.flex_1() } else { d.flex_none() })
            .child(
                Collapsible::new()
                    .open(open)
                    .min_h_0()
                    .when(open, Styled::flex_1)
                    .child(
                        div().h_6().flex_none().flex().items_center().pr_2().child(
                            patchwork_design_theme::button(SharedString::from(format!(
                                "pane:{title}"
                            )))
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
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(fs_sm()))
                                    .child(icon(caret, 12.))
                                    .child(title),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if title == "Graph" {
                                        this.graph_open = !this.graph_open;
                                    } else {
                                        this.changes_open = !this.changes_open;
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                    )
                    .content(body),
            )
    }
}

impl Render for ChangesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let changes = self.host.changes(cx).to_vec();
        let has_project = self.host.has_project(cx);
        let full_access = self
            .host
            .open_chat(cx)
            .is_some_and(|th| th.access_mode == AccessMode::FullAccess);
        let replies = self.host.reply_files(cx);
        let live: Vec<_> = AppState::get(cx)
            .chats
            .iter()
            .filter(|th| th.archived_at.is_none() && th.parent.is_none())
            .cloned()
            .collect();
        let archived: Vec<_> = AppState::get(cx)
            .chats
            .iter()
            .filter(|th| th.archived_at.is_some() && th.parent.is_none())
            .cloned()
            .collect();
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

        let entry: patchwork_design_theme::RenderRow = std::rc::Rc::new(
            cx.processor(|this, ix: usize, window, cx| this.entry(ix, window, cx)),
        );
        let changes_body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                list(self.list.state().clone(), {
                    let entry = std::rc::Rc::clone(&entry);
                    move |ix, window, cx| entry(ix, window, cx)
                })
                .size_full(),
            )
            // The entries out of view are measured a few each frame, so the scrollbar shows
            // the list's real length without laying every entry out at once.
            .child(self.list.measurer(entry))
            .vertical_scrollbar(&self.list)
            .into_any_element();
        let graph_body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("graph-scroll")
                    .size_full()
                    .pb_1()
                    .map(|d| {
                        if has_project {
                            d.child(commit_graph::section(self, &live, &archived, &t, cx))
                        } else {
                            d.child(
                                Empty::new().p_4().header(
                                    EmptyHeader::new()
                                        .title(EmptyTitle::new().child("No project open"))
                                        .description(
                                            EmptyDescription::new()
                                                .child("Open a project to see its history"),
                                        ),
                                ),
                            )
                        }
                    })
                    .overflow_y_scrollbar(),
            )
            .into_any_element();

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
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .mt_1p5()
                    .h_8()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Source control")
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .child(
                                patchwork_design_theme::button("refresh-changes")
                                    .ghost()
                                    .accessibility_label("Refresh")
                                    .tooltip("Refresh")
                                    .size_7()
                                    .p_0()
                                    .rounded(px(radius_sm()))
                                    .text_color(t.text_muted)
                                    .child(icon(IconName::ArrowsClockwise, 18.).mt(px(1.)))
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh_all(cx))),
                            )
                            .when(has_project, |d| {
                                d.child(
                                    patchwork_design_theme::button("repository-actions")
                                        .ghost()
                                        .accessibility_label("Repository actions")
                                        .tooltip("Repository actions")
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
            .child(div().flex_1().min_h_0().child(panes))
            .into_any_element()
    }
}

/// The Graph's height in `state`, or the one it starts at until the panes are measured.
fn graph_height(state: &ResizableState) -> f32 {
    match state.sizes().get(1) {
        Some(height) if state.container_size() > px(0.) => f32::from(*height),
        _ => GRAPH_HEIGHT,
    }
}

/// Makes the Graph in `state` `step` taller, as far as the panes' least heights allow.
fn nudge(state: &Entity<ResizableState>, step: f32, window: &mut Window, cx: &mut App) {
    state.update(cx, |state, cx| {
        let height = px(graph_height(state) + step);
        state.resize_panel(1, height, window, cx);
    });
}

#[cfg(test)]
mod tests {
    use gpui::component::resizable::ResizableState;
    use gpui::{
        Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, Window, div,
        point, prelude::*, px, size,
    };

    use super::{GRAPH_HEIGHT, PANE_MIN, graph_height, lone_pane, nudge, split, splitter};

    /// The two panes as the view draws them, without what they hold.
    struct Panes {
        state: Entity<ResizableState>,
        both_open: bool,
    }

    impl Render for Panes {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let changes = div().flex_1().debug_selector(|| "changes".into());
            let graph = div().flex_1().debug_selector(|| "graph".into());
            if self.both_open {
                split(
                    &self.state,
                    splitter(&self.state, gpui::red()),
                    changes,
                    graph,
                )
                .into_any_element()
            } else {
                div()
                    .id("panes")
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(lone_pane(0, false, div().h_6()))
                    .child(lone_pane(1, true, graph))
                    .into_any_element()
            }
        }
    }

    fn panes(cx: &mut TestAppContext) -> (Entity<Panes>, &mut VisualTestContext) {
        cx.update(gpui::init);
        let (view, cx) = cx.add_window_view(|_, cx| Panes {
            state: cx.new(|_| ResizableState::default()),
            both_open: true,
        });
        cx.simulate_resize(size(px(300.), px(600.)));
        frames(cx);
        (view, cx)
    }

    /// The test window draws a frame only when told to; the kit measures on one and settles on
    /// the next.
    fn frames(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    fn heights(cx: &mut VisualTestContext) -> (Pixels, Pixels) {
        let height = |cx: &mut VisualTestContext, name| {
            cx.debug_bounds(name)
                .expect("the pane is drawn")
                .size
                .height
        };
        (height(cx, "changes"), height(cx, "graph"))
    }

    #[gpui::test]
    fn the_graph_starts_at_its_height_and_changes_takes_the_rest(cx: &mut TestAppContext) {
        let (view, cx) = panes(cx);
        assert_eq!(heights(cx), (px(600. - GRAPH_HEIGHT), px(GRAPH_HEIGHT)));
        let state = view.read_with(cx, |view, _| view.state.clone());
        assert_eq!(
            state.read_with(cx, |state, _| graph_height(state)),
            GRAPH_HEIGHT
        );
    }

    #[gpui::test]
    fn the_graph_keeps_its_height_when_the_view_grows(cx: &mut TestAppContext) {
        let (_, cx) = panes(cx);
        cx.simulate_resize(size(px(300.), px(800.)));
        frames(cx);
        assert_eq!(heights(cx), (px(800. - GRAPH_HEIGHT), px(GRAPH_HEIGHT)));
    }

    #[gpui::test]
    fn the_arrow_keys_step_stops_at_each_panes_least_height(cx: &mut TestAppContext) {
        let (view, cx) = panes(cx);
        let state = view.read_with(cx, |view, _| view.state.clone());
        cx.update(|window, cx| nudge(&state, 16., window, cx));
        frames(cx);
        assert_eq!(
            heights(cx),
            (px(600. - GRAPH_HEIGHT - 16.), px(GRAPH_HEIGHT + 16.))
        );

        cx.update(|window, cx| nudge(&state, 1000., window, cx));
        frames(cx);
        assert_eq!(heights(cx), (px(PANE_MIN), px(600. - PANE_MIN)));

        cx.update(|window, cx| nudge(&state, -1000., window, cx));
        frames(cx);
        assert_eq!(heights(cx), (px(600. - PANE_MIN), px(PANE_MIN)));
    }

    #[gpui::test]
    fn dragging_the_divider_resizes_the_graph(cx: &mut TestAppContext) {
        let (_, cx) = panes(cx);
        let edge = 600. - GRAPH_HEIGHT;
        let at = |y: f32| point(px(150.), px(y));
        cx.simulate_mouse_down(at(edge), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(edge - 20.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(edge - 60.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at(edge - 60.), MouseButton::Left, Modifiers::none());
        frames(cx);
        assert_eq!(heights(cx), (px(edge - 60.), px(GRAPH_HEIGHT + 60.)));

        // Past the top, Changes stops at its least height.
        cx.simulate_mouse_down(at(edge - 60.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(edge - 80.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(0.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at(0.), MouseButton::Left, Modifiers::none());
        frames(cx);
        assert_eq!(heights(cx), (px(PANE_MIN), px(600. - PANE_MIN)));
    }

    #[gpui::test]
    fn a_release_away_from_the_panes_lets_go_of_the_divider(cx: &mut TestAppContext) {
        let (_, cx) = panes(cx);
        let edge = 600. - GRAPH_HEIGHT;
        let at = |x: f32, y: f32| point(px(x), px(y));
        cx.simulate_mouse_down(at(150., edge), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(150., edge - 20.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(150., edge - 60.), MouseButton::Left, Modifiers::none());
        // Out past the panes' right edge, as onto the chat beside the sidebar.
        cx.simulate_mouse_move(at(450., edge - 60.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at(450., edge - 60.), MouseButton::Left, Modifiers::none());
        frames(cx);
        let after = heights(cx);
        assert_eq!(after, (px(edge - 60.), px(GRAPH_HEIGHT + 60.)));

        cx.simulate_mouse_move(at(150., 100.), None, Modifiers::none());
        cx.simulate_mouse_move(at(150., 500.), None, Modifiers::none());
        frames(cx);
        assert_eq!(
            heights(cx),
            after,
            "the divider no longer follows the pointer"
        );
    }

    /// The release is lost when the button comes up where the window doesn't hear it.
    #[gpui::test]
    fn a_drag_whose_release_is_lost_ends_on_the_next_move(cx: &mut TestAppContext) {
        let (view, cx) = panes(cx);
        let state = view.read_with(cx, |view, _| view.state.clone());
        let edge = 600. - GRAPH_HEIGHT;
        let at = |y: f32| point(px(150.), px(y));
        cx.simulate_mouse_down(at(edge), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(edge - 20.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(edge - 60.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(edge - 80.), None, Modifiers::none());
        frames(cx);
        let after = heights(cx);
        assert!(!state.read_with(cx, |state, _| state.is_resizing()));

        cx.simulate_mouse_move(at(edge - 200.), None, Modifiers::none());
        cx.simulate_mouse_move(at(edge + 100.), None, Modifiers::none());
        frames(cx);
        assert_eq!(heights(cx), after, "the divider stays where it was let go");
    }

    #[gpui::test]
    fn a_click_on_the_divider_gives_it_the_arrow_keys(cx: &mut TestAppContext) {
        let (_, cx) = panes(cx);
        let at = point(px(150.), px(600. - GRAPH_HEIGHT));
        cx.simulate_click(at, Modifiers::none());
        cx.simulate_keystrokes("up up");
        frames(cx);
        assert_eq!(
            heights(cx),
            (px(600. - GRAPH_HEIGHT - 32.), px(GRAPH_HEIGHT + 32.))
        );
        cx.simulate_keystrokes("down");
        frames(cx);
        assert_eq!(
            heights(cx),
            (px(600. - GRAPH_HEIGHT - 16.), px(GRAPH_HEIGHT + 16.))
        );
    }

    #[gpui::test]
    fn the_graph_has_its_height_back_after_changes_reopens(cx: &mut TestAppContext) {
        let (view, cx) = panes(cx);
        let state = view.read_with(cx, |view, _| view.state.clone());
        cx.update(|window, cx| nudge(&state, 40., window, cx));
        frames(cx);

        view.update(cx, |view, cx| {
            view.both_open = false;
            cx.notify();
        });
        frames(cx);
        let graph = cx.debug_bounds("graph").expect("the pane is drawn");
        assert_eq!(
            graph.size.height,
            px(600. - 24.),
            "alone, the Graph takes the room"
        );

        view.update(cx, |view, cx| {
            view.both_open = true;
            cx.notify();
        });
        frames(cx);
        assert_eq!(
            heights(cx),
            (px(600. - GRAPH_HEIGHT - 40.), px(GRAPH_HEIGHT + 40.))
        );
    }
}
