use std::collections::HashMap;
use std::time::Duration;

use gpui::{Focusable, Keystroke, Window, prelude::*};
use patchwork_client::AppState;
use patchwork_client::local::core::chats::{Approval, ApprovalStatus, MessageStatus, Role as MsgRole};

use crate::chat::window::is_working;
use crate::window::Workspace;

use super::parse::{parse_choices, summarize_values};
use super::{AnsweredReceipt, Answering, ChoiceForm, Prompt, RECEIPT_MS};

impl Workspace {
    fn asking(&self) -> Option<&Approval> {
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

    pub(crate) fn answering_in_composer(&self) -> bool {
        let Some(asking) = self.asking() else {
            return false;
        };
        self.answering
            .as_ref()
            .is_some_and(|a| a.id == asking.id && a.in_composer)
    }

    pub(super) fn composer_question_title(&self) -> Option<String> {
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

    pub(super) fn back_to_options(&mut self, cx: &mut Context<Self>) {
        if let Some(answering) = self.answering.as_mut() {
            answering.in_composer = false;
            cx.notify();
        }
    }

    pub(super) fn previous_question(&mut self, cx: &mut Context<Self>) {
        let Some(asking) = self.asking().cloned() else {
            return;
        };
        let mut answers = self.answered(&asking.id);
        let current_ix = asking
            .questions
            .iter()
            .position(|q| !answers.contains_key(&q.id))
            .unwrap_or(asking.questions.len());
        let Some(target_ix) = current_ix.checked_sub(1) else {
            return;
        };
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

    fn choices(&self) -> Option<(String, Vec<String>)> {
        let chat = self.chat.as_ref()?;
        let last = chat.messages.last()?;
        if is_working(chat)
            || last.role != MsgRole::Assistant
            || last.status != MessageStatus::Complete
            || self.dismissed_choices.contains(&last.id)
        {
            return None;
        }
        Some((last.id.clone(), parse_choices(&last.text)?))
    }

    pub(super) fn prompt(&mut self) -> Option<Prompt> {
        if let Some(asking) = self.asking() {
            let answered = self.answered(&asking.id);
            let total = asking.questions.len();
            let ix = asking
                .questions
                .iter()
                .position(|q| !answered.contains_key(&q.id))
                .filter(|_| !self.answering_in_composer())?;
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

    pub(super) fn ensure_choice_form(&mut self, key: &str) -> &mut ChoiceForm {
        let matches = self.choice_form.as_ref().is_some_and(|f| f.key == key);
        if !matches {
            self.choice_form = Some(ChoiceForm {
                key: key.to_string(),
                cursor: None,
                selected: Vec::new(),
                receipt: None,
            });
        }
        self.choice_form.get_or_insert_with(|| ChoiceForm {
            key: key.to_string(),
            cursor: None,
            selected: Vec::new(),
            receipt: None,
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

    pub(crate) fn answer_question(&mut self, answer: String, cx: &mut Context<Self>) {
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
        let receipt = AnsweredReceipt {
            chat_id,
            seq,
            summary,
        };
        if let Some(form) = self.choice_form.as_mut() {
            form.receipt = Some(receipt);
        } else {
            self.choice_form = Some(ChoiceForm {
                key: String::new(),
                cursor: None,
                selected: Vec::new(),
                receipt: Some(receipt),
            });
        }
        patchwork_ui::tasks::after(cx, Duration::from_millis(RECEIPT_MS), move |this, cx| {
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

    pub(super) fn write_own(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn dismiss_prompt(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.asking().map(|a| a.id.clone()) {
            self.answering = None;
            self.respond_question(&id, false, HashMap::new(), cx);
        } else if let Some((id, _)) = self.choices() {
            self.dismissed_choices.insert(id);
        }
        cx.notify();
    }

    pub(super) fn toggle_choice(
        &mut self,
        key: &str,
        idx: usize,
        multi_select: bool,
        cx: &mut Context<Self>,
    ) {
        let form = self.ensure_choice_form(key);
        form.cursor = Some(idx);
        if multi_select {
            if let Some(pos) = form.selected.iter().position(|&v| v == idx) {
                form.selected.remove(pos);
            } else {
                form.selected.push(idx);
                form.selected.sort_unstable();
            }
        } else {
            form.selected.clear();
            form.selected.push(idx);
        }
        cx.notify();
    }

    pub(super) fn submit_prompt(
        &mut self,
        prompt: &Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (cursor, selected) = self
            .choice_form
            .as_ref()
            .filter(|f| f.key == prompt.key)
            .map_or((None, Vec::new()), |f| (f.cursor, f.selected.clone()));
        let own_idx = prompt.options.len();
        if prompt.multi_select {
            if cursor == Some(own_idx) {
                return self.write_own(window, cx);
            }
            let picked: Vec<String> = selected
                .into_iter()
                .filter_map(|i| prompt.options.get(i).cloned())
                .collect();
            self.pick_many(picked, cx);
            return;
        }
        match selected.first().copied() {
            Some(i) if i == own_idx => self.write_own(window, cx),
            Some(i) => {
                if let Some(option) = prompt.options.get(i).cloned() {
                    self.pick(option, cx);
                }
            }
            None => {}
        }
    }

    pub(crate) fn on_prompt_key(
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
        let empty = editor.read(cx).content.is_empty();
        if self.answering_in_composer() && keystroke.key == "escape" && empty {
            self.back_to_options(cx);
            cx.stop_propagation();
            return;
        }
        let writing = !empty && keystroke.key != "escape";
        if window
            .focused(cx)
            .is_some_and(|f| (f != composer && f != self.focus) || (f == composer && writing))
        {
            return;
        }
        let Some(prompt) = self.prompt() else {
            return;
        };
        let rows = prompt.options.len() + 1;
        let own_idx = prompt.options.len();
        match keystroke.key.as_str() {
            "escape" => self.dismiss_prompt(cx),
            key @ ("down" | "up") => {
                let form = self.ensure_choice_form(&prompt.key);
                let next = match form.cursor {
                    None if key == "down" => 0,
                    None => rows - 1,
                    Some(i) if key == "down" => (i + 1) % rows,
                    Some(i) => (i + rows - 1) % rows,
                };
                form.cursor = Some(next);
                if !prompt.multi_select {
                    form.selected.clear();
                    form.selected.push(next);
                }
                cx.notify();
            }
            "space" if prompt.multi_select => {
                let cursor = self
                    .choice_form
                    .as_ref()
                    .filter(|f| f.key == prompt.key)
                    .and_then(|f| f.cursor);
                match cursor {
                    Some(i) if i == own_idx => self.write_own(window, cx),
                    Some(i) => self.toggle_choice(&prompt.key, i, true, cx),
                    None => return,
                }
            }
            "enter" => {
                let has_action = self
                    .choice_form
                    .as_ref()
                    .filter(|f| f.key == prompt.key)
                    .is_some_and(|f| {
                        !f.selected.is_empty() || (prompt.multi_select && f.cursor == Some(own_idx))
                    });
                if !has_action {
                    return;
                }
                self.submit_prompt(&prompt, window, cx);
            }
            key => {
                let Some(n) = key.parse::<usize>().ok().filter(|n| (1..=rows).contains(n)) else {
                    return;
                };
                let idx = n - 1;
                if prompt.multi_select && idx == own_idx {
                    self.write_own(window, cx);
                } else {
                    self.toggle_choice(&prompt.key, idx, prompt.multi_select, cx);
                }
            }
        }
        cx.stop_propagation();
    }
}
