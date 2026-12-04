//! Keeps the transcript steady while the on-screen keyboard moves, and lets a downward drag on
//! the transcript put the keyboard away.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, DispatchPhase, HitboxBehavior, IntoElement, ListState, ScrollEvent, ScrollSource,
    Styled as _, TouchPhase, Window, canvas, px,
};

/// How far, in pixels, a frame's downward drag must move before it puts the keyboard away.
const DISMISS_MIN_DY: f32 = 1.;

/// How far the list must scroll toward its end so the row above the composer stays put.
///
/// `previous` is the bottom inset at the last frame and `bottom` the one now. A list that
/// follows its newest row is already pinned to the bottom and needs no shift.
pub(crate) fn anchor_shift(previous: Option<f32>, bottom: f32, following: bool) -> f32 {
    match previous {
        Some(previous) if !following && previous.is_finite() && bottom.is_finite() => {
            bottom - previous
        }
        _ => 0.,
    }
}

pub(crate) fn fit_shift(shift: f32, room: f32, owed: f32) -> (f32, f32) {
    if shift > 0. {
        let applied = shift.min(room).max(0.);
        (applied, owed + shift - applied)
    } else {
        let forgiven = owed.min(-shift).max(0.);
        (shift + forgiven, owed - forgiven)
    }
}

/// Whether a touch scroll moving `dy` across and `dx` down puts the keyboard away.
///
/// Only a mostly vertical drag toward older messages counts, and only once per gesture while
/// the keyboard is up.
pub(crate) fn drag_dismisses(
    phase: TouchPhase,
    dx: f32,
    dy: f32,
    keyboard_up: bool,
    dismissed: bool,
) -> bool {
    phase == TouchPhase::Moved
        && keyboard_up
        && !dismissed
        && dy >= DISMISS_MIN_DY
        && dy >= dx.abs()
}

/// The keyboard's last bottom inset, and whether the current drag has put it away.
#[derive(Debug, Default)]
pub(crate) struct KeyboardFollow {
    bottom: Cell<Option<f32>>,
    owed: Cell<f32>,
    dismissed: Rc<Cell<bool>>,
}

impl KeyboardFollow {
    /// Shifts `list` by the change in the window's bottom inset since the last frame.
    pub(crate) fn hold_anchor(&self, list: &ListState, window: &Window) {
        let bottom = f32::from(window.insets().effective().bottom);
        self.hold_anchor_at(list, bottom);
    }

    /// Shifts `list` by the change from the last bottom inset to `bottom`.
    pub(crate) fn hold_anchor_at(&self, list: &ListState, bottom: f32) {
        let following = list.is_following_tail();
        let shift = anchor_shift(self.bottom.replace(Some(bottom)), bottom, following);
        if following {
            self.owed.set(0.);
            return;
        }
        let room =
            f32::from(list.max_offset_for_scrollbar().y + list.scroll_px_offset_for_scrollbar().y)
                + shift;
        let (applied, owed) = fit_shift(shift, room, self.owed.get());
        self.owed.set(owed);
        if applied != 0. {
            list.scroll_by(px(applied));
        }
    }

