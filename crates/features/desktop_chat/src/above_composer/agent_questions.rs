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
use patchwork_design_icons::{IconName, icon};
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
    /// The request or reply it belongs to; the highlighted row starts over when it changes.
    key: String,
    question: Option<String>,
    header: Option<String>,
    options: Vec<String>,
    descriptions: Vec<String>,
    multi_select: bool,
    /// A click or number key only highlights an option, and a second one sends it.
    confirm: bool,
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
    fn prompt(&mut self, cx: &gpui::App) -> Option<Prompt> {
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
                    confirm: AppState::get(cx).settings.confirm_answers,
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
            confirm: false,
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
        patchwork_design_tasks::after(cx, Duration::from_millis(RECEIPT_MS), move |this, cx| {
            if let Some(form) = this.choice_form.as_mut()
                && form.receipt.as_ref().is_some_and(|r| r.seq == seq)
            {
                form.receipt = None;
                cx.notify();
            }
        });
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
        // A message already being written keeps its digits, arrows and Enter.
        let writing = !editor.read(cx).content.is_empty() && keystroke.key != "escape";
        if in_form {
            if keystroke.key != "escape" {
                return;
            }
        } else if window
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
                state.update(cx, |s, cx| {
                    let _ = s.activate_choice(ITEM, &value(next, rows), cx);
                });
            }
            "enter" => {
                if current.is_none() {
                    return;
                }
                state.update(cx, |s, cx| s.confirm_current(window, cx));
            }
            key => {
                let Some(n) = key.parse::<usize>().ok().filter(|n| (1..=rows).contains(n)) else {
                    return;
                };
                let val = value(n - 1, rows);
                if prompt.confirm {
                    let send = current == Some(n - 1);
                    state.update(cx, |s, cx| {
                        let _ = s.activate_choice(ITEM, &val, cx);
                        if send {
                            s.confirm_current(window, cx);
                        }
                    });
                } else {
                    state.update(cx, |s, cx| {
                        let _ = s.choose(ITEM, &val, window, cx);
                    });
                }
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
        let (options, confirm, multi_select) =
            (prompt.options.clone(), prompt.confirm, prompt.multi_select);
        let events = cx.subscribe_in(
            &state,
            window,
            move |w: &mut Self, state, event: &QuestionnaireEvent, window, cx| match event {
                // With confirming on, a click only picks the row: the questionnaire's own
                // confirm, which would send it, is called off, and a second click sends it.
                QuestionnaireEvent::AnswerChanged(_) if confirm && !multi_select => {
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
    let confirm = prompt.confirm;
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
                    confirm,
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
                if confirm && cs.is_selected() {
                    confirm_chip(&t_sc).mb(px(1.)).into_any_element()
                } else {
                    keycap_badge(own_key.clone(), &t_sc)
                        .mb(px(1.))
                        .into_any_element()
                }
            })
            .child(
                div()
                    .text_size(px(fs_md()))
                    .line_height(px(20.))
                    .text_color(if is_selected { t.text } else { t.text_muted })
                    .child(OWN_LABEL),
            );
        wrap_row_feedback("choices-row-own".into(), choice, is_selected, &theme_copy)
            .into_any_element()
    };

    let list_divider = div().h(px(1.)).mx_2().my_1().bg(hairline);

    let list = QuestionnaireChoices::new(&state, ITEM)
        .p_2()
        .gap_1()
        .children(choice_rows)
        .child(list_divider)
        .child(custom_row);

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
    } else if confirm && current_single.is_some() {
        ("Press Enter or click again to send".to_string(), true)
    } else {
        (format!("1–{rows} pick · ↑↓ move · Esc dismiss"), false)
    };

    let show_back = prompt.step.is_some_and(|(cur, _)| cur > 1);
    let is_last_step = prompt.step.is_none_or(|(cur, total)| cur >= total);
    let primary_verb = if is_last_step { "Send" } else { "Continue" };
    let show_primary = multi_select || confirm;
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

    let primary_btn = show_primary.then(|| {
        let state_for_submit = state.clone();
        button("choices-submit")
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
            })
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
                .children(primary_btn),
        );

    div().id("choices").mb_2().child(
        Questionnaire::new(&state)
            .small()
            .gap_0()
            .rounded(px(SHEET_RADIUS))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .overflow_hidden()
            .child(
                QuestionnaireItem::new(&state, ITEM)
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
    confirm: bool,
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
        confirm,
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

    let title_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .text_size(px(fs_md()))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text)
                .child(parsed.title),
        )
        .when(parsed.recommended, |row| {
            row.child(
                div()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(t.bg_accent_soft)
                    .text_size(px(fs_xs()))
                    .line_height(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_text)
                    .child("Recommended"),
            )
        });

    let choice = QuestionnaireChoice::new(state, ITEM, val)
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
            if !multi_select && confirm && cs.is_selected() {
                confirm_chip(&t_sc).mb(px(1.)).into_any_element()
            } else {
                keycap_badge(key_label.clone(), &t_sc)
                    .mb(px(1.))
                    .into_any_element()
            }
        })
        .child(title_row)
        .when_some(parsed.description, |choice, desc| {
            choice.child(
                div()
                    .text_size(px(fs_sm()))
                    .line_height(px(17.))
                    .text_color(t.text_muted)
                    .child(desc),
            )
        });

    wrap_row_feedback(row_id, choice, is_selected, t)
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
        .child("↵ Confirm")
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
}
