//! The controls every settings pane draws: a section's card of rows, a switch, a row of
//! choices, a text field, a dropdown, and the badges around them.

// Rust guideline compliant 2026-11-29

mod fields;
mod found;
mod radio_set;
mod section;
mod select;
mod widgets;

pub use fields::{Field, FieldKind};
pub use found::{anchored, center_when_drawn, flashing, seek, sought};
pub use radio_set::{RadioItem, RadioSet, radio};
pub use section::{Section, key_cap, tint};
pub(in crate::settings) use select::SelectSlot;
pub use select::{menu_of, select_box};
pub use widgets::{
    ACCESS_MODES, accent_tag, letter_badge, token_row, described_token_row, section_heading,
    switch, segmented, choice, switch_row, form_footer, remove_button, empty, empty_action,
    empty_described, empty_described_action, loading_row, empty_icon_action, search_box,
    detail_header, minutes_stepper, alert, warning_alert, success_alert, labeled, chip, list_box,
    tildify, tile, tile_grid, example, vault_notice, submenu, share_with_clis,
};
