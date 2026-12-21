//! Prepare task handoff: the open chat's brief, written by the handoff model, to copy or to start
//! a new chat with. The dialog shows the brief being written, then the brief to edit, or why it
//! could not be written, with Retry. Nothing else stands in for it.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ClipboardItem, Entity, Role, Task, WeakEntity, Window, div, prelude::*, px,
};
use patchwork_client::AppState;
use patchwork_ui::editor::{TextArea, Textarea};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{fs_sm, tabular_figures, theme};
use quilt::Disableable as _;
use quilt::button::ButtonVariants as _;
use quilt::overlay::{Dialog, DialogExt as _};
use quilt::{ShimmerText, Skeleton};

use crate::window::Workspace;

/// The sections a brief is written in, which the placeholder is shaped after.
const SECTIONS: usize = 5;

/// Where the brief stands.
enum State {
    Writing {
        since: Instant,
    },
    Ready {
        brief: Entity<TextArea>,
        writer: String,
    },
    Failed(String),
}

struct HandoffEditor {
    chat_id: String,
    project_id: Option<String>,
    state: State,
    workspace: WeakEntity<Workspace>,
    /// Redraws the elapsed seconds while the brief is being written.
    ticker: Option<Task<()>>,
}

impl HandoffEditor {
    fn new(
        chat_id: String,
        project_id: Option<String>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut editor = Self {
            chat_id,
            project_id,
            state: State::Failed(String::new()),
            workspace,
            ticker: None,
        };
        editor.write(window, cx);
        editor
    }

    /// Asks for the brief, and shows it being written until it comes.
    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Writing {
            since: Instant::now(),
        };
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let writing = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        matches!(this.state, State::Writing { .. })
                    })
                    .unwrap_or(false);
                if !writing {
                    break;
                }
            }
        }));
        let core = Arc::clone(AppState::get(cx).core());
        let chat = self.chat_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let written = cx
                .background_spawn(async move { core.handoff_brief(&chat) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.state = match written {
                    Ok(written) => {
                        let text = written.text();
                        let writer = written.writer;
                        let brief = cx.new(|cx| {
                            let mut area = TextArea::multi_line(cx).auto_grow(10, 20);
                            area.set_value(&text, window, cx);
                            area
                        });
                        State::Ready { brief, writer }
                    }
                    Err(e) => State::Failed(e.to_string()),
                };
                this.ticker = None;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn text(&self, cx: &App) -> Option<String> {
        match &self.state {
            State::Ready { brief, .. } => Some(brief.read(cx).value().to_string()),
            State::Writing { .. } | State::Failed(_) => None,
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if let Some(text) = self.text(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn start_new_chat(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.text(cx) else {
            return;
        };
        let project_id = self.project_id.clone();
        window.close_dialog(cx);
        let _ = self.workspace.update(cx, |w, cx| {
            w.new_chat_in(project_id, None, window, cx);
            // The composer takes up the new chat's draft only after this update, so the brief
            // goes in as that draft; filling the composer now would leave it with the old chat.
            if let Some(id) = w.chat.as_ref().map(|c| c.id.clone()) {
                w.keep_chat_draft(&id, &text);
            }
        });
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        match &self.state {
            State::Writing { since } => {
                let skeleton = (0..SECTIONS).map(|i| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(Skeleton::new().h_2().w(px(72. + 16. * (i % 2) as f32)))
                        .child(Skeleton::new().secondary().h_2())
                });
                div()
                    .id("handoff-writing")
                    .role(Role::Status)
                    .aria_label("Generating handoff")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(fs_sm()))
                            .child(
                                div().flex_1().min_w_0().child(
                                    ShimmerText::new("Generating handoff")
                                        .id("handoff-shimmer")
                                        .duration(Duration::from_millis(2500))
                                        .highlight_color(t.text)
                                        .spread(px(60.))
                                        .text_color(t.text_muted),
                                ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(t.text_subtle)
                                    .font_features(tabular_figures())
                                    .child(format!("{}s", since.elapsed().as_secs())),
                            ),
                    )
                    .children(skeleton)
                    .into_any_element()
            }
            State::Failed(cause) => div()
                .id("handoff-failed")
                .role(Role::Alert)
                .flex()
                .items_start()
                .gap_1p5()
                .text_size(px(fs_sm()))
                .child(
                    icon(IconName::Warning, 14.)
                        .flex_none()
                        .text_color(t.danger),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(t.text)
                        .child(cause.clone()),
                )
                .into_any_element(),
            State::Ready { brief, writer } => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(format!(
                            "Written by {writer}. Edit it before copying or starting a new chat."
                        )),
                )
                .child(Textarea::new(brief).aria_label("Handoff brief"))
                .into_any_element(),
        }
    }
}

impl Render for HandoffEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = matches!(self.state, State::Ready { .. });
        let failed = matches!(self.state, State::Failed(_));
        let body = self.body(cx);
        let retry = failed.then(|| {
            patchwork_ui::button("handoff-retry")
                .ghost()
                .label("Retry")
                .on_click(cx.listener(|this, _, window, cx| this.write(window, cx)))
        });
        div().flex().flex_col().gap_3().child(body).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap_2()
                .children(retry)
                .child(
                    patchwork_ui::button("handoff-copy")
                        .ghost()
                        .label("Copy brief")
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                )
                .child(
                    patchwork_ui::button("handoff-new-chat")
                        .primary()
                        .label("Start new chat with brief")
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_new_chat(window, cx);
                        })),
                ),
        )
    }
}

/// Opens Prepare task handoff for the workspace's open chat.
pub(crate) fn open_handoff(
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some((chat_id, project_id)) = workspace
        .read_with(cx, |w, _| {
            let chat = w.chat.as_ref()?;
            Some((chat.id.clone(), chat.project_id.clone()))
        })
        .ok()
        .flatten()
    else {
        return;
    };

    let view = cx.new(|cx| HandoffEditor::new(chat_id, project_id, workspace, window, cx));
    window.open_dialog(cx, move |dialog: Dialog, _, _| {
        dialog
            .title(patchwork_ui::dialog_title("Prepare task handoff"))
            .w(px(640.))
            .child(view.clone())
    });
}
