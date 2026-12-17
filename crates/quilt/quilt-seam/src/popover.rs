//! Where a menu beside a held row goes, kept on the screen and clear of its bars.

use gpui::{Bounds, Pixels, Size};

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

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};

    use super::*;

    fn room() -> PopoverRoom {
        PopoverRoom {
            screen: size(px(800.), px(600.)),
            top: 40.,
            bottom: 27.,
        }
    }

    #[test]
    fn a_menu_goes_under_its_row_when_there_is_room() {
        let row = Bounds::new(point(px(100.), px(100.)), size(px(200.), px(30.)));
        assert_eq!(place_popover(row, 2, room()), (116., 134.));
    }

    #[test]
    fn a_menu_goes_above_its_row_near_the_bottom() {
        let row = Bounds::new(point(px(100.), px(520.)), size(px(200.), px(30.)));
        let (_, top) = place_popover(row, 2, room());
        assert!(top + POPOVER_ROW * 2. + POPOVER_PAD * 2. <= 520.);
    }

    #[test]
    fn a_menu_stays_on_the_screen_at_the_right_edge() {
        let row = Bounds::new(point(px(780.), px(100.)), size(px(20.), px(30.)));
        let (left, _) = place_popover(row, 1, room());
        assert!(left + POPOVER_WIDTH <= 800. - EDGE);
    }
}
