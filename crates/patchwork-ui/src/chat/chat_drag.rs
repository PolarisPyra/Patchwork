//! A chat being dragged, from a pane's tabs or the sidebar's task tree, and what follows the
//! pointer while it is.

use gpui::{
    Context, IntoElement, ParentElement, Pixels, Point, Render, SharedString, Styled, Window, div,
    px,
};
use crate::{fs_sm, radius, theme};

/// How wide a chat's tab is, which the dragged chat's ghost matches.
pub const TAB_WIDTH: f32 = 240.;

/// A chat being dragged: its id, and its title for what follows the pointer.
#[derive(Clone, Debug)]
pub struct ChatDrag {
    /// The dragged chat's id.
    pub chat: String,
    /// The dragged chat's title.
    pub title: SharedString,
}

/// What follows the pointer while a chat is dragged: its title in a tab's shape.
#[derive(Debug)]
pub struct ChatGhost {
    title: SharedString,
    /// How far the card sits from where GPUI draws the dragged view.
    shift: Point<Pixels>,
}

impl ChatGhost {
    /// A ghost drawn where the dragged row was picked up.
    #[must_use]
    pub fn new(title: SharedString) -> Self {
        Self {
            title,
            shift: Point::default(),
        }
    }

    /// Hangs the card below and right of the pointer instead, so it never covers what it is
    /// dragged over. `grabbed` is where in the dragged element the pointer took hold, which
    /// GPUI keeps under the pointer.
    #[must_use]
    pub fn below_pointer(mut self, grabbed: Point<Pixels>) -> Self {
        self.shift = grabbed + Point::new(px(14.), px(18.));
        self
    }
}

impl Render for ChatGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let card = div()
            .w(px(TAB_WIDTH))
            .h_7()
            .flex()
            .items_center()
            .px_2p5()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.bg_panel)
            .text_size(px(fs_sm()))
            .text_color(t.text)
            .shadow_md()
            .child(div().min_w_0().truncate().child(self.title.clone()));
        div().pl(self.shift.x).pt(self.shift.y).child(card)
    }
}
