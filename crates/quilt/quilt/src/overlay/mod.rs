//! Overlays: dialogs over the window, with the stack that holds them, and popovers and popups
//! that hang from a trigger.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

mod dialog;
mod modal;
mod parts;
mod popover;
mod popup;
mod stack;
mod tooltip;

use gpui::{App, KeyBinding};

pub use dialog::Dialog;
pub use modal::Modal;
pub use parts::{
    DialogAction, DialogButtonProps, DialogDescription, DialogFooter, DialogHeader, DialogTitle,
};
pub use popover::{Popover, PopoverTrigger};
pub use popup::{POPUP_PRIORITY, Popup};
pub(crate) use popup::hang_over;
pub use quilt_seam::DialogEntrance;
pub use stack::{DialogExt, DialogLayer};
pub use tooltip::text_tooltip;

gpui::actions!(
    quilt_overlay,
    [
        /// Closes a dialog or popover, as Escape does.
        Cancel,
        /// Confirms a dialog, or opens and closes a popover from its trigger.
        Confirm,
        /// Moves focus to the next control, kept inside an open dialog.
        FocusNext,
        /// Moves focus to the previous control, kept inside an open dialog.
        FocusPrev
    ]
);

/// The key context every dialog host has: Tab stays inside it.
pub(crate) const MODAL_CONTEXT: &str = "QuiltModal";
/// The key context of a dialog that Escape and Enter close.
pub(crate) const MODAL_KEYS_CONTEXT: &str = "QuiltModalKeys";
/// The key context of a popover's trigger.
pub(crate) const POPOVER_CONTEXT: &str = "QuiltPopover";
/// The key context around a popover's open content.
pub(crate) const POPOVER_CONTENT_CONTEXT: &str = "QuiltPopoverContent";

/// Binds the dialog and popover keys. Call once at startup.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, Some(MODAL_CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrev, Some(MODAL_CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(MODAL_KEYS_CONTEXT)),
        KeyBinding::new("enter", Confirm, Some(MODAL_KEYS_CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(POPOVER_CONTEXT)),
        KeyBinding::new("enter", Confirm, Some(POPOVER_CONTEXT)),
        KeyBinding::new("space", Confirm, Some(POPOVER_CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(POPOVER_CONTENT_CONTEXT)),
        // Enter and Space belong to what is inside, not to the trigger around it.
        KeyBinding::new("enter", gpui::NoAction, Some(POPOVER_CONTENT_CONTEXT)),
        KeyBinding::new("space", gpui::NoAction, Some(POPOVER_CONTENT_CONTEXT)),
    ]);
}
