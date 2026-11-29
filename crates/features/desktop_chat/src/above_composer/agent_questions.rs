//! What the agent waits on above the composer: its questions, and the options a reply offers in a
//! ```choices``` fence.

// Rust guideline compliant 2026-11-27

use crate::prelude::*;
use patchwork_client::AppState;
use std::collections::HashMap;

use gpui::component::questionnaire::{
    Questionnaire, QuestionnaireChoice, QuestionnaireChoiceDefinition, QuestionnaireChoices,
    QuestionnaireEvent, QuestionnaireItem, QuestionnaireItemDefinition, QuestionnaireShortcutMode,
    QuestionnaireState, QuestionnaireTitle,
};
use gpui::component::Sizable as _;
use gpui::{
    Div, Entity, Focusable, FontWeight, Keystroke, Stateful, StyleRefinement, Subscription, Window,
    div, prelude::*, px,
};
use patchwork_client::local::core::chats::{ApprovalStatus, MessageStatus, Role as MessageRole};

use patchwork_design_theme::{fs_md, radius, radius_sm, Theme};
use crate::window::{is_working};

/// Most options a ```choices``` fence offers.
const MAX_CHOICES: usize = 9;

/// The answers given so far to a request's questions, and whether the shown one is being written in
/// the composer instead of picked.
pub struct Answering {
    id: String,
    answers: HashMap<String, Vec<String>>,
    in_composer: bool,
}

/// What the panel shows: a question the agent asked, or the options of the last reply.
pub struct Prompt {
    /// The request or reply it belongs to; the highlighted row starts over when it changes.
    key: String,
    question: Option<String>,
    options: Vec<String>,
    descriptions: Vec<String>,
    /// A click or number key only highlights an option, and a second one sends it.
    confirm: bool,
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
            let question = asking
                .questions
                .iter()
                .find(|q| !answered.contains_key(&q.id));
            if let Some(q) = question.filter(|_| !self.answering_in_composer()) {
                return Some(Prompt {
                    key: format!("{}-{}", asking.id, q.id),
                    question: Some(q.question.clone()),
                    options: q.options.iter().map(|o| o.label.clone()).collect(),
                    descriptions: q.options.iter().map(|o| o.description.clone()).collect(),
                    confirm: AppState::get(cx).settings.confirm_answers,
                });
            }
        }
        let (id, options) = self.choices()?;
        self.shown_choice = Some(id.clone());
        Some(Prompt {
            key: id,
            question: None,
            options,
            descriptions: Vec::new(),
            confirm: false,
        })
    }

    /// Records the answer to the shown question, and sends them all once the last is answered.
    fn answer_question(&mut self, answer: String, cx: &mut Context<Self>) {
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
        answers.insert(question.id.clone(), vec![answer]);
        if asking.questions.iter().all(|q| answers.contains_key(&q.id)) {
            self.answering = None;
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
        self.send(option, Vec::new(), None, None, cx);
    }

    /// "Submit my own response": the composer takes the answer.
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
        let form = self.choice_form.as_ref().map(|f| f.state.clone());
        let in_form = form
            .as_ref()
            .is_some_and(|f| f.read(cx).focus_handle().contains_focused(window, cx));
        let editor = &self.composer.read(cx).editor;
        let composer = editor.focus_handle(cx);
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
        let rows = prompt.options.len() + 1;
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
                let send = !prompt.confirm || current == Some(n - 1);
                state.update(cx, |s, cx| {
                    let _ = s.activate_choice(ITEM, &value(n - 1, rows), cx);
                    if send {
                        s.confirm_current(window, cx);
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
        );
        for (i, option) in prompt.options.iter().enumerate() {
            let mut choice = QuestionnaireChoiceDefinition::new(value(i, rows), option.clone());
            if let Some(d) = prompt.descriptions.get(i).filter(|d| !d.is_empty()) {
                choice = choice.with_description(d.clone());
            }
            item = item.with_choice(choice);
        }
        item = item.with_choice(QuestionnaireChoiceDefinition::new(OWN, OWN_LABEL));
        let state = cx.new(|cx| {
            QuestionnaireState::new(vec![item], cx)
                // Its rows are named by their place, so no two share a name.
                .expect("questionnaire rows have distinct names")
                .with_shortcuts(QuestionnaireShortcutMode::Numbers)
        });
        let (options, confirm) = (prompt.options.clone(), prompt.confirm);
        let events = cx.subscribe_in(
            &state,
            window,
            move |w: &mut Self, state, event: &QuestionnaireEvent, window, cx| match event {
                // With confirming on, a click only picks the row: the questionnaire's own
                // confirm, which would send it, is called off, and a second click sends it.
                QuestionnaireEvent::AnswerChanged(_) if confirm => {
                    let focused = state.read(cx).focused_current_choice(window).cloned();
                    state.update(cx, |s, cx| {
                        let _ = s.set_current_item(ITEM, window, cx);
                        if let Some(value) = focused {
                            s.focus_choice(ITEM, &value, window, cx);
                        }
                    });
                }
                QuestionnaireEvent::Submit(submission) => {
                    let picked = submission
                        .answer(ITEM)
                        .and_then(|a| a.choices().first().cloned());
                    match picked.as_deref() {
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
            _events: [events, redraw],
        });
        state
    }
}

impl<W: ChatWindow> AgentQuestionsExt for W {}

/// Numbered options above the composer, as gpui-kit's questionnaire.
///
/// A click or number key sends an option, and the arrows pick one for Enter; with `confirm`, a
/// click or number key picks it and a second sends it. The last row writes the answer instead
/// of sending.
pub fn choice_panel<W: ChatWindow>(
    w: &mut W,
    prompt: Prompt,
    t: &Theme,
    window: &mut Window,
    cx: &mut Context<W>,
) -> Stateful<Div> {
    let state = w.choice_form_for(&prompt, window, cx);
    let rows = prompt.options.len() + 1;
    // The label and description may shrink below their one-line width, so a long description
    // wraps inside its card instead of running past it.
    let row = |i: usize| {
        QuestionnaireChoice::new(&state, ITEM, value(i, rows))
            .rounded(px(radius_sm()))
            .content_style(StyleRefinement::default().min_w_0())
    };
    let choices = (0..prompt.options.len())
        .map(row)
        .chain(std::iter::once(row(rows - 1)))
        .collect::<Vec<_>>();
    div().id("choices").mb_1p5().child(
        Questionnaire::new(&state)
            .small()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .p_2()
            .child(
                QuestionnaireItem::new(&state, ITEM)
                    .children(prompt.question.map(|q| {
                        QuestionnaireTitle::new(&state, ITEM)
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(q)
                    }))
                    .child(QuestionnaireChoices::new(&state, ITEM).children(choices)),
            ),
    )
}

/// The one question a panel's questionnaire asks.
const ITEM: &str = "answer";
/// The row that writes the answer in the composer.
const OWN: &str = "own";
const OWN_LABEL: &str = "Submit my own response";

/// The questionnaire behind the panel, and the prompt it was made for.
pub struct ChoiceForm {
    key: String,
    state: Entity<QuestionnaireState>,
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
