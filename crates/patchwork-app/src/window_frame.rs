//! Native resize grips and input-region clipping around the live client-decorated window.
use gpui::{
    AnyElement, App, Bounds, CursorStyle, Decorations, MouseButton, Pixels, ResizeEdge, Window,
    div, point, prelude::*, px,
};
use quilt_base::{Root, RootPlugin};

/// Width of the straight resize grips along the visible window edge.
const RESIZE_GRIP: Pixels = px(5.);

#[derive(Default)]
pub(crate) struct WindowFrame {
    input_region: Option<Bounds<Pixels>>,
}

impl Render for WindowFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

impl RootPlugin for WindowFrame {
    fn prepare(&mut self, window: &mut Window, _: &mut Context<Self>) {
        let client_windowed = matches!(window.window_decorations(), Decorations::Client { .. })
            && !window.is_fullscreen()
            && !window.is_maximized();
        if client_windowed {
            window.set_client_inset(super::logical(super::WINDOW_INSET));
        }

        let desired = if client_windowed {
            let pad = quilt::window::window_paddings(window);
            let inner = quilt::window::window_inner_size(window);
            let has_shadow =
                pad.top > px(0.) || pad.bottom > px(0.) || pad.left > px(0.) || pad.right > px(0.);
            (has_shadow && inner.width > px(0.) && inner.height > px(0.))
                .then(|| Bounds::new(point(pad.left, pad.top), inner))
        } else {
            None
        };

        if self.input_region != desired {
            self.input_region = desired;
            match desired {
                Some(rect) => window.set_input_region(Some(&[rect])),
                None => window.set_input_region(None),
            }
        }
    }

    fn decorate(
        &self,
        surface: AnyElement,
        _: &Root,
        window: &mut Window,
        _: &mut App,
    ) -> impl IntoElement {
        use ResizeEdge::{Top, Bottom, Left, Right, TopLeft, TopRight, BottomLeft, BottomRight};
        let Decorations::Client { tiling } = window.window_decorations() else {
            return surface;
        };
        if window.is_fullscreen() || window.is_maximized() {
            return surface;
        }
        let pad = quilt::window::window_paddings(window);
        let mut frame = div()
            .relative()
            .size_full()
            .pt(pad.top)
            .pb(pad.bottom)
            .pl(pad.left)
            .pr(pad.right)
            .child(surface);
        // Place resize grips along the visible window edge, never out in the shadow.
        // Paint corners last so they take precedence over the two adjoining straight grips.
        let corner = super::logical(super::WINDOW_RADIUS);
        for (edge, tiled) in [
            (Top, tiling.top),
            (Bottom, tiling.bottom),
            (Left, tiling.left),
            (Right, tiling.right),
            (TopLeft, tiling.top || tiling.left),
            (TopRight, tiling.top || tiling.right),
            (BottomLeft, tiling.bottom || tiling.left),
            (BottomRight, tiling.bottom || tiling.right),
        ] {
            if tiled {
                continue;
            }
            let cursor = match edge {
                Top | Bottom => CursorStyle::ResizeUpDown,
                Left | Right => CursorStyle::ResizeLeftRight,
                TopLeft | BottomRight => CursorStyle::ResizeUpLeftDownRight,
                TopRight | BottomLeft => CursorStyle::ResizeUpRightDownLeft,
            };
            let handle = div().absolute().occlude().cursor(cursor);
            let handle = match edge {
                Top => handle
                    .top(pad.top)
                    .left(pad.left)
                    .right(pad.right)
                    .h(RESIZE_GRIP),
                Bottom => handle
                    .bottom(pad.bottom)
                    .left(pad.left)
                    .right(pad.right)
                    .h(RESIZE_GRIP),
                Left => handle
                    .left(pad.left)
                    .top(pad.top)
                    .bottom(pad.bottom)
                    .w(RESIZE_GRIP),
                Right => handle
                    .right(pad.right)
                    .top(pad.top)
                    .bottom(pad.bottom)
                    .w(RESIZE_GRIP),
                TopLeft => handle.top(pad.top).left(pad.left).size(corner),
                TopRight => handle.top(pad.top).right(pad.right).size(corner),
                BottomLeft => handle.bottom(pad.bottom).left(pad.left).size(corner),
                BottomRight => handle.bottom(pad.bottom).right(pad.right).size(corner),
            };
            frame = frame.child(
                handle.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(edge);
                }),
            );
        }
        frame.into_any_element()
    }
}
