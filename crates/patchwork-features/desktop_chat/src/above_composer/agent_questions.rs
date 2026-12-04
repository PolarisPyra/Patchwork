//! What the agent waits on above the composer: its questions, and the options a reply offers in a
//! ```choices``` fence.

// Rust guideline compliant 2026-12-01

use std::collections::HashMap;
use std::time::Duration;

use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::questionnaire::{
    Questionnaire, QuestionnaireChoice, QuestionnaireChoiceDefinition, QuestionnaireChoices,
    QuestionnaireEvent, QuestionnaireItem, QuestionnaireItemDefinition, QuestionnaireShortcutMode,
    QuestionnaireState, QuestionnaireTitle,
};
use gpui::component::Disableable as _;
use gpui::{
    AnyElement, Div, Entity, Focusable, FontWeight, Keystroke, Role, SharedString, Stateful,
    StyleRefinement, Subscription, Window, div, prelude::*, px,
};
use patchwork_client::AppState;
use patchwork_client::local::core::chats::{ApprovalStatus, MessageStatus, Role as MessageRole};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, button, font_mono, fs_md, fs_sm, fs_xs};

use crate::prelude::*;
use crate::window::is_working;

const MAX_CHOICES: usize = 9;
const RECEIPT_MS: u64 = 2_400;
const SHEET_RADIUS: f32 = 16.;
const ROW_RADIUS: f32 = 8.;

/// The answers given so far to a request's questions, and whether the shown one is being written in
/// the composer instead of picked.
pub struct Answering {
    id: String,
    answers: HashMap<String, Vec<String>>,
    in_composer: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AnsweredReceipt {
    chat_id: Option<String>,
    seq: u64,
    summary: String,
}

/// What the panel shows: a question the agent asked, or the options of the last reply.
pub struct Prompt {
    key: String,
    question: Option<String>,
    header: Option<String>,
    options: Vec<String>,
    descriptions: Vec<String>,
    multi_select: bool,
    step: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedOption {
    title: String,
    description: Option<String>,
    recommended: bool,
}

fn parse_option(label: &str, explicit_description: Option<&str>) -> ParsedOption {
    let trimmed = label.trim();
    let (recommended, rest) = strip_recommended_prefix(trimmed);
    let explicit = explicit_description
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string);

    if explicit.is_some() {
        return ParsedOption {
            title: rest.to_string(),
            description: explicit,
            recommended,
        };
    }

    if let Some((head, tail)) = split_trailing_parenthetical(rest) {
        return ParsedOption {
            title: head.to_string(),
            description: Some(capitalize_first(tail)),
            recommended,
        };
    }

    ParsedOption {
        title: rest.to_string(),
        description: None,
        recommended,
    }
}

fn strip_recommended_prefix(s: &str) -> (bool, &str) {
    const TAG: &str = "(recommended)";
    if s.len() >= TAG.len() && s[..TAG.len()].eq_ignore_ascii_case(TAG) {
        let rest = s[TAG.len()..].trim_start();
        if !rest.is_empty() {
            return (true, rest);
        }
    }
    (false, s)
}

fn split_trailing_parenthetical(s: &str) -> Option<(&str, &str)> {
    let inner = s.strip_suffix(')')?;
    let open = inner.rfind(" (")?;
    let head = inner[..open].trim_end();
    let tail = inner[open + 2..].trim();
    if head.is_empty() || tail.is_empty() || tail.contains(['(', ')']) {
        return None;
    }
    Some((head, tail))
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    out
}

fn summarize_values(values: &[String]) -> String {
    values
        .iter()
        .map(|v| parse_option(v, None).title)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The options in a reply's last ```choices``` fence: a JSON list of strings.
fn parse_choices(text: &str) -> Option<Vec<String>> {
    let start = text.rfind("```choices")?;
    let body = &text[start + "```choices".len()..];
    let body = body.trim_start_matches([' ', '\t']).strip_prefix('\n')?;
    let end = body.find("\n```")?;
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&body[..end]).ok()?;
    let options: Vec<String> = parsed
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .filter(|o| !o.trim().is_empty())
        .take(MAX_CHOICES)
        .collect();
    (!options.is_empty()).then_some(options)
}

/// The window's agent questions methods, for any [`ChatWindow`].
pub trait AgentQuestionsExt: ChatWindow {
    /// The request whose questions the agent is waiting on. A secret is entered in its own card.
    fn asking(&self) -> Option<&patchwork_client::local::core::chats::Approval> {
        self.chat
            .as_ref()?
            .messages
            .iter()
            .flat_map(|m| &m.approvals)
            .find(|a| {
                a.status == ApprovalStatus::Pending && a.secret.is_none() && !a.questions.is_empty()
            })
    }

    fn answered(&self, id: &str) -> HashMap<String, Vec<String>> {
        self.answering
            .as_ref()
            .filter(|a| a.id == id)
            .map(|a| a.answers.clone())
            .unwrap_or_default()
    }

    /// The answer to the agent's question is being written in the composer, which sends it there.
    fn answering_in_composer(&self) -> bool {
        let Some(asking) = self.asking() else {
            return false;
        };
        self.answering
            .as_ref()
            .is_some_and(|a| a.id == asking.id && a.in_composer)
    }

    fn composer_question_title(&self) -> Option<String> {
        if !self.answering_in_composer() {
            return None;
        }
        let asking = self.asking()?;
        let answered = self.answered(&asking.id);
        asking
            .questions
            .iter()
            .find(|q| !answered.contains_key(&q.id))
            .map(|q| q.question.clone())
    }

    fn back_to_options(&mut self, cx: &mut Context<Self>) {
        if let Some(answering) = self.answering.as_mut() {
            answering.in_composer = false;
            cx.notify();
        }
    }

    fn reopen_question(&mut self, question_id: &str, cx: &mut Context<Self>) {
        let Some(asking) = self.asking().cloned() else {
            return;
        };
        let Some(target_ix) = asking.questions.iter().position(|q| q.id == question_id) else {
            return;
        };
        let mut answers = self.answered(&asking.id);
        for q in &asking.questions[target_ix..] {
            answers.remove(&q.id);
        }
        self.answering = Some(Answering {
            id: asking.id,
            answers,
            in_composer: false,
        });
        cx.notify();
    }

