//! A text field drawn in its frame: [`Input`] puts a [`TextArea`] in Quilt's [`InputFrame`], with
//! an optional clear button, and a field with lines in a box that grows with them.

// Rust guideline compliant 2026-10-09

use gpui::{
    AbsoluteLength, AnyElement, App, DefiniteLength, Entity, Pixels, SharedString, StyleRefinement,
    Window, div, prelude::*,
};
use quilt::{
    Button, ButtonVariants as _, INPUT_LINE_HEIGHT, InputFrame, ScrollableElement as _, Sizable,
    Size, input_padding_x, input_padding_y,
};

use super::field::TextArea;

/// A [`TextArea`] in its frame, as a form shows it.
///
/// A one-line field sits in a frame the height of its [`Size`]; a field with lines grows from
/// its fewest rows to its most and scrolls past them. Styles set on it apply to the frame.
#[derive(IntoElement)]
pub struct Input {
    state: Entity<TextArea>,
    style: StyleRefinement,
    size: Size,
    appearance: bool,
    cleanable: bool,
    label: Option<SharedString>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
}

/// A field with lines in its frame; the same element as [`Input`], named for what it holds.
pub type Textarea = Input;

impl Input {
    /// Draws `state` in a frame.
    #[must_use]
    pub fn new(state: &Entity<TextArea>) -> Self {
        Self {
            state: state.clone(),
            style: StyleRefinement::default(),
            size: Size::default(),
            appearance: true,
            cleanable: false,
            label: None,
            prefix: None,
            suffix: None,
        }
    }

    /// Whether the frame draws its box, border and focus ring.
    #[must_use]
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    /// Shows a button that clears a one-line field while it holds text.
    #[must_use]
    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    /// What a screen reader calls the field; without one it reads the placeholder.
    #[must_use]
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// What sits before the text, such as a search icon.
    #[must_use]
    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    /// What sits after the text, such as a button.
    #[must_use]
    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Input")
            .field("size", &self.size)
            .field("appearance", &self.appearance)
            .field("cleanable", &self.cleanable)
            .finish_non_exhaustive()
    }
}

impl Styled for Input {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Input {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

/// The height of a box that shows `rows` lines `line` high, with `pad` above and below them.
pub(crate) fn rows_height(rows: usize, line: Pixels, pad: Pixels) -> Pixels {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a field shows a handful of rows"
    )]
    let rows = rows as f32;
    line * rows + pad * 2.
}

/// The line height `style` sets, in pixels, or the frame's own when it sets none.
fn line_height_of(style: &StyleRefinement, window: &Window) -> Pixels {
    let rem = window.rem_size();
    match style.text.line_height {
        Some(DefiniteLength::Absolute(length)) => length.to_pixels(rem),
        Some(DefiniteLength::Fraction(fraction)) => {
            let font = style
                .text
                .font_size
                .unwrap_or(AbsoluteLength::Rems(gpui::rems(0.875)))
                .to_pixels(rem);
            font * fraction
        }
        None => AbsoluteLength::Rems(INPUT_LINE_HEIGHT).to_pixels(rem),
    }
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(label) = self.label
            && self.state.read(cx).label != label
        {
            self.state.update(cx, |area, _| area.label = label);
        }
        let area = self.state.read(cx);
        let focused = area.focus.contains_focused(window, cx);
        let single_line = area.single_line;
        let show_clear = self.cleanable && single_line && !area.content.is_empty();
        let text = if single_line {
            div()
                .flex_1()
                .min_w_0()
                .child(self.state.clone())
                .into_any_element()
        } else {
            let (min, max) = area.rows;
            let line = line_height_of(&self.style, window);
            let pad = input_padding_y(self.size);
            let scroll = area.scroll.clone();
            div()
                .relative()
                .flex_1()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .id(("textarea-scroll", self.state.entity_id()))
                        .w_full()
                        .min_h(rows_height(min, line, pad))
                        .max_h(rows_height(max, line, pad))
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .px(input_padding_x(self.size))
                        .py(pad)
                        .child(self.state.clone()),
                )
                .vertical_scrollbar(&scroll)
                .into_any_element()
        };
        let mut frame = InputFrame::new()
            .with_size(self.size)
            .appearance(self.appearance)
            .multi_line(!single_line)
            .focused(focused)
            .on_press({
                let state = self.state.clone();
                move |window, cx| state.update(cx, |area, cx| area.focus(window, cx))
            })
            .text(text);
        *frame.style() = self.style;
        if let Some(prefix) = self.prefix {
            frame = frame.prefix(prefix);
        }
        if show_clear {
            let state = self.state.clone();
            frame = frame.suffix(
                Button::new("clean")
                    .icon(quilt::Icon::new("icons/close.svg", None))
                    .accessibility_label("Clear")
                    .text()
                    .xsmall()
                    .tab_stop(false)
                    .on_click(move |_, window, cx| {
                        state.update(cx, |area, cx| {
                            area.clear(window, cx);
                            area.focus(window, cx);
                        });
                    }),
            );
        }
        if let Some(suffix) = self.suffix {
            frame = frame.suffix(suffix);
        }
        frame
    }
}
