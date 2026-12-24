//! Quilt's seams: the behavior its components share and nothing they draw. Where a popover
//! goes, when a control shows that it holds focus, when a tooltip shows and where, how a
//! scroll area's scrollbar and wheel behave, how a menu moves, names keys and opens, and how a
//! dialog comes in and where it sits.

mod focus;
mod menu;
mod overlay;
mod popover;
mod scroll;
mod tooltip;

pub use focus::{
    FOCUS_RING_OPACITY, FOCUS_RING_WIDTH, border_width, corner_of, focus_ring, is_focus_visible,
};
pub use menu::{MenuStep, dropdown_origin, key_label, opens_left, step_menu, submenu_target};
pub use overlay::{
    DIALOG_FADE, DIALOG_MARGIN, DIALOG_SLIDE, DIALOG_STACK_STEP, DialogEntrance, DialogFrame,
    DialogPlacement, cubic_bezier,
};
pub use popover::{POPOVER_PAD, POPOVER_ROW, POPOVER_WIDTH, PopoverRoom, place_popover};
pub use scroll::{
    SCROLLBAR_ENTER, SCROLLBAR_EXIT, SCROLLBAR_EXPAND, SCROLLBAR_IDLE, ScrollWheel, ScrollbarAxis,
    ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ThumbGeometry, Visibility, VisibilitySample,
    WidthAnimation, ease_in_cubic, ease_out_cubic, last_wheel_turn, max_scroll, sideways_wheel,
    takes_wheel,
};
pub use tooltip::{TOOLTIP_DELAY, TooltipContent, TooltipState};
