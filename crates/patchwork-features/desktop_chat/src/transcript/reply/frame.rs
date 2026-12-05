//! The top and bottom of a reply: who sent it, and its actions, files and usage.

// Rust guideline compliant 2026-11-29

use crate::prelude::*;
use patchwork_client::AppState;
use patchwork_services::platform::now_ms;
use super::pieces::is_open;
use super::pieces::action_button;
use gpui::component::Icon;
use gpui::component::alert::Alert;
use gpui::component::button::Button;
use gpui::component::collapsible::Collapsible;
use gpui::component::clipboard::Clipboard;
use gpui::component::shimmer::ShimmerText;
use gpui::{AnyElement, Div, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{Message, Part, Role as MessageRole, Chat};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xs};
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use patchwork_design_theme::text::{format_clock, full_elapsed};
use patchwork_design_theme::icons::icon;
use crate::window::{ReplyNotice};
use patchwork_design_theme::chat::{
    turn_contents::FoldSummary, turn_contents::fold_head_of, turn_contents::fold_layout_of,
    turn_contents::steps_of,
};
use super::{approvals, changed_files, checks, review};
use crate::above_composer::interrupted_reply;

/// What sits under a reply's steps: approvals from before they had a place in the timeline, its
/// files, checks and review, a refusal or error, and its actions.
pub(super) fn foot<W: ChatWindow>(
    w: &W,
    chat: &Chat,
    m: &Message,
    previous: Option<&Message>,
    actions: bool,
    t: &Theme,
    cx: &mut Context<W>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    // Replies saved before approvals had their place in the timeline show them here.
    let loose: Vec<&str> = m
        .approvals
        .iter()
        .filter(|a| {
            !m.parts
                .iter()
                .any(|p| matches!(p, Part::Approval { id } if id == &a.id))
        })
        .map(|a| a.id.as_str())
        .collect();
    if !loose.is_empty() {
        out.push(approvals::approvals(w, m, &loose, t, cx).into_any_element());
    }
    out.extend(changed_files::reply_files(w, m, t, cx).map(IntoElement::into_any_element));
    out.extend(checks::checks_card(w, m, t, cx).map(IntoElement::into_any_element));
    out.extend(review::review_card(w, m, t, cx).map(IntoElement::into_any_element));
    if let Some(refusal) = &m.refusal {
        out.push(
            refusal_alert(&m.id, refusal.category.as_deref(), &refusal.explanation, t)
                .into_any_element(),
        );
    }
    let resumable = chat
        .resumable_reply()
        .is_some_and(|last| last.id == m.id && !crate::window::is_working(chat));
    let mut row_retry = None;
    if let Some(error) = &m.error {
        // A reply that failed before writing anything has no action row, so its Retry sits under
        // the error, in the resume row when the reply has one.
        let retry = previous
            .filter(|p| {
                p.role == MessageRole::User
                    && actions
                    && !m.is_streaming()
                    && m.text.trim().is_empty()
            })
            .map(|p| {
                let retry_id = p.id.clone();
                retry_button(&m.id).on_click(cx.listener(move |w, _, _, cx| {
                    if let Some(p) = w.message(&retry_id) {
                        let (text, attachments) = (p.text.clone(), p.attachments.clone());
                        w.send(text, attachments, None, None, cx);
                    }
                }))
            });
        let retry = if resumable {
            row_retry = retry;
            None
        } else {
            retry
        };
        out.push(error_callout(&m.id, error, retry, t).into_any_element());
    }
    if let Some(row) =
        interrupted_reply::resume_row(&w.core, &w.composer, chat, m, row_retry, t, cx)
    {
        out.push(row.into_any_element());
    }
    if actions && !m.cut_off && !m.text.trim().is_empty() {
        let streaming = m.is_streaming();
        // The buttons find their message when clicked, so drawing does not copy its text.
        let retry = previous
            .filter(|p| p.role == MessageRole::User)
            .map(|p| p.id.clone());
        let (chat_id, message_id) = (chat.id.clone(), m.id.clone());
        let clock = match w.core.room_author(chat, &m.id) {
            Some(author) => format!("{author} · {}", format_clock(m.created_at)),
            None => format_clock(m.created_at),
        };
        // In a worktree, a second button forks the other way than the setting.
        let other_fork = w.chat_folder().map(|_| {
            let new =
                chat.project_id.is_none() || !AppState::get(cx).settings.worktrees.fork_into_new;
            let label = if new {
                "Fork into a new worktree"
            } else {
                "Fork into the same worktree"
            };
            let (chat_id, message_id) = (chat_id.clone(), message_id.clone());
            action_button(format!("fork-other-{}", m.id), label, IconName::GitFork, t).on_click(
                cx.listener(move |w, _, _, cx| {
                    w.fork(&chat_id, &message_id, Some(new), cx);
                }),
            )
        });
        let copy_id = m.id.clone();
        out.push(
            div()
                .flex()
                .items_center()
                .when(streaming, gpui::Styled::invisible)
                .child({
                    let window = cx.entity().downgrade();
                    Clipboard::new(SharedString::from(format!("copy-{}", m.id)))
                        .label("Copy")
                        .value_fn(move |_, cx| {
                            window
                                .upgrade()
                                .and_then(|w| w.read(cx).message(&copy_id).map(|m| m.text.clone()))
                                .unwrap_or_default()
                                .into()
                        })
                })
                .children(retry.map(|retry_id| {
                    action_button(
                        format!("retry-{}", m.id),
                        "Retry",
                        IconName::ArrowClockwise,
                        t,
                    )
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(p) = w.message(&retry_id) {
                            let (text, attachments) = (p.text.clone(), p.attachments.clone());
                            w.send(text, attachments, None, None, cx);
                        }
                    }))
                }))
                .child(
                    action_button(format!("fork-{}", m.id), "Fork", IconName::GitFork, t).on_click(
                        cx.listener(move |w, _, _, cx| w.fork(&chat_id, &message_id, None, cx)),
                    ),
                )
                .children(other_fork)
                .child(
                    div()
                        .ml_1p5()
                        .h_6()
                        .flex()
                        .items_center()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(clock),
                )
                .into_any_element(),
        );
    }
    out
}

