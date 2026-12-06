//! The approvals agents wait on, in every chat, each a card with Allow and Deny.

// Rust guideline compliant 2026-10-09

use std::collections::{BTreeMap, HashMap};

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{Disableable as _, h_flex, v_flex};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use patchwork_client::{Features, PendingApproval, Session};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};

use crate::shared::compat;
use crate::shared::{TOUCH, empty_state, lead_button, list_head};

/// What the approvals screen asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalsEvent {
    /// Go back to the project list.
    Back,
    /// Open the app's menu, when the approvals are the first screen.
    Menu,
    /// Open the chat that asks.
    Open(String),
}

/// The approvals waiting, drawn from [`Session`].
pub struct ApprovalsScreen {
    /// Whether the approvals are the first screen, so the top left opens the menu.
    menu: bool,
    approvals: Vec<PendingApproval>,
    chat_titles: Vec<(String, String)>,
    choices: HashMap<String, BTreeMap<String, Vec<String>>>,
    other_on: HashMap<(String, String), bool>,
    inputs: HashMap<(String, String), (Entity<InputState>, Subscription)>,
    /// Redraws the screen whenever the session changes.
    _session: Subscription,
}

impl std::fmt::Debug for ApprovalsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApprovalsScreen").finish_non_exhaustive()
    }
}

impl ApprovalsScreen {
    /// Makes the screen, which draws again whenever the session changes.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Session::reload_approvals(cx);
        let session = Session::get(cx);
        let approvals = session.approvals.list.clone();
        let chat_titles = session
            .chats
            .list
            .iter()
            .map(|chat| (chat.id.clone(), chat.title.clone()))
            .collect();
        Self {
            menu: false,
            approvals,
            chat_titles,
            choices: HashMap::new(),
            other_on: HashMap::new(),
            inputs: HashMap::new(),
            _session: cx.observe_global::<Session>(|this, cx| {
                let session = Session::get(cx);
                let approvals_changed = this.approvals != session.approvals.list;
                if approvals_changed {
                    this.approvals.clone_from(&session.approvals.list);
                    this.choices
                        .retain(|id, _| this.approvals.iter().any(|a| &a.id == id));
                    this.other_on
                        .retain(|(id, _), _| this.approvals.iter().any(|a| &a.id == id));
                    this.inputs
                        .retain(|(id, _), _| this.approvals.iter().any(|a| &a.id == id));
                }
                let titles_changed = !session.approvals.list.is_empty()
                    && !this
                        .chat_titles
                        .iter()
                        .map(|(id, title)| (id, title))
                        .eq(session
                            .chats
                            .list
                            .iter()
                            .map(|chat| (&chat.id, &chat.title)));
                if titles_changed {
                    this.chat_titles = session
                        .chats
                        .list
                        .iter()
                        .map(|chat| (chat.id.clone(), chat.title.clone()))
                        .collect();
                }
                if approvals_changed || titles_changed {
                    cx.notify();
                }
            }),
        }
    }
}

impl ApprovalsScreen {
    /// Makes the button at the top left open the app's menu, when `menu`, or go back.
    pub fn set_menu(&mut self, menu: bool, cx: &mut Context<'_, Self>) {
        if self.menu != menu {
            self.menu = menu;
            cx.notify();
        }
    }
}

impl EventEmitter<ApprovalsEvent> for ApprovalsScreen {}

impl Render for ApprovalsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let approvals = Session::get(cx).approvals.list.clone();
        for approval in &approvals {
            for q in &approval.questions {
                let key = (approval.id.clone(), q.id.clone());
                let needs_input =
                    q.options.is_empty() || self.other_on.get(&key).copied().unwrap_or(false);
                if needs_input && !self.inputs.contains_key(&key) {
                    let field =
                        cx.new(|cx| InputState::new(window, cx).placeholder("Type your answer"));
                    let sub = cx.subscribe_in(&field, window, |_, _, event, _, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    });
                    self.inputs.insert(key, (field, sub));
                }
            }
        }
        let choices = self.choices.clone();
        let other_on = self.other_on.clone();
        let fields: HashMap<(String, String), Entity<InputState>> = self
            .inputs
            .iter()
            .map(|(k, (field, _))| (k.clone(), field.clone()))
            .collect();
        let cards: Vec<_> = approvals
            .iter()
            .map(|a| card(a, choices.get(&a.id), &other_on, &fields, &t, cx))
            .collect();
        let empty = cards.is_empty().then(|| {
            empty_state(
                "Nothing waiting. Agents that ask before they act show here.",
                &t,
            )
        });
        let back = lead_button("approvals.back", self.menu, &t, cx).on_click(cx.listener(
            |this, _, _, cx| {
                cx.emit(if this.menu {
                    ApprovalsEvent::Menu
                } else {
                    ApprovalsEvent::Back
                });
            },
        ));
        v_flex()
            .size_full()
            .child(list_head(back, None, Vec::new(), "Approvals", &t))
            .child(
                div()
                    .id("approvals")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_4()
                    .pt_2()
                    .pb_4()
                    .overflow_y_scrollbar()
                    .children(empty)
                    .children(cards),
            )
    }
}

