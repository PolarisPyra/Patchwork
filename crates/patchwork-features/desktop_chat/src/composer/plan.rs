//! The workspace row's tasks button: how far the turn's plan has got, and a popover with its
//! steps.
//!
//! The plan belongs to the turn, not to one reply. A turn the app's closing cut off keeps its
//! plan while it waits to be resumed, and the replies that resume it show it until the agent
//! writes a new one.

// Rust guideline compliant 2026-10-09

use std::time::Duration;

use gpui::component::Sizable as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui::component::popover::Popover;
use gpui::component::scroll::ScrollableElement as _;
use gpui::{Anchor, AnyElement, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{Chat, Message, PlanStep, Role as MessageRole, StepStatus};
use patchwork_design_theme::icons::{IconName, Spinner, icon};
use patchwork_design_theme::{Theme, fs_sm, fs_xs};

use super::draft::Composer;

/// How long a finished plan stays before it folds away.
const FOLD_MS: u64 = 1200;
/// The popover's width.
const POPOVER_W: f32 = 420.;
/// The popover's greatest height; more steps than fit scroll inside it.
const POPOVER_MAX_H: f32 = 360.;
/// The space between the button and the popover above it.
const GAP: f32 = 8.;

/// The tasks button's own state, kept on the composer.
#[derive(Debug, Default)]
pub(crate) struct PlanState {
    /// The popover is open.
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
/// person's last message.
fn turn_plan(chat: &Chat) -> Option<(&Message, bool)> {
    let holder = chat
        .messages
        .iter()
        .rev()
        .filter(|m| !m.queued)
        .take_while(|m| m.role != MessageRole::User)
        .find(|m| m.role == MessageRole::Assistant && !m.plan.is_empty())?;
    let live = chat.is_replying() || chat.resumable_reply().is_some();
    Some((holder, live))
}

/// The turn's plan, as the button takes it.
#[derive(Debug)]
pub(super) struct TurnPlan {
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
    /// The steps the button shows. A finished plan, or one whose turn ended, stays a moment, then
    /// folds away; a new plan brings it back. Plans that ended before the chat was opened are not
    /// shown.
    fn plan_steps(&mut self, plan: Option<TurnPlan>, cx: &mut Context<Self>) -> Vec<PlanStep> {
        let Some(TurnPlan { id, steps, live }) = plan else {
            return Vec::new();
        };
        if live && self.plan.shown.as_deref() != Some(id.as_str()) {
            self.plan.shown = Some(id.clone());
            self.plan.folded = None;
        }
        if self.plan.shown.as_deref() != Some(id.as_str()) {
            return Vec::new();
        }
        let key = steps_key(&steps);
        let over = !live || steps.iter().all(|s| s.status == StepStatus::Done);
        if !over {
            self.plan.folded = None;
            return steps;
        }
        if self.plan.folded.as_deref() == Some(key.as_str()) {
            return Vec::new();
        }
        if self.plan.fold_queued.as_deref() != Some(key.as_str()) {
            self.plan.fold_queued = Some(key.clone());
            patchwork_design_theme::tasks::after(
                cx,
                Duration::from_millis(FOLD_MS),
                move |this, cx| {
                    if this.plan.fold_queued.as_deref() == Some(key.as_str())
                        && this.plan.shown.as_deref() == Some(id.as_str())
                    {
                        this.plan.folded = Some(key);
                        this.plan.open = false;
                        cx.notify();
                    }
                },
            );
        }
        steps
    }

    /// The tasks button and its popover, while the turn has a plan.
    pub(super) fn plan_chip(
        &mut self,
        plan: Option<TurnPlan>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let steps = self.plan_steps(plan, cx);
        if steps.is_empty() {
            self.plan.open = false;
            return None;
        }
        let open = self.plan.open;
        let done = done_count(&steps);
        let label = format!("Tasks {done} of {} done", steps.len());
        let button = patchwork_design_theme::button("plan-steps")
            .custom(ButtonCustomVariant::new(cx).foreground(t.text))
            .accessibility_label(label.clone())
            .tooltip(label)
            .aria_expanded(open)
            .h_5()
            .px_0()
            .text_color(if open { t.text } else { t.text_muted })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .line_height(px(16.))
                    .whitespace_nowrap()
                    .child(icon(IconName::ListChecks, 13.).flex_none())
                    .child(format!("{done}/{}", steps.len())),
            );
        let body = open.then(|| plan_body(&steps, t));
        let composer = cx.entity().downgrade();
        Some(
            Popover::new("plan-popover")
                .anchor(Anchor::BottomRight)
                .offset(px(GAP))
                .open(open)
                .on_open_change(move |&open, _, cx| {
                    _ = composer.update(cx, |c, cx| {
                        c.plan.open = open;
                        cx.notify();
                    });
                })
                .trigger(button)
                .w(px(POPOVER_W))
                .p_0()
                .overflow_hidden()
                .text_color(t.text)
                .children(body)
                .into_any_element(),
        )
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
        .max_h(px(POPOVER_MAX_H))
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
                .child(div().min_w_0().child(step.text.clone()))
        }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use patchwork_client::local::core::chats::{Chat, Message, PlanStep, StepStatus};

    use super::{done_count, turn_plan};

    fn message(id: &str, role: &str, status: &str, plan: &[StepStatus]) -> Arc<Message> {
        let mut m: Message = serde_json::from_str(&format!(
            r#"{{"id":"{id}","role":"{role}","text":"t","createdAt":0,"status":"{status}","parts":[]}}"#
        ))
        .expect("a message");
        m.plan = plan
            .iter()
            .map(|status| PlanStep {
                text: format!("{status:?}"),
                status: *status,
            })
            .collect();
        Arc::new(m)
    }

    fn chat(messages: Vec<Arc<Message>>) -> Chat {
        let mut chat: Chat = serde_json::from_str(
            r#"{"id":"c","title":"t","agent":"claude","createdAt":0,"messages":[]}"#,
        )
        .expect("a chat");
        chat.messages = messages;
        chat
    }

    const PLAN: &[StepStatus] = &[StepStatus::Done, StepStatus::Running];

    #[test]
    fn a_cut_off_turn_keeps_its_plan() {
        let c = chat(vec![
            message("u", "user", "complete", &[]),
            message("r", "assistant", "interrupted", PLAN),
        ]);
        let (holder, live) = turn_plan(&c).expect("a plan");
        assert_eq!(holder.id, "r");
        assert!(live);
    }

    #[test]
    fn a_resumed_reply_shows_the_plan_it_carries_on() {
        let c = chat(vec![
            message("u", "user", "complete", &[]),
            message("r", "assistant", "interrupted", PLAN),
            message("again", "assistant", "streaming", &[]),
        ]);
        let (holder, live) = turn_plan(&c).expect("a plan");
        assert_eq!(holder.id, "r");
        assert!(live);
    }

    #[test]
    fn a_newer_plan_replaces_the_older_one() {
        let c = chat(vec![
            message("u", "user", "complete", &[]),
            message("r", "assistant", "interrupted", PLAN),
            message("again", "assistant", "streaming", &[StepStatus::Pending]),
        ]);
        assert_eq!(turn_plan(&c).expect("a plan").0.id, "again");
    }

    #[test]
    fn a_new_message_starts_without_the_last_turns_plan() {
        let c = chat(vec![
            message("r", "assistant", "complete", PLAN),
            message("u", "user", "complete", &[]),
            message("s", "assistant", "streaming", &[]),
        ]);
        assert!(turn_plan(&c).is_none());
    }

    #[test]
    fn a_finished_turn_is_not_live() {
        let c = chat(vec![
            message("u", "user", "complete", &[]),
            message("r", "assistant", "complete", PLAN),
        ]);
        assert!(!turn_plan(&c).expect("a plan").1);
    }

    #[test]
    fn a_queued_message_does_not_end_the_turn() {
        let mut queued: Message = (*message("q", "user", "complete", &[])).clone();
        queued.queued = true;
        let c = chat(vec![
            message("u", "user", "complete", &[]),
            message("r", "assistant", "streaming", PLAN),
            Arc::new(queued),
        ]);
        assert_eq!(turn_plan(&c).expect("a plan").0.id, "r");
    }

    #[test]
    fn only_done_steps_count() {
        let steps: Vec<PlanStep> = [StepStatus::Done, StepStatus::Error, StepStatus::Pending]
            .iter()
            .map(|status| PlanStep {
                text: String::new(),
                status: *status,
            })
            .collect();
        assert_eq!(done_count(&steps), 1);
    }
}
