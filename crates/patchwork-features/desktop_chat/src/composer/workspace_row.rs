//! The row on the composer's outer frame, as the web's workspace row: the chat's project, which
//! opens a list to move to another, the worktree, and the machine the chat runs on.

// Rust guideline compliant 2026-10-09

use gpui::{AnyElement, Div, Window, div, prelude::*, px};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_xs};
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_theme::icons::icon;
use patchwork_design_theme::text::full_elapsed;

use super::chips::TRIGGER_H;
use super::draft::{Composer, Picks};
use super::menus::Menu;

/// What the row shows, read from the workspace before it is built.
pub(super) struct WorkspaceState {
    /// The project's name and folder, or none for a chat in no project.
    pub project: Option<(String, String)>,
    /// The worktree picker and the worktree's status, which the web's row lacks.
    pub worktree_pick: AnyElement,
    pub worktree: Option<AnyElement>,
    pub goal_seconds: Option<u64>,
    /// The tasks button, while the turn has a plan.
    pub plan: Option<AnyElement>,
    /// The queued messages button, while messages wait.
    pub queued: Option<AnyElement>,
}

impl Composer {
    /// The workspace row.
    pub(super) fn workspace_row(
        &mut self,
        s: WorkspaceState,
        picks: &Picks,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let fg = t.text;
        let name = match &s.project {
            Some((name, _)) => name.clone(),
            None => "No project".to_owned(),
        };
        let project = patchwork_design_theme::button("project")
            .custom(ButtonCustomVariant::new(cx).foreground(fg))
            .accessibility_label(format!("Select project, current: {name}"))
            .h(px(TRIGGER_H))
            .min_w_0()
            .max_w(px(300.))
            .px_1p5()
            .rounded(px(8.))
            .line_height(px(16.))
            .text_color(t.text_muted)
            .child(
                div()
                    .size_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .child(div().min_w_0().flex_1().truncate().child(name))
                    .child(icon(IconName::CaretDown, 12.)),
            );
        let project = self
            .host
            .picks_project(cx)
            .then(|| self.chip_with_menu(Menu::Project, project, picks, false, t, window, cx));
        // Muted at rest, the full text on hover, with no fill.
        let machine = patchwork_design_theme::button("machine")
            .custom(ButtonCustomVariant::new(cx).foreground(fg))
            .accessibility_label("Machine")
            .tooltip("Machine")
            .size_5()
            .px_0()
            .text_color(t.text_muted)
            .child(icon(IconName::Desktop, 13.))
            .on_click(cx.listener(|_, _, _, cx| {
                // Settings' Devices pane, where the machines are added and picked.
                cx.emit(crate::host::ChatEvent::OpenSettings("ssh"));
            }));
        let goal = s.goal_seconds.map(|seconds| {
            let elapsed = full_elapsed(seconds * 1000);
            div()
                .id("goal-time")
                .role(gpui::Role::Status)
                .aria_label(format!("Goal time: {elapsed}"))
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(fs_xs()))
                .line_height(px(16.))
                .text_color(t.text_muted)
                .child(icon(IconName::Target, 13.).flex_none())
                .child(div().whitespace_nowrap().child(elapsed))
        });
        let small = |child: AnyElement| {
            div()
                .min_w_0()
                .text_size(px(fs_xs()))
                .line_height(px(16.))
                .child(child)
        };
        div()
            .h_10()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .pl_1()
            .pr_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(project)
                    .child(small(s.worktree_pick))
                    .children(s.worktree.map(small)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(s.plan)
                    .children(goal)
                    .children(s.queued)
                    .child(machine),
            )
    }
}
