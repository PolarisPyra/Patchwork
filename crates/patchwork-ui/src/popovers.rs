use gpui::{Bounds, Div, ElementId, Pixels, Size, Stateful, prelude::*, px};
use gpui::component::v_flex;

use crate::Theme;

/// The width of a menu beside a held row.
pub const POPOVER_WIDTH: f32 = 232.;
/// The height of one choice in that menu.
pub const POPOVER_ROW: f32 = 48.;
/// The space inside that menu, above its first choice and below its last.
pub const POPOVER_PAD: f32 = 6.;
/// The least room the menu keeps from the screen's edges.
const EDGE: f32 = 8.;

/// The screen the menu beside a held row fits in: its size, and the bars at its top and
/// bottom that the menu keeps clear of.
#[derive(Debug, Clone, Copy)]
pub struct PopoverRoom {
    pub screen: Size<Pixels>,
    pub top: f32,
    pub bottom: f32,
}

/// Where the top left corner of a menu of `items` choices goes beside the row at `anchor`: just
/// under the row, or above it when there is no room below, and always on the screen.
#[must_use]
pub fn place_popover(anchor: Bounds<Pixels>, items: usize, room: PopoverRoom) -> (f32, f32) {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a menu holds a handful of choices"
    )]
    let height = POPOVER_ROW * items as f32 + POPOVER_PAD * 2.;
    let (width, tall) = (f32::from(room.screen.width), f32::from(room.screen.height));
    let left = (f32::from(anchor.left()) + 16.)
        .min(width - POPOVER_WIDTH - EDGE)
        .max(EDGE);
    let below = f32::from(anchor.bottom()) + 4.;
    let floor = tall - room.bottom - EDGE;
    let top = if below + height <= floor {
        below
    } else {
        f32::from(anchor.top()) - height - 4.
    };
    (left, top.min(floor - height).max(room.top + EDGE))
}

/// The card a menu beside a held row is drawn on, at `at`, with corners of `corner`.
pub fn popover_card(
    id: impl Into<ElementId>,
    at: (f32, f32),
    corner: f32,
    t: &Theme,
) -> Stateful<Div> {
    v_flex()
        .id(id)
        .absolute()
        .left(px(at.0))
        .top(px(at.1))
        .w(px(POPOVER_WIDTH))
        .occlude()
        .p(px(POPOVER_PAD))
        .rounded(px(corner))
        .bg(t.bg_elevated)
        .border_1()
        .border_color(t.border)
        .shadow_lg()
}
