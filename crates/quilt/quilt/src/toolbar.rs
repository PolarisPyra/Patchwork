//! A toolbar: a transparent row of commands that moves keyboard focus among them with the arrow
//! keys.
//!
//! Adapted from gpui-component 1.0 and gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    AnyElement, App, ElementId, FocusHandle, KeyDownEvent, Role, StyleRefinement, Window,
    accesskit, div, prelude::*,
};

use crate::{Sizable, Size, StyledExt as _};

/// One item of a toolbar: a control drawn at the toolbar's size, or content drawn as given.
enum ToolbarItem {
    Sized(Box<dyn FnOnce(Size) -> AnyElement>),
    Content(AnyElement),
}

impl ToolbarItem {
    fn sized(item: impl Sizable + IntoElement + 'static) -> Self {
        Self::Sized(Box::new(move |size| {
            item.with_size(size).into_any_element()
        }))
    }

    fn into_element(self, size: Size) -> AnyElement {
        match self {
            Self::Sized(item) => div()
                .flex()
                .items_center()
                .map(|this| match size {
                    Size::Large => this.h_11(),
                    Size::Medium => this.h_8(),
                    Size::XSmall => this.h_5(),
                    Size::Small | Size::Size(_) => this.h_6(),
                })
                .child(item(size))
                .into_any_element(),
            Self::Content(content) => content,
        }
    }
}

/// A transparent row of commands for a window, pane or section; whatever holds it draws the
/// background and border.
///
/// Assistive technology hears a horizontal toolbar. While one of its controls has focus, Left
/// and Right move focus to the previous or next one, wrapping at the ends. A text input inside
/// keeps the arrow keys for its caret, so put inputs at the end of the row.
///
/// The id keeps the toolbar's focus state from frame to frame: give each toolbar in a window its
/// own.
#[derive(IntoElement)]
pub struct Toolbar {
    id: ElementId,
    style: StyleRefinement,
    size: Size,
    disabled: bool,
    items: Vec<ToolbarItem>,
}

impl std::fmt::Debug for Toolbar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Toolbar")
            .field("id", &self.id)
            .field("size", &self.size)
            .field("disabled", &self.disabled)
            .field("items", &self.items.len())
            .finish_non_exhaustive()
    }
}

impl Toolbar {
    /// An empty toolbar at [\``Size::Small`\`].
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            size: Size::Small,
            disabled: false,
            items: Vec::new(),
        }
    }

    /// Turns off the arrow-key navigation. The controls inside stay as their owners set them.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Adds a control drawn at the toolbar's size, whenever that is set.
    #[must_use]
    pub fn child(mut self, child: impl Sizable + IntoElement + 'static) -> Self {
        self.items.push(ToolbarItem::sized(child));
        self
    }

    /// Adds controls drawn at the toolbar's size.
    #[must_use]
    pub fn children<T>(mut self, children: impl IntoIterator<Item = T>) -> Self
    where
        T: Sizable + IntoElement + 'static,
    {
        self.items
            .extend(children.into_iter().map(ToolbarItem::sized));
        self
    }

    /// Adds content drawn as given: a label, a separator, a spacer, a custom layout.
    #[must_use]
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.items
            .push(ToolbarItem::Content(content.into_any_element()));
        self
    }

    /// Adds several pieces of content drawn as given.
    #[must_use]
    pub fn contents(mut self, contents: impl IntoIterator<Item = AnyElement>) -> Self {
        self.items
            .extend(contents.into_iter().map(ToolbarItem::Content));
        self
    }
}

/// \``ParentElement`\`'s \`child\` and \`children\` are shadowed by the sized ones above; \`extend\` adds
/// content drawn as given.
impl ParentElement for Toolbar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.items
            .extend(elements.into_iter().map(ToolbarItem::Content));
    }
}

impl Styled for Toolbar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Toolbar {
    /// Large draws as medium.
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = match size.into() {
            Size::Large => Size::Medium,
            size => size,
        };
        self
    }
}

/// Moves focus to the next (or previous) stop inside \`container\`.
///
/// Walks the window's tab order, passing over stops outside the container, and lands on the
/// first one inside it; the order wraps around the window, so past the last stop the walk comes
/// back in at the first. GPUI's order can cycle short of the whole window, so the walk ends at
/// the first stop it has seen before and puts focus back where it started.
fn move_focus(container: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) {
    let Some(start) = window.focused(cx) else {
        return;
    };
    let mut visited = vec![start.clone()];
    loop {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        let Some(focused) = window.focused(cx) else {
            break;
        };
        if visited.contains(&focused) {
            break;
        }
        if container.contains_focused(window, cx) {
            return;
        }
        visited.push(focused);
    }
    window.focus(&start, cx);
}

impl RenderOnce for Toolbar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size;
        let disabled = self.disabled;
        // Kept across frames, so the key handler checks containment against the same node.
        let focus_handle = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_stop(false)
            })
            .read(cx)
            .clone();
        let container = focus_handle.clone();

        div()
            .id(self.id)
            .track_focus(&focus_handle)
            .role(Role::Toolbar)
            .aria_orientation(accesskit::Orientation::Horizontal)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if disabled {
                    return;
                }
                let forward = match event.keystroke.key.as_str() {
                    "left" => false,
                    "right" => true,
                    _ => return,
                };
                move_focus(&container, forward, window, cx);
                cx.stop_propagation();
            })
            // The handle is only for the containment check: a press on blank space must not
            // focus the toolbar and take focus from the rest of the window.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .map(|this| match size {
                Size::XSmall => this.min_h_7().p_1().gap_1().text_xs(),
                Size::Small => this.min_h_8().p_1().gap_1().text_sm(),
                Size::Medium | Size::Large | Size::Size(_) => {
                    this.min_h_12().p_2().gap_2().text_sm()
                }
            })
            .refine_style(&self.style)
            .children(self.items.into_iter().map(|item| item.into_element(size)))
    }
}
