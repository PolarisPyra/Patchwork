use quilt::overlay::DialogExt as _;
use quilt::button::ButtonVariants as _;
use quilt::overlay::Dialog;
use patchwork_ui::editor::{Input, InputEvent, TextArea};
use gpui::{Entity, FontWeight, SharedString, Subscription, WeakEntity, Window, div, prelude::*, px};
use patchwork_domain::workflows::{BUILTIN_WORKFLOWS, WorkflowTemplate, render_workflow};
use patchwork_ui::{fs_sm, fs_xs, radius, theme};

use crate::window::Workspace;

struct WorkflowPicker {
    selected: usize,
    objective: Entity<TextArea>,
    workspace: WeakEntity<Workspace>,
    _sub: Subscription,
}

impl WorkflowPicker {
    fn new(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let objective =
            cx.new(|cx| TextArea::input(cx).placeholder("Describe the task objective (optional)"));
        let sub = cx.subscribe_in(
            &objective,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.insert(window, cx);
                } else {
                    cx.notify();
                }
            },
        );
        Self {
            selected: 0,
            objective,
            workspace,
            _sub: sub,
        }
    }

    fn current(&self) -> &'static WorkflowTemplate {
        BUILTIN_WORKFLOWS
            .get(self.selected)
            .unwrap_or(&BUILTIN_WORKFLOWS[0])
    }

    fn insert(&self, window: &mut Window, cx: &mut Context<Self>) {
        let objective = self.objective.read(cx).value().to_string();
        let prompt = render_workflow(self.current(), &objective);
        window.close_dialog(cx);
        let _ = self.workspace.update(cx, |w, cx| {
            w.composer.update(cx, |c, cx| {
                c.fill(&prompt, Vec::new(), window, cx);
            });
        });
    }
}

impl Render for WorkflowPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let active = self.current();

        let list_rows: Vec<_> = BUILTIN_WORKFLOWS
            .iter()
            .enumerate()
            .map(|(ix, wf)| {
                let selected = ix == self.selected;
                div()
                    .id(SharedString::from(format!("workflow-item-{}", wf.id)))
                    .px_3()
                    .py_2()
                    .rounded(px(radius()))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.bg_hover))
                    .hover(move |s| s.bg(t.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = ix;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(fs_sm()))
                            .font_weight(if selected {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(t.text)
                            .child(wf.name),
                    )
            })
            .collect();

        let steps: Vec<_> = active
            .steps
            .iter()
            .enumerate()
            .map(|(ix, step)| {
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .py_1()
                    .child(
                        div()
                            .w(px(18.))
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text_muted)
                            .child(format!("{}.", ix + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.text)
                                    .child(step.title),
                            )
                            .child(
                                div()
                                    .text_size(px(fs_xs()))
                                    .text_color(t.text_muted)
                                    .child(step.instruction),
                            ),
                    )
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(
                        div()
                            .w(px(210.))
                            .min_w(px(160.))
                            .max_w_full()
                            .flex_shrink(1.)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(list_rows),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_muted)
                                    .child(active.summary),
                            )
                            .children(steps),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .child("Objective"),
                    )
                    .child(Input::new(&self.objective).aria_label("Objective")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        patchwork_ui::button("workflow-cancel")
                            .ghost()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        patchwork_ui::button("workflow-insert")
                            .primary()
                            .label("Insert into draft")
                            .on_click(cx.listener(|this, _, window, cx| this.insert(window, cx))),
                    ),
            )
    }
}

pub(crate) fn open_workflows(
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let view = cx.new(|cx| WorkflowPicker::new(workspace, window, cx));
    window.open_dialog(cx, move |dialog: Dialog, _, _| {
        dialog
            .title(patchwork_ui::dialog_title("Workflow templates"))
            .w(px(640.))
            .child(view.clone())
    });
}
