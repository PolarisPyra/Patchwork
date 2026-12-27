//! A switch: a track with a thumb that slides to the end while it is on.
//!
//! Its state belongs to the caller: a click, or Enter or Space while it has focus, asks for the
//! other state through [`Switch::on_click`], and the caller draws what it decides. Adapted from
//! gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::{
    App, ElementId, Hsla, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Toggled, Window, div, prelude::FluentBuilder as _, px, transparent_black,
};
use quilt_swatch::{border_focus, radius, theme};

use crate::checkbox::{Spring, spring};
use crate::{Disableable, FocusableExt, Sizable, Size, StyledExt as _};

type ClickHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A switch that is on or off.
///
/// [`Styled`] methods style a box around the switch, which takes no input of its own.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    style: StyleRefinement,
    checked: bool,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    on_click: Option<ClickHandler>,
    size: Size,
    color: Option<Hsla>,
    focus_ring_enabled: bool,
}

impl std::fmt::Debug for Switch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Switch")
            .field("id", &self.id)
            .field("checked", &self.checked)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Switch {
    /// A switch with the given id, off.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            checked: false,
            disabled: false,
            accessibility_label: None,
            on_click: None,
            size: Size::Medium,
            color: None,
            focus_ring_enabled: true,
        }
    }

    /// Whether the switch is on.
    #[must_use]
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// The name a screen reader announces. A switch draws no text, so give it one.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Runs `handler` with the state asked for, the opposite of the current one, on a click or on
    /// Enter or Space while the switch has focus. A disabled switch does not run it.
    #[must_use]
    pub fn on_click(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// The track's color while on; the accent by default.
    #[must_use]
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }
}

impl Styled for Switch {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Switch {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Disableable for Switch {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl FocusableExt for Switch {
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.focus_ring_enabled = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.focus_ring_enabled
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *theme(cx);
        let checked = self.checked;
        let disabled = self.disabled;
        let focus_handle = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let focus_visible = quilt_seam::is_focus_visible(&focus_handle, window);

        let on_bg = self.color.unwrap_or(t.accent);
        let off_bg = t.border_strong;
        // Element opacity multiplies each primitive's alpha rather than fading the switch as one
        // layer, so fading it whole would let the track show through the thumb. Fade the track.
        let track_bg = if checked { on_bg } else { off_bg };
        let track_bg = if disabled {
            track_bg.opacity(0.5)
        } else {
            track_bg
        };

        let (width, height) = match self.size {
            Size::XSmall | Size::Small => (px(28.), px(16.)),
            Size::Large => (px(44.), px(24.)),
            Size::Medium | Size::Size(_) => (px(36.), px(20.)),
        };
        let thumb = match self.size {
            Size::XSmall | Size::Small => px(12.),
            Size::Large => px(20.),
            Size::Medium | Size::Size(_) => px(16.),
        };
        let inset = px(2.);
        let corner = if radius() >= 4. { height } else { px(radius()) };
        let thumb_x = spring(
            (self.id.clone(), "thumb").into(),
            if checked {
                f32::from(width - thumb - inset * 2.)
            } else {
                0.
            },
            Spring::MOVE.with_travel(!disabled),
            window,
            cx,
        );

        // The thumb's inset is a 1px border plus 1px of padding: the focus ring tints the border,
        // and that line keeps the ring visible on a track that is off.
        let mut track = div()
            .id((self.id.clone(), "track"))
            .w(width)
            .h(height)
            .flex_shrink_0()
            .rounded(corner)
            .flex_row()
            .items_center()
            .border_1()
            .border_color(transparent_black())
            .p(inset - px(1.))
            .bg(track_bg);
        // The ring hugs the track.
        if focus_visible && self.focus_ring_enabled {
            let ring_corner = quilt_seam::corner_of(track.style(), window);
            let border = quilt_seam::border_width(track.style(), window);
            track = track
                .border_color(border_focus())
                .child(quilt_seam::focus_ring(ring_corner, border, border_focus()));
        }
        let track = track.child(
            div()
                .rounded(corner)
                .size(thumb)
                .left(px(thumb_x))
                .bg(t.bg_editor),
        );

        let on_click = self.on_click.filter(|_| !disabled);
        let control = div()
            .id(self.id.clone())
            .role(Role::Switch)
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            // A control disabled while focused keeps its focus in the tree, so Tab can still
            // leave it in either direction.
            .when(!disabled || focus_handle.is_focused(window), |this| {
                this.track_focus(&focus_handle.clone().tab_index(0).tab_stop(!disabled))
            })
            .when(disabled, |this| {
                this.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .when_some(on_click, |this, on_click| {
                this.cursor_pointer()
                    .on_click(move |_, window, cx| on_click(&!checked, window, cx))
            })
            .h_flex()
            .gap_2()
            .items_start()
            .when(disabled, |this| {
                this.text_color(t.text_muted).cursor_not_allowed()
            })
            .child(track);

        div()
            .refine_style(&self.style)
            .child(quilt_base::A11yDisabledExt::a11y_disabled(
                control, disabled,
            ))
    }
}
