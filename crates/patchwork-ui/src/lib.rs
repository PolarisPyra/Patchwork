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
mod measured_list;
mod menus;
mod popovers;
mod navigation;
mod rows;
mod sheets;
pub mod tasks;
pub mod text;
mod theme;
mod tooltips;
mod toasts;
mod tokens;

use theme::{component_theme, in_scheme, palette};
use tokens::sizes;

pub use feedback::alert_with_actions;
pub use assets::{Assets, asset, fonts};
pub use buttons::{ACTION_MIN_W, Clipboard, action_button, button, dialog_title};
pub use divider::divider;
pub use in_scheme::{InSchemeElement, in_scheme};
pub use menus::{Choice, fill as fill_menu, shape as menu_shape};
pub use tooltips::text_tooltip;
pub use inputs::{select_box, switch};
pub use rows::loading_row;
pub use dialogs::prompt_dialog;
pub use navigation::{activity_button, activity_count};
pub use theme::component_theme::init_kit;
pub use toasts::{Toast, ToastDismiss, init_toasts, push_toast, remove_toast, undo_toast};
pub use popovers::{POPOVER_PAD, POPOVER_ROW, POPOVER_WIDTH, PopoverRoom, place_popover, popover_card};
pub use sheets::{modal_sheet, scrim};
pub use measured_list::{MeasuredList, RenderRow};
#[doc(inline)]
pub use palette::{InScheme, Theme, applied, apply, border_focus, follow, glass_over, ink_over, theme};
#[doc(inline)]
pub use sizes::{
    ACTIVITY_BAR_W, FONT_MONO, FONT_UI, STATUSBAR_H, TOOLBAR_H, font_mono, font_ui, fs, fs_lg,
    fs_md, fs_sm, fs_xl, fs_xs, fs_xxl, line_height, radius, radius_lg, radius_sm, radius_xl,
    roomy, tabular_figures,
};