fn card(
    approval: &PendingApproval,
    picked: Option<&BTreeMap<String, Vec<String>>>,
    other_on_map: &HashMap<(String, String), bool>,
    fields: &HashMap<(String, String), Entity<InputState>>,
    t: &Theme,
    cx: &mut Context<'_, ApprovalsScreen>,
) -> impl IntoElement + use<> {
    let target_chat_id = approval
        .parent_chat_id
        .as_deref()
        .unwrap_or(&approval.chat_id);
    let chat = Session::get(cx)
        .chats
        .list
        .iter()
        .find(|c| c.id == target_chat_id)
        .map_or_else(String::new, |c| c.title.clone());
    let opened = target_chat_id.to_string();
    let header = h_flex()
        .id(SharedString::from(format!(
            "approvals.chat:{}",
            approval.id
        )))
        .min_h(px(TOUCH))
        .gap_2()
        .min_w_0()
        .child(icon(IconName::ChatCircle, 16.).text_color(t.text_muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(chat),
        )
        .child(icon(IconName::CaretRight, 14.).text_color(t.text_subtle))
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.emit(ApprovalsEvent::Open(opened.clone()));
        }));

    if approval.secret {
        return v_flex()
            .gap_2()
            .p_4()
            .rounded(px(16.))
            .bg(t.bg_panel)
            .child(header)
            .child(
                div()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.text)
                    .child(approval.title.clone()),
            )
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child("Enter this secret on your computer."),
            );
    }

    if !approval.questions.is_empty() {
        let mut q_blocks = Vec::new();
        let mut answers_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for q in &approval.questions {
            let key = (approval.id.clone(), q.id.clone());
            let selected = picked.and_then(|m| m.get(&q.id));
            let other_on = other_on_map.get(&key).copied().unwrap_or(false);
            let custom = fields
                .get(&key)
                .map(|field| field.read(cx).value().trim().to_string())
                .filter(|s| !s.is_empty());
            let values = if q.options.is_empty() {
                custom.map(|s| vec![s]).unwrap_or_default()
            } else if !q.multi_select {
                if other_on {
                    custom.map(|s| vec![s]).unwrap_or_default()
                } else {
                    selected.cloned().unwrap_or_default()
                }
            } else {
                let mut out = selected.cloned().unwrap_or_default();
                if other_on && let Some(text) = custom {
                    out.push(text);
                }
                out
            };
            if !values.is_empty() {
                answers_map.insert(q.id.clone(), values);
            }

            let mut opts: Vec<AnyElement> = Vec::new();
            for (ix, opt) in q.options.iter().enumerate() {
                let is_on = selected.is_some_and(|v| v.iter().any(|s| s == &opt.label));
                let aid = approval.id.clone();
                let qid = q.id.clone();
                let label = opt.label.clone();
                let multi = q.multi_select;
                let glyph = if is_on {
                    IconName::CheckCircle
                } else {
                    IconName::Circle
                };
                let mut row = h_flex()
                    .id(SharedString::from(format!(
                        "approvals.opt:{}:{}:{ix}",
                        approval.id, q.id
                    )))
                    .min_h(px(TOUCH))
                    .px_3()
                    .py_2()
                    .gap_2()
                    .rounded(px(10.))
                    .child(icon(glyph, 16.).text_color(if is_on {
                        t.accent
                    } else {
                        t.text_subtle
                    }))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text)
                                    .child(opt.label.clone()),
                            )
                            .children((!opt.description.trim().is_empty()).then(|| {
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_muted)
                                    .child(opt.description.clone())
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let entry = this
                            .choices
                            .entry(aid.clone())
                            .or_default()
                            .entry(qid.clone())
                            .or_default();
                        if multi {
                            if let Some(pos) = entry.iter().position(|s| s == &label) {
                                entry.remove(pos);
                            } else {
                                entry.push(label.clone());
                            }
                        } else {
                            *entry = vec![label.clone()];
                            this.other_on.insert((aid.clone(), qid.clone()), false);
                        }
                        cx.notify();
                    }));
                if is_on {
                    row = row.bg(t.bg_hover);
                }
                opts.push(row.into_any_element());
            }

            if !q.options.is_empty() {
                let aid = approval.id.clone();
                let qid = q.id.clone();
                let multi = q.multi_select;
                let glyph = if other_on {
                    IconName::CheckCircle
                } else {
                    IconName::Circle
                };
                let mut other_row = h_flex()
                    .id(SharedString::from(format!(
                        "approvals.other:{}:{}",
                        approval.id, q.id
                    )))
                    .min_h(px(TOUCH))
                    .px_3()
                    .py_2()
                    .gap_2()
                    .rounded(px(10.))
                    .child(icon(glyph, 16.).text_color(if other_on {
                        t.accent
                    } else {
                        t.text_subtle
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(fs_sm()))
                            .text_color(t.text)
                            .child("Other"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let key = (aid.clone(), qid.clone());
                        let focus = if multi {
                            let next = !this.other_on.get(&key).copied().unwrap_or(false);
                            this.other_on.insert(key.clone(), next);
                            next
                        } else {
                            if let Some(map) = this.choices.get_mut(&aid) {
                                map.remove(&qid);
                            }
                            this.other_on.insert(key.clone(), true);
                            true
                        };
                        if focus && let Some((field, _)) = this.inputs.get(&key) {
                            field.update(cx, |state, cx| state.focus(window, cx));
                        }
                        cx.notify();
                    }));
                if other_on {
                    other_row = other_row.bg(t.bg_hover);
                }
                opts.push(other_row.into_any_element());
            }

            if (q.options.is_empty() || other_on)
                && let Some(field) = fields.get(&key)
            {
                opts.push(
                    div()
                        .min_h(px(TOUCH))
                        .px_3()
                        .py_2()
                        .rounded(px(10.))
                        .bg(t.bg_input)
                        .flex()
                        .items_center()
                        .child(
                            Input::new(field)
                                .appearance(false)
                                .px_0()
                                .text_size(px(fs_sm()))
                                .text_color(t.text),
                        )
                        .into_any_element(),
                );
            }

            q_blocks.push(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text)
                            .child(q.question.clone()),
                    )
                    .children(opts),
            );
        }
        let all_answered = approval
            .questions
            .iter()
            .all(|q| answers_map.get(&q.id).is_some_and(|v| !v.is_empty()));
        let dismissed = approval.clone();
        let submitted = approval.clone();
        return v_flex()
            .gap_3()
            .p_4()
            .rounded(px(16.))
            .bg(t.bg_panel)
            .child(header)
            .children(q_blocks)
            .child(
                h_flex()
                    .pt_1()
                    .gap_3()
                    .child(
                        Button::new(SharedString::from(format!(
                            "approvals.dismiss:{}",
                            approval.id
                        )))
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Dismiss")
                        .on_click(move |_, window, cx| {
                            if compat::gate("answer approvals", Features::APPROVALS, window, cx) {
                                Session::answer(&dismissed, false, cx);
                            }
                        }),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "approvals.submit:{}",
                            approval.id
                        )))
                        .primary()
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Submit")
                        .disabled(!all_answered)
                        .on_click(move |_, window, cx| {
                            if all_answered
                                && compat::gate("answer approvals", Features::APPROVALS, window, cx)
                            {
                                Session::answer_questions(&submitted, answers_map.clone(), cx);
                            }
                        }),
                    ),
            );
    }

    let allowed = approval.clone();
    let denied = approval.clone();
    let detail = (!approval.detail.is_empty()).then(|| {
        div()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(approval.detail.clone())
    });
    v_flex()
        .gap_2()
        .p_4()
        .rounded(px(16.))
        .bg(t.bg_panel)
        .child(header)
        .child(
            div()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::BOLD)
                .text_color(t.text)
                .child(approval.title.clone()),
        )
        .children(detail)
        .child(
            h_flex()
                .pt_2()
                .gap_3()
                .child(
                    Button::new(SharedString::from(format!(
                        "approvals.deny:{}",
                        approval.id
                    )))
                    .flex_1()
                    .h(px(TOUCH))
                    .rounded_full()
                    .label("Deny")
                    .on_click(move |_, window, cx| {
                        if compat::gate("answer approvals", Features::APPROVALS, window, cx) {
                            Session::answer(&denied, false, cx);
                        }
                    }),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "approvals.allow:{}",
                        approval.id
                    )))
                    .primary()
                    .flex_1()
                    .h(px(TOUCH))
                    .rounded_full()
                    .label("Allow")
                    .on_click(move |_, window, cx| {
                        if compat::gate("answer approvals", Features::APPROVALS, window, cx) {
                            Session::answer(&allowed, true, cx);
                        }
                    }),
                ),
        )
}