    fn previous_question(&mut self, cx: &mut Context<Self>) {
        let Some(asking) = self.asking().cloned() else {
            return;
        };
        let answered = self.answered(&asking.id);
        let current_ix = asking
            .questions
            .iter()
            .position(|q| !answered.contains_key(&q.id))
            .unwrap_or(asking.questions.len());
        if let Some(prev) = current_ix
            .checked_sub(1)
            .and_then(|i| asking.questions.get(i))
        {
            self.reopen_question(&prev.id, cx);
        }
    }

    /// The reply whose options show: the last one, settled, while nothing runs.
    fn choices(&self) -> Option<(String, Vec<String>)> {
        let chat = self.chat.as_ref()?;
        let last = chat.messages.last()?;
        if is_working(chat)
            || last.role != MessageRole::Assistant
            || last.status != MessageStatus::Complete
            || self.dismissed_choices.contains(&last.id)
        {
            return None;
        }
        Some((last.id.clone(), parse_choices(&last.text)?))
    }

    /// The panel above the composer, if anything waits on an answer. Remembers which reply's
    /// options it shows, since leaving the chat with them open counts as dismissing them.
    fn prompt(&mut self, _cx: &gpui::App) -> Option<Prompt> {
        if let Some(asking) = self.asking() {
            let answered = self.answered(&asking.id);
            let total = asking.questions.len();
            let current_ix = asking
                .questions
                .iter()
                .position(|q| !answered.contains_key(&q.id));
            if let Some(ix) = current_ix.filter(|_| !self.answering_in_composer()) {
                let q = &asking.questions[ix];
                let header = (!q.header.trim().is_empty()).then(|| q.header.trim().to_string());
                return Some(Prompt {
                    key: format!("{}-{}", asking.id, q.id),
                    question: Some(q.question.clone()),
                    header,
                    options: q.options.iter().map(|o| o.label.clone()).collect(),
                    descriptions: q.options.iter().map(|o| o.description.clone()).collect(),
                    multi_select: q.multi_select,
                    step: (total > 1).then_some((ix + 1, total)),
                });
            }
            return None;
        }
        let (id, options) = self.choices()?;
        self.shown_choice = Some(id.clone());
        Some(Prompt {
            key: id,
            question: None,
            header: None,
            options,
            descriptions: Vec::new(),
            multi_select: false,
            step: None,
        })
    }

    fn answer_question_many(&mut self, values: Vec<String>, cx: &mut Context<Self>) {
        if values.is_empty() {
            return;
        }
        let Some(asking) = self.asking().cloned() else {
            return;
        };
        let mut answers = self.answered(&asking.id);
        let Some(question) = asking
            .questions
            .iter()
            .find(|q| !answers.contains_key(&q.id))
        else {
            return;
        };
        answers.insert(question.id.clone(), values);
        if asking.questions.iter().all(|q| answers.contains_key(&q.id)) {
            let summary = asking
                .questions
                .iter()
                .filter_map(|q| answers.get(&q.id).map(|v| summarize_values(v)))
                .collect::<Vec<_>>()
                .join(" · ");
            self.answering = None;
            self.record_answered_receipt(summary, cx);
            self.respond_question(&asking.id, true, answers, cx);
        } else {
            self.answering = Some(Answering {
                id: asking.id,
                answers,
                in_composer: false,
            });
        }
        cx.notify();
    }

    /// Records the answer to the shown question, and sends them all once the last is answered.
    fn answer_question(&mut self, answer: String, cx: &mut Context<Self>) {
        self.answer_question_many(vec![answer], cx);
    }

    fn record_answered_receipt(&mut self, summary: String, cx: &mut Context<Self>) {
        if summary.trim().is_empty() {
            return;
        }
        let chat_id = self.chat.as_ref().map(|t| t.id.clone());
        let seq = self
            .choice_form
            .as_ref()
            .and_then(|f| f.receipt.as_ref())
            .map_or(1, |r| r.seq.wrapping_add(1));
        if let Some(form) = self.choice_form.as_mut() {
            form.receipt = Some(AnsweredReceipt {
                chat_id,
                seq,
                summary,
            });
        }
        patchwork_design_theme::tasks::after(
            cx,
            Duration::from_millis(RECEIPT_MS),
            move |this, cx| {
                if let Some(form) = this.choice_form.as_mut()
                    && form.receipt.as_ref().is_some_and(|r| r.seq == seq)
                {
                    form.receipt = None;
                    cx.notify();
                }
            },
        );
    }

    fn respond_question(
        &mut self,
        id: &str,
        allow: bool,
        answers: HashMap<String, Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_id) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        if let Err(e) = self.core.chats().answer(&chat_id, id, allow, answers, None) {
            AppState::set_error(cx, Some(e.to_string()));
        }
        cx.notify();
    }

    /// Sends an option: the answer to the agent's question, or the next message.
    fn pick(&mut self, option: String, cx: &mut Context<Self>) {
        if self.asking().is_some() {
            return self.answer_question(option, cx);
        }
        if let Some((id, _)) = self.choices() {
            self.dismissed_choices.insert(id);
        }
        self.record_answered_receipt(summarize_values(std::slice::from_ref(&option)), cx);
        self.send(option, Vec::new(), None, None, cx);
    }

    fn pick_many(&mut self, options: Vec<String>, cx: &mut Context<Self>) {
        if options.is_empty() {
            return;
        }
        if self.asking().is_some() {
            return self.answer_question_many(options, cx);
        }
        self.pick(options.join(", "), cx);
    }

    /// "Write your own response": the composer takes the answer.
    fn write_own(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(asking) = self.asking() {
            let (id, answers) = (asking.id.clone(), self.answered(&asking.id));
            self.answering = Some(Answering {
                id,
                answers,
                in_composer: true,
            });
        } else if let Some((id, _)) = self.choices() {
            self.dismissed_choices.insert(id);
        }
        self.composer.update(cx, |c, cx| c.focus(window, cx));
        cx.notify();
    }

    /// Escape: the question is declined, or the options put away.
    fn dismiss_prompt(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.asking().map(|a| a.id.clone()) {
            self.answering = None;
            self.respond_question(&id, false, HashMap::new(), cx);
        } else if let Some((id, _)) = self.choices() {
            self.dismissed_choices.insert(id);
        }
        cx.notify();
    }

