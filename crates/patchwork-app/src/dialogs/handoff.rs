use gpui::component::WindowExt as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::dialog::Dialog;
use gpui::component::input::{Textarea, TextareaState};
use gpui::{ClipboardItem, Entity, WeakEntity, Window, div, prelude::*, px};
use patchwork_domain::handoff::build_handoff_brief;
use patchwork_ui::{fs_sm, theme};

use crate::window::Workspace;

struct HandoffEditor {
    brief: Entity<TextareaState>,
    project_id: Option<String>,
    workspace: WeakEntity<Workspace>,
}

impl HandoffEditor {
    fn new(
        initial: &str,
        project_id: Option<String>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let brief = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(10, 20);
            state.set_value(initial, window, cx);
            state
        });
        Self {
            brief,
            project_id,
            workspace,
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let text = self.brief.read(cx).value().to_string();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn start_new_chat(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.brief.read(cx).value().to_string();
        let project_id = self.project_id.clone();
        window.close_dialog(cx);
        let _ = self.workspace.update(cx, |w, cx| {
            w.new_chat_in(project_id, None, window, cx);
            w.composer.update(cx, |c, cx| {
                c.fill(&text, Vec::new(), window, cx);
            });
        });
    }
}

impl Render for HandoffEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child("Review or edit the summary before copying or starting a new chat."),
            )
            .child(Textarea::new(&self.brief).aria_label("Handoff brief"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        patchwork_ui::button("handoff-copy")
                            .ghost()
                            .label("Copy brief")
                            .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                    )
                    .child(
                        patchwork_ui::button("handoff-new-chat")
                            .primary()
                            .label("Start new chat with brief")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_new_chat(window, cx);
                            })),
                    ),
            )
    }
}

pub(crate) fn open_handoff(
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some((brief, project_id)) = workspace
        .read_with(cx, |w, cx| {
            let chat = w.chat.as_ref()?;
            let project_name = w.project(cx).map(|p| p.name.as_str());
            Some((
                build_handoff_brief(chat, project_name),
                chat.project_id.clone(),
            ))
        })
        .ok()
        .flatten()
    else {
        return;
    };

    let view = cx.new(|cx| HandoffEditor::new(&brief, project_id, workspace, window, cx));
    window.open_dialog(cx, move |dialog: Dialog, _, _| {
        dialog
            .close_button(false)
            .title(patchwork_ui::dialog_title("Prepare task handoff"))
            .w(px(640.))
            .child(view.clone())
    });
}
