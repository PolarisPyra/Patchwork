//! The overlay scrollbar: a thin thumb over a scroll area's edge that shows while it scrolls.
//!
//! Where the system hides its scrollbars it fades in on a scroll and out two seconds after the
//! last one; where it keeps them it shows on hover, or always on Windows. Pointing at the thumb
//! widens it, and it can be dragged or the track clicked to jump. Adapted from gpui-base 1.0
//! (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::{fmt, rc::Rc, time::Duration, time::Instant};

use gpui::{
    Anchor, App, Axis, Bounds, ContentMask, Element, ElementId, GlobalElementId, Hitbox,
    HitboxBehavior, Hsla, InspectorElementId, LayoutId, Pixels, Point, Position, Style, Window,
    point, px, relative, size,
};
use quilt_seam::{
    SCROLLBAR_ENTER, SCROLLBAR_EXIT, SCROLLBAR_EXPAND, SCROLLBAR_IDLE, ScrollbarAxis,
    ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ThumbGeometry,
};
use quilt_swatch::{radius, theme};

use super::state::ScrollbarState;

mod paint;

/// How wide the band is that the pointer can grab: the widest thumb and its inset, with room.
const TRACK_WIDTH: Pixels = px(16.);
/// The shortest a thumb gets, however long the content.
const MIN_THUMB: Pixels = px(48.);
/// How wide the thumb is at rest.
const THUMB: Pixels = px(4.);
/// How wide it is under the pointer or in a drag.
const THUMB_ENGAGED: Pixels = px(6.);
/// How far the thumb sits in from the edge and the ends of what it scrolls.
const THUMB_INSET: Pixels = px(3.);
/// The radius that rounds a resting thumb fully on a phone, as the system's indicator is.
const RADIUS_FULL: Pixels = px(9999.);
/// The most times a second a drag redraws the view.
const MAX_FPS: f64 = 120.;
/// How long after a wheel turn the area moving still counts as the user's scroll, which covers
/// a smooth scroll easing to its stop.
const USER_SCROLL: Duration = Duration::from_millis(400);

/// Whether the platform is a phone, where the resting thumb is fully round.
const IS_MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// A scrollbar over a scroll area, for one axis or both.
///
/// It fills its parent, which should be laid over the area, and reads the area through
/// `handle`. Bars show at the right and bottom edges, and only where the content overflows.
pub struct Scrollbar {
    id: ElementId,
    handle: Rc<dyn ScrollbarHandle>,
    axis: ScrollbarAxis,
    /// Whether only the user's own scrolling shows it, not the area moving by itself.
    user_scroll_only: bool,
}

impl fmt::Debug for Scrollbar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scrollbar")
            .field("id", &self.id)
            .field("axis", &self.axis)
            .field("user_scroll_only", &self.user_scroll_only)
            .finish_non_exhaustive()
    }
}

impl Scrollbar {
    /// A vertical scrollbar for the area `handle` scrolls.
    pub fn new<H: ScrollbarHandle + Clone>(handle: &H) -> Self {
        Self {
            id: "scrollbar".into(),
            handle: Rc::new(handle.clone()),
            axis: ScrollbarAxis::Vertical,
            user_scroll_only: false,
        }
    }

    /// A vertical scrollbar for the area a shared `handle` scrolls.
    pub(super) fn from_shared(handle: Rc<dyn ScrollbarHandle>) -> Self {
        Self {
            id: "scrollbar".into(),
            handle,
            axis: ScrollbarAxis::Vertical,
            user_scroll_only: false,
        }
    }

    /// Names the scrollbar, so it keeps its state when more than one shares a parent.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// The axes it shows bars for.
    #[must_use]
    pub fn axis(mut self, axis: impl Into<ScrollbarAxis>) -> Self {
        self.axis = axis.into();
        self
    }

    /// Shows it only while the user scrolls, with the wheel or by its thumb, and not when the
    /// area moves by itself, as one following new content does.
    #[must_use]
    pub fn user_scroll_only(mut self) -> Self {
        self.user_scroll_only = true;
        self
    }
}

/// How a thumb is drawn: its color, width and corner radius.
#[derive(Debug, Clone, Copy)]
struct ThumbLook {
    color: Hsla,
    width: Pixels,
    radius: Pixels,
}

