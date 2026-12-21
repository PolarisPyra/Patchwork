//! Two panes with a fixed pane at either edge.
use std::{ops::Range, rc::Rc};
use gpui::{
    prelude::*, Axis, Window, App, AnyElement, Pixels, px, Entity, div, Point, canvas,
    MouseMoveEvent, MouseButton, MouseUpEvent,
};

pub type ResizeHandleRenderer = Rc<dyn Fn(Axis, &mut Window, &mut App) -> Option<AnyElement>>;

#[derive(Debug, Default)]
pub struct ResizableState {
    preferred: Option<Pixels>,
    measured: Pixels,
    total: Option<Pixels>,
    drag: Option<(Pixels, Pixels)>,
    hovered: bool,
    limits: Range<Pixels>,
}

impl ResizableState {
    #[must_use]
    pub fn extent(&self, initial: Pixels) -> Pixels {
        if self.measured > px(0.) {
            self.measured
        } else {
            initial
        }
    }
    #[must_use]
    pub fn preferred(&self, initial: Pixels) -> Pixels {
        self.preferred.unwrap_or(initial)
    }
    pub fn resize(&mut self, size: Pixels, cx: &mut Context<Self>) {
        let clamped = if self.limits.end > px(0.) && self.limits.end >= self.limits.start {
            size.clamp(self.limits.start, self.limits.end)
        } else {
            size.max(px(0.))
        };
        self.preferred = Some(clamped);
        cx.notify();
    }
    #[must_use]
    pub fn highlighted(&self) -> bool {
        self.hovered || self.drag.is_some()
    }
}

/// Effective `(fixed_min, fixed_max, flexible_min)` for a split of `total` pixels.
///
/// When `total` is smaller than the sum of both minimums plus the 1px divider, both minimums
/// scale down proportionally so neither pane overflows the container.
fn effective_bounds(
    total: Option<Pixels>,
    limits: &Range<Pixels>,
    flexible_min: Pixels,
) -> (Pixels, Pixels, Pixels) {
    let lo = limits.start.max(px(0.));
    let hi = limits.end.max(lo);
    let fmin = flexible_min.max(px(0.));
    let Some(total) = total.filter(|&t| t > px(0.)) else {
        return (lo, hi, fmin);
    };
    let avail = (total - px(1.)).max(px(0.));
    let needed = lo + fmin;
    if needed <= avail {
        let max = (avail - fmin).min(hi).max(lo);
        (lo, max, fmin)
    } else if needed > px(0.) {
        let scale = f32::from(avail) / f32::from(needed);
        let fixed_min = px((f32::from(lo) * scale).floor()).min(avail);
        let flex_min = (avail - fixed_min).max(px(0.));
        (fixed_min, fixed_min, flex_min)
    } else {
        (px(0.), avail.min(hi), px(0.))
    }
}

#[derive(IntoElement)]
pub struct Split {
    pub state: Entity<ResizableState>,
    pub axis: Axis,
    pub leading: bool,
    pub initial: Pixels,
    pub limits: Range<Pixels>,
    pub flexible_min: Pixels,
    pub handle: ResizeHandleRenderer,
    pub fixed: Option<AnyElement>,
    pub flexible: AnyElement,
}

