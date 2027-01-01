//! The approvals waiting across chats, each with the chat it is in, and Allow and Deny.

use crate::shared::prefs::MobilePrefs;
use std::collections::{BTreeMap, HashMap};

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, PendingApproval, Session};
use patchwork_ui::{fs_lg, fs_md, fs_sm, fs_xs, radius, radius_lg, radius_sm, theme};
use crate::shared::{Haptic, TOUCH, UNTITLED, haptic, title_of};
use patchwork_protocol::messages::Question;

use crate::screens::chat::gate;
use crate::shell::Shell;
use crate::ui::markdown;
use crate::ui::{Cx, Ui as _, col, color, icon, input, row, scroll, spacer, text, top_bar};

#[derive(Default)]
pub(crate) struct State {
    drafts: HashMap<String, QuestionDraft>,
}

impl State {
    pub(crate) fn prune(&mut self, waiting: &[PendingApproval]) {
        self.drafts
            .retain(|id, _| waiting.iter().any(|a| &a.id == id));
    }
}

#[derive(Default)]
struct QuestionDraft {
    step: usize,
    choices: HashMap<String, Vec<String>>,
    other_on: HashMap<String, bool>,
    other_text: HashMap<String, String>,
    focus_other: Option<String>,
}

impl QuestionDraft {
    fn values_for(&self, q: &Question) -> Vec<String> {
        let custom = self
            .other_text
            .get(&q.id)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        if q.options.is_empty() {
            return custom.map(|s| vec![s.to_string()]).unwrap_or_default();
        }
        if !q.multi_select {
            if self.other_on.get(&q.id).copied().unwrap_or(false) {
                return custom.map(|s| vec![s.to_string()]).unwrap_or_default();
            }
            return self.choices.get(&q.id).cloned().unwrap_or_default();
        }
        let mut out = self.choices.get(&q.id).cloned().unwrap_or_default();
        if self.other_on.get(&q.id).copied().unwrap_or(false)
            && let Some(text) = custom
        {
            out.push(text.to_string());
        }
        out
    }

    fn all_answers(&self, questions: &[Question]) -> Option<BTreeMap<String, Vec<String>>> {
        let mut answers = BTreeMap::new();
        for q in questions {
            let values = self.values_for(q);
            if values.is_empty() {
                return None;
            }
            answers.insert(q.id.clone(), values);
        }
        Some(answers)
    }
}

fn answer(shell: &mut Shell, approval: &PendingApproval, allow: bool, cx: &mut Cx<'_>) {
    if gate(shell, "answer approvals", Features::APPROVALS, cx) {
        haptic(Haptic::VirtualKey, cx);
        let weak = cx.entity().downgrade();
        Session::answer(approval, allow, cx, move |err, cx| refused(&weak, &err, cx));
        shell.refresh();
    }
}

fn refused(weak: &gpui::WeakEntity<Shell>, err: &str, cx: &mut App) {
    let _ = weak.update(cx, |shell, cx| {
        shell.toast(format!("Couldn't answer: {err}"), None, cx);
        shell.refresh();
    });
}

fn is_answering(approval: &PendingApproval, cx: &App) -> bool {
    Session::get(cx).approvals.answering.contains(&approval.id)
}

fn submit_questions(
    shell: &mut Shell,
    approval: &PendingApproval,
    answers: BTreeMap<String, Vec<String>>,
    cx: &mut Cx<'_>,
) {
    if gate(shell, "answer approvals", Features::APPROVALS, cx) {
        haptic(Haptic::VirtualKey, cx);
        let weak = cx.entity().downgrade();
        Session::answer_questions(approval, answers, cx, move |err, cx| {
            refused(&weak, &err, cx);
        });
        shell.refresh();
    }
}

pub(crate) fn answers(approval: PendingApproval, cx: &App) -> Element {
    let t = theme(cx);
    let busy = is_answering(&approval, cx);
    let denied = approval.clone();
    let mut deny = row()
        .with_key("deny")
        .h(TOUCH)
        .pad_h(20.0)
        .justify("center")
        .radius(radius())
        .bg(t.bg_hover)
        .label("Deny")
        .with_child(text("Deny").size(fs_md()).bold().fg(if busy {
            t.text_subtle
        } else {
            t.text
        }));
    let mut allow = row()
        .with_key("allow")
        .h(TOUCH)
        .pad_h(20.0)
        .justify("center")
        .radius(radius())
        .bg(if busy { t.bg_hover } else { t.accent })
        .label("Allow")
        .with_child(text("Allow").size(fs_md()).bold().fg(if busy {
            t.text_subtle
        } else {
            t.text_on_accent
        }));
    if !busy {
        deny = deny
            .press(t.bg_selected)
            .tap(move |shell, cx| answer(shell, &denied, false, cx));
        allow = allow
            .press(t.accent_hover)
            .tap(move |shell, cx| answer(shell, &approval, true, cx));
    }
    row()
        .gap(8.0)
        .with_child(spacer())
        .with_child(deny)
        .with_child(allow)
}

