//! The finished slider: a pill bar, filled up to the value, with a round thumb that grows a
//! ring while hovered, dragged or focused.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::time::{Duration, Instant};

use gpui::{
    App, Axis, Background, Corners, DefiniteLength, ElementId, Entity, EntityId, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Rems,
    RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled, Window,
    div, prelude::FluentBuilder as _, px, relative, rems,
};
use quilt_seam::WidthAnimation;
use quilt_swatch::{border_focus, radius, theme};

use super::SliderState;
use super::parts::{Slider as BaseSlider, SliderIndicator, SliderThumb, SliderTrack};
use crate::StyledExt as _;

/// Offset that centers the 1rem thumb across the 0.375rem bar.
const THUMB_CROSS_OFFSET: Rems = rems(-0.3125);
/// Offset that centers the 1rem thumb on its value along the bar.
const THUMB_MAIN_OFFSET: Rems = rems(-0.5);
/// Width of the translucent ring that grows outside a hovered thumb.
const THUMB_RING_WIDTH: Pixels = px(3.);
/// Opacity of the fully grown thumb ring.
const THUMB_RING_OPACITY: f32 = 0.5;
/// How long the ring takes to grow or shrink: the response of gpui-component's control spring.
const THUMB_RING_GROW: Duration = Duration::from_millis(180);
/// A corner radius large enough to round any bar or thumb into a pill.
const RADIUS_FULL: Pixels = px(9999.);
/// Height of a vertical slider, which has no width to fill.
const VERTICAL_HEIGHT: Pixels = px(120.);

/// The pill radius, or square when the theme squares its corners.
fn radius_full() -> Pixels {
    if radius() == 0. { px(0.) } else { RADIUS_FULL }
}

/// Pointer state of one thumb, written by its own listeners and read on the next frame to size
/// the ring, with the ring's width as it grows.
struct ThumbInteraction {
    hovered: bool,
    pressed: bool,
    width: WidthAnimation,
}

impl ThumbInteraction {
    /// The ring shows while the pointer is over the thumb, and stays while the thumb is dragged:
    /// dragging moves the thumb under the pointer, so hover alone drops out for a frame on every
    /// move and the ring would flicker.
    fn is_active(&self) -> bool {
        self.hovered || self.pressed
    }
}

/// The animated hover ring of one thumb.
struct ThumbRing {
    interaction: Entity<ThumbInteraction>,
    width: Pixels,
    color: Hsla,
}

impl ThumbRing {
    /// Samples the ring for the `start` or end thumb of the slider `id`. The ring also shows
    /// while the thumb is `focused`: the one the keys move.
    fn new(
        id: EntityId,
        start: bool,
        focused: bool,
        color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let channel = if start { "start" } else { "end" };
        let now = Instant::now();
        let interaction = window.use_keyed_state(
            ElementId::NamedChild(
                std::sync::Arc::new(("slider-thumb-ring", id).into()),
                channel.into(),
            ),
            cx,
            move |_, _| ThumbInteraction {
                hovered: false,
                pressed: false,
                width: WidthAnimation::new(now),
            },
        );
        let grow = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            THUMB_RING_GROW
        };
        let (width, running) = interaction.update(cx, |interaction, _| {
            let target = if focused || interaction.is_active() {
                THUMB_RING_WIDTH
            } else {
                px(0.)
            };
            interaction.width.set_target(target, grow, now)
        });
        if running {
            window.request_animation_frame();
        }
        let progress = width / THUMB_RING_WIDTH;

        Self {
            interaction,
            width,
            color: color.opacity(THUMB_RING_OPACITY * progress),
        }
    }

    /// Returns a listener that records whether the thumb is being pressed.
    fn press_listener<E>(&self, pressed: bool) -> impl Fn(&E, &mut Window, &mut App) + use<E> {
        let interaction = self.interaction.clone();
        move |_, _, cx| {
            interaction.update(cx, |interaction, cx| {
                if interaction.pressed != pressed {
                    interaction.pressed = pressed;
                    cx.notify();
                }
            });
        }
    }
}

/// A slider: a bar filled up to its value, with a thumb to drag, that also takes clicks, the
/// arrow, Page and Home and End keys, and an assistive technology's adjustments.
///
/// Its bar takes the color set with `bg`, its thumb the one set with `text_color`.
#[derive(IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    axis: Axis,
    style: StyleRefinement,
    accessibility_label: Option<SharedString>,
}

impl std::fmt::Debug for Slider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slider")
            .field("state", &self.state.entity_id())
            .field("axis", &self.axis)
            .field("accessibility_label", &self.accessibility_label)
            .finish_non_exhaustive()
    }
}

