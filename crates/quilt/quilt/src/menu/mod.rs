//! Menus: a popup menu of items, opened from a button as a dropdown or by a right click.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

mod context;
mod dropdown;
mod item;
mod popup;
mod render;

use gpui::{App, Global, KeyBinding, SharedString};

pub use context::{ContextMenu, ContextMenuExt};
pub use dropdown::{DropdownMenu, DropdownMenuPopover};
pub use item::PopupMenuItem;
pub use popup::PopupMenu;

gpui::actions!(
    quilt_menu,
    [
        /// Runs the chosen item of a menu, or opens and closes a dropdown.
        Confirm,
        /// Closes the menu, or the dropdown it is in.
        Cancel,
        /// Chooses the item above, wrapping to the last.
        SelectUp,
        /// Chooses the item below, wrapping to the first.
        SelectDown,
        /// Opens or leaves a submenu on the left.
        SelectLeft,
        /// Opens or leaves a submenu on the right.
        SelectRight,
        /// Opens the context menu of the focused element, as a right click on it would.
        ShowContextMenu
    ]
);

/// The key context of an open menu.
pub(crate) const MENU_CONTEXT: &str = "QuiltMenu";
/// The key context of a dropdown's trigger.
pub(crate) const DROPDOWN_CONTEXT: &str = "QuiltDropdown";
/// The key context around a dropdown's open menu.
pub(crate) const DROPDOWN_CONTENT_CONTEXT: &str = "QuiltDropdownContent";
/// The paint priority of a menu's layer: above the deferred layers the app draws itself, as
/// gpui-component's popups were.
pub(crate) const MENU_PRIORITY: usize = 100;

/// The SVG assets a menu draws for its marks.
#[derive(Debug, Clone, Default)]
pub struct MenuGlyphs {
    /// The check beside a checked item.
    pub check: SharedString,
    /// The chevron at the end of an item that opens a submenu.
    pub submenu: SharedString,
}

impl Global for MenuGlyphs {}

/// Binds the menu keys and sets the glyphs menus draw. Call once at startup.
pub fn init(cx: &mut App, glyphs: MenuGlyphs) {
    cx.set_global(glyphs);
    cx.bind_keys([
        KeyBinding::new("enter", Confirm, Some(MENU_CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(MENU_CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(MENU_CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(MENU_CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(MENU_CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(MENU_CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(DROPDOWN_CONTEXT)),
        KeyBinding::new("enter", Confirm, Some(DROPDOWN_CONTEXT)),
        KeyBinding::new("space", Confirm, Some(DROPDOWN_CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(DROPDOWN_CONTENT_CONTEXT)),
        // Enter and Space belong to the menu inside, not to the trigger around it.
        KeyBinding::new("enter", gpui::NoAction, Some(DROPDOWN_CONTENT_CONTEXT)),
        KeyBinding::new("space", gpui::NoAction, Some(DROPDOWN_CONTENT_CONTEXT)),
        // Shift+F10 is the keyboard's way to a context menu on Windows and Linux.
        KeyBinding::new("shift-f10", ShowContextMenu, None),
    ]);
}

/// The side of a menu its check marks, or a submenu, are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    /// The start side.
    #[default]
    Left,
    /// The end side.
    Right,
}