/// The first line of a refusal's callout, with the policy area when the agent named one.
fn refusal_title(category: Option<&str>) -> String {
    match category {
        Some(category) => format!("Blocked by a safety classifier · {category}"),
        None => "Blocked by a safety classifier".to_owned(),
    }
}

/// The callout under a reply a safety classifier stopped: what stopped it, then why.
fn refusal_alert(id: &str, category: Option<&str>, explanation: &str, t: &Theme) -> Alert {
    let title = refusal_title(category);
    Alert::warning(
        SharedString::from(format!("refusal-{id}")),
        explanation.to_owned(),
    )
    .icon(Icon::from(IconName::ShieldWarning).text_color(t.warning))
    .title(title)
    .small()
    .bg(t.warning_soft)
    .border_color(t.warning)
    .text_color(t.text)
    .text_size(px(fs_sm()))
}

/// The Retry button of the error callout under reply `id`, before it is told what to send again.
fn retry_button(id: &str) -> Button {
    patchwork_design_theme::action_button(SharedString::from(format!("error-retry-{id}")))
        .accessibility_label("Send the message again")
        .child("Retry")
}

/// The callout under a reply that failed: what went wrong, with `retry` under it.
fn error_callout(id: &str, error: &str, retry: Option<Button>, t: &Theme) -> Div {
    let alert = Alert::error(SharedString::from(format!("error-{id}")), error.to_owned())
        .icon(Icon::from(IconName::Warning).text_color(t.danger))
        .small()
        .bg(t.danger_soft)
        .border_color(t.danger)
        .text_color(t.danger)
        .text_size(px(fs_sm()));
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .w_full()
        .child(div().w_full().child(alert))
        .children(retry)
}

/// The button that folds and unfolds the steps of reply `id`: what the turn did, then what
/// pressing it does, then a caret when there are steps to show.
///
/// It is the trigger of the reply's [`Collapsible`], and takes its click from the caller.
fn fold_trigger(id: &str, head: FoldSummary, actions: usize, open: bool, t: &Theme) -> Button {
    patchwork_design_theme::button(SharedString::from(format!("fold-{id}")))
        .text()
        .accessibility_label(head.label.clone())
        .aria_expanded(open)
        .h_6()
        .text_color(t.text_muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_md()))
                .child(head.label)
                .children(
                    head.action
                        .map(|a| div().text_color(t.text_subtle).child(format!("· {a}"))),
                )
                .when(actions > 0, |b| {
                    b.child(icon(
                        if open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretRight
                        },
                        13.,
                    ))
                }),
        )
}

