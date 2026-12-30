//! The workspace row's tasks button opens the task list in a card over the chat, above the row.
//!
//! The plan belongs to the turn, not to one reply. A steer sent while the turn runs carries the
//! turn on, so the plan written before it stays until the agent writes a new one. A turn the app's closing cut off keeps its plan
//! while it waits to be resumed, and the replies that resume it show it until the agent writes a
//! new one.

use std::collections::HashMap;
use std::time::Duration;

use quilt::Sizable as _;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use quilt::ScrollableElement as _;
use gpui::{AnyElement, Role, SharedString, deferred, div, prelude::*, px, relative};
use patchwork_client::AppState;
use patchwork_client::local::core::chats::{Chat, Message, PlanStep, Role as MessageRole, StepStatus};
use patchwork_ui::icons::{IconName, Spinner, icon};
use patchwork_ui::text::markdown::markdown;
use patchwork_ui::{Theme, fs_sm, fs_xs, radius_lg};

use super::draft::Composer;

/// How long a finished plan stays before it folds away.
const FOLD_MS: u64 = 1200;

/// The tasks button's own state for each chat, kept on the composer, so opening or closing one
/// chat's tasks leaves the others as they were.
#[derive(Debug, Default)]
pub(crate) struct PlanState {
    chats: HashMap<String, ChatPlan>,
}

/// The tasks button's state in one chat.
#[derive(Debug, Default)]
struct ChatPlan {
    /// The user expanded the checklist.
    open: bool,
    /// The reply whose plan the button shows.
    shown: Option<String>,
    /// The steps the shown plan held when it folded away.
    folded: Option<String>,
    /// The steps a fold is waiting on.
    fold_queued: Option<String>,
}

/// The reply holding the turn's plan, and whether the turn still goes on: a reply runs, or the
/// last one was cut off and waits to be resumed. The plan is the newest one written since the
/// person's last message, a steer not counting as one: it goes on with the same turn.
fn turn_plan(chat: &Chat) -> Option<(&Message, bool)> {
    let holder = chat
        .messages
        .iter()
        .rev()
        .filter(|m| !m.queued)
        .take_while(|m| m.role != MessageRole::User || m.steer)
        .find(|m| m.role == MessageRole::Assistant && !m.plan.is_empty())?;
    let live = chat.is_replying() || chat.resumable_reply().is_some();
    Some((holder, live))
}

/// The turn's plan, as the button takes it.
#[derive(Debug)]
pub(super) struct TurnPlan {
    /// The chat it is in.
    chat_id: String,
    /// The reply that holds it.
    id: String,
    steps: Vec<PlanStep>,
    /// The turn still goes on.
    live: bool,
}

impl TurnPlan {
    /// The plan of `chat`'s current turn, if it has one.
    pub(super) fn of(chat: &Chat) -> Option<Self> {
        turn_plan(chat).map(|(holder, live)| Self {
            chat_id: chat.id.clone(),
            id: holder.id.clone(),
            steps: holder.plan.clone(),
            live,
        })
    }
}

