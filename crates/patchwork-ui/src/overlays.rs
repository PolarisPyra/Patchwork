//! The window's dialog stack, drawn over the app by quilt-base's root.

// Rust guideline compliant 2026-10-09

use quilt_base::{Root, RootPlugin};
use gpui::{App, AppContext as _, Context, Entity, IntoElement, Render, Window};
use quilt::overlay::DialogLayer;

/// Holds the window's Quilt dialog stack, so quilt-base's root draws it over the app.
struct DialogOverlay {
    layer: Entity<DialogLayer>,
}

impl DialogOverlay {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            layer: cx.new(|cx| DialogLayer::new(window, cx)),
        }
    }
}

impl RootPlugin for DialogOverlay {
    fn has_open_layers(&self, cx: &App) -> bool {
        self.layer.read(cx).is_showing()
    }
}

impl Render for DialogOverlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.layer.clone()
    }
}

/// Binds the overlays' keys and gives each window opened after this a dialog stack.
pub fn init_overlays(cx: &mut App) {
    quilt::overlay::init(cx);
    Root::register_plugin::<DialogOverlay>(cx, DialogOverlay::new);
}