    /// A layer over the transcript that puts the keyboard away when a drag pulls the rows down.
    pub(crate) fn listener(&self) -> AnyElement {
        let dismissed = Rc::clone(&self.dismissed);
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let dismissed = Rc::clone(&dismissed);
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, _| {
                    if phase != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    if event.touch_phase == TouchPhase::Started {
                        let inside = bounds.contains(&event.position)
                            && hitbox.is_hovered_at(event.position, window);
                        dismissed.set(!inside);
                        return;
                    }
                    let delta = event.delta.pixel_delta(px(1.));
                    let keyboard_up = window.insets().ime.bottom > px(0.);
                    if drag_dismisses(
                        event.touch_phase,
                        f32::from(delta.x),
                        f32::from(delta.y),
                        keyboard_up,
                        dismissed.get(),
                    ) {
                        dismissed.set(true);
                        window.dismiss_virtual_keyboard();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui::test::TestWindowExt as _;
    use gpui::{
        AnyWindowHandle, AppContext as _, Bounds, Context, Entity, FollowMode, IntoElement,
        ListAlignment, ListOffset, ListState, ParentElement as _, Point, Render, Styled as _,
        TestAppContext, TouchPhase, Window, WindowBounds, WindowOptions, div, list, px, size,
    };

    use super::{KeyboardFollow, anchor_shift, drag_dismisses, fit_shift};

    const ROW: f32 = 50.;
    const ROWS: usize = 40;
    const TALL: f32 = 800.;
    const KEYBOARD: f32 = 300.;

    #[test]
    fn a_scrolled_up_reader_shifts_by_the_inset_change() {
        assert_eq!(anchor_shift(Some(0.), 300., false), 300.);
        assert_eq!(anchor_shift(Some(300.), 40., false), -260.);
        assert_eq!(anchor_shift(Some(120.), 120., false), 0.);
    }

    #[test]
    fn a_following_reader_or_first_frame_does_not_shift() {
        assert_eq!(anchor_shift(Some(0.), 300., true), 0.);
        assert_eq!(anchor_shift(None, 300., false), 0.);
        assert_eq!(anchor_shift(Some(f32::NAN), 300., false), 0.);
    }

    #[test]
    fn a_rise_shifts_only_as_far_as_the_list_can_scroll() {
        assert_eq!(fit_shift(300., 500., 0.), (300., 0.));
        assert_eq!(fit_shift(300., 120., 0.), (120., 180.));
        assert_eq!(fit_shift(300., -10., 0.), (0., 300.));
    }

    #[test]
    fn a_fall_reverses_only_what_the_rise_applied() {
        assert_eq!(fit_shift(-300., 0., 180.), (-120., 0.));
        assert_eq!(fit_shift(-100., 0., 180.), (0., 80.));
        assert_eq!(fit_shift(-300., 0., 0.), (-300., 0.));
        let (up, owed) = fit_shift(300., 120., 0.);
        let (down, owed) = fit_shift(-300., 0., owed);
        assert_eq!((up + down, owed), (0., 0.));
    }

    #[test]
    fn only_a_downward_drag_with_the_keyboard_up_dismisses_once() {
        assert!(drag_dismisses(TouchPhase::Moved, 0., 6., true, false));
        assert!(!drag_dismisses(TouchPhase::Moved, 0., 6., false, false));
        assert!(!drag_dismisses(TouchPhase::Moved, 0., 6., true, true));
        assert!(!drag_dismisses(TouchPhase::Moved, 0., -6., true, false));
        assert!(!drag_dismisses(TouchPhase::Moved, 9., 6., true, false));
        assert!(!drag_dismisses(TouchPhase::Started, 0., 6., true, false));
        assert!(!drag_dismisses(TouchPhase::Ended, 0., 6., true, false));
    }

    /// A bottom-aligned list of equal rows above a keyboard `inset` pixels tall.
    struct Transcript {
        list: ListState,
        follow: KeyboardFollow,
        inset: f32,
    }

    impl Render for Transcript {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.follow.hold_anchor_at(&self.list, self.inset);
            div().size_full().child(
                div().h(px(TALL - self.inset)).child(
                    list(self.list.clone(), |_, _, _| {
                        div().h(px(ROW)).w_full().into_any_element()
                    })
                    .size_full(),
                ),
            )
        }
    }

    fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Transcript>) {
        let (window, view) = cx.update(|cx| {
            gpui::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(TALL)),
                })),
                ..WindowOptions::default()
            };
            let list = ListState::new(ROWS, ListAlignment::Bottom, px(ROW));
            list.set_follow_mode(FollowMode::Tail);
            let view = cx.new(|_| Transcript {
                list,
                follow: KeyboardFollow::default(),
                inset: 0.,
            });
            let root = view.clone();
            let window = gpui::open_window(options, cx, move |_, _| root)
                .expect("a test window")
                .0;
            (window, view)
        });
        cx.run_until_parked();
        draw(cx, (window, &view), |_| {});
        (window, view)
    }

    /// Changes the transcript with `change`, draws a frame, and returns its list.
    fn draw(
        cx: &mut TestAppContext,
        (window, view): (AnyWindowHandle, &Entity<Transcript>),
        change: impl FnOnce(&mut Transcript),
    ) -> ListState {
        cx.update_window(window, |_, window, cx| {
            let list = view.update(cx, |this, _| {
                change(this);
                this.list.clone()
            });
            window.refresh();
            window.render_frame(cx);
            list
        })
        .expect("the window draws")
    }

    /// How far above the list's bottom edge `row` ends.
    fn gap(list: &ListState, row: usize) -> f32 {
        let view = list.viewport_bounds();
        list.bounds_for_item(row).map_or(f32::NAN, |bounds| {
            f32::from(view.bottom() - bounds.bottom())
        })
    }

    #[gpui::test]
    fn a_scrolled_up_row_stays_above_the_keyboard(cx: &mut TestAppContext) {
        let (window, view) = open(cx);
        let list = draw(cx, (window, &view), |this| {
            this.list.scroll_to(ListOffset {
                item_ix: 10,
                offset_in_item: px(0.),
            });
        });
        assert!(!list.is_following_tail());
        let row = 22;
        let before = gap(&list, row);
        assert!(before.is_finite() && before > 0.);
        for inset in [KEYBOARD, 0.] {
            let list = draw(cx, (window, &view), |this| this.inset = inset);
            let after = gap(&list, row);
            assert!((after - before).abs() < 0.5, "{before} then {after}");
        }
    }

    #[gpui::test]
    fn a_reader_near_the_bottom_keeps_its_place_through_the_keyboard(cx: &mut TestAppContext) {
        let (window, view) = open(cx);
        let list = draw(cx, (window, &view), |this| {
            this.list.scroll_to(ListOffset {
                item_ix: 23,
                offset_in_item: px(0.),
            });
        });
        assert!(!list.is_following_tail());
        let row = 30;
        let before = gap(&list, row);
        assert!(before.is_finite() && before > 0.);
        for inset in [KEYBOARD, 0.] {
            let list = draw(cx, (window, &view), |this| this.inset = inset);
            let after = gap(&list, row);
            assert!(!list.is_following_tail());
            assert!((after - before).abs() < 0.5, "{before} then {after}");
        }
    }

    #[gpui::test]
    fn a_following_list_stays_pinned_to_the_bottom(cx: &mut TestAppContext) {
        let (window, view) = open(cx);
        let list = draw(cx, (window, &view), |this| this.inset = KEYBOARD);
        assert!(list.is_following_tail());
        assert_eq!(list.logical_scroll_top().item_ix, ROWS);
    }
}