impl RenderOnce for Split {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let horizontal = self.axis == Axis::Horizontal;
        let mut root = div()
            .relative()
            .flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .when(!horizontal, gpui::Styled::flex_col);
        let flexible = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.flexible);
        let Some(content) = self.fixed else {
            return root.child(flexible);
        };
        let state = self.state;
        let (eff_min, eff_max, eff_flex_min) =
            effective_bounds(state.read(cx).total, &self.limits, self.flexible_min);
        let size = state
            .read(cx)
            .preferred
            .unwrap_or(self.initial)
            .clamp(eff_min, eff_max);
        let coordinate = move |point: Point<Pixels>| {
            let p = if horizontal { point.x } else { point.y };
            if self.leading { p } else { -p }
        };
        let measure = state.clone();
        let moving = state.clone();
        let releasing = state.clone();
        let fixed = div()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .flex_shrink(1.)
            .map(|el| {
                if horizontal {
                    el.w(size).h_full().min_w(eff_min)
                } else {
                    el.h(size).w_full().min_h(eff_min)
                }
            })
            .child(content)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        measure.update(cx, |s, _| {
                            s.measured = if horizontal {
                                bounds.size.width
                            } else {
                                bounds.size.height
                            }
                        });
                    },
                    move |_, (), window, _| {
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase.capture()
                                && let Some((start, extent)) = moving.read(cx).drag
                            {
                                moving.update(cx, |s, cx| {
                                    if e.pressed_button == Some(MouseButton::Left) {
                                        s.resize(extent + coordinate(e.position) - start, cx);
                                    } else {
                                        s.drag = None;
                                    }
                                });
                                window.refresh();
                            }
                        });
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                            if phase.capture()
                                && e.button == MouseButton::Left
                                && releasing.read(cx).drag.is_some()
                            {
                                releasing.update(cx, |s, _| s.drag = None);
                                window.refresh();
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            );
        let limit = state.clone();
        let limits = self.limits.clone();
        let flexible_min = self.flexible_min;
        let watch = canvas(
            move |bounds, window, cx| {
                let total = if horizontal {
                    bounds.size.width
                } else {
                    bounds.size.height
                };
                let (next_min, next_max, _) = effective_bounds(Some(total), &limits, flexible_min);
                let mut needs_refresh = false;
                limit.update(cx, |s, _| {
                    let total_changed = s
                        .total
                        .is_none_or(|p| (f32::from(p) - f32::from(total)).abs() > 0.5);
                    let limits_changed = (f32::from(s.limits.start) - f32::from(next_min)).abs()
                        > 0.5
                        || (f32::from(s.limits.end) - f32::from(next_max)).abs() > 0.5;
                    s.total = Some(total);
                    s.limits = next_min..next_max;
                    needs_refresh = total_changed || limits_changed;
                });
                if needs_refresh {
                    window.refresh();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        let hover = state.clone();
        let release = state.clone();
        let finish = move |_: &MouseUpEvent, window: &mut Window, cx: &mut App| {
            if release.read(cx).drag.is_some() {
                release.update(cx, |s, _| s.drag = None);
                window.refresh();
            }
        };
        let handle = div()
            .id(("split-handle", state.entity_id()))
            .relative()
            .flex_none()
            .map(|el| {
                if horizontal {
                    el.w(px(9.))
                        .mx(px(-4.))
                        .px(px(4.))
                        .h_full()
                        .cursor_col_resize()
                } else {
                    el.h(px(9.))
                        .my(px(-4.))
                        .py(px(4.))
                        .w_full()
                        .cursor_row_resize()
                }
            })
            .children((self.handle)(self.axis, window, cx))
            .on_hover(move |active, window, cx| {
                hover.update(cx, |s, _| s.hovered = *active);
                window.refresh();
            })
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                state.update(cx, |s, _| {
                    let start_extent = if s.measured > px(0.) {
                        s.measured
                    } else {
                        size
                    };
                    s.drag = Some((coordinate(e.position), start_extent));
                });
                window.refresh();
            })
            .on_mouse_up(MouseButton::Left, finish.clone())
            .on_mouse_up_out(MouseButton::Left, finish);
        let flexible = flexible.map(|el| {
            if horizontal {
                el.min_w(eff_flex_min)
            } else {
                el.min_h(eff_flex_min)
            }
        });
        root = root.child(watch);
        if self.leading {
            root.child(fixed).child(handle).child(flexible)
        } else {
            root.child(flexible).child(handle).child(fixed)
        }
    }
}
impl std::fmt::Debug for Split {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Split")
            .field("axis", &self.axis)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}
