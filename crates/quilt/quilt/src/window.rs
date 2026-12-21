//! Geometry shared by the frame, app bars and full-window overlays.
use gpui::{Corners, Decorations, Edges, Pixels, Size, Window, px, size};

pub const TITLE_BAR_HEIGHT: Pixels = px(34.);

/// Only the two untiled edges of a client-drawn corner can be rounded.
#[must_use]
pub fn window_corner_radii(window: &Window) -> Corners<Pixels> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Corners::default();
    };
    let corner = |tiled| {
        if tiled {
            px(0.)
        } else {
            px(quilt_swatch::RADIUS_LG)
        }
    };
    Corners {
        top_left: corner(tiling.top || tiling.left),
        top_right: corner(tiling.top || tiling.right),
        bottom_left: corner(tiling.bottom || tiling.left),
        bottom_right: corner(tiling.bottom || tiling.right),
    }
}

/// Client-drawn shadows occupy the untiled sides of the window.
#[must_use]
pub fn window_paddings(window: &Window) -> Edges<Pixels> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Edges::all(px(0.));
    };
    let inset = window
        .client_inset()
        .unwrap_or(px(if cfg!(target_os = "linux") { 20. } else { 0. }));
    let side = |tiled| if tiled { px(0.) } else { inset };
    Edges {
        top: side(tiling.top),
        bottom: side(tiling.bottom),
        left: side(tiling.left),
        right: side(tiling.right),
    }
}

/// The window's drawable area inside any client-drawn shadow insets.
#[must_use]
pub fn window_inner_size(window: &Window) -> Size<Pixels> {
    let viewport = window.viewport_size();
    let paddings = window_paddings(window);
    size(
        (viewport.width - paddings.left - paddings.right).max(px(0.)),
        (viewport.height - paddings.top - paddings.bottom).max(px(0.)),
    )
}
