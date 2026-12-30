//! The canvas drawn.

use quilt::ScrollableElement as _;
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use gpui::{KeyDownEvent, Role, Window, div, prelude::*, px};
use patchwork_ui::icons::IconName;
use patchwork_domain::chats::Message;
use patchwork_ui::{fs_sm, theme};
use super::open_file::{Canvas, CanvasTab};

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_canvas(window, cx)
    }
}

impl Canvas {
    fn render_canvas(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *theme(cx);
        // The download icon's arrow is dropping.
        if patchwork_ui::icons::download_progress(self.downloaded, cx).is_some() {
            window.request_animation_frame();
        }
        // The agent may have edited the file while it was streaming.
        let streaming = self
            .with_live_message(cx, Message::is_streaming)
            .unwrap_or(false);
        if self.was_streaming && !streaming {
            self.load(cx);
        }
        self.was_streaming = streaming;
        // The browser is in the window only while its tab is shown.
        if self.active_tab() != CanvasTab::Browser {
            self.browser = None;
            self.browser_events.clear();
        }
        let header = self.header(&t, cx);
        let tabs = self.tabs(&t, cx);
        let body = self.body(window, cx);
        let footer = self.footer(&t, cx);
        // The code and the diff are lists that scroll themselves and draw only what is in view.
        // The PDF's pages do too, under a scrollbar of their own.
        let scrolls = !matches!(
            self.active_tab(),
            CanvasTab::Code
                | CanvasTab::Diff
                | CanvasTab::Pdf
                | CanvasTab::Markdown
                | CanvasTab::Browser
        );
        div()
            .id("canvas")
            .role(Role::Complementary)
            .aria_label("File viewer")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    if this.draft.is_some() || this.editing.is_some() {
                        this.cancel_note(window, cx);
                    } else {
                        cx.emit(super::CanvasEvent::Close);
                    }
                    cx.stop_propagation();
                } else if e.keystroke.key == "s"
                    && e.keystroke.modifiers.secondary(cx)
                    && this.active_tab() == CanvasTab::Markdown
                {
                    this.save_markdown(cx);
                    cx.stop_propagation();
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(t.bg_editor)
            .text_color(t.text)
            .border_l_1()
            .border_color(t.border)
            .child(header)
            .child(tabs)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("canvas-body")
                            .role(Role::TabPanel)
                            .size_full()
                            .when(scrolls, |d| d.overflow_scroll().track_scroll(&self.body))
                            .child(body),
                    )
                    .when(scrolls, |d| d.vertical_scrollbar(&self.body)),
            )
            .when_some(self.action_error.clone(), |d, e| {
                d.child(
                    div()
                        .id("canvas-action-error")
                        .role(Role::Alert)
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .py_2()
                        .pl_5()
                        .pr_3()
                        .border_t_1()
                        .border_color(t.border)
                        .text_color(t.danger)
                        .text_size(px(fs_sm()))
                        .child(div().flex_1().min_w_0().child(e))
                        .child(
                            patchwork_ui::button("canvas-action-error-close")
                                .icon(IconName::X)
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.action_error = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .children(footer)
    }
}