/// What a running reply's head line says after "Working for 12s".
fn notice_text(notice: &ReplyNotice) -> String {
    match notice {
        ReplyNotice::Retrying(reason, Some(attempt), Some(max)) => {
            format!("· Retrying, {reason} ({attempt}/{max})")
        }
        ReplyNotice::Retrying(reason, _, _) => format!("· Retrying, {reason}"),
        ReplyNotice::Quiet(since) => format!(
            "· No output for {}",
            full_elapsed(now_ms().saturating_sub(*since))
        ),
    }
}

/// The reply's head line: "Working for 12s" while it streams, else its fold.
pub(super) fn head<W: ChatWindow>(w: &W, m: &Message, t: &Theme, cx: &mut Context<W>) -> Div {
    let streaming = m.is_streaming();
    let notes = w.shows_notes(cx);
    let steps = crate::transcript::message_list::plan_for(w, m, notes)
        .and_then(|plan| plan.steps(m))
        .unwrap_or_else(|| steps_of(m, notes));
    let layout = fold_layout_of(m, &steps, streaming);
    let open = is_open(w, m);
    let author = w
        .chat
        .as_ref()
        .and_then(|chat| w.core.room_author(chat, &m.id));
    let head_box = |row: AnyElement| {
        div()
            // A row, so the fold's button takes its words' width and starts where "Working for"
            // did, not stretched across with its words in the middle.
            .flex()
            .mb_1p5()
            .border_b_1()
            .border_color(t.border)
            .pt_1()
            .pb_2()
            .child(row)
    };
    if streaming {
        head_box(
            div()
                .id(SharedString::from(format!("status-{}", m.id)))
                .role(Role::Status)
                .h_6()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_md()))
                .text_color(t.text_muted)
                // A fixed id keeps the sweep going as the seconds tick over.
                .child(
                    ShimmerText::new(format!(
                        "{}Working for {}",
                        author.map_or_else(String::new, |author| format!("{author} · ")),
                        full_elapsed(now_ms().saturating_sub(m.created_at))
                    ))
                    .id(SharedString::from(format!("working-{}", m.id))),
                )
                .children(
                    w.notices.get(&m.id).map(|(_, notice)| {
                        div().text_color(t.text_subtle).child(notice_text(notice))
                    }),
                )
                .into_any_element(),
        )
    } else {
        let head = fold_head_of(m, layout.actions, open);
        let id = m.id.clone();
        let trigger = fold_trigger(&m.id, head, layout.actions, open, t).on_click(cx.listener(
            move |w, _, _, cx| {
                if !w.transcript.open_folds.remove(&id) {
                    w.transcript.open_folds.insert(id.clone());
                }
                cx.notify();
            },
        ));
        // The steps the fold shows are rows of the transcript's list, cut again when the fold
        // opens or closes, so the collapsible holds the trigger and the list holds its content.
        head_box(
            Collapsible::new()
                .open(open)
                .child(trigger)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{error_callout, fold_trigger, refusal_alert, refusal_title, retry_button};
    use gpui::component::collapsible::Collapsible;
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{Bounds, Pixels, TestAppContext, Window, div, prelude::*, px};
    use patchwork_design_theme::Theme;
    use patchwork_design_theme::chat::turn_contents::FoldSummary;

    /// The width of the column the callout is drawn in.
    const COLUMN: f32 = 480.;

    /// A refusal's callout in a column as a reply's, saying `explanation`.
    struct Callout(&'static str);

    impl Render for Callout {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(COLUMN))
                .child(div().id("callout").test_support().child(refusal_alert(
                    "m1",
                    Some("cyber"),
                    self.0,
                    &Theme::dark(),
                )))
        }
    }

    /// Where the callout is drawn when it says `explanation`.
    fn drawn(cx: &mut TestAppContext, explanation: &'static str) -> Bounds<Pixels> {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        let (_, cx) = cx.add_window_view(move |_, _| Callout(explanation));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("callout").bounds()
        })
    }

    #[test]
    fn a_refusal_names_its_category_when_it_has_one() {
        assert_eq!(
            refusal_title(Some("cyber")),
            "Blocked by a safety classifier · cyber"
        );
        assert_eq!(refusal_title(None), "Blocked by a safety classifier");
    }

    #[gpui::test]
    fn a_refusal_fills_its_column_and_wraps_a_long_explanation(cx: &mut TestAppContext) {
        let short = drawn(cx, "It asked for malware.");
        assert_eq!(short.size.width, px(COLUMN));
        assert!(short.size.height > px(0.));
        let long = drawn(
            cx,
            "The request asked for working code that takes over machines its author does not \
             own, which is outside what this agent writes, however the request is worded.",
        );
        assert_eq!(long.size.width, px(COLUMN));
        assert!(
            long.size.height > short.size.height,
            "a long explanation is cut off: {long:?} against {short:?}"
        );
    }

    /// A failed reply's callout in a column as a reply's, with Retry when `retry` is set, and
    /// how many times Retry was pressed.
    struct Failed {
        retry: bool,
        retried: usize,
    }

    impl Render for Failed {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let retry = self.retry.then(|| {
                retry_button("m1").on_click(cx.listener(|this, _, _, cx| {
                    this.retried += 1;
                    cx.notify();
                }))
            });
            div()
                .w(px(COLUMN))
                .child(div().id("callout").test_support().child(error_callout(
                    "m1",
                    "The agent stopped answering.",
                    retry,
                    &Theme::dark(),
                )))
        }
    }

    #[gpui::test]
    fn an_error_fills_its_column_and_its_retry_sends_again(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        let (view, cx) = cx.add_window_view(|_, _| Failed {
            retry: true,
            retried: 0,
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            let callout = window.find("callout").bounds();
            let retry = window.find("error-retry-m1").bounds();
            assert_eq!(callout.size.width, px(COLUMN));
            // Retry sits under the alert, at the leading edge.
            assert_eq!(retry.left(), callout.left());
            assert!(retry.top() > callout.top(), "{retry:?} in {callout:?}");
            assert!(retry.bottom() <= callout.bottom());
            window.click("error-retry-m1", cx);
        });
        assert_eq!(view.read_with(cx, |v, _| v.retried), 1);
    }

    #[gpui::test]
    fn an_error_without_retry_is_the_alert_alone(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        let (_, cx) = cx.add_window_view(|_, _| Failed {
            retry: false,
            retried: 0,
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("callout").bounds().size.width, px(COLUMN));
            assert!(window.try_find("error-retry-m1").is_none());
        });
    }

    /// A settled reply's head in a row as the transcript's, owning whether its steps show.
    struct Fold {
        open: bool,
    }

    impl Render for Fold {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let head = FoldSummary {
                label: "Worked for 12s".into(),
                action: Some(if self.open { "Hide steps" } else { "3 steps" }.into()),
            };
            let trigger = fold_trigger("m1", head, 3, self.open, &Theme::dark()).on_click(
                cx.listener(|this, _, _, cx| {
                    this.open = !this.open;
                    cx.notify();
                }),
            );
            div().w(px(COLUMN)).flex().child(
                div()
                    .id("fold")
                    .test_support()
                    .child(Collapsible::new().open(self.open).child(trigger)),
            )
        }
    }

    #[gpui::test]
    fn a_fold_opens_on_a_click_and_closes_from_the_keyboard(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        let (view, cx) = cx.add_window_view(|_, _| Fold { open: false });
        cx.update(|window, cx| {
            window.render_frame(cx);
            let fold = window.find("fold").bounds();
            // The head is as wide as its words, not stretched across the reply.
            assert!(fold.size.width < px(COLUMN), "{fold:?}");
            assert!(fold.size.height > px(0.));
            window.click("fold-m1", cx);
        });
        assert!(view.read_with(cx, |v, _| v.open));
        cx.update(|window, cx| {
            window.render_frame(cx);
            // Tab reaches the head, and Enter and Space press it.
            window.activate_window();
            window.focus_next(cx);
            window.render_frame(cx);
            assert!(window.focused(cx).is_some());
            window.press("enter", cx);
        });
        assert!(!view.read_with(cx, |v, _| v.open));
        cx.update(|window, cx| window.press("space", cx));
        assert!(view.read_with(cx, |v, _| v.open));
    }
}