pub(crate) fn secret_notice(title: &str, cx: &App) -> Element {
    let t = theme(cx);
    col()
        .gap(6.0)
        .with_child(text("Secret requested").size(fs_sm()).bold().fg(t.warning))
        .with_child(text(title.to_string()).size(fs_lg()).bold().fg(t.text))
        .with_child(
            text("Enter this secret on your computer.")
                .size(fs_sm())
                .fg(t.text_muted),
        )
}

pub(crate) fn questionnaire(
    shell: &Shell,
    approval: &PendingApproval,
    interactive: bool,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let total = approval.questions.len();
    let draft = shell.screens.approvals.drafts.get(&approval.id);
    let step = draft.map_or(0, |d| d.step.min(total.saturating_sub(1)));
    let Some(q) = approval.questions.get(step) else {
        return col();
    };
    let header_label = if q.header.trim().is_empty() {
        "Question"
    } else {
        q.header.trim()
    };
    let mut header = row()
        .gap(8.0)
        .with_child(text(header_label).size(fs_sm()).bold().fg(t.text_muted))
        .with_child(spacer());
    if total > 1 {
        header = header.with_child(
            text(format!("{} of {total}", step + 1))
                .size(fs_sm())
                .fg(t.text_muted),
        );
    }
    let mut body = col()
        .gap(10.0)
        .with_child(header)
        .with_child(markdown::inline(
            &q.question,
            fs_lg(),
            t.text,
            true,
            true,
            cx,
        ));

    let chosen = draft
        .and_then(|d| d.choices.get(&q.id))
        .cloned()
        .unwrap_or_default();
    let other_on = draft
        .and_then(|d| d.other_on.get(&q.id))
        .copied()
        .unwrap_or(false);
    let other_text = draft
        .and_then(|d| d.other_text.get(&q.id))
        .cloned()
        .unwrap_or_default();

    let mut options = col().gap(6.0);
    for (ix, opt) in q.options.iter().enumerate() {
        let selected = chosen.iter().any(|c| c == &opt.label);
        let glyph = if selected {
            "check-circle-fill"
        } else if q.multi_select {
            "square"
        } else {
            "circle"
        };
        let tint = if selected { t.accent } else { t.text_subtle };
        let mut copy = col().grow(1.0).gap(2.0).with_child(markdown::inline(
            &opt.label,
            fs_md(),
            t.text,
            false,
            false,
            cx,
        ));
        if !opt.description.trim().is_empty() {
            copy = copy.with_child(markdown::inline(
                opt.description.trim(),
                fs_sm(),
                t.text_muted,
                false,
                false,
                cx,
            ));
        }
        let mut item = row()
            .with_key(format!("opt-{}-{ix}", q.id))
            .min_h(TOUCH)
            .pad_h(10.0)
            .pad_v(8.0)
            .radius(radius_sm())
            .align("start")
            .gap(10.0)
            .label(&if selected {
                format!("{}, selected", opt.label)
            } else {
                opt.label.clone()
            })
            .with_child(icon(glyph, 18.0, tint))
            .with_child(copy);
        if interactive {
            let approval_id = approval.id.clone();
            let qid = q.id.clone();
            let label = opt.label.clone();
            let multi = q.multi_select;
            item = item.press(t.bg_hover).tap(move |shell, cx| {
                haptic(Haptic::VirtualKey, cx);
                let draft = shell
                    .screens
                    .approvals
                    .drafts
                    .entry(approval_id.clone())
                    .or_default();
                if multi {
                    let entry = draft.choices.entry(qid.clone()).or_default();
                    if let Some(pos) = entry.iter().position(|v| v == &label) {
                        entry.remove(pos);
                    } else {
                        entry.push(label.clone());
                    }
                } else {
                    draft.choices.insert(qid.clone(), vec![label.clone()]);
                    draft.other_on.insert(qid.clone(), false);
                }
                shell.refresh();
            });
        }
        options = options.with_child(item);
    }

    if !q.options.is_empty() {
        let glyph = if other_on {
            "check-circle-fill"
        } else if q.multi_select {
            "square"
        } else {
            "circle"
        };
        let tint = if other_on { t.accent } else { t.text_subtle };
        let mut other_row = row()
            .with_key(format!("opt-{}-other", q.id))
            .min_h(TOUCH)
            .pad_h(10.0)
            .pad_v(8.0)
            .radius(radius_sm())
            .gap(10.0)
            .label(if other_on { "Other, selected" } else { "Other" })
            .with_child(icon(glyph, 18.0, tint))
            .with_child(text("Other").size(fs_md()).fg(t.text).grow(1.0));
        if interactive {
            let approval_id = approval.id.clone();
            let qid = q.id.clone();
            let multi = q.multi_select;
            other_row = other_row.press(t.bg_hover).tap(move |shell, cx| {
                haptic(Haptic::VirtualKey, cx);
                let draft = shell
                    .screens
                    .approvals
                    .drafts
                    .entry(approval_id.clone())
                    .or_default();
                if multi {
                    let next = !draft.other_on.get(&qid).copied().unwrap_or(false);
                    draft.other_on.insert(qid.clone(), next);
                    if next {
                        draft.focus_other = Some(qid.clone());
                    }
                } else {
                    draft.choices.remove(&qid);
                    draft.other_on.insert(qid.clone(), true);
                    draft.focus_other = Some(qid.clone());
                }
                shell.refresh();
            });
        }
        options = options.with_child(other_row);
    }

    if (other_on || q.options.is_empty()) && interactive {
        let approval_id = approval.id.clone();
        let qid = q.id.clone();
        let want_focus = draft
            .and_then(|d| d.focus_other.as_deref())
            .is_some_and(|id| id == q.id);
        let focus_approval = approval.id.clone();
        let focus_question = q.id.clone();
        let field = input(&other_text, 0)
            .prop("caret_color", color(t.accent))
            .with_key(format!("input-{}-{}", approval.id, q.id))
            .prop("placeholder", "Type your answer")
            .label("Your answer")
            .prop("placeholder_color", color(t.text_subtle))
            .prop("action", "done")
            .prop("focused", want_focus)
            .size(fs_md())
            .fg(t.text)
            .bg(t.bg_input)
            .radius(radius_lg())
            .min_h(TOUCH)
            .pad_h(12.0)
            .pad_v(10.0)
            .on_focus(move |shell, focused, _| {
                if focused
                    && let Some(d) = shell.screens.approvals.drafts.get_mut(&focus_approval)
                    && d.focus_other.as_deref() == Some(focus_question.as_str())
                {
                    d.focus_other = None;
                }
            })
            .on_text(move |shell, value, _| {
                let draft = shell
                    .screens
                    .approvals
                    .drafts
                    .entry(approval_id.clone())
                    .or_default();
                if draft.other_text.get(&qid).map(String::as_str) != Some(value.as_str()) {
                    draft.other_text.insert(qid.clone(), value);
                    shell.refresh();
                }
            })
            .on_submit(|_, _| loom_android::call("keyboard_hide", ""));
        options = options.with_child(field);
    }

    body = body.with_child(options);

    if interactive {
        let busy = is_answering(approval, cx);
        let current_ready = draft.is_some_and(|d| !d.values_for(q).is_empty());
        let all_ready = draft
            .and_then(|d| d.all_answers(&approval.questions))
            .filter(|_| !busy);
        let dismissed = approval.clone();
        let mut dismiss = row()
            .with_key("dismiss")
            .h(TOUCH)
            .pad_h(20.0)
            .justify("center")
            .radius(radius())
            .bg(t.bg_hover)
            .label("Dismiss")
            .with_child(text("Dismiss").size(fs_md()).bold().fg(if busy {
                t.text_subtle
            } else {
                t.text
            }));
        if !busy {
            dismiss = dismiss
                .press(t.bg_selected)
                .tap(move |shell, cx| answer(shell, &dismissed, false, cx));
        }
        let mut actions = row().gap(8.0).with_child(dismiss);
        actions = actions.with_child(spacer());
        if step > 0 {
            let approval_id = approval.id.clone();
            actions = actions.with_child(
                row()
                    .with_key("back")
                    .h(TOUCH)
                    .pad_h(20.0)
                    .justify("center")
                    .radius(radius())
                    .bg(t.bg_hover)
                    .press(t.bg_selected)
                    .label("Back")
                    .with_child(text("Back").size(fs_md()).bold().fg(t.text))
                    .tap(move |shell, _| {
                        let draft = shell
                            .screens
                            .approvals
                            .drafts
                            .entry(approval_id.clone())
                            .or_default();
                        draft.step = draft.step.saturating_sub(1);
                        shell.refresh();
                    }),
            );
        }
        if step + 1 < total {
            let approval_id = approval.id.clone();
            let mut next_btn = row()
                .with_key("next")
                .h(TOUCH)
                .pad_h(20.0)
                .justify("center")
                .radius(radius())
                .bg(if current_ready { t.accent } else { t.bg_hover })
                .label(if current_ready {
                    "Next"
                } else {
                    "Next, answer this question first"
                })
                .with_child(text("Next").size(fs_md()).bold().fg(if current_ready {
                    t.text_on_accent
                } else {
                    t.text_subtle
                }));
            if current_ready {
                next_btn = next_btn.press(t.accent_hover).tap(move |shell, cx| {
                    haptic(Haptic::VirtualKey, cx);
                    let draft = shell
                        .screens
                        .approvals
                        .drafts
                        .entry(approval_id.clone())
                        .or_default();
                    draft.step = (draft.step + 1).min(total.saturating_sub(1));
                    shell.refresh();
                });
            }
            actions = actions.with_child(next_btn);
        } else {
            let ready = all_ready.is_some();
            let mut submit_btn = row()
                .with_key("submit")
                .h(TOUCH)
                .pad_h(20.0)
                .justify("center")
                .radius(radius())
                .bg(if ready { t.accent } else { t.bg_hover })
                .label(if ready || busy {
                    "Submit"
                } else {
                    "Submit, answer every question first"
                })
                .with_child(text("Submit").size(fs_md()).bold().fg(if ready {
                    t.text_on_accent
                } else {
                    t.text_subtle
                }));
            if let Some(answers_map) = all_ready {
                let submitted = approval.clone();
                submit_btn = submit_btn.press(t.accent_hover).tap(move |shell, cx| {
                    if MobilePrefs::get(cx).confirm_answers {
                        let request = submitted.clone();
                        let answers = answers_map.clone();
                        shell.show_confirm(
                            crate::shell::Confirm {
                                title: "Send your answers?".into(),
                                message: None,
                                action: "Send".into(),
                                danger: false,
                                act: std::rc::Rc::new(move |shell, cx| {
                                    submit_questions(shell, &request, answers.clone(), cx);
                                }),
                            },
                            cx,
                        );
                    } else {
                        submit_questions(shell, &submitted, answers_map.clone(), cx);
                    }
                });
            }
            actions = actions.with_child(submit_btn);
        }
        body = body.with_child(actions);
    }

    body
}