    /// The panel takes its keys before the composer's own bindings: Escape, the arrows and Enter,
    /// and the number of a row. Another field being typed in keeps its keys, and so does a
    /// message already begun in the composer, but for Escape. Once a row has the focus, the
    /// questionnaire answers its own keys, and the panel only Escape.
    fn on_prompt_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = &keystroke.modifiers;
        if m.control || m.alt || m.shift || m.platform {
            return;
        }
        let editor = &self.composer.read(cx).editor;
        let composer = editor.focus_handle(cx);
        if self.answering_in_composer()
            && keystroke.key == "escape"
            && editor.read(cx).content.is_empty()
        {
            self.back_to_options(cx);
            cx.stop_propagation();
            return;
        }
        let form = self.choice_form.as_ref().map(|f| f.state.clone());
        let in_form = form
            .as_ref()
            .is_some_and(|f| f.read(cx).focus_handle().contains_focused(window, cx));
        let writing = !editor.read(cx).content.is_empty() && keystroke.key != "escape";
        if !in_form
            && window
                .focused(cx)
                .is_some_and(|f| (f != composer && f != self.focus) || (f == composer && writing))
        {
            return;
        }
        let Some(prompt) = self.prompt(cx) else {
            return;
        };
        let Some(state) = form.filter(|_| {
            self.choice_form
                .as_ref()
                .is_some_and(|f| f.key == prompt.key)
        }) else {
            return;
        };
        if in_form && prompt.multi_select && keystroke.key != "escape" {
            return;
        }
        let option_count = prompt.options.len();
        let rows = option_count + 1;
        if prompt.multi_select {
            match keystroke.key.as_str() {
                "escape" => self.dismiss_prompt(cx),
                "down" => {
                    state.update(cx, |s, cx| {
                        s.focus_next_answer(window, cx);
                    });
                }
                "up" => {
                    state.update(cx, |s, cx| {
                        s.focus_previous_answer(window, cx);
                    });
                }
                "enter" => {
                    let chosen = selected_indices(&state, cx);
                    if chosen.is_empty() {
                        return;
                    }
                    state.update(cx, |s, cx| {
                        s.confirm_current(window, cx);
                    });
                }
                key => {
                    let Some(n) = key.parse::<usize>().ok().filter(|n| (1..=rows).contains(n))
                    else {
                        return;
                    };
                    if n == rows {
                        self.write_own(window, cx);
                    } else {
                        let val = (n - 1).to_string();
                        state.update(cx, |s, cx| {
                            let _ = s.activate_choice(ITEM, &val, cx);
                        });
                    }
                }
            }
            cx.stop_propagation();
            return;
        }
        let current = selected(&state, cx);
        match keystroke.key.as_str() {
            "escape" => self.dismiss_prompt(cx),
            key @ ("down" | "up") => {
                let next = match current {
                    None if key == "down" => 0,
                    None => rows - 1,
                    Some(i) if key == "down" => (i + 1) % rows,
                    Some(i) => (i + rows - 1) % rows,
                };
                let val = value(next, rows);
                state.update(cx, |s, cx| {
                    let _ = s.activate_choice(ITEM, &val, cx);
                    if in_form {
                        s.focus_choice(ITEM, &val, window, cx);
                    }
                });
            }
            "enter" => {
                if in_form
                    && state.read(cx).focused_current_choice(window).is_none()
                    && !state.read(cx).focus_handle().is_focused(window)
                {
                    return;
                }
                if current.is_none() {
                    return;
                }
                state.update(cx, |s, cx| s.confirm_current(window, cx));
            }
            "space" if in_form => {
                if let Some(val) = state.read(cx).focused_current_choice(window).cloned() {
                    state.update(cx, |s, cx| {
                        let _ = s.activate_choice(ITEM, &val, cx);
                    });
                } else {
                    return;
                }
            }
            key => {
                let Some(n) = key.parse::<usize>().ok().filter(|n| (1..=rows).contains(n)) else {
                    return;
                };
                let val = value(n - 1, rows);
                state.update(cx, |s, cx| {
                    let _ = s.activate_choice(ITEM, &val, cx);
                    if in_form {
                        s.focus_choice(ITEM, &val, window, cx);
                    }
                });
            }
        }
        cx.stop_propagation();
    }

    /// The questionnaire behind the panel for `prompt`, made anew when the prompt changes.
    fn choice_form_for(
        &mut self,
        prompt: &Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<QuestionnaireState> {
        if let Some(form) = self.choice_form.as_ref().filter(|f| f.key == prompt.key) {
            return form.state.clone();
        }
        let rows = prompt.options.len() + 1;
        let mut item = QuestionnaireItemDefinition::new(
            ITEM,
            prompt
                .question
                .clone()
                .unwrap_or_else(|| "Choose a reply".into()),
        )
        .with_multiple(prompt.multi_select);
        for (i, option) in prompt.options.iter().enumerate() {
            let parsed = parse_option(option, prompt.descriptions.get(i).map(String::as_str));
            let val = if prompt.multi_select {
                i.to_string()
            } else {
                value(i, rows)
            };
            let mut choice = QuestionnaireChoiceDefinition::new(val, parsed.title);
            if let Some(d) = parsed.description {
                choice = choice.with_description(d);
            }
            item = item.with_choice(choice);
        }
        if !prompt.multi_select {
            item = item.with_choice(QuestionnaireChoiceDefinition::new(OWN, OWN_LABEL));
        }
        let state = cx.new(|cx| {
            QuestionnaireState::new(vec![item], cx)
                // Its rows are named by their place, so no two share a name.
                .expect("questionnaire rows have distinct names")
                .with_shortcuts(QuestionnaireShortcutMode::Numbers)
        });
        let (options, multi_select) = (prompt.options.clone(), prompt.multi_select);
        let events = cx.subscribe_in(
            &state,
            window,
            move |w: &mut Self, state, event: &QuestionnaireEvent, window, cx| match event {
                QuestionnaireEvent::AnswerChanged(_) if !multi_select => {
                    let focused = state.read(cx).focused_current_choice(window).cloned();
                    state.update(cx, |s, cx| {
                        let _ = s.set_current_item(ITEM, window, cx);
                        if let Some(value) = focused {
                            s.focus_choice(ITEM, &value, window, cx);
                        }
                    });
                }
                QuestionnaireEvent::Submit(submission) => {
                    let choices = submission
                        .answer(ITEM)
                        .map(|a| a.choices().to_vec())
                        .unwrap_or_default();
                    if multi_select {
                        let picked: Vec<String> = choices
                            .iter()
                            .filter_map(|c| c.parse::<usize>().ok().and_then(|i| options.get(i)))
                            .cloned()
                            .collect();
                        w.pick_many(picked, cx);
                        return;
                    }
                    match choices.first().map(SharedString::as_ref) {
                        Some(OWN) => w.write_own(window, cx),
                        Some(i) => {
                            if let Some(option) =
                                i.parse::<usize>().ok().and_then(|i| options.get(i))
                            {
                                w.pick(option.clone(), cx);
                            }
                        }
                        None => {}
                    }
                }
                _ => {}
            },
        );
        // A row picked by a key or click redraws the panel.
        let redraw = cx.observe(&state, |_, _, cx| cx.notify());
        self.choice_form = Some(ChoiceForm {
            key: prompt.key.clone(),
            state: state.clone(),
            receipt: None,
            _events: [events, redraw],
        });
        state
    }
}

