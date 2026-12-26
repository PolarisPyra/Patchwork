//! The row on the composer's outer frame, as the web's workspace row: the chat's project, which
//! opens a list to move to another, the worktree, and the machine the chat runs on.

use gpui::{AnyElement, Div, Window, div, prelude::*, px};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_xs};
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::icons::icon;
use patchwork_ui::text::full_elapsed;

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
    /// Inline agent selection trigger shown when granular chats are enabled.
    pub granular: Option<(String, String)>,
    pub tight: bool,
    pub compact_layout: bool,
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
        let tight = s.tight;
        let compact = tight || s.compact_layout;
        let row_h = if compact { 26. } else { TRIGGER_H };
        let name = match &s.project {
            Some((name, _)) => name.clone(),
            None => "No project".to_owned(),
        };
        let project = patchwork_ui::button("project")
            .custom(ButtonCustomVariant::new(cx).foreground(fg))
            .accessibility_label(format!("Select project, current: {name}"))
            .h(px(row_h))
            .min_w_0()
            .max_w(px(if tight { 120. } else { 300. }))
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
                    .child(icon(IconName::CaretDown, 12.).flex_none()),
            );
        let project = self
            .host
            .picks_project(cx)
            .then(|| self.chip_with_menu(Menu::Project, project, picks, false, t, window, cx));
        // Muted at rest, the full text on hover, with no fill.
        let machine = patchwork_ui::button("machine")
            .custom(ButtonCustomVariant::new(cx).foreground(fg))
            .accessibility_label("Machine")
            .tooltip("Machine")
            .h(px(row_h))
            .w_5()
            .px_0()
            .line_height(px(16.))
            .text_color(t.text_muted)
            .child(icon(IconName::Desktop, 13.).flex_none())
            .on_click(cx.listener(|_, _, _, cx| {
                // Settings' Devices pane, where the machines are added and picked.
                cx.emit(crate::chat::host::ChatEvent::OpenSettings("ssh"));
            }));
        let goal = s.goal_seconds.map(|seconds| {
            let elapsed = full_elapsed(seconds * 1000);
            div()
                .id("goal-time")
                .role(gpui::Role::Status)
                .aria_label(format!("Goal time: {elapsed}"))
                .h(px(row_h))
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
        let granular = s.granular.map(|(label, tip)| {
            patchwork_ui::button("granular-inline")
                .custom(ButtonCustomVariant::new(cx).foreground(fg))
                .accessibility_label(tip.clone())
                .tooltip(tip)
                .h(px(row_h))
                .px_0()
                .rounded(px(patchwork_ui::radius()))
                .line_height(px(16.))
                .text_color(t.text_muted)
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .text_size(px(fs_xs()))
                        .child(div().whitespace_nowrap().child(label)),
                )
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(crate::chat::host::ChatEvent::OpenGranular);
                }))
        });
        let item_slot = |child: AnyElement| {
            div()
                .h(px(row_h))
                .flex_none()
                .flex()
                .items_center()
                .text_size(px(fs_xs()))
                .line_height(px(16.))
                .child(child)
        };
        let worktree_slot = |child: AnyElement| {
            div()
                .min_h(px(row_h))
                .min_w_0()
                .flex()
                .items_center()
                .text_size(px(fs_xs()))
                .line_height(px(16.))
                .child(child)
        };
        let has_project = project.is_some();
        div()
            .when(compact, |d| d.min_h_8().py_0p5())
            .when(!compact, |d| d.min_h_10().py_1())
            .flex_none()
            .min_w_0()
            .flex()
            .when(tight, gpui::Styled::flex_wrap)
            .items_center()
            .justify_between()
            .gap_x_1()
            .when(tight, gpui::Styled::gap_y_0p5)
            .when(!tight, gpui::Styled::gap_y_1)
            .when(has_project, gpui::Styled::pl_1)
            .when(!has_project, gpui::Styled::pl_2p5)
            .pr_1p5()
            .child(
                div()
                    .when(!tight, gpui::Styled::flex_1)
                    .min_w_0()
                    .when(tight, gpui::Styled::max_w_full)
                    .flex()
                    .when(tight, gpui::Styled::flex_wrap)
                    .items_center()
                    .when(tight, |d| d.gap_x_1p5().gap_y_0p5())
                    .when(!tight, |d| d.gap_x_2().gap_y_1())
                    .children(project)
                    .child(item_slot(s.worktree_pick))
                    .children(s.worktree.map(worktree_slot)),
            )
            .child(
                div()
                    .when(!tight, gpui::Styled::flex_none)
                    .when(tight, |d| {
                        d.ml_auto().min_w_0().max_w_full().flex_wrap().justify_end()
                    })
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .children(s.plan.map(item_slot))
                    .children(goal)
                    .children(granular)
                    .child(machine),
            )
    }
}
