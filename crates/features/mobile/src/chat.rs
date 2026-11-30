//! One chat: its messages, and a box that sends to it or stops its turn.

// Rust guideline compliant 2026-11-29

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::bubble::{Bubble, BubbleContent, BubbleVariant};
use gpui::component::message::MessageAlignment;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Subscription, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use patchwork_client::Session;
use patchwork_protocol::chats::ChatStatus;
use patchwork_protocol::messages::{Message, Part, Role};
use patchwork_design_text::markdown::markdown;
use patchwork_design_theme::{Theme, fs_sm, radius_lg, theme};
use patchwork_views_chat::image_markdown::without_image_markdown;

use crate::{back_button, top_bar};

/// What the chat asks the app for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatEvent {
    /// Go back to the chat list.
    Back,
}

/// The open chat, drawn from [`Session`].
pub struct ChatScreen {
    focus: FocusHandle,
    draft: String,
    /// Redraws the screen whenever the session changes.
    _session: Subscription,
}

impl std::fmt::Debug for ChatScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatScreen")
            .field("draft", &self.draft)
            .finish_non_exhaustive()
    }
}

impl ChatScreen {
    /// Makes the screen, which draws again whenever the session changes.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            draft: String::new(),
            _session: cx.observe_global::<Session>(|_, cx| cx.notify()),
        }
    }

    /// Takes a key typed into the box.
    fn key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<'_, Self>) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "backspace" => {
                self.draft.pop();
            }
            "enter" => self.send(cx),
            _ => match &keystroke.key_char {
                Some(typed) if !keystroke.modifiers.control => self.draft.push_str(typed),
                _ => return,
            },
        }
        cx.notify();
    }

    /// Sends the draft, when there is one.
    fn send(&mut self, cx: &mut Context<'_, Self>) {
        let text = std::mem::take(&mut self.draft);
        if !text.trim().is_empty() {
            Session::send(text, cx);
        }
    }
}

impl EventEmitter<ChatEvent> for ChatScreen {}

impl Focusable for ChatScreen {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ChatScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let session = Session::get(cx);
        let title = session
            .chats
            .open_chat()
            .map_or_else(String::new, |chat| chat.title.clone());
        let running = session
            .chats
            .open_chat()
            .is_some_and(|chat| chat.status == ChatStatus::Running);
        let messages: Vec<_> = session
            .messages
            .list
            .iter()
            .map(|m| message(m, &t))
            .collect();
        let back = back_button("chat.back").on_click(cx.listener(|_, _, _, cx| {
            Session::close(cx);
            cx.emit(ChatEvent::Back);
        }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(top_bar(Some(back), title, &t))
            .child(
                div()
                    .id("chat.messages")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .px_4()
                    .py_3()
                    .overflow_y_scrollbar()
                    .children(messages),
            )
            .child(self.composer(running, &t, window, cx))
    }
}

impl ChatScreen {
    /// The box a reply is typed into, with its send or stop button.
    fn composer(
        &self,
        running: bool,
        t: &Theme,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let draft = if self.draft.is_empty() {
            div().text_color(t.text_muted).child("Message")
        } else {
            div().text_color(t.text).child(self.draft.clone())
        };
        let button = if running {
            Button::new("composer.stop")
                .small()
                .label("Stop")
                .on_click(cx.listener(|_, _, _, cx| Session::stop(cx)))
        } else {
            Button::new("composer.send")
                .primary()
                .small()
                .label("Send")
                .on_click(cx.listener(|this, _, _, cx| this.send(cx)))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .p_3()
            .border_t_1()
            .border_color(t.border)
            .child(
                crate::field_box(self.focus.is_focused(window), t)
                    .flex_1()
                    .child(
                        div()
                            .id("composer.input")
                            .size_full()
                            .flex()
                            .items_center()
                            .track_focus(&self.focus)
                            .on_key_down(cx.listener(Self::key))
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                window.request_virtual_keyboard();
                            }))
                            .child(draft),
                    ),
            )
            .child(button)
    }
}

/// One message: its text as markdown, and a line for each tool it ran.
fn message(message: &Message, t: &Theme) -> impl IntoElement + use<> {
    let lines = message
        .parts
        .iter()
        .enumerate()
        .filter_map(|(i, part)| match part {
            Part::Text { text } => Some(div().text_color(t.text).child(markdown(
                without_image_markdown(text),
                format!("message.text:{}:{i}", message.id),
            ))),
            Part::Tool { summary, .. } => Some(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(summary.clone()),
            ),
            Part::Approval { title, .. } => Some(div().text_color(t.warning).child(title.clone())),
            Part::Error { text } => Some(div().text_color(t.danger).child(text.clone())),
            Part::Reasoning { .. } | Part::Plan { .. } => None,
        });
    // The person's messages sit in a bubble at the right; the agent's fill the row, unboxed.
    let (alignment, variant) = match message.role {
        Role::User => (MessageAlignment::End, BubbleVariant::Muted),
        Role::Assistant => (MessageAlignment::Start, BubbleVariant::Ghost),
    };
    let content = BubbleContent::new()
        .flex()
        .flex_col()
        .gap_1p5()
        .px_3()
        .py_2()
        .rounded(px(radius_lg()))
        .border_0()
        // The window's own text size, which the kit's surface would make smaller.
        .text_base()
        .when(variant == BubbleVariant::Muted, |c| c.bg(t.bubble));
    div()
        .id(SharedString::from(format!(
            "message.content:{}",
            message.id
        )))
        .flex()
        .child(
            Bubble::new()
                .alignment(alignment)
                .with_variant(variant)
                .content(content)
                .children(lines),
        )
}

#[cfg(test)]
mod tests {
    use super::message;
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{
        AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _,
        Pixels, Point, Render, Styled as _, TestAppContext, Window, WindowBounds, WindowOptions,
        div, px, size,
    };
    use patchwork_design_theme::Theme;
    use patchwork_protocol::messages::{Message, MessageStatus, Part, Role};

    fn sent(role: Role, text: &str) -> Message {
        Message {
            id: "m".into(),
            chat_id: "c".into(),
            role,
            parts: vec![Part::Text { text: text.into() }],
            status: MessageStatus::Complete,
            files: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
        }
    }

    /// One message in a row 400px wide.
    struct Row(Message);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(400.)).flex().flex_col().child(
                div()
                    .id("row")
                    .test_support()
                    .child(message(&self.0, &Theme::dark())),
            )
        }
    }

    /// The row's bounds and the bounds of the text drawn in it, for a message from `role`.
    fn drawn(cx: &mut TestAppContext, role: Role) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let window = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(300.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, move |_, cx| cx.new(|_| Row(sent(role, "hi"))))
                .expect("a test window")
                .0
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let text = gpui::base::test_support::texts(window)
                .iter()
                .map(gpui::base::test_support::TextSnapshot::bounds)
                .reduce(|a, b| a.union(&b))
                .expect("the message's text is drawn");
            (window.find("row").bounds(), text)
        })
        .expect("the window draws")
    }

    #[gpui::test]
    fn the_persons_message_sits_at_the_right(cx: &mut TestAppContext) {
        let (row, text) = drawn(cx, Role::User);
        assert!(text.left() > row.center().x, "text at {text:?} in {row:?}");
    }

    #[gpui::test]
    fn the_agents_message_starts_at_the_left(cx: &mut TestAppContext) {
        let (row, text) = drawn(cx, Role::Assistant);
        assert!(text.left() < row.center().x, "text at {text:?} in {row:?}");
    }
}
