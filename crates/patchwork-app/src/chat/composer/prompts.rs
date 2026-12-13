use std::sync::Arc;
use gpui::Context;
use patchwork_client::AppState;
use patchwork_ui::{Choice, tasks::off_thread};
use super::Composer;

impl Composer {
    pub(super) fn load_prompts(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(AppState::get(cx).core());
        off_thread(
            cx,
            move || core.saved_prompts(),
            |this, prompts, cx| {
                match prompts {
                    Ok(items) => this.prompts = items,
                    Err(error) => AppState::set_error(cx, Some(error.to_string())),
                }
                cx.notify();
            },
        );
    }

    fn prompt_action(label: &'static str, text: String, keep: bool, cx: &Context<Self>) -> Choice {
        let composer = cx.entity().downgrade();
        Choice::new(label, move |window, cx| {
            let _ = composer.update(cx, |this, cx| {
                this.close_menu(window, cx);
                let core = Arc::clone(AppState::get(cx).core());
                let text = text.clone();
                off_thread(
                    cx,
                    move || core.save_prompt(&text, keep),
                    |this, result, cx| {
                        if let Err(error) = result {
                            AppState::set_error(cx, Some(error.to_string()));
                        }
                        this.load_prompts(cx);
                    },
                );
            });
        })
    }

    pub(super) fn prompt_menu(&self, cx: &Context<Self>) -> Option<Choice> {
        let draft = &self.editor.read(cx).content;
        let mut rows = Vec::new();
        if !draft.trim().is_empty() && !self.prompts.contains(draft) {
            rows.push(Self::prompt_action(
                "Save draft text",
                draft.clone(),
                true,
                cx,
            ));
        }
        for text in &self.prompts {
            let composer = cx.entity().downgrade();
            let value = text.clone();
            let insert = Choice::new("Insert at cursor", move |window, cx| {
                let _ = composer.update(cx, |this, cx| {
                    this.close_menu(window, cx);
                    this.focus(window, cx);
                    this.editor.update(cx, |field, cx| {
                        let at = field.caret().unwrap_or(field.content.len());
                        field.replace(at..at, &value, window, cx);
                    });
                });
            });
            let remove = Self::prompt_action("Remove from library", text.clone(), false, cx);
            let label: String = text
                .split_whitespace()
                .take(10)
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(60)
                .collect();
            rows.push(Choice::submenu(label, vec![insert, remove]));
        }
        (!rows.is_empty()).then(|| Choice::submenu("Saved prompts", rows))
    }
}