impl<W: ChatWindow> AgentQuestionsExt for W {}

pub fn panel<W: ChatWindow>(
    w: &mut W,
    t: &Theme,
    window: &mut Window,
    cx: &mut Context<W>,
) -> Option<Stateful<Div>> {
    if let Some(prompt) = w.prompt(cx) {
        return Some(choice_panel(w, &prompt, t, window, cx));
    }
    if let Some(question) = w.composer_question_title() {
        return Some(composer_answering_strip(question, t, cx));
    }
    let chat_id = w.chat.as_ref().map(|c| c.id.clone());
    let summary = w
        .choice_form
        .as_ref()
        .and_then(|f| f.receipt.as_ref())
        .filter(|r| r.chat_id == chat_id)
        .map(|r| r.summary.clone())?;
    Some(answered_receipt_strip(summary, t))
}

fn composer_answering_strip<W: ChatWindow>(
    question: String,
    t: &Theme,
    cx: &mut Context<W>,
) -> Stateful<Div> {
    div()
        .id("choices-in-composer")
        .role(Role::Status)
        .mb_2()
        .rounded(px(12.))
        .border_1()
        .border_color(t.accent.opacity(0.4))
        .bg(t.bg_accent_soft)
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    icon(IconName::PencilSimple, 14.)
                        .flex_none()
                        .text_color(t.accent_text),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(fs_sm()))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.accent_text)
                        .child("Answering"),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text)
                        .child(question),
                ),
        )
        .child(
            button("choices-back-to-options")
                .accessibility_label("Back to options")
                .h_6()
                .px_2()
                .rounded(px(6.))
                .border_1()
                .border_color(t.border)
                .bg(t.bg_panel)
                .text_color(t.text)
                .child(div().text_size(px(fs_xs())).child("Back to options"))
                .on_click(cx.listener(|w, _, _, cx| w.back_to_options(cx))),
        )
}

fn answered_receipt_strip(summary: String, t: &Theme) -> Stateful<Div> {
    div()
        .id("choices-receipt")
        .role(Role::Status)
        .mb_2()
        .rounded(px(12.))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .size(px(20.))
                .flex_none()
                .rounded_full()
                .bg(t.success.opacity(0.16))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(IconName::Check, 12.).text_color(t.success)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .text_size(px(fs_sm()))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child("Answered"),
                )
                .child(div().flex_none().text_color(t.text_subtle).child("·"))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_muted)
                        .child(summary),
                ),
        )
}