fn card(shell: &Shell, approval: &PendingApproval, cx: &App) -> Element {
    let t = theme(cx);
    let target_chat_id = approval
        .parent_chat_id
        .as_deref()
        .unwrap_or(&approval.chat_id);
    let chat = Session::get(cx)
        .chats
        .find(target_chat_id)
        .map_or_else(|| UNTITLED.to_string(), title_of);
    let open_id = target_chat_id.to_string();
    let open_label = format!("Open {chat}");
    let mut card = col()
        .with_key(format!("a:{}:{}", approval.chat_id, approval.id))
        .bg(t.bg_panel)
        .radius(radius_lg())
        .pad(16.0)
        .gap(8.0)
        .with_child(
            row()
                .min_h(TOUCH)
                .align("center")
                .press(t.bg_hover)
                .label(&open_label)
                .with_child(text(chat).size(fs_sm()).fg(t.text_muted).lines(1).grow(1.0))
                .tap(move |shell, cx| shell.open_chat(open_id.clone(), cx)),
        );
    if approval.secret {
        return card.with_child(secret_notice(&approval.title, cx));
    }
    if !approval.questions.is_empty() {
        return card.with_child(questionnaire(shell, approval, true, cx));
    }
    card = card.with_child(markdown::inline(
        &approval.title,
        fs_lg(),
        t.text,
        true,
        true,
        cx,
    ));
    if !approval.detail.trim().is_empty() {
        card = card.with_child(
            text(approval.detail.trim().to_string())
                .prop("font_family", "mono")
                .prop("selectable", true)
                .size(fs_xs())
                .fg(t.text_muted),
        );
    }
    card.with_child(answers(approval.clone(), cx))
}

pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let waiting = &Session::get(cx).approvals.list;
    let mut list = col()
        .prop("animate_rows", !MobilePrefs::get(cx).motion_reduced())
        .pad_h(16.0)
        .pad_top(8.0)
        .pad_bottom(24.0)
        .gap(16.0);
    if waiting.is_empty() {
        list = list.with_child(crate::screens::chats::rows::empty_state(
            "Nothing waiting. Agents that ask before they act show here.",
            t,
        ));
    }
    for approval in waiting {
        list = list.with_child(card(shell, approval, cx));
    }
    col()
        .bg(t.bg_app)
        .with_child(top_bar(shell, "Approvals", Vec::new(), cx))
        .with_child(scroll().with_child(list))
}

pub(crate) fn back(_shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    false
}

pub(crate) fn has_back(_shell: &Shell) -> bool {
    false
}

pub(crate) fn shown(_shell: &mut Shell, cx: &mut Cx<'_>) {
    Session::reload_approvals(cx);
}