fn steps_key(steps: &[PlanStep]) -> String {
    steps
        .iter()
        .map(|s| format!("{:?} {}", s.status, s.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn done_count(steps: &[PlanStep]) -> usize {
    steps
        .iter()
        .filter(|s| s.status == StepStatus::Done)
        .count()
}

impl Composer {
    /// The steps the button shows. A finished plan, or one whose turn ended, folds away after a
    /// moment unless "Keep task list open when done" is on and the checklist is currently open; a
    /// new plan brings it back. Plans that ended before the chat was opened are not shown.
    fn plan_steps(
        &mut self,
        plan: TurnPlan,
        cx: &mut Context<Self>,
    ) -> (Vec<PlanStep>, bool, String) {
        let TurnPlan {
            chat_id,
            id,
            steps,
            live,
        } = plan;
        let keep_finished = AppState::get(cx).settings.keep_finished_tasks;
        let state = self.plan.chats.entry(chat_id.clone()).or_default();
        if live && state.shown.as_deref() != Some(id.as_str()) {
            state.shown = Some(id.clone());
            state.folded = None;
            state.fold_queued = None;
        }
        if state.shown.as_deref() != Some(id.as_str()) {
            return (Vec::new(), false, String::new());
        }
        let key = steps_key(&steps);
        let over = !live || steps.iter().all(|s| s.status == StepStatus::Done);
        if !over || (keep_finished && state.open) {
            state.folded = None;
            state.fold_queued = None;
            return (steps, over, key);
        }
        if state.folded.as_deref() == Some(key.as_str()) {
            return (Vec::new(), over, key);
        }
        if state.fold_queued.as_deref() != Some(key.as_str()) {
            state.fold_queued = Some(key.clone());
            let timer_key = key.clone();
            patchwork_ui::tasks::after(cx, Duration::from_millis(FOLD_MS), move |this, cx| {
                let Some(state) = this.plan.chats.get_mut(&chat_id) else {
                    return;
                };
                if state.fold_queued.as_deref() == Some(timer_key.as_str())
                    && state.shown.as_deref() == Some(id.as_str())
                {
                    state.folded = Some(timer_key);
                    state.open = false;
                    cx.notify();
                }
            });
        }
        (steps, over, key)
    }

    /// The tasks button, and the checklist that floats above the row while it is open, while the
    /// turn has a plan.
    pub(super) fn plan_parts(
        &mut self,
        plan: Option<TurnPlan>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>) {
        let Some(plan) = plan else {
            return (None, None);
        };
        let chat_id = plan.chat_id.clone();
        let (steps, over, key) = self.plan_steps(plan, cx);
        let Some(state) = self.plan.chats.get_mut(&chat_id) else {
            return (None, None);
        };
        if steps.is_empty() {
            state.open = false;
            return (None, None);
        }
        let open = state.open;
        let done = done_count(&steps);
        let label = format!("Tasks {done} of {} done", steps.len());
        let button = patchwork_ui::button("plan-steps")
            .custom(ButtonCustomVariant::new(cx).foreground(t.text))
            .accessibility_label(label.clone())
            .tooltip(label)
            .aria_expanded(open)
            .h_full()
            .px_0()
            .line_height(px(16.))
            .text_color(if open { t.text } else { t.text_muted })
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .child(icon(IconName::ListChecks, 13.).flex_none())
                    .child(
                        div()
                            .whitespace_nowrap()
                            .child(format!("{done}/{}", steps.len())),
                    ),
            );
        let button = button.on_click(cx.listener(move |this, _, _, cx| {
            if let Some(state) = this.plan.chats.get_mut(&chat_id) {
                state.open = !state.open;
                if !state.open && over {
                    state.folded = Some(key.clone());
                    state.fold_queued = None;
                }
                cx.notify();
            }
        }));
        let body = open.then(|| plan_overlay(&steps, t).into_any_element());
        (Some(button.into_any_element()), body)
    }
}

fn step_icon(status: StepStatus, t: &Theme) -> AnyElement {
    let slot = div().flex_none().mt_0p5();
    match status {
        StepStatus::Done => slot
            .child(icon(IconName::Check, 14.).text_color(t.accent_text))
            .into_any_element(),
        StepStatus::Running => slot
            .child(Spinner::new().with_size(px(14.)).color(t.accent_text))
            .into_any_element(),
        StepStatus::Error => slot
            .child(icon(IconName::XCircle, 14.).text_color(t.danger))
            .into_any_element(),
        StepStatus::Pending => slot
            .child(icon(IconName::Circle, 14.).text_color(t.text_subtle))
            .into_any_element(),
    }
}

/// The checklist in a card over the chat, above the row it is placed in, so opening it moves
/// nothing below.
fn plan_overlay(steps: &[PlanStep], t: &Theme) -> impl IntoElement + use<> {
    let card = quilt::popover_surface(div(), t)
        .occlude()
        .w_full()
        .overflow_hidden()
        .rounded(px(radius_lg()))
        .child(plan_body(steps, t));
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(relative(1.))
        .pb_1p5()
        .child(deferred(card).with_priority(1))
}

fn plan_body(steps: &[PlanStep], t: &Theme) -> impl IntoElement + use<> {
    div()
        .id("plan-step-list")
        .role(Role::List)
        .aria_label("Tasks")
        .flex()
        .flex_col()
        .gap_1p5()
        .px_3()
        .py_2p5()
        .w_full()
        .max_h_48()
        .text_color(t.text)
        .overflow_y_scrollbar()
        .text_size(px(fs_sm()))
        .children(steps.iter().enumerate().map(|(i, step)| {
            div()
                .id(SharedString::from(format!("plan-step-{i}")))
                .role(Role::ListItem)
                .flex()
                .items_start()
                .gap_2()
                .child(step_icon(step.status, t))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(markdown(step.text.clone(), format!("plan-step-md-{i}"))),
                )
        }))
}