impl Slider {
    /// A horizontal slider over `state`.
    #[must_use]
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            style: StyleRefinement::default(),
            accessibility_label: None,
        }
    }

    /// Lays the slider out across.
    #[must_use]
    pub fn horizontal(mut self) -> Self {
        self.axis = Axis::Horizontal;
        self
    }

    /// Lays the slider out upright, its lowest value at the bottom.
    #[must_use]
    pub fn vertical(mut self) -> Self {
        self.axis = Axis::Vertical;
        self
    }

    /// Sets the label exposed to accessibility clients.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Styled for Slider {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *theme(cx);
        let axis = self.axis;
        let vertical = axis == Axis::Vertical;
        let state = self.state.read(cx);
        let is_range = state.value().is_range();
        let percentage = state.percentage();
        let (bar_start, bar_end) = (relative(percentage.start), relative(1. - percentage.end));
        let rem_size = window.rem_size();

        let bar_color = self
            .style
            .background
            .clone()
            .and_then(|bg| bg.color())
            .unwrap_or_else(|| t.accent.into());
        let thumb_bg: Background = self
            .style
            .text
            .color
            .map_or_else(|| t.bg_editor.into(), Into::into);
        // The bar is a pill by default, and square when the theme squares its corners. A
        // caller's own corner radii still win.
        let corner_radii = self.style.corner_radii.clone();
        let corner = |radius: Option<gpui::AbsoluteLength>| {
            radius.map_or_else(radius_full, |v| v.to_pixels(rem_size))
        };
        let bar_radius = Corners {
            top_left: corner(corner_radii.top_left),
            top_right: corner(corner_radii.top_right),
            bottom_left: corner(corner_radii.bottom_left),
            bottom_right: corner(corner_radii.bottom_right),
        };

        let ring_color = border_focus();
        let entity_id = self.state.entity_id();
        let focus_handle = window
            .use_keyed_state(("slider-focus", entity_id), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let is_focused = focus_handle.is_focused(window);
        let start_ring =
            is_range.then(|| ThumbRing::new(entity_id, true, false, ring_color, window, cx));
        // The keys move the end thumb, so it carries the focus ring.
        let end_ring = ThumbRing::new(entity_id, false, is_focused, ring_color, window, cx);

        let thumb = |position: DefiniteLength, start: bool, ring: ThumbRing| {
            SliderThumb::new(&self.state)
                .axis(axis)
                .start(start)
                .absolute()
                // In rems, like the thumb (`size_4`) and the bar (`h_1p5`) they center it on,
                // so they hold at any rem size.
                .map(|this| {
                    if vertical {
                        this.bottom(position)
                            .left(THUMB_CROSS_OFFSET)
                            .mb(THUMB_MAIN_OFFSET)
                    } else {
                        this.top(THUMB_CROSS_OFFSET)
                            .left(position)
                            .ml(THUMB_MAIN_OFFSET)
                    }
                })
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .rounded(radius_full())
                .bg(bar_color.opacity(0.5))
                .size_4()
                .p(px(1.))
                .on_hover({
                    let interaction = ring.interaction.clone();
                    move |entered, _, cx| {
                        let entered = *entered;
                        interaction.update(cx, |interaction, cx| {
                            if interaction.hovered != entered {
                                interaction.hovered = entered;
                                cx.notify();
                            }
                        });
                    }
                })
                // The thumb stops propagation on mouse down to own the drag, so the press is
                // read in the capture phase.
                .capture_any_mouse_down(ring.press_listener(true))
                .capture_any_mouse_up(ring.press_listener(false))
                .on_mouse_up_out(MouseButton::Left, ring.press_listener(false))
                // The ring grows outward from the thumb's edge: inset by its own width so its
                // inner edge sits flush against it.
                .child(
                    div()
                        .flex_none()
                        .absolute()
                        .top(-ring.width)
                        .left(-ring.width)
                        .right(-ring.width)
                        .bottom(-ring.width)
                        .rounded(radius_full())
                        .border(ring.width)
                        .border_color(ring.color),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .size_full()
                        .rounded(radius_full())
                        .bg(thumb_bg),
                )
        };

        BaseSlider::new(&self.state)
            .axis(axis)
            .track_focus(&focus_handle.tab_index(0).tab_stop(true))
            .when_some(self.accessibility_label, BaseSlider::accessibility_label)
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .map(|this| {
                if vertical {
                    this.h(VERTICAL_HEIGHT)
                } else {
                    this.w_full()
                }
            })
            .refine_style(&self.style)
            .bg(gpui::transparent_black())
            .text_color(t.text)
            .child(
                SliderTrack::new(&self.state)
                    .axis(axis)
                    .flex()
                    .map(|this| {
                        if vertical {
                            this.justify_center().w_6().h_full()
                        } else {
                            this.items_center().h_6().w_full()
                        }
                    })
                    .flex_shrink_0()
                    .child(
                        SliderIndicator::new(&self.state)
                            .relative()
                            .map(|this| {
                                if vertical {
                                    this.h_full().w_1p5()
                                } else {
                                    this.w_full().h_1p5()
                                }
                            })
                            .bg(bar_color.opacity(0.2))
                            .active(|this| this.bg(bar_color.opacity(0.4)))
                            .map(|mut this| {
                                let corners = &mut this.style().corner_radii;
                                corners.top_left = Some(bar_radius.top_left.into());
                                corners.top_right = Some(bar_radius.top_right.into());
                                corners.bottom_left = Some(bar_radius.bottom_left.into());
                                corners.bottom_right = Some(bar_radius.bottom_right.into());
                                this
                            })
                            .child(
                                div()
                                    .absolute()
                                    .map(|this| {
                                        if vertical {
                                            this.w_full().bottom(bar_start).top(bar_end)
                                        } else {
                                            this.h_full().left(bar_start).right(bar_end)
                                        }
                                    })
                                    .bg(bar_color)
                                    .rounded(radius_full()),
                            )
                            .when_some(start_ring, |this, ring| {
                                this.child(thumb(relative(percentage.start), true, ring))
                            })
                            .child(thumb(relative(percentage.end), false, end_ring)),
                    ),
            )
    }
}
