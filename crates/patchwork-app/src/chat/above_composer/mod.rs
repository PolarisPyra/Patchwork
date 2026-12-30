//! What sits between the transcript and the composer.
//!
//! The waiting request, the plan, the goal, the agent's questions, queued messages, the chat
//! carried on in a terminal, and the strips about the chat's folder and worktree.

pub mod approval_banner;
pub mod agent_questions;
pub mod goal_bar;
pub mod in_terminal;
pub mod interrupted_reply;
pub mod missing_folder;
pub mod plan_steps;
pub mod proposed_plan;
pub mod queued_messages;
pub mod secret_request;
pub mod worktree_status;

use gpui::{Div, FontWeight, Role, div, prelude::*, px};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_sm, radius_sm};
use quilt::button::Button;

/// A strip above the composer: `title` and `subtitle` beside `icon`, with `action` at the end.
pub(super) fn notice_strip(
    id: &'static str,
    icon_name: IconName,
    title: String,
    subtitle: impl IntoElement,
    action: Button,
    t: &Theme,
) -> Div {
    div()
        .mb_1p5()
        .overflow_hidden()
        .rounded(px(radius_sm()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .text_size(px(fs_sm()))
        .child(
            div()
                .id(id)
                .role(Role::Status)
                .flex()
                .flex_wrap()
                .min_h_9()
                .py_1()
                .min_w_0()
                .items_center()
                .gap_x_2()
                .gap_y_1()
                // The strip's `overflow_hidden` clips to a rectangle, so the row rounds its
                // own corners to match the strip's.
                .rounded(px(radius_sm()))
                .bg(t.bg_app)
                .px_2p5()
                .child(icon(icon_name, 13.).flex_none().text_color(t.text_subtle))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(title),
                )
                .child(subtitle)
                .child(div().ml_auto().flex_none().child(action)),
        )
}
