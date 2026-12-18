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
        self.preferred = Some(size.clamp(self.limits.start, self.limits.end));
        cx.notify();
    }
    #[must_use]
    pub fn highlighted(&self) -> bool {
        self.hovered || self.drag.is_some()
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
        let size = state
            .read(cx)
            .preferred
            .unwrap_or(self.initial)
            .clamp(self.limits.start, self.limits.end);
        let coordinate = move |point: Point<Pixels>| {
            let p = if horizontal { point.x } else { point.y };
            if self.leading { p } else { -p }
        };
        let measure = state.clone();
        let moving = state.clone();
        let fixed = div()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .flex_shrink(1.)
            .map(|el| {
                if horizontal {
                    el.w(size).h_full().min_w(self.limits.start)
                } else {
                    el.h(size).w_full().min_h(self.limits.start)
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
                    },
                )
                .absolute()
                .size_full(),
            );
        let limit = state.clone();
        let watch = canvas(
            move |bounds, _, cx| {
                let total = if horizontal {
                    bounds.size.width
                } else {
                    bounds.size.height
                };
                let max = (total - self.flexible_min - px(1.))
                    .min(self.limits.end)
                    .max(self.limits.start);
                limit.update(cx, |s, _| s.limits = self.limits.start..max);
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
                    s.drag = Some((coordinate(e.position), s.measured));
                });
                window.refresh();
            })
            .on_mouse_up(MouseButton::Left, finish.clone())
            .on_mouse_up_out(MouseButton::Left, finish);
        let flexible = flexible.map(|el| {
            if horizontal {
                el.min_w(self.flexible_min)
            } else {
                el.min_h(self.flexible_min)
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
