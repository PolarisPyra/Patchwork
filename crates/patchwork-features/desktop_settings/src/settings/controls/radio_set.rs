//! A set of choices of which one is picked, drawn by its owner: cards, swatches, chips or icons.
//!
//! The choices are the kit's unstyled [`Radio`] in its [`RadioGroup`], which carry the roles, the
//! checked state, each choice's place in the set and its focus. The kit's styled radio always
//! draws a dot before a label, which a card or a swatch has no place for. Neither group moves
//! between its radios with the arrow keys, so the set does.

// Rust guideline compliant 2026-11-29

use gpui::base::{Radio, RadioGroup};
use gpui::{
    AnyElement, App, ElementId, FocusHandle, KeyDownEvent, SharedString, StyleRefinement, Window,
    prelude::*,
};

/// Wraps a radio in what its owner draws around it, such as a menu a right click opens.
type Wrap = Box<dyn FnOnce(Radio) -> AnyElement>;

/// Lays the drawn radios out, for a set that is not one wrapping row.
type Arrange = Box<dyn FnOnce(Vec<AnyElement>) -> Vec<AnyElement>>;

/// One choice of a [`RadioSet`]: a [`Radio`] its owner has styled, from [`radio`].
pub struct RadioItem {
    radio: Radio,
    wrap: Option<Wrap>,
}

impl RadioItem {
    /// Draws the choice inside what `wrap` makes of it.
    ///
    /// The set gives the radio its focus and its place first, so the wrapper keeps both.
    #[must_use]
    pub fn wrap(mut self, wrap: impl FnOnce(Radio) -> AnyElement + 'static) -> Self {
        self.wrap = Some(Box::new(wrap));
        self
    }
}

impl From<Radio> for RadioItem {
    fn from(radio: Radio) -> Self {
        Self { radio, wrap: None }
    }
}

/// A choice with the id `id`, named `label`, for a [`RadioSet`].
///
/// It is bare: the caller styles it and handles its click.
#[must_use]
pub fn radio(id: impl Into<SharedString>, label: impl Into<SharedString>, checked: bool) -> Radio {
    Radio::new(ElementId::Name(id.into()))
        .cursor_pointer()
        .accessibility_label(label)
        .checked(checked)
}

/// Where the arrow key `key` moves the focus from choice `at` of `count`, around the ends.
///
/// Home and End go to the first and the last. `None` for any other key, or an empty set.
fn step(key: &str, at: usize, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        "left" | "up" => Some((at + count - 1) % count),
        "right" | "down" => Some((at + 1) % count),
        "home" => Some(0),
        "end" => Some(count - 1),
        _ => None,
    }
}

/// A group of [`RadioItem`]s named `label`, of which one is picked.
///
/// Tab reaches every choice; the arrow keys, Home and End move the focus between them. The
/// caller lays the group out with the style methods.
#[derive(IntoElement)]
pub struct RadioSet {
    id: ElementId,
    label: SharedString,
    items: Vec<RadioItem>,
    after: Vec<AnyElement>,
    arrange: Option<Arrange>,
    style: StyleRefinement,
}

impl RadioSet {
    /// An empty set with the element id `id`, which a screen reader calls `label`.
    #[must_use]
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items: Vec::new(),
            after: Vec::new(),
            arrange: None,
            style: StyleRefinement::default(),
        }
    }

    /// Adds `items` to the choices.
    #[must_use]
    pub fn items<I: Into<RadioItem>>(mut self, items: impl IntoIterator<Item = I>) -> Self {
        self.items.extend(items.into_iter().map(Into::into));
        self
    }

    /// Draws `element` after the last choice. It is in the group but is not a choice.
    #[must_use]
    pub fn after(mut self, element: Option<AnyElement>) -> Self {
        self.after.extend(element);
        self
    }

    /// Lays the choices out as `arrange` returns them, such as in rows of a fixed count.
    #[must_use]
    pub fn arrange(
        mut self,
        arrange: impl FnOnce(Vec<AnyElement>) -> Vec<AnyElement> + 'static,
    ) -> Self {
        self.arrange = Some(Box::new(arrange));
        self
    }
}

impl Styled for RadioSet {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for RadioSet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.items.len();
        // The choices' focus is kept by the set, so a key pressed in one can move to another.
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, _| Vec::<FocusHandle>::new());
        focus.update(cx, |focus, cx| {
            focus.truncate(count);
            while focus.len() < count {
                focus.push(cx.focus_handle());
            }
        });
        let handles = focus.read(cx).clone();
        let radios: Vec<AnyElement> = self
            .items
            .into_iter()
            .zip(&handles)
            .enumerate()
            .map(|(at, (item, handle))| {
                let radio = item.radio.track_focus(handle).set_position(at + 1, count);
                match item.wrap {
                    Some(wrap) => wrap(radio),
                    None => radio.into_any_element(),
                }
            })
            .collect();
        let radios = match self.arrange {
            Some(arrange) => arrange(radios),
            None => radios,
        };
        let mut group = RadioGroup::new(self.id)
            .aria_label(self.label)
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                // A key pressed in a button inside a choice is that button's.
                let Some(at) = handles.iter().position(|h| h.is_focused(window)) else {
                    return;
                };
                if e.keystroke.modifiers.modified() {
                    return;
                }
                if let Some(next) = step(e.keystroke.key.as_str(), at, handles.len()) {
                    window.focus(&handles[next], cx);
                    cx.stop_propagation();
                }
            })
            .children(radios)
            .children(self.after);
        *group.style() = self.style;
        group
    }
}
