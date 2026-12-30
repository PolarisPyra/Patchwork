//! Patchwork's look: the palette, sizes, fonts and buttons, a child drawn in another scheme,
//! and the files built into the binary that the window draws with.

mod assets;
pub mod actions;
pub mod backgrounds;
mod buttons;
pub mod chat;
mod dialogs;
mod divider;
pub mod editor;
mod feedback;
pub mod icons;
mod inputs;
pub mod logos;
pub mod media;
mod measured_list;
mod menus;
mod navigation;
mod overlays;
mod rows;
mod sheets;
mod system;
pub mod tasks;
pub mod text;
mod theme;
pub mod thumbnails;
mod toasts;

pub use feedback::alert_with_actions;
pub use assets::{Assets, fonts};
pub use buttons::{
    ACTION_MIN_W, Clipboard, ICON_BUTTON_ICON, ICON_BUTTON_SIZE, action_button, button,
    chrome_button_look, dialog_title, icon_button,
};
pub use divider::divider;
pub use menus::{Choice, fill as fill_menu, init as init_menus, shape as menu_shape};
pub use quilt::overlay::text_tooltip;
pub use inputs::{select_box, switch};
pub use rows::{RowInView, loading_row, row_in_view};
pub use dialogs::prompt_dialog;
pub use navigation::{activity_button, activity_count};
pub use overlays::init_overlays;
pub use theme::base_theme::init_ui;
pub use toasts::{Toast, ToastDismiss, init_toasts, push_toast, remove_toast, undo_toast};
pub use quilt::popover_card;
pub use quilt_seam::{POPOVER_PAD, POPOVER_WIDTH};
pub use sheets::scrim;
pub use system::{SystemOpeners, open_url, open_with_system, reveal_path, set_system_openers};
pub use measured_list::{MeasuredList, RenderRow, frame_began};
pub use theme::{apply, follow};
// The design tokens live in Quilt's `quilt-swatch`; they stay reachable here while the app moves over.
#[doc(inline)]
pub use quilt_swatch::{
    ACTIVITY_BAR_W, FONT_MONO, FONT_UI, InScheme, InSchemeElement, STATUSBAR_H, TOOLBAR_H, Theme,
    applied, border_focus, font_mono, font_ui, fs, fs_lg, fs_md, fs_sm, fs_xl, fs_xs, fs_xxl,
    glass_over, in_scheme, ink_over, line_height, mix_oklab, radius, radius_lg, radius_sm,
    radius_xl, roomy, tabular_figures, theme,
};
