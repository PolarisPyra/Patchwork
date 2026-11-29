//! The dock's dropdown menus, filled from its state as they open.

// Rust guideline compliant 2026-10-09

use gpui::component::menu::{PopupMenu, PopupMenuItem};
use gpui::{Context, WeakEntity, Window};

use super::open_tabs::Dock;

/// A dropdown menu builder that asks the dock for `items` each time the menu opens, so a menu
/// shows the terminals and logs there are then. A dock that has gone gives an empty menu.
pub(crate) fn fill(
    this: WeakEntity<Dock>,
    items: fn(&Dock, &WeakEntity<Dock>) -> Vec<PopupMenuItem>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, cx| match this.upgrade() {
        Some(dock) => items(dock.read(cx), &this)
            .into_iter()
            .fold(menu, PopupMenu::item),
        None => menu,
    }
}