/// Numbered options above the composer, as gpui-kit's questionnaire.
pub fn choice_panel<W: ChatWindow>(
    w: &mut W,
    prompt: &Prompt,
    t: &Theme,
    window: &mut Window,
    cx: &mut Context<W>,
) -> Stateful<Div> {
    let state = w.choice_form_for(prompt, window, cx);
    let option_count = prompt.options.len();
    let rows = option_count + 1;
    let multi_select = prompt.multi_select;
    let current_single = (!multi_select).then(|| selected(&state, cx)).flatten();
    let selected_multi = if multi_select {
        selected_indices(&state, cx)
    } else {
        Vec::new()
    };

    let hairline = t.border.opacity(0.6);
    let footer_bg = t.bg_editor.opacity(0.35);

    let title_text = prompt
        .question
        .clone()
        .unwrap_or_else(|| "Choose a reply".into());
    let subtitle_text = if multi_select {
        Some("Select all that apply".to_string())
    } else {
        prompt.header.clone()
    };

    let step_badge = prompt.step.map(|(cur, total)| {
        let dots = (1..=total).map(|i| {
            let (width, color) = match i.cmp(&cur) {
                std::cmp::Ordering::Equal => (14., t.accent),
                std::cmp::Ordering::Less => (5., t.success),
                std::cmp::Ordering::Greater => (5., t.border_strong),
            };
            div().h(px(5.)).w(px(width)).rounded_full().bg(color)
        });
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(fs_xs()))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text_muted)
            .child(format!("{cur} / {total}"))
            .child(div().flex().items_center().gap_1().children(dots))
    });

    let dismiss_btn = button("choices-dismiss")
        .ghost()
        .accessibility_label("Dismiss")
        .tooltip("Dismiss (Esc)")
        .size(px(24.))
        .p_0()
        .rounded(px(6.))
        .text_color(t.text_muted)
        .child(icon(IconName::X, 14.))
        .on_click(cx.listener(|w, _, _, cx| w.dismiss_prompt(cx)));

    let header = div()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(hairline)
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .min_w_0()
                .child(
                    QuestionnaireTitle::new(&state, ITEM)
                        .mb_0()
                        .text_size(px(fs_md()))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(title_text),
                )
                .when_some(subtitle_text, |col, sub| {
                    col.child(
                        div()
                            .text_size(px(fs_xs()))
                            .line_height(px(16.))
                            .text_color(t.text_muted)
                            .child(sub),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_none()
                .children(step_badge)
                .child(dismiss_btn),
        );

    let theme_copy = *t;
    let choice_rows: Vec<AnyElement> = prompt
        .options
        .iter()
        .enumerate()
        .map(|(i, raw_label)| {
            let parsed = parse_option(raw_label, prompt.descriptions.get(i).map(String::as_str));
            let val = if multi_select {
                i.to_string()
            } else {
                value(i, rows)
            };
            let is_selected = if multi_select {
                selected_multi.contains(&i)
            } else {
                current_single == Some(i)
            };
            let key_label = (i + 1).to_string();

            styled_choice_row(
                &state,
                ChoiceRowProps {
                    val,
                    parsed,
                    key_label,
                    is_selected,
                    multi_select,
                },
                &theme_copy,
            )
            .into_any_element()
        })
        .collect();

    let custom_key = rows.to_string();
    let custom_row: AnyElement = if multi_select {
        div()
            .id("choices-write-own")
            .role(Role::Button)
            .aria_label(OWN_LABEL)
            .cursor_pointer()
            .w_full()
            .min_h(px(36.))
            .px(px(7.))
            .py(px(7.))
            .rounded(px(ROW_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .hover({
                let hover = t.bg_hover.opacity(0.65);
                move |s| s.bg(hover)
            })
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .size(px(15.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(IconName::PencilSimple, 13.).text_color(t.text_muted)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(fs_md()))
                    .line_height(px(20.))
                    .text_color(t.text_muted)
                    .child(OWN_LABEL),
            )
            .child(keycap_badge(custom_key, &theme_copy))
            .on_click(cx.listener(|w, _, window, cx| w.write_own(window, cx)))
            .into_any_element()
    } else {
        let is_selected = current_single == Some(rows - 1);
        let t_ind = theme_copy;
        let t_sc = theme_copy;
        let own_key = custom_key.clone();
        let choice = QuestionnaireChoice::new(&state, ITEM, OWN)
            .w_full()
            .min_w_0()
            .cursor_pointer()
            .items_center()
            .min_h(px(36.))
            .px(px(7.))
            .py(px(7.))
            .gap_3()
            .rounded(px(ROW_RADIUS))
            .border_1()
            .border_color(if is_selected {
                t.accent.opacity(0.45)
            } else {
                gpui::transparent_black()
            })
            .bg(if is_selected {
                t.bg_accent_soft
            } else {
                gpui::transparent_black()
            })
            .content_style(StyleRefinement::default().min_w_0())
            .render_indicator(move |cs, _, _| {
                let color = if cs.is_selected() {
                    t_ind.accent_text
                } else {
                    t_ind.text_muted
                };
                div()
                    .size(px(15.))
                    .mb(px(3.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(IconName::PencilSimple, 13.).text_color(color))
                    .into_any_element()
            })
            .render_shortcut(move |cs, _, _| {
                if cs.is_selected() {
                    confirm_chip(&t_sc).mb(px(1.)).into_any_element()
                } else {
                    keycap_badge(own_key.clone(), &t_sc)
                        .mb(px(1.))
                        .into_any_element()
                }
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(fs_md()))
                    .line_height(px(20.))
                    .text_color(if is_selected { t.text } else { t.text_muted })
                    .child(OWN_LABEL),
            );
        wrap_row_feedback("choices-row-own".into(), choice, is_selected, &theme_copy)
            .capture_any_mouse_down(cx.listener(|w, event: &gpui::MouseDownEvent, window, cx| {
                if event.button == gpui::MouseButton::Left {
                    w.write_own(window, cx);
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    };

    let list_divider = div().h(px(1.)).mx_2().my_1().bg(hairline);

    let list = QuestionnaireChoices::new(&state, ITEM)
        .w_full()
        .min_w_0()
        .p_2()
        .gap_1()
        .children(choice_rows)
        .child(list_divider)
        .child(custom_row);

    let show_back = prompt.step.is_some_and(|(cur, _)| cur > 1);
    let is_last_step = prompt.step.is_none_or(|(cur, total)| cur >= total);
    let primary_verb = if is_last_step { "Send" } else { "Continue" };
    let (hint_text, hint_emphasized) = if multi_select {
        let count = selected_multi.len();
        if count > 0 {
            (
                format!("{count} selected · 1–{option_count} toggle · Enter send"),
                true,
            )
        } else {
            (format!("Pick one or more · 1–{option_count} toggle"), false)
        }
    } else if current_single == Some(rows - 1) {
        ("Press Enter to write your own response".to_string(), true)
    } else if current_single.is_some() {
        let verb = if is_last_step { "send" } else { "continue" };
        (format!("Press Enter to {verb}"), true)
    } else {
        let verb = if is_last_step { "send" } else { "continue" };
        (
            format!("1–{rows} pick · ↑↓ move · Enter {verb} · Esc dismiss"),
            false,
        )
    };

    let primary_enabled = if multi_select {
        !selected_multi.is_empty()
    } else {
        current_single.is_some()
    };
    let primary_label = if multi_select && !selected_multi.is_empty() {
        format!("{primary_verb} ({})", selected_multi.len())
    } else {
        primary_verb.to_string()
    };

    let back_btn = show_back.then(|| {
        button("choices-back")
            .ghost()
            .accessibility_label("Previous question")
            .h_7()
            .px_2()
            .rounded(px(6.))
            .text_color(t.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .child(icon(IconName::CaretLeft, 12.))
                    .child("Back"),
            )
            .on_click(cx.listener(|w, _, _, cx| w.previous_question(cx)))
    });

    let state_for_submit = state.clone();
    let primary_btn = button("choices-submit")
        .primary()
        .accessibility_label(primary_label.clone())
        .disabled(!primary_enabled)
        .h_7()
        .px_3()
        .rounded(px(6.))
        .bg(t.accent)
        .text_color(t.text_on_accent)
        .child(
            div()
                .text_size(px(fs_xs()))
                .font_weight(FontWeight::MEDIUM)
                .child(primary_label),
        )
        .on_click(move |_, window, cx| {
            state_for_submit.update(cx, |s, cx| {
                s.confirm_current(window, cx);
            });
        });

    let footer = div()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(hairline)
        .bg(footer_bg)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(fs_xs()))
                .font_weight(if hint_emphasized {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if hint_emphasized {
                    t.text
                } else {
                    t.text_muted
                })
                .child(hint_text),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_none()
                .children(back_btn)
                .child(primary_btn),
        );

    div().id("choices").mb_2().w_full().min_w_0().child(
        Questionnaire::new(&state)
            .small()
            .w_full()
            .min_w_0()
            .gap_0()
            .rounded(px(SHEET_RADIUS))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .overflow_hidden()
            .child(
                QuestionnaireItem::new(&state, ITEM)
                    .w_full()
                    .min_w_0()
                    .gap_0()
                    .child(header)
                    .child(list)
                    .child(footer),
            ),
    )
}

struct ChoiceRowProps {
    val: String,
    parsed: ParsedOption,
    key_label: String,
    is_selected: bool,
    multi_select: bool,
}

fn styled_choice_row(
    state: &Entity<QuestionnaireState>,
    props: ChoiceRowProps,
    t: &Theme,
) -> Stateful<Div> {
    let ChoiceRowProps {
        val,
        parsed,
        key_label,
        is_selected,
        multi_select,
    } = props;
    let row_id = SharedString::from(format!("choices-row-{val}"));
    let t_ind = *t;
    let t_sc = *t;
    let border_col = if is_selected {
        t.accent.opacity(0.45)
    } else {
        gpui::transparent_black()
    };
    let bg_col = if is_selected {
        t.bg_accent_soft
    } else {
        gpui::transparent_black()
    };

    let title_text = mark_test(
        format!("choices-row-{val}-title"),
        div()
            .min_w_0()
            .max_w_full()
            .text_size(px(fs_md()))
            .line_height(px(20.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(parsed.title),
    );
    let rec_badge_id = format!("choices-row-{val}-recommended");
    let title_row = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(title_text)
        .when(parsed.recommended, |row| {
            row.child(mark_test(
                rec_badge_id,
                div()
                    .flex_none()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(t.bg_accent_soft)
                    .text_size(px(fs_xs()))
                    .line_height(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_text)
                    .child("Recommended"),
            ))
        });

    let shortcut_id = format!("choices-row-{val}-shortcut");
    let choice = QuestionnaireChoice::new(state, ITEM, val.clone())
        .w_full()
        .min_w_0()
        .cursor_pointer()
        .items_center()
        .min_h(px(36.))
        .px(px(7.))
        .py(px(7.))
        .gap_3()
        .rounded(px(ROW_RADIUS))
        .border_1()
        .border_color(border_col)
        .bg(bg_col)
        .content_style(StyleRefinement::default().min_w_0().gap_0p5())
        .render_indicator(move |cs, _, _| {
            let checked = cs.is_selected();
            let base = div()
                .size(px(15.))
                .mb(px(3.))
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(if checked {
                    t_ind.accent
                } else {
                    t_ind.border_strong
                })
                .bg(if checked {
                    t_ind.accent
                } else {
                    gpui::transparent_black()
                });
            if multi_select {
                base.rounded(px(4.))
                    .when(checked, |b| {
                        b.child(icon(IconName::Check, 11.).text_color(t_ind.text_on_accent))
                    })
                    .into_any_element()
            } else {
                base.rounded_full()
                    .when(checked, |b| {
                        b.child(div().size(px(5.)).rounded_full().bg(t_ind.text_on_accent))
                    })
                    .into_any_element()
            }
        })
        .render_shortcut(move |cs, _, _| {
            let badge = if !multi_select && cs.is_selected() {
                confirm_chip(&t_sc).mb(px(1.))
            } else {
                keycap_badge(key_label.clone(), &t_sc).mb(px(1.))
            };
            mark_test(shortcut_id.clone(), badge).into_any_element()
        })
        .child(title_row)
        .when_some(parsed.description, |choice, desc| {
            choice.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(fs_sm()))
                    .line_height(px(17.))
                    .text_color(t.text_muted)
                    .child(desc),
            )
        });

    let row = wrap_row_feedback(row_id, choice, is_selected, t);
    if multi_select {
        row
    } else {
        let state_for_click = state.clone();
        row.capture_any_mouse_down(move |event, window, cx| {
            if event.button == gpui::MouseButton::Left {
                state_for_click.update(cx, |s, cx| {
                    let _ = s.activate_choice(ITEM, &val, cx);
                    s.focus_choice(ITEM, &val, window, cx);
                });
                cx.stop_propagation();
            }
        })
    }
}

fn wrap_row_feedback(
    id: SharedString,
    choice: QuestionnaireChoice,
    is_selected: bool,
    t: &Theme,
) -> Stateful<Div> {
    let hover_bg = t.bg_hover;
    let active_bg = t.bg_selected_muted;
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .cursor_pointer()
        .rounded(px(ROW_RADIUS))
        .when(!is_selected, |row| {
            row.hover(move |s| s.bg(hover_bg))
                .active(move |s| s.bg(active_bg))
        })
        .child(choice)
}

fn keycap_badge(label: String, t: &Theme) -> Div {
    div()
        .min_w(px(20.))
        .h(px(20.))
        .px_1p5()
        .rounded(px(5.))
        .border_1()
        .border_color(t.border_strong)
        .bg(t.bg_editor)
        .flex()
        .items_center()
        .justify_center()
        .font_family(font_mono())
        .text_size(px(fs_xs()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text_muted)
        .child(label)
}

#[cfg(test)]
fn mark_test(id: String, el: Div) -> impl IntoElement {
    use gpui::test::TestSupportExt as _;
    el.id(SharedString::from(id)).test_support()
}

#[cfg(not(test))]
fn mark_test(_id: String, el: Div) -> impl IntoElement {
    el
}

fn confirm_chip(t: &Theme) -> Div {
    div()
        .h(px(20.))
        .px_2()
        .rounded(px(5.))
        .border_1()
        .border_color(t.accent.opacity(0.45))
        .bg(t.bg_accent_soft)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(fs_xs()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.accent_text)
        .child("↵ Enter")
}

/// The one question a panel's questionnaire asks.
const ITEM: &str = "answer";
/// The row that writes the answer in the composer.
const OWN: &str = "own";
const OWN_LABEL: &str = "Write your own response…";

/// The questionnaire behind the panel, and the prompt it was made for.
pub struct ChoiceForm {
    key: String,
    state: Entity<QuestionnaireState>,
    receipt: Option<AnsweredReceipt>,
    _events: [Subscription; 2],
}

/// The name of row `i` of `rows`: its place, or [`OWN`] for the last.
fn value(i: usize, rows: usize) -> String {
    if i + 1 == rows {
        OWN.into()
    } else {
        i.to_string()
    }
}

/// The row picked so far, by its place.
fn selected(state: &Entity<QuestionnaireState>, cx: &gpui::App) -> Option<usize> {
    let state = state.read(cx);
    let picked = state.answer(ITEM)?.choices().first()?.clone();
    let rows = state.item_definition(ITEM)?.choices().len();
    if picked.as_ref() == OWN {
        Some(rows - 1)
    } else {
        picked.parse().ok()
    }
}

fn selected_indices(state: &Entity<QuestionnaireState>, cx: &gpui::App) -> Vec<usize> {
    let state = state.read(cx);
    let Some(answer) = state.answer(ITEM) else {
        return Vec::new();
    };
    answer
        .choices()
        .iter()
        .filter_map(|c| c.parse::<usize>().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_option_extracts_recommended_and_parenthetical() {
        let parsed = parse_option(
            "(Recommended) Chat composer input pill (currently 46dp tall with 28dp buttons)",
            None,
        );
        assert!(parsed.recommended);
        assert_eq!(parsed.title, "Chat composer input pill");
        assert_eq!(
            parsed.description.as_deref(),
            Some("Currently 46dp tall with 28dp buttons")
        );
    }

    #[test]
    fn parse_option_prefers_explicit_description() {
        let parsed = parse_option(
            "(recommended) Balanced density (ignored)",
            Some("Matches composer rhythm."),
        );
        assert!(parsed.recommended);
        assert_eq!(parsed.title, "Balanced density (ignored)");
        assert_eq!(
            parsed.description.as_deref(),
            Some("Matches composer rhythm.")
        );
    }

    #[test]
    fn parse_option_leaves_plain_label_intact() {
        let parsed = parse_option("Keep current layout", None);
        assert!(!parsed.recommended);
        assert_eq!(parsed.title, "Keep current layout");
        assert_eq!(parsed.description, None);
    }

    #[test]
    fn parse_option_does_not_strip_sole_recommended_word() {
        let parsed = parse_option("(Recommended)", None);
        assert!(!parsed.recommended);
        assert_eq!(parsed.title, "(Recommended)");
    }

    #[test]
    fn summarize_values_strips_recommended_and_parentheticals() {
        let summary = summarize_values(&[
            "(Recommended) Chat composer input pill (currently 46dp)".into(),
            "Drawer search pill (currently 44dp)".into(),
        ]);
        assert_eq!(summary, "Chat composer input pill, Drawer search pill");
    }

    #[test]
    fn parse_choices_reads_last_choices_fence() {
        let text = "Pick one:\n```choices\n[\"One\", \"Two\"]\n```\nLater:\n```choices\n[\"Alpha\", \"\", \"Beta\"]\n```\n";
        assert_eq!(
            parse_choices(text),
            Some(vec!["Alpha".to_string(), "Beta".to_string()])
        );
    }

    #[gpui::test]
    fn multi_select_toggles_and_reports_selected_indices(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|cx| {
            let item = QuestionnaireItemDefinition::new(ITEM, "Pick improvements")
                .with_multiple(true)
                .with_choice(QuestionnaireChoiceDefinition::new("0", "Badges"))
                .with_choice(QuestionnaireChoiceDefinition::new("1", "Receipts"))
                .with_choice(QuestionnaireChoiceDefinition::new("2", "Stepper"));
            QuestionnaireState::new(vec![item], cx)
                .expect("valid schema")
                .with_shortcuts(QuestionnaireShortcutMode::Numbers)
        });

        cx.update(|cx| {
            assert!(selected_indices(&state, cx).is_empty());
            state.update(cx, |s, cx| {
                s.activate_choice(ITEM, "0", cx).unwrap();
                s.activate_choice(ITEM, "2", cx).unwrap();
            });
            assert_eq!(selected_indices(&state, cx), vec![0, 2]);
            state.update(cx, |s, cx| {
                s.activate_choice(ITEM, "0", cx).unwrap();
            });
            assert_eq!(selected_indices(&state, cx), vec![2]);
        });
    }

    #[gpui::test]
    fn single_select_selected_maps_own_to_last_index(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|cx| {
            let item = QuestionnaireItemDefinition::new(ITEM, "Pick one")
                .with_choice(QuestionnaireChoiceDefinition::new("0", "First"))
                .with_choice(QuestionnaireChoiceDefinition::new("1", "Second"))
                .with_choice(QuestionnaireChoiceDefinition::new(OWN, OWN_LABEL));
            QuestionnaireState::new(vec![item], cx).expect("valid schema")
        });

        cx.update(|cx| {
            assert_eq!(selected(&state, cx), None);
            state.update(cx, |s, cx| {
                s.activate_choice(ITEM, "1", cx).unwrap();
            });
            assert_eq!(selected(&state, cx), Some(1));
            state.update(cx, |s, cx| {
                s.activate_choice(ITEM, OWN, cx).unwrap();
            });
            assert_eq!(selected(&state, cx), Some(2));
        });
    }

    struct ChoicePanelFixture {
        width: f32,
        state: Entity<QuestionnaireState>,
        options: Vec<String>,
        submitted: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
        _sub: Subscription,
    }

    impl ChoicePanelFixture {
        fn new(
            width: f32,
            options: Vec<String>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Self {
            let mut item = QuestionnaireItemDefinition::new(ITEM, "How should we proceed?");
            for (i, option) in options.iter().enumerate() {
                let parsed = parse_option(option, None);
                item = item.with_choice(QuestionnaireChoiceDefinition::new(
                    i.to_string(),
                    parsed.title,
                ));
            }
            let state = cx.new(|cx| {
                QuestionnaireState::new(vec![item], cx)
                    .expect("valid schema")
                    .with_shortcuts(QuestionnaireShortcutMode::Numbers)
            });
            let submitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let submitted_ref = std::rc::Rc::clone(&submitted);
            let sub = cx.subscribe_in(
                &state,
                window,
                move |_, state, event: &QuestionnaireEvent, window, cx| match event {
                    QuestionnaireEvent::AnswerChanged(_) => {
                        let focused = state.read(cx).focused_current_choice(window).cloned();
                        state.update(cx, |s, cx| {
                            let _ = s.set_current_item(ITEM, window, cx);
                            if let Some(value) = focused {
                                s.focus_choice(ITEM, &value, window, cx);
                            }
                        });
                    }
                    QuestionnaireEvent::Submit(submission) => {
                        if let Some(first) =
                            submission.answer(ITEM).and_then(|a| a.choices().first())
                        {
                            submitted_ref.borrow_mut().push(first.to_string());
                        }
                    }
                    _ => {}
                },
            );
            Self {
                width,
                state,
                options,
                submitted,
                _sub: sub,
            }
        }
    }

    impl Render for ChoicePanelFixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            use gpui::test::TestSupportExt as _;

            let t = Theme::dark();
            let current = selected(&self.state, cx);
            let rows = self
                .options
                .iter()
                .enumerate()
                .map(|(i, raw)| {
                    let parsed = parse_option(raw, None);
                    styled_choice_row(
                        &self.state,
                        ChoiceRowProps {
                            val: i.to_string(),
                            parsed,
                            key_label: (i + 1).to_string(),
                            is_selected: current == Some(i),
                            multi_select: false,
                        },
                        &t,
                    )
                    .test_support()
                })
                .collect::<Vec<_>>();

            div().w(px(self.width)).p_4().child(
                div().id("card").test_support().w_full().min_w_0().child(
                    Questionnaire::new(&self.state)
                        .small()
                        .w_full()
                        .min_w_0()
                        .gap_0()
                        .rounded(px(SHEET_RADIUS))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.bg_panel)
                        .overflow_hidden()
                        .child(
                            QuestionnaireItem::new(&self.state, ITEM)
                                .w_full()
                                .min_w_0()
                                .gap_0()
                                .child(
                                    QuestionnaireChoices::new(&self.state, ITEM)
                                        .w_full()
                                        .min_w_0()
                                        .p_2()
                                        .gap_1()
                                        .children(rows),
                                ),
                        ),
                ),
            )
        }
    }

    #[gpui::test]
    fn long_choice_title_wraps_without_overlapping_shortcut(cx: &mut gpui::TestAppContext) {
        use gpui::test::TestWindowExt as _;

        let opt0 = "(Recommended) All 4 steps now: move provider/mcp/ to mcp/{client,builtin,bridge}/ + ipc/ and add mcp_naming in patchwork_harness";
        let opt1 = "Steps 1–3 only first (no file moves yet): add mcp_naming, builtin registry, and ipc/ while keeping provider/mcp/ in place";
        let opt2 = "(Recommended) Keep default";

        for width in [420., 560., 720.] {
            cx.update(|cx| {
                gpui::init(cx);
                cx.set_global(gpui::component::Theme::default());
                cx.set_global(Theme::dark());
            });
            let options = vec![opt0.to_string(), opt1.to_string(), opt2.to_string()];
            let (_, vcx) =
                cx.add_window_view(move |w, cx| ChoicePanelFixture::new(width, options, w, cx));
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.render_frame(cx);
                let card = window.find("card").bounds();
                let title0 = window.find("choices-row-0-title").bounds();
                let title1 = window.find("choices-row-1-title").bounds();
                let title2 = window.find("choices-row-2-title").bounds();
                let badge2 = window.find("choices-row-2-recommended").bounds();
                let key1 = window.find("choices-row-0-shortcut").bounds();
                let key2 = window.find("choices-row-1-shortcut").bounds();
                let key3 = window.find("choices-row-2-shortcut").bounds();

                assert!(
                    title0.right() <= key1.left(),
                    "at {width}px option 0 title {title0:?} overlaps shortcut 1 {key1:?}"
                );
                assert!(
                    title1.right() <= key2.left(),
                    "at {width}px option 1 title {title1:?} overlaps shortcut 2 {key2:?}"
                );
                assert!(
                    title0.right() <= card.right(),
                    "at {width}px option 0 title {title0:?} overflows card {card:?}"
                );
                assert!(
                    title1.right() <= card.right(),
                    "at {width}px option 1 title {title1:?} overflows card {card:?}"
                );
                assert!(
                    badge2.left() >= title2.right() && badge2.right() <= key3.left(),
                    "at {width}px short option badge {badge2:?} should sit inline between title {title2:?} and shortcut {key3:?}"
                );
                if width <= 560. {
                    assert!(
                        title0.size.height > px(24.),
                        "at {width}px option 0 title did not wrap: {title0:?}"
                    );
                    assert!(
                        title1.size.height > px(24.),
                        "at {width}px option 1 title did not wrap: {title1:?}"
                    );
                }
            });
        }
    }

    #[gpui::test]
    fn single_select_click_selects_without_submitting_until_enter(cx: &mut gpui::TestAppContext) {
        use gpui::test::TestWindowExt as _;
        use gpui::{Modifiers, MouseButton, MouseUpEvent};

        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            cx.set_global(Theme::dark());
        });
        let options = vec!["Option A".to_string(), "Option B".to_string()];
        let (view, vcx) =
            cx.add_window_view(move |w, cx| ChoicePanelFixture::new(600., options, w, cx));
        vcx.run_until_parked();

        let (row0_center, row1_center) = vcx.update(|window, cx| {
            window.render_frame(cx);
            (
                window.find("choices-row-0").bounds().center(),
                window.find("choices-row-1").bounds().center(),
            )
        });

        let click = |vcx: &mut gpui::VisualTestContext, at| {
            vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            vcx.simulate_event(MouseUpEvent {
                position: at,
                button: MouseButton::Left,
                modifiers: Modifiers::none(),
                click_count: 1,
            });
            vcx.run_until_parked();
        };

        click(vcx, row0_center);
        vcx.update(|window, cx| {
            let fixture = view.read(cx);
            assert_eq!(selected(&fixture.state, cx), Some(0));
            assert_eq!(
                fixture
                    .state
                    .read(cx)
                    .focused_current_choice(window)
                    .map(SharedString::as_ref),
                Some("0")
            );
            assert!(
                fixture.submitted.borrow().is_empty(),
                "first click must not submit"
            );
        });

        click(vcx, row0_center);
        vcx.update(|_, cx| {
            let fixture = view.read(cx);
            assert_eq!(selected(&fixture.state, cx), Some(0));
            assert!(
                fixture.submitted.borrow().is_empty(),
                "clicking an already-selected row must not submit"
            );
        });

        click(vcx, row1_center);
        vcx.update(|_, cx| {
            let fixture = view.read(cx);
            assert_eq!(selected(&fixture.state, cx), Some(1));
            assert!(
                fixture.submitted.borrow().is_empty(),
                "clicking another row must not submit"
            );
        });

        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            let fixture = view.read(cx);
            assert_eq!(fixture.submitted.borrow().as_slice(), &["1"]);
        });
    }
}
