//! The frame a text field sits in: its box, border, padding, text size and focus ring, with room
//! for something before and after the text. The text itself is the caller's.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    AnyElement, App, Hsla, MouseButton, Pixels, Rems, StyleRefinement, Window, div, prelude::*, px,
    rems,
};
use quilt_swatch::{border_focus, radius, theme};

use crate::size::{Sizable, Size};

/// The line height text in a field is set in.
pub const INPUT_LINE_HEIGHT: Rems = rems(1.25);

/// The space left and right of a field's text at `size`.
#[must_use]
pub fn input_padding_x(size: Size) -> Pixels {
    match size {
        Size::Large => px(12.),
        Size::Medium => px(10.),
        Size::XSmall => px(4.),
        Size::Small | Size::Size(_) => px(8.),
    }
}

/// The space above and below a field's text at `size`.
#[must_use]
pub fn input_padding_y(size: Size) -> Pixels {
    match size {
        Size::Large => px(10.),
        Size::Medium => px(8.),
        Size::XSmall => px(0.),
        Size::Small | Size::Size(_) => px(2.),
    }
}

/// The space between a field's text and what sits before or after it, at `size`.
#[must_use]
pub fn input_gap(size: Size) -> Pixels {
    match size {
        Size::Small => px(4.),
        Size::Large => px(8.),
        _ => px(6.),
    }
}

/// The height of a one-line field at `size`.
#[must_use]
pub fn input_height(size: Size) -> Rems {
    match size {
        Size::Large => rems(2.75),
        Size::Medium => rems(2.),
        Size::XSmall => rems(1.25),
        Size::Small | Size::Size(_) => rems(1.5),
    }
}

/// Sets `el`'s text to the size a field at `size` draws its text in.
fn text_size_for<E: Styled>(el: E, size: Size) -> E {
    match size {
        Size::XSmall => el.text_xs(),
        Size::Small | Size::Medium => el.text_sm(),
        Size::Large => el.text_base(),
        Size::Size(size) => el.text_size(size * 0.875),
    }
}

/// What a field's box is filled with: in a dark scheme the strong border color at 30%, so the
/// field reads as sunk into the surface; in a light one the app's background.
#[must_use]
pub fn input_background(dark: bool, border_strong: Hsla, bg_app: Hsla) -> Hsla {
    if dark {
        border_strong.opacity(0.3)
    } else {
        bg_app
    }
}

type PressHandler = Box<dyn Fn(&mut Window, &mut App)>;

/// The box a text field sits in, drawn as Patchwork's fields are.
///
/// It holds the text element the caller passes to [`InputFrame::text`], between an optional
/// [`prefix`](InputFrame::prefix) and [`suffix`](InputFrame::suffix). A one-line frame is a
/// fixed height for its [`Size`] and pads its text; a frame with lines grows with what it holds
/// and leaves the padding to it. A focused frame with an appearance draws its border and a ring
/// in the focus color. Styles set on the frame apply after its own, so they can change any of
/// them.
#[derive(IntoElement)]
pub struct InputFrame {
    style: StyleRefinement,
    size: Size,
    appearance: bool,
    multi_line: bool,
    focused: bool,
    prefix: Option<AnyElement>,
    text: Option<AnyElement>,
    suffix: Vec<AnyElement>,
    on_press: Option<PressHandler>,
}

impl Default for InputFrame {
    fn default() -> Self {
        Self::new()
    }
}

impl InputFrame {
    /// A one-line frame with a box and a border.
    #[must_use]
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            size: Size::default(),
            appearance: true,
            multi_line: false,
            focused: false,
            prefix: None,
            text: None,
            suffix: Vec::new(),
            on_press: None,
        }
    }

    /// Whether the frame draws its box, border and focus ring; without them only the text shows.
    #[must_use]
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    /// Holds lines of text, so it grows with them instead of keeping one line's height.
    #[must_use]
    pub fn multi_line(mut self, multi_line: bool) -> Self {
        self.multi_line = multi_line;
        self
    }

    /// Draws the frame as the focused field.
    #[must_use]
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// What sits before the text, such as an icon.
    #[must_use]
    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    /// The text element itself.
    #[must_use]
    pub fn text(mut self, text: impl IntoElement) -> Self {
        self.text = Some(text.into_any_element());
        self
    }

    /// Adds something after the text, such as a button; each one is spaced from the last.
    #[must_use]
    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix.push(suffix.into_any_element());
        self
    }

    /// Runs `handler` when the frame's padding is pressed, so its owner can focus the text.
    #[must_use]
    pub fn on_press(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Box::new(handler));
        self
    }
}

impl std::fmt::Debug for InputFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InputFrame")
            .field("size", &self.size)
            .field("appearance", &self.appearance)
            .field("multi_line", &self.multi_line)
            .field("focused", &self.focused)
            .finish_non_exhaustive()
    }
}

impl Styled for InputFrame {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for InputFrame {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for InputFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let size = self.size;
        let gap = input_gap(size);
        let ring = self.focused && self.appearance;
        let mut frame = div()
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .line_height(INPUT_LINE_HEIGHT)
            .when(!self.multi_line, |this| {
                this.px(input_padding_x(size)).py(input_padding_y(size))
            })
            .h(input_height(size))
            .items_center()
            .when(self.multi_line, Styled::h_auto)
            .when(self.appearance, |this| {
                this.bg(input_background(t.is_dark(), t.border_strong, t.bg_app))
                    .rounded(px(radius()))
                    .border_1()
                    .border_color(t.border_strong)
            })
            .gap(gap)
            .text_color(t.text);
        frame = text_size_for(frame, size);
        frame.style().refine(&self.style);
        let corner = quilt_seam::corner_of(frame.style(), window);
        let border = quilt_seam::border_width(frame.style(), window);
        let has_suffix = !self.suffix.is_empty();
        frame
            .when_some(self.on_press, |this, press| {
                this.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    // A press on a button before or after the text is that button's.
                    if !window.default_prevented() {
                        press(window, cx);
                        window.prevent_default();
                    }
                })
            })
            .when(ring, |this| this.border_color(border_focus()))
            .children(self.prefix)
            .children(self.text)
            .when(has_suffix, |this| {
                this.pr(input_padding_x(size)).child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(gap)
                        .items_center()
                        .cursor_default()
                        .children(self.suffix),
                )
            })
            .when(ring, |this| {
                this.child(quilt_seam::focus_ring(corner, border, border_focus()))
            })
    }
}
