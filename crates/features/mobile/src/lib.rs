//! Patchwork's phone screens: pairing with a Patchwork, the chat list, one chat, and the approvals
//! waiting. Each is a view drawn from [`Session`](patchwork_client::Session) in the shared theme
//! and components, and asks the app to move between them with an event.

// Rust guideline compliant 2026-11-27

pub mod approvals;
pub mod chat;
pub mod chats;
pub mod pairing;

pub use approvals::{ApprovalsEvent, ApprovalsScreen};
pub use chat::{ChatEvent, ChatScreen};
pub use chats::{ChatsEvent, ChatsScreen};
pub use pairing::{PairingEvent, PairingScreen};

use gpui::component::button::Button;
use gpui::component::Sizable as _;
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::{Div, ElementId, FontWeight, IntoElement, ParentElement as _, Styled as _, div, px};
use patchwork_design_theme::{Theme, fs_sm, fs_xl, radius_sm};

/// The box a field's text sits in, its border in the accent while it has the keyboard.
fn field_box(focused: bool, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .h_7()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(radius_sm()))
        .border_1()
        .border_color(if focused { t.accent } else { t.border_strong })
        .bg(t.bg_editor)
        .px_2()
        .text_size(px(fs_sm()))
        .text_color(t.text)
}

/// A screen's top bar: a Back button when `back` is given, then the title.
fn top_bar(back: Option<Button>, title: impl IntoElement, t: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(t.border)
        .children(back)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(fs_xl()))
                .text_color(t.text)
                .child(title),
        )
}

/// gpui-kit's [`Empty`] with `title` as the reason a screen's list has nothing in it.
fn empty_state(title: &'static str, t: &Theme) -> Empty {
    Empty::new().p_4().header(
        EmptyHeader::new().title(
            EmptyTitle::new()
                .font_weight(FontWeight::NORMAL)
                .text_color(t.text_muted)
                .child(title),
        ),
    )
}

/// A Back button with `id`.
fn back_button(id: impl Into<ElementId>) -> Button {
    Button::new(id).small().label("Back")
}
