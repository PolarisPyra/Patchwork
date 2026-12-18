//! A checkbox: a box that shows a check mark while checked, beside an optional label.
//!
//! Its checked state belongs to the caller: a click, or Enter or Space while it has focus, asks for
//! the other state through [`Checkbox::on_click`], and the caller draws what it decides. Adapted
//! from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

mod a11y;
mod spring;

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, Interactivity, IntoElement, MouseButton,
    ParentElement, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Toggled, Window, div, prelude::FluentBuilder as _, px, relative, rems,
    svg,
};
use quilt_swatch::{border_focus, radius, theme};

pub(crate) use a11y::A11yDisabled;
pub(crate) use spring::{Spring, spring};

use crate::{
    Disableable, FocusableExt, Selectable, Sizable, Size, StyledExt as _, input_background, v_flex,
};

type ClickHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A checkbox.
///
/// [`Styled`] methods style the row that holds the box and the label. The box is filled with the
/// field background while unchecked and the accent while checked.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    base: Stateful<Div>,
    style: StyleRefinement,
    label: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    children: Vec<AnyElement>,
    checked: bool,
    disabled: bool,
    size: Size,
    on_click: Option<ClickHandler>,
    focus_ring_enabled: bool,
}

impl std::fmt::Debug for Checkbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checkbox")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("checked", &self.checked)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Checkbox {
    /// A checkbox with the given id, unchecked.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            id,
            style: StyleRefinement::default(),
            label: None,
            accessibility_label: None,
            children: Vec::new(),
            checked: false,
            disabled: false,
            size: Size::default(),
            on_click: None,
            focus_ring_enabled: true,
        }
    }

    /// The text beside the box, which is also the name a screen reader announces.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The name a screen reader announces, in place of the label.
    ///
    /// It does not change what is drawn. A checkbox with no label has no name, so give it one.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Whether the box is checked.
    #[must_use]
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Runs `handler` with the state asked for, the opposite of the current one, on a click or on
    /// Enter or Space while the checkbox has focus. A disabled checkbox does not run it.
    #[must_use]
    pub fn on_click(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl InteractiveElement for Checkbox {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Checkbox {}

impl Styled for Checkbox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Checkbox {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Disableable for Checkbox {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl FocusableExt for Checkbox {
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.focus_ring_enabled = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.focus_ring_enabled
    }
}

impl Selectable for Checkbox {
    fn selected(self, selected: bool) -> Self {
        self.checked(selected)
    }

    fn is_selected(&self) -> bool {
        self.checked
    }
}

impl Sizable for Checkbox {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *theme(cx);
        let checked = self.checked;
        let disabled = self.disabled;
        let has_content = self.label.is_some() || !self.children.is_empty();
        // The box and the label text come from different ladders: at Medium a 1rem box sits
        // beside 0.875rem text. Center the box on the label's first 1.25em line.
        let (box_rem, label_rem) = match self.size {
            Size::XSmall => (0.75, 0.75),
            Size::Small => (0.875, 0.875),
            Size::Medium => (1., 0.875),
            Size::Large => (1.125, 1.),
            Size::Size(_) => (1., 1.),
        };
        let box_offset = rems(((label_rem * 1.25 - box_rem) * 0.5_f32).max(0.));

        let accessibility_label = self.accessibility_label.or_else(|| self.label.clone());
        let focus_handle = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let focus_visible = quilt_seam::is_focus_visible(&focus_handle, window);

        let fill = t.accent;
        let faded = if checked { fill } else { t.text_muted }.opacity(0.5);
        let box_radius = px(radius()).min(px(4.));
        let instance = self.style;
        let on_click = self.on_click.filter(|_| !disabled);

        let mut root = self
            .base
            .role(Role::CheckBox)
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .when_some(
                accessibility_label,
                gpui::StatefulInteractiveElement::aria_label,
            )
            // A control disabled while focused keeps its focus in the tree, so Tab can still
            // leave it in either direction.
            .when(!disabled || focus_handle.is_focused(window), |this| {
                this.track_focus(&focus_handle.clone().tab_index(0).tab_stop(!disabled))
            })
            .when_some(on_click, |this, on_click| {
                this.cursor_pointer().on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    on_click(&!checked, window, cx);
                })
            })
            .h_flex()
            .flex_row()
            .gap_2()
            .items_start()
            .line_height(relative(1.))
            .text_color(t.text)
            .map(|this| match self.size {
                Size::Size(_) => this,
                size => text_size(this, size),
            })
            .rounded(px(radius()) * 0.5);
        if focus_visible && self.focus_ring_enabled {
            let corner = quilt_seam::corner_of(root.style(), window);
            let border = quilt_seam::border_width(root.style(), window);
            root = root
                .border_color(border_focus())
                .child(quilt_seam::focus_ring(corner, border, border_focus()));
        }

        let indicator = div()
            .relative()
            .size(rems(box_rem))
            .when(has_content, |this| this.mt(box_offset))
            .flex_shrink_0()
            .border_1()
            .rounded(box_radius)
            .when(!checked, |this| {
                this.bg(input_background(t.is_dark(), t.border_strong, t.bg_app))
                    .when(!disabled, |this| this.border_color(t.text_muted))
            })
            .when(checked, |this| this.border_color(fill).bg(fill))
            .when(disabled, |this| {
                this.border_color(faded)
                    .when(checked, |this| this.bg(faded))
            })
            .child(check_mark(
                &self.id, self.size, checked, disabled, window, cx,
            ));

        let label = self.label;
        let children = self.children;
        let root = root
            .refine_style(&instance)
            .when(disabled, |this| {
                this.text_color(t.text_muted).refine_style(&instance)
            })
            .child(indicator)
            .when(has_content, |this| {
                this.child(
                    v_flex()
                        .flex_1()
                        .overflow_hidden()
                        .line_height(relative(1.25))
                        .gap_1()
                        .when_some(label, |this, label| {
                            this.child(
                                div()
                                    .size_full()
                                    .text_color(if disabled { t.text_muted } else { t.text })
                                    .child(label),
                            )
                        })
                        .children(children),
                )
            })
            // A press does not move focus, even on a disabled checkbox.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
        A11yDisabled::new(root, disabled)
    }
}

/// Sets `el`'s text to the size a field at `size` draws its text in.
fn text_size<E: Styled>(el: E, size: Size) -> E {
    match size {
        Size::XSmall => el.text_xs(),
        Size::Small | Size::Medium => el.text_sm(),
        Size::Large => el.text_base(),
        Size::Size(size) => el.text_size(size * 0.875),
    }
}

/// The check mark inside the box, which fades in as the box is checked and out as it is cleared.
fn check_mark(
    id: &ElementId,
    size: Size,
    checked: bool,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let opacity = spring(
        (id.clone(), "mark").into(),
        if checked { 1. } else { 0. },
        Spring::CONTROL,
        window,
        cx,
    );
    let t = theme(cx);
    let color = if disabled {
        t.text_on_accent.opacity(0.5)
    } else {
        t.text_on_accent
    };

    svg()
        .absolute()
        .top_px()
        .left_px()
        .map(|this| match size {
            Size::XSmall => this.size_2(),
            Size::Small => this.size_2p5(),
            Size::Large => this.size_3p5(),
            Size::Medium | Size::Size(_) => this.size_3(),
        })
        .text_color(color)
        .when(opacity > 0., |this| {
            this.path("icons/check.svg").opacity(opacity)
        })
}
