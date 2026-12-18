//! A radio and the group that holds a set of them.
//!
//! Both are unstyled: the caller draws the indicator, the label and the colors, and decides which
//! radio is checked. [`Radio`] supplies the activation, focus and accessibility of a radio;
//! [`RadioGroup`] makes a set of them one tab stop that the arrow keys move through. Adapted from
//! gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

mod group;

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement, Interactivity,
    IntoElement, ParentElement, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Toggled, Window, div,
    prelude::FluentBuilder as _,
};

pub use group::RadioGroup;
use group::{RadioEntry, RadioRegistry};

use crate::StyledExt as _;
use crate::checkbox::A11yDisabled;

/// What a radio runs when it is asked to be checked.
type ChangeHandler = Rc<dyn Fn(bool, &ClickEvent, &mut Window, &mut App)>;

/// An unstyled radio.
///
/// Selection belongs to the caller through [`Radio::checked`]. A click, or Space while it has
/// focus, on an unchecked radio runs [`Radio::on_change`] with `true`, as does an arrow key
/// that moves onto it inside a [`RadioGroup`]. A radio cannot clear itself.
#[derive(IntoElement)]
pub struct Radio {
    id: ElementId,
    base: Stateful<Div>,
    style: StyleRefinement,
    checked: bool,
    disabled: bool,
    children: Vec<AnyElement>,
    on_change: Option<ChangeHandler>,
    accessibility_label: Option<SharedString>,
    tab_index: isize,
    tab_stop: bool,
    focus_handle: Option<FocusHandle>,
    position_in_set: Option<usize>,
    size_of_set: Option<usize>,
}

impl std::fmt::Debug for Radio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Radio")
            .field("id", &self.id)
            .field("checked", &self.checked)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Radio {
    /// A radio with the given id, unchecked.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            id,
            style: StyleRefinement::default(),
            checked: false,
            disabled: false,
            children: Vec::new(),
            on_change: None,
            accessibility_label: None,
            tab_index: 0,
            tab_stop: true,
            focus_handle: None,
            position_in_set: None,
            size_of_set: None,
        }
    }

    /// Gives the radio another id, for a group that numbers its radios after building them.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        let id = id.into();
        self.base.interactivity().element_id = Some(id.clone());
        self.id = id;
        self
    }

    /// Whether the radio is checked.
    #[must_use]
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Whether the radio ignores clicks and keys and is passed over by Tab and the arrow keys.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The name a screen reader announces.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Runs `handler` with `true` when the radio is asked to be checked: on a click or Space
    /// while it is unchecked, or when a group's arrow key moves onto it.
    #[must_use]
    pub fn on_change(
        mut self,
        handler: impl Fn(bool, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Uses a caller-owned focus handle, so the caller can draw a focus ring from it.
    #[must_use]
    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    /// The radio's place in its set, from 1, and the set's size, so a screen reader can announce
    /// "2 of 5".
    #[must_use]
    pub fn set_position(mut self, position: usize, size: usize) -> Self {
        self.position_in_set = position.checked_sub(1);
        self.size_of_set = Some(size);
        self
    }

    /// The radio's place in Tab order; 0 by default. Inside a group, the group decides.
    #[must_use]
    pub fn tab_index(mut self, tab_index: isize) -> Self {
        self.tab_index = tab_index;
        self
    }

    /// Whether Tab stops on the radio; it does by default. Inside a group, the group decides.
    #[must_use]
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }
}

impl Styled for Radio {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Radio {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for Radio {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Radio {}

impl RenderOnce for Radio {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus_handle = self.focus_handle.clone().unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let disabled = self.disabled;
        let checked = self.checked;
        let on_change = self.on_change;

        // Inside a group, the group owns the one tab stop and the arrow keys, over this radio's
        // own tab settings.
        let registry = RadioRegistry::current();
        let standalone_size = self.size_of_set.filter(|_| registry.is_none());
        let (tab_index, tab_stop) = match registry {
            Some(registry) => {
                let mut registry = registry.borrow_mut();
                registry.register(RadioEntry {
                    focus_handle: focus_handle.clone(),
                    checked,
                    disabled,
                    on_change: on_change.clone(),
                    size_of_set: self.size_of_set,
                });
                (0, registry.is_stop(&focus_handle))
            }
            None => (self.tab_index, self.tab_stop),
        };

        let root = self
            .base
            .role(Role::RadioButton)
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            // Some assistive technology reads "toggled" and some "selected", so state both.
            .aria_selected(checked)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .when_some(self.position_in_set, |this, position| {
                this.aria_position_in_set(position)
            })
            .when_some(
                standalone_size,
                gpui::StatefulInteractiveElement::aria_size_of_set,
            )
            // A control disabled while focused keeps its focus in the tree, so Tab can still
            // leave it in either direction.
            .when(!disabled || focus_handle.is_focused(window), |this| {
                this.track_focus(
                    &focus_handle
                        .clone()
                        .tab_index(tab_index)
                        .tab_stop(tab_stop && !disabled),
                )
            })
            .when_some(
                on_change.filter(|_| !disabled && !checked),
                |this, on_change| {
                    this.cursor_pointer()
                        .on_click(move |event, window, cx| on_change(true, event, window, cx))
                },
            )
            .children(self.children)
            .refine_style(&self.style);
        A11yDisabled::new(root, disabled)
    }
}