impl ThumbLook {
    /// The thumb at rest, or `engaged` under the pointer or in a drag.
    fn new(engaged: bool, cx: &App) -> Self {
        let t = theme(cx);
        // The theme's radius; a square theme keeps square thumbs, even on a phone.
        let theme_radius = px(radius());
        let radius = if theme_radius == Pixels::ZERO {
            Pixels::ZERO
        } else if IS_MOBILE && !engaged {
            RADIUS_FULL
        } else {
            theme_radius
        };
        if engaged {
            Self {
                color: t.scrollbar_thumb_hover(),
                width: THUMB_ENGAGED,
                radius,
            }
        } else {
            Self {
                color: t.scrollbar_thumb(),
                width: THUMB,
                radius,
            }
        }
    }
}

/// The offset that moves a bar on `axis` in from its edge, `progress` of the way shown.
fn visibility_translation(axis: Axis, progress: f32) -> Point<Pixels> {
    let offset = TRACK_WIDTH * (1.0 - progress.clamp(0.0, 1.0));
    match axis {
        Axis::Vertical => point(offset, px(0.)),
        Axis::Horizontal => point(px(0.), offset),
    }
}

/// What one bar paints and listens with.
#[derive(Debug)]
#[doc(hidden)]
pub struct AxisPrepaint {
    axis: Axis,
    bar_hitbox: Hitbox,
    thumb_bounds: Bounds<Pixels>,
    thumb_fill_bounds: Bounds<Pixels>,
    look: ThumbLook,
    geometry: ThumbGeometry,
    opacity: f32,
    position: f32,
    requested: bool,
}

/// What the scrollbar keeps from prepaint to paint.
#[derive(Debug)]
#[doc(hidden)]
pub struct Prepaint {
    hitbox: Hitbox,
    state: ScrollbarState,
    mode: ScrollbarMode,
    axes: Vec<AxisPrepaint>,
}

