use std::collections::HashMap;

use gpui::component::WindowExt as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::dialog::DialogFooter;
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::{
    App, Entity, FontWeight, SharedString, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use patchwork_domain::prompt_templates::{
    BUILTIN_TEMPLATES, PromptTemplate, extract_placeholders, render_template,
};
use patchwork_ui::{font_mono, fs_xs, radius, theme};

use crate::window::Workspace;

const DIALOG_W: f32 = 560.;

struct PromptStudioView {
    workspace: WeakEntity<Workspace>,
    project_name: String,
    selected: usize,
    fields: Vec<(String, Entity<InputState>)>,
    subs: Vec<Subscription>,
}

impl PromptStudioView {
    fn new(
        workspace: WeakEntity<Workspace>,
        project_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            workspace,
            project_name,
            selected: 0,
            fields: Vec::new(),
            subs: Vec::new(),
        };
        view.rebuild_fields(window, cx);
        view
    }

    fn current(&self) -> PromptTemplate {
        BUILTIN_TEMPLATES
            .get(self.selected)
            .copied()
            .unwrap_or(BUILTIN_TEMPLATES[0])
    }

    fn rebuild_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fields.clear();
        self.subs.clear();
        let keys = extract_placeholders(self.current().body);
        for key in keys {
            let initial = if key == "project" {
                self.project_name.clone()
            } else {
                String::new()
            };
            let placeholder = format!("Value for {key}");
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                if !initial.is_empty() {
                    state.set_value(initial, window, cx);
                }
                state
            });
            let sub = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            self.fields.push((key, input));
            self.subs.push(sub);
        }
    }

    fn rendered(&self, cx: &App) -> String {
        let mut values = HashMap::with_capacity(self.fields.len());
        for (key, input) in &self.fields {
            values.insert(key.clone(), input.read(cx).value().to_string());
        }
        render_template(self.current().body, &values)
    }
}

impl Render for PromptStudioView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let preview = self.rendered(cx);
        let list =
            div()
                .flex()
                .flex_wrap()
                .gap_1p5()
                .children(
                    BUILTIN_TEMPLATES
                        .iter()
                        .enumerate()
                        .map(|(index, template)| {
                            let active = index == self.selected;
                            let button = patchwork_ui::button(SharedString::from(format!(
                                "prompt-template-{}",
                                template.id
                            )))
                            .accessibility_label(template.title)
                            .child(template.title)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.selected = index;
                                    this.rebuild_fields(window, cx);
                                    cx.notify();
                                },
                            ));
                            if active {
                                button.primary()
                            } else {
                                button.ghost()
                            }
                        }),
                );

        let inputs = div()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.fields.iter().map(|(key, input)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(fs_xs()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text_muted)
                            .child(key.clone()),
                    )
                    .child(Input::new(input))
            }));

        let preview_box = div()
            .rounded(px(radius()))
            .bg(t.bg_hover)
            .p_3()
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .text_color(t.text)
            .child(preview.clone());

        let workspace = self.workspace.clone();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(list)
            .when(!self.fields.is_empty(), |col| col.child(inputs))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(fs_xs()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text_muted)
                            .child("Preview"),
                    )
                    .child(preview_box),
            )
            .child(
                DialogFooter::new()
                    .child(
                        patchwork_ui::action_button("prompt-studio-cancel")
                            .accessibility_label("Cancel")
                            .child("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        patchwork_ui::action_button("prompt-studio-insert")
                            .primary()
                            .accessibility_label("Insert into draft")
                            .child("Insert into draft")
                            .on_click(move |_, window, cx| {
                                let text = preview.clone();
                                let _ = workspace.update(cx, |w, cx| {
                                    w.composer.update(cx, |composer, cx| {
                                        composer.fill(&text, Vec::new(), window, cx);
                                    });
                                });
                                window.close_dialog(cx);
                            }),
                    ),
            )
    }
}

pub(crate) fn open_prompt_studio(
    workspace: WeakEntity<Workspace>,
    project_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| PromptStudioView::new(workspace, project_name, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .close_button(false)
            .title(patchwork_ui::dialog_title("Prompt templates"))
            .w(px(DIALOG_W))
            .child(view.clone())
    });
}
