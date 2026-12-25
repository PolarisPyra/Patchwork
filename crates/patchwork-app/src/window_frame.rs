//! Native resize grips around the live client-decorated window.
use gpui::{
    AnyElement, App, CursorStyle, Decorations, MouseButton, ResizeEdge, Window, div, prelude::*, px,
};
use quilt_base::{Root, RootPlugin};

pub(crate) struct WindowFrame;

impl Render for WindowFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

impl RootPlugin for WindowFrame {
    #[cfg(target_os = "windows")]
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use quilt::overlay::DialogExt as _;
        let active = window.has_active_dialog(cx) || window.has_active_prompt();
        crate::win32_chrome::set_root_overlay_active(window, active);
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
        let inset = super::logical(super::WINDOW_INSET);
        window.set_client_inset(inset);
        let pad = quilt::window::window_paddings(window);
        let mut frame = div()
            .relative()
            .size_full()
            .pt(pad.top)
            .pb(pad.bottom)
            .pl(pad.left)
            .pr(pad.right)
            .child(surface);
        // Extend the shadow hit area just inside the visible edge. Paint corners last
        // so they take precedence over the two adjoining straight grips.
        let grip = inset + px(2.);
        let corner = inset + super::logical(super::WINDOW_RADIUS);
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
                Top => handle.top_0().left_0().right_0().h(grip),
                Bottom => handle.bottom_0().left_0().right_0().h(grip),
                Left => handle.left_0().top_0().bottom_0().w(grip),
                Right => handle.right_0().top_0().bottom_0().w(grip),
                TopLeft => handle.top_0().left_0().size(corner),
                TopRight => handle.top_0().right_0().size(corner),
                BottomLeft => handle.bottom_0().left_0().size(corner),
                BottomRight => handle.bottom_0().right_0().size(corner),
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