impl Element for Scrollbar {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            position: Position::Absolute,
            flex_grow: 1.0,
            flex_shrink: 1.0,
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        });
        let state = window
            .use_state(cx, |_, _| ScrollbarState::default())
            .read(cx)
            .clone();
        let mode = ScrollbarMode::system(cx);
        let now = Instant::now();
        // An always-shown bar skips the fade but still eases its width; reduced motion snaps all.
        let reduce_motion = cx.reduce_motion();
        let (enter, exit) = if mode == ScrollbarMode::Always || reduce_motion {
            (Duration::ZERO, Duration::ZERO)
        } else {
            (SCROLLBAR_ENTER, SCROLLBAR_EXIT)
        };
        let expand = if reduce_motion {
            Duration::ZERO
        } else {
            SCROLLBAR_EXPAND
        };

        let mut inner = state.get();
        let offset = self.handle.offset();
        if offset != inner.last_scroll_offset {
            let recent = |at: Instant| now.saturating_duration_since(at) < USER_SCROLL;
            // A ScrollWheel area takes its turn before this bar's listener sees it, so a turn
            // there counts when the pointer is over this bar's area.
            let wheel_here = quilt_seam::last_wheel_turn().is_some_and(recent)
                && hitbox.bounds.contains(&window.mouse_position());
            let by_user = !self.user_scroll_only
                || inner.dragged_axis.is_some()
                || wheel_here
                || state.wheel_time().is_some_and(recent);
            let time = if by_user {
                Some(now)
            } else {
                inner.last_scroll_time
            };
            inner = inner.with_last_scroll(offset, time);
        }
        let hovered = inner.hovered_axis.is_some() || inner.hovered_on_thumb.is_some();
        let dragging = inner.dragged_axis.is_some();
        let showing = inner.visibility.is_showing(now);
        let visible = mode.hover_keeps_visible(hovered, showing)
            || mode.wants_visible(
                hovered,
                dragging,
                inner.last_scroll_time,
                SCROLLBAR_IDLE,
                now,
            );
        inner.visibility.set_visible(
            visible,
            ScrollbarEntrance::for_mode(mode, inner.hovered_on_thumb.is_some()),
            enter,
            exit,
            now,
        );
        let visibility = inner.visibility.sample(now);
        if visibility.running {
            window.request_animation_frame();
        }
        // Redraw once the idle hold runs out, so the bar fades away with nothing else moving.
        if !hovered
            && !dragging
            && let Some(last) = inner.last_scroll_time
        {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < SCROLLBAR_IDLE && !inner.idle_timer_scheduled {
                inner.idle_timer_scheduled = true;
                let state = state.clone();
                let view = window.current_view();
                let delay = SCROLLBAR_IDLE.saturating_sub(elapsed);
                window
                    .spawn(cx, async move |cx| {
                        cx.background_executor().timer(delay).await;
                        let mut inner = state.get();
                        inner.idle_timer_scheduled = false;
                        state.set(inner);
                        // The window may have closed meanwhile; then there is nothing to redraw.
                        let _ = cx.update(|_, cx| cx.notify(view));
                    })
                    .detach();
            }
        }

        let content = self.handle.content_size();
        let viewport = hitbox.size;
        // The horizontal bar stops short of the vertical one only while that one is there.
        let shows_vertical = self.axis.has_vertical() && content.height > viewport.height;
        let mut axes = Vec::new();
        for &axis in self.axis.axes() {
            let vertical = axis == Axis::Vertical;
            let (content_len, track_len, viewport_len, position) = if vertical {
                (
                    content.height,
                    bounds.size.height,
                    viewport.height,
                    offset.y,
                )
            } else {
                (content.width, bounds.size.width, viewport.width, offset.x)
            };
            if content_len <= viewport_len {
                continue;
            }
            let margin = if shows_vertical && !vertical {
                TRACK_WIDTH
            } else {
                Pixels::ZERO
            };
            let bar = if vertical {
                Bounds::new(
                    point(bounds.right() - TRACK_WIDTH, bounds.top()),
                    size(TRACK_WIDTH, bounds.size.height),
                )
            } else {
                Bounds::new(
                    point(bounds.left(), bounds.bottom() - TRACK_WIDTH),
                    size(bounds.size.width, TRACK_WIDTH),
                )
            };
            let engaged = inner.dragged_axis == Some(axis) || inner.hovered_on_thumb == Some(axis);
            let mut look = ThumbLook::new(engaged, cx);
            let width = if vertical {
                &mut inner.vertical_width
            } else {
                &mut inner.horizontal_width
            };
            let (animated, running) = width.set_target(look.width, expand, now);
            look.width = animated;
            if running {
                window.request_animation_frame();
            }

            let origin = if vertical { bar.origin.y } else { bar.origin.x };
            let geometry = ThumbGeometry::new(
                origin,
                track_len,
                viewport_len,
                content_len,
                margin,
                THUMB_INSET,
                MIN_THUMB,
            );
            let start = geometry.start(position) - origin;
            let (anchor, thumb_origin, thumb_size): (_, _, fn(Pixels, Pixels) -> _) = if vertical {
                (
                    Anchor::TopRight,
                    bar.top_right() + point(-THUMB_INSET, start),
                    |width, length| size(width, length),
                )
            } else {
                (
                    Anchor::BottomLeft,
                    bar.bottom_left() + point(start, -THUMB_INSET),
                    |width, length| size(length, width),
                )
            };
            // The thumb takes the pointer across the whole band but is drawn at its own width.
            let thumb_bounds = Bounds::from_anchor_and_size(
                anchor,
                thumb_origin,
                thumb_size(TRACK_WIDTH, geometry.length),
            );
            let thumb_fill_bounds = Bounds::from_anchor_and_size(
                anchor,
                thumb_origin,
                thumb_size(look.width, geometry.length),
            );
            let bar_hitbox = window
                .with_content_mask(Some(ContentMask { bounds: bar }), |window| {
                    window.insert_hitbox(bar, HitboxBehavior::Normal)
                });
            axes.push(AxisPrepaint {
                axis,
                bar_hitbox,
                thumb_bounds,
                thumb_fill_bounds,
                look,
                geometry,
                opacity: visibility.opacity,
                position: visibility.position,
                requested: visible,
            });
        }
        state.set(inner);
        Prepaint {
            hitbox,
            state,
            mode,
            axes,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let hitbox_bounds = prepaint.hitbox.bounds;
        window.with_content_mask(
            Some(ContentMask {
                bounds: hitbox_bounds,
            }),
            |window| {
                for bar in &prepaint.axes {
                    self.paint_axis(
                        bar,
                        &prepaint.state,
                        prepaint.mode,
                        hitbox_bounds,
                        window,
                        cx,
                    );
                }
            },
        );
    }
}
