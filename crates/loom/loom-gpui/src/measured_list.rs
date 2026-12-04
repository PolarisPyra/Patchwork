//! A list of rows of any height whose scrollbar shows its real length.

// Rust guideline compliant 2026-11-29

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::base::ScrollbarHandle;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, FollowMode, ListAlignment, ListOffset, ListState,
    Pixels, Point, Size, Window, point, px, size,
};

/// Draws row `ix` of a [`MeasuredList`], as its list does.
pub type RenderRow = Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

/// A GPUI list that draws only the rows in reach, with every row's height on record so the
/// scrollbar shows the list's real length.
///
/// A list knows the height of a row only once it has drawn it, and counts the rest as nothing,
/// which leaves its scrollbar's thumb too long until every row has scrolled past. The list can
/// measure them all itself, but in one frame: three quarters of a second for a chat of 900 rows,
/// on opening it and on every frame of a resize. So the heights are kept here. The rows the list
/// draws report theirs, the others are laid out off screen a few milliseconds a frame until none
/// is left, and the kit's scrollbar reads this, as its handle, in place of the list.
#[derive(Clone)]
pub struct MeasuredList {
    state: ListState,
    heights: Rc<RefCell<Heights>>,
    /// Whether the list follows rows added at its end, as a log does.
    tail: bool,
}

impl std::fmt::Debug for MeasuredList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeasuredList")
            .field("rows", &self.state.item_count())
            .field("unmeasured", &self.heights.borrow().pending)
            .field("tail", &self.tail)
            .finish()
    }
}

impl MeasuredList {
    /// No rows, starting at the top, with rows laid out `overdraw` past the view.
    #[must_use]
    pub fn new(overdraw: Pixels) -> Self {
        Self {
            state: ListState::new(0, ListAlignment::Top, overdraw),
            heights: Rc::default(),
            tail: false,
        }
    }

    /// No rows, following rows added at the end, with rows laid out `overdraw` past the view.
    #[must_use]
    pub fn following_tail(overdraw: Pixels) -> Self {
        let state = ListState::new(0, ListAlignment::Top, overdraw);
        state.set_follow_mode(FollowMode::Tail);
        Self {
            state,
            heights: Rc::default(),
            tail: true,
        }
    }

    /// The list itself, for the element that draws it.
    #[must_use]
    pub fn state(&self) -> &ListState {
        &self.state
    }

    /// Follows new rows from the end of the list again.
    pub fn follow_tail(&self) {
        self.state.set_follow_mode(FollowMode::Tail);
    }

    /// Follows new rows again and scrolls to the end.
    pub fn jump_to_end(&self) {
        self.state.set_follow_mode(FollowMode::Tail);
        self.state.scroll_to_end();
    }

    /// Whether the list is scrolled up from its end.
    #[must_use]
    pub fn is_scrolled_up(&self) -> bool {
        let max = self.max_offset();
        // The list cannot say where its end is until it has drawn every row; the heights can.
        let at_end = self.state.is_scrolled_to_end().unwrap_or_else(|| {
            let top = self.state.logical_scroll_top();
            self.heights.borrow().above(top.item_ix) + top.offset_in_item >= max
        });
        is_scrolled_up(max, self.state.is_following_tail(), at_end)
    }

    /// Starts over with `count` rows: at the end if the list follows it, else at the top.
    pub fn reset(&self, count: usize) {
        self.state.reset(count);
        if self.tail {
            self.state.set_follow_mode(FollowMode::Tail);
        }
        self.heights.borrow_mut().splice(0..usize::MAX, count);
    }

    /// Puts `count` rows where `range` was.
    pub fn splice(&self, range: Range<usize>, count: usize) {
        self.state.splice(range.clone(), count);
        self.heights.borrow_mut().splice(range, count);
    }

    /// Measures every row again, as after a change of font or text size.
    pub fn remeasure(&self) {
        self.state.remeasure();
        self.heights.borrow_mut().stale(0..usize::MAX);
    }

    /// Measures the rows in `range` again.
    pub fn remeasure_items(&self, range: Range<usize>) {
        self.state.remeasure_items(range.clone());
        self.heights.borrow_mut().stale(range);
    }

    /// The row at the top of the view, and how far into it the list is scrolled.
    #[must_use]
    pub fn logical_scroll_top(&self) -> ListOffset {
        self.state.logical_scroll_top()
    }

    /// Scrolls so that `offset` is at the top of the view.
    pub fn scroll_to(&self, offset: ListOffset) {
        self.state.scroll_to(offset);
    }

    /// Scrolls by `delta`, down when positive.
    pub fn scroll_by(&self, delta: Pixels) {
        self.state.scroll_by(delta);
    }

    /// The list's view, as last laid out.
    #[must_use]
    pub fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.state.viewport_bounds()
    }

    /// Row `ix`, if it was laid out last frame.
    #[must_use]
    pub fn bounds_for_item(&self, ix: usize) -> Option<Bounds<Pixels>> {
        self.state.bounds_for_item(ix)
    }

    /// How far the list can scroll: its rows' whole height less the view's.
    fn max_offset(&self) -> Pixels {
        (self.heights.borrow().total() - self.state.viewport_bounds().size.height).max(px(0.))
    }

    /// Brings the rows' heights up to date, after the list has laid out its own for the frame.
    ///
    /// The rows the list drew report their heights. Of the rest, those not measured at `width`
    /// are drawn with `render` and laid out off screen until [`MEASURE_BUDGET`] is spent, and
    /// another frame is asked for while any are left. A frame whose width differs from the last
    /// measures nothing: a resize changes it every frame, and each would only undo the last.
    pub fn measure(
        &self,
        width: Pixels,
        render: &dyn Fn(usize, &mut Window, &mut App) -> AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.heights.borrow_mut().set_width(width) {
            window.request_animation_frame();
            return;
        }
        // The rows the list laid out run both ways from the one at the top of the view.
        let top = self.state.logical_scroll_top().item_ix;
        let count = self.state.item_count();
        let drawn = |ix: usize| {
            let bounds = self.state.bounds_for_item(ix)?;
            self.heights.borrow_mut().record(ix, bounds.size.height);
            Some(())
        };
        let _ = (top..count).try_for_each(drawn);
        let _ = (0..top).rev().try_for_each(drawn);
        let space = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
        let started = Instant::now();
        loop {
            // The book is not borrowed while a row draws: drawing one can reach back here.
            let Some(ix) = self.heights.borrow_mut().next_stale() else {
                return;
            };
            let height = render(ix, window, cx)
                .layout_as_root(space, window, cx)
                .height;
            self.heights.borrow_mut().record(ix, height);
            if started.elapsed() >= MEASURE_BUDGET {
                break;
            }
        }
        if self.heights.borrow().pending > 0 {
            window.request_animation_frame();
        }
    }

    /// An element that measures the rows each frame, to lay over the list as its sibling.
    ///
    /// It fills its parent, which must be the list's too and positioned (`relative`), so that it
    /// is as wide as the list; it draws nothing and takes no input. `render` draws row `ix` as
    /// the list does.
    pub fn measurer(&self, render: RenderRow) -> impl gpui::IntoElement + use<> {
        use gpui::Styled as _;
        let list = self.clone();
        gpui::canvas(
            move |bounds, window, cx| list.measure(bounds.size.width, &*render, window, cx),
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }
}

/// The kit's scrollbar reads the list's length and place from the rows' recorded heights,
/// and a drag of its thumb scrolls the list to the row at that height.
impl ScrollbarHandle for MeasuredList {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.state.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        let max = self.max_offset();
        let scrolled = if self.state.is_following_tail() {
            max
        } else {
            let top = self.state.logical_scroll_top();
            (self.heights.borrow().above(top.item_ix) + top.offset_in_item).min(max)
        };
        point(px(0.), -scrolled)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let scrolled = -offset.y;
        // At the bottom the list takes up following new output again.
        if scrolled >= self.max_offset() {
            self.state.scroll_to_end();
            return;
        }
        let (item_ix, offset_in_item) = self.heights.borrow().locate(scrolled.max(px(0.)));
        self.state.scroll_to(ListOffset {
            item_ix,
            offset_in_item,
        });
    }

    fn content_size(&self) -> Size<Pixels> {
        let view = self.state.viewport_bounds().size;
        size(view.width, view.height + self.max_offset())
    }

    fn start_drag(&self) {
        self.state.scrollbar_drag_started();
    }

    fn end_drag(&self) {
        self.state.scrollbar_drag_ended();
    }
}

/// How long one frame spends laying out rows out of sight for their heights.
const MEASURE_BUDGET: Duration = Duration::from_millis(5);

/// What a row counts for until it has been measured, when no other row has been either.
const UNMEASURED_ROW: Pixels = px(96.);

/// Whether a list is scrolled up from its end: it can scroll, it does not follow new output, and
/// it is not at the bottom.
fn is_scrolled_up(max_offset_y: Pixels, following: bool, at_end: bool) -> bool {
    max_offset_y > px(0.) && !following && !at_end
}

/// One row's height in the book.
#[derive(Clone, Copy, Default)]
struct RowHeight {
    /// The height it last measured, at any width.
    height: Option<Pixels>,
    /// Whether that was at the book's width and of the row's present content.
    fresh: bool,
}

/// The height of every row of a list at one width.
///
/// A row whose height is out of date keeps counting for what it last measured, so the scrollbar
/// holds still through a resize and settles as the rows are measured again.
#[derive(Default)]
struct Heights {
    rows: Vec<RowHeight>,
    /// The width the fresh heights were measured at.
    width: Option<Pixels>,
    /// How many rows are not fresh.
    pending: usize,
    /// No row before this one is stale.
    cursor: usize,
    /// A Fenwick tree over the rows: each node sums the measured heights and counts the
    /// unmeasured rows of its span, so a height above a row is found without walking the rows.
    tree: Vec<Span>,
}

/// The measured heights and unmeasured rows of a run of rows.
#[derive(Clone, Copy, Default)]
struct Span {
    measured: f64,
    unmeasured: i64,
}

impl Span {
    fn of(row: RowHeight) -> Self {
        row.height.map_or(
            Self {
                measured: 0.,
                unmeasured: 1,
            },
            |h| Self {
                measured: f64::from(h.as_f32()),
                unmeasured: 0,
            },
        )
    }

    fn add(&mut self, other: Self) {
        self.measured += other.measured;
        self.unmeasured += other.unmeasured;
    }

    fn height(self, unmeasured: f64) -> f64 {
        self.measured + self.unmeasured as f64 * unmeasured
    }
}

fn lowest_bit(i: usize) -> usize {
    i & i.wrapping_neg()
}

impl Heights {
    /// Takes `width` as the rows' width. `true` if it changed, which makes every height stale.
    fn set_width(&mut self, width: Pixels) -> bool {
        if self.width == Some(width) {
            return false;
        }
        self.width = Some(width);
        self.stale(0..usize::MAX);
        true
    }

    /// Puts `count` unmeasured rows where `range` was.
    fn splice(&mut self, range: Range<usize>, count: usize) {
        let end = range.end.min(self.rows.len());
        let start = range.start.min(end);
        let removed_pending = self.rows[start..end].iter().filter(|r| !r.fresh).count();
        self.rows
            .splice(start..end, std::iter::repeat_n(RowHeight::default(), count));
        self.pending = self.pending - removed_pending + count;
        self.cursor = self.cursor.min(start);
        self.tree.truncate(start);
        for ix in start..self.rows.len() {
            self.push_node(Span::of(self.rows[ix]));
        }
    }

    /// Adds the node for the row after the last in the tree.
    fn push_node(&mut self, leaf: Span) {
        let i = self.tree.len() + 1;
        let first = i - lowest_bit(i);
        let mut node = leaf;
        let mut j = i - 1;
        while j > first {
            node.add(self.tree[j - 1]);
            j -= lowest_bit(j);
        }
        self.tree.push(node);
    }

    /// The measured heights and unmeasured rows of the first `ix` rows.
    fn prefix(&self, ix: usize) -> Span {
        let mut sum = Span::default();
        let mut i = ix.min(self.tree.len());
        while i > 0 {
            sum.add(self.tree[i - 1]);
            i -= lowest_bit(i);
        }
        sum
    }

    /// Marks the rows in `range` as needing to be measured again.
    fn stale(&mut self, range: Range<usize>) {
        let end = range.end.min(self.rows.len());
        let start = range.start.min(end);
        for row in &mut self.rows[start..end] {
            if row.fresh {
                row.fresh = false;
                self.pending += 1;
            }
        }
        self.cursor = self.cursor.min(start);
    }

    /// Takes `height` as row `ix`'s, measured at the book's width.
    fn record(&mut self, ix: usize, height: Pixels) {
        let Some(row) = self.rows.get_mut(ix) else {
            return;
        };
        if !row.fresh {
            row.fresh = true;
            self.pending -= 1;
        }
        let before = Span::of(*row);
        row.height = Some(height);
        let after = Span::of(*row);
        let delta = Span {
            measured: after.measured - before.measured,
            unmeasured: after.unmeasured - before.unmeasured,
        };
        let mut i = ix + 1;
        while i <= self.tree.len() {
            self.tree[i - 1].add(delta);
            i += lowest_bit(i);
        }
    }

    /// The first row that needs measuring, if any.
    fn next_stale(&mut self) -> Option<usize> {
        if self.pending == 0 {
            self.cursor = self.rows.len();
            return None;
        }
        let ix = self.cursor + self.rows[self.cursor..].iter().position(|r| !r.fresh)?;
        self.cursor = ix;
        Some(ix)
    }

    /// What a row never measured counts for: the mean of those that have been.
    fn unmeasured_height(&self) -> f64 {
        let all = self.prefix(self.rows.len());
        let known = self.rows.len() as i64 - all.unmeasured;
        if known <= 0 {
            f64::from(UNMEASURED_ROW.as_f32())
        } else {
            all.measured / known as f64
        }
    }

    /// The height of the rows before row `ix`.
    fn above(&self, ix: usize) -> Pixels {
        px(self.prefix(ix).height(self.unmeasured_height()) as f32)
    }

    /// The height of all the rows.
    fn total(&self) -> Pixels {
        self.above(self.rows.len())
    }

    /// The row `y` down from the top falls in, and how far into it.
    fn locate(&self, y: Pixels) -> (usize, Pixels) {
        let unmeasured = self.unmeasured_height();
        let y = f64::from(y.as_f32());
        let len = self.tree.len();
        let mut ix = 0;
        let mut top = 0.;
        let mut step = if len == 0 { 0 } else { 1 << len.ilog2() };
        while step > 0 {
            let next = ix + step;
            if next <= len {
                let height = self.tree[next - 1].height(unmeasured);
                if top + height <= y {
                    ix = next;
                    top += height;
                }
            }
            step >>= 1;
        }
        if ix >= len {
            (len, px(0.))
        } else {
            (ix, px((y - top) as f32))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Heights, MeasuredList, UNMEASURED_ROW, is_scrolled_up};
    use gpui::base::ScrollbarHandle as _;
    use gpui::{
        ListOffset, Pixels, TestAppContext, Window, canvas, div, list, point, prelude::*, px, size,
    };

    #[test]
    fn jump_shows_only_when_scrolled_up() {
        assert!(is_scrolled_up(px(120.), false, false));
        assert!(!is_scrolled_up(px(0.), false, false), "nothing to scroll");
        assert!(!is_scrolled_up(px(120.), true, false), "following the tail");
        assert!(!is_scrolled_up(px(120.), false, true), "at the end");
    }

    fn book(heights: &[f32]) -> Heights {
        let mut book = Heights::default();
        book.splice(0..0, heights.len());
        assert!(book.set_width(px(300.)));
        for (ix, h) in heights.iter().enumerate() {
            book.record(ix, px(*h));
        }
        book
    }

    #[test]
    fn rows_are_found_by_their_heights() {
        let book = book(&[10., 30., 20.]);
        assert_eq!(book.total(), px(60.));
        assert_eq!(book.above(2), px(40.));
        assert_eq!(book.locate(px(0.)), (0, px(0.)));
        assert_eq!(book.locate(px(25.)), (1, px(15.)));
        assert_eq!(book.locate(px(40.)), (2, px(0.)));
        assert_eq!(book.locate(px(60.)), (3, px(0.)), "past the last row");
    }

    #[test]
    fn an_unmeasured_row_counts_as_the_mean_of_the_measured() {
        let mut book = book(&[10., 30.]);
        book.splice(2..2, 2);
        assert_eq!(book.total(), px(80.));
        assert_eq!(book.pending, 2);
        assert_eq!(book.next_stale(), Some(2));
        book.record(2, px(50.));
        assert_eq!(book.next_stale(), Some(3));
        book.record(3, px(50.));
        assert_eq!(book.next_stale(), None);
        assert_eq!(book.total(), px(140.));
    }

    #[test]
    fn a_new_width_keeps_the_heights_until_they_are_measured_again() {
        let mut book = book(&[10., 30., 20.]);
        assert!(!book.set_width(px(300.)), "the same width changes nothing");
        assert_eq!(book.pending, 0);
        assert!(book.set_width(px(200.)));
        assert_eq!(book.pending, 3);
        assert_eq!(book.total(), px(60.), "the old heights stand in");
        assert_eq!(book.next_stale(), Some(0));
    }

    #[test]
    fn a_splice_drops_the_rows_it_replaces_and_a_stale_row_is_measured_again() {
        let mut book = book(&[10., 30., 20.]);
        book.splice(1..2, 0);
        assert_eq!(book.total(), px(30.));
        assert_eq!(book.pending, 0);
        book.stale(1..2);
        assert_eq!(book.next_stale(), Some(1));
        book.record(1, px(25.));
        assert_eq!((book.total(), book.pending), (px(35.), 0));
        book.splice(0..usize::MAX, 1);
        assert_eq!((book.rows.len(), book.pending), (1, 1));
    }

    #[test]
    fn splice_counts_only_removed_stale_rows_and_new_rows() {
        let mut book = book(&[10., 20., 30., 40., 50.]);
        book.stale(1..4);
        book.splice(2..5, 2);
        assert_eq!(book.pending, 3);
        assert_eq!(book.next_stale(), Some(1));
        book.record(1, px(20.));
        book.record(2, px(30.));
        book.record(3, px(40.));
        assert_eq!(book.pending, 0);
        assert_eq!(book.next_stale(), None);
    }

    /// Rows of 50px each in a 200px view, measured as a view measures its own.
    struct Rows(MeasuredList);

    fn row(_: usize, _: &mut Window, _: &mut gpui::App) -> gpui::AnyElement {
        div().h(px(50.)).w_full().into_any_element()
    }

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let rows = self.0.clone();
            div()
                .size_full()
                .child(list(self.0.state().clone(), row).size_full())
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            rows.measure(bounds.size.width, &row, window, cx);
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
        }
    }

    /// The scrollbar's length is the rows' whole height, though the list drew only the rows in
    /// reach: 100 rows of 50px in a 200px view are 5000px, and scroll 4800px.
    #[gpui::test]
    fn the_scrollbar_has_every_row_measured(cx: &mut TestAppContext) {
        let rows = MeasuredList::following_tail(px(800.));
        rows.reset(100);
        let (_, cx) = cx.add_window_view(|_, _| Rows(rows.clone()));
        cx.simulate_resize(size(px(300.), px(200.)));
        // The test window draws a frame only when told to: one takes the width, the next
        // measures.
        let frames = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
        };
        frames(cx);
        assert_eq!(rows.heights.borrow().pending, 0);
        assert_eq!(rows.content_size().height, px(5000.));
        assert!(
            rows.state().max_offset_for_scrollbar().y < px(4800.),
            "the list alone knows only the rows it drew"
        );
        // Following the end, the thumb is at the bottom.
        assert_eq!(rows.offset(), point(px(0.), px(-4800.)));

        // Rows that arrive while the view is elsewhere are measured too.
        rows.scroll_to(ListOffset {
            item_ix: 10,
            offset_in_item: px(5.),
        });
        rows.splice(100..100, 10);
        frames(cx);
        assert_eq!(rows.content_size().height, px(5500.));
        assert_eq!(rows.offset(), point(px(0.), px(-505.)));

        // A drag of the thumb scrolls to the row at that height, and to the end at the bottom.
        rows.set_offset(point(px(0.), px(-1020.)));
        let top = rows.logical_scroll_top();
        assert_eq!((top.item_ix, top.offset_in_item), (20, px(20.)));
        rows.set_offset(point(px(0.), px(-5300.)));
        frames(cx);
        assert_eq!(rows.offset(), point(px(0.), px(-5300.)));
        assert!(!rows.is_scrolled_up());
    }

    /// A list that does not follow its end starts at the top, with its whole length known, and
    /// stays there when it starts over.
    #[gpui::test]
    fn a_list_from_the_top_knows_its_length_too(cx: &mut TestAppContext) {
        let rows = MeasuredList::new(px(200.));
        rows.splice(0..0, 100);
        let (_, cx) = cx.add_window_view(|_, _| Rows(rows.clone()));
        cx.simulate_resize(size(px(300.), px(200.)));
        for _ in 0..3 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        assert_eq!(rows.content_size().height, px(5000.));
        assert_eq!(rows.offset(), point(px(0.), px(0.)));
        assert!(
            rows.state().max_offset_for_scrollbar().y < px(4800.),
            "the list alone knows only the rows it drew"
        );
        rows.set_offset(point(px(0.), px(-2510.)));
        let top = rows.logical_scroll_top();
        assert_eq!((top.item_ix, top.offset_in_item), (50, px(10.)));
        rows.reset(40);
        assert_eq!(rows.logical_scroll_top().item_ix, 0);
    }
    #[test]
    fn the_tree_agrees_with_walking_the_rows() {
        let mut book = Heights::default();
        let mut seed = 7_u64;
        let mut next = |bound: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % bound.max(1)
        };
        for _ in 0..400 {
            let len = book.rows.len();
            match next(3) {
                0 => {
                    let start = next(len + 1);
                    let end = start + next(len - start + 1);
                    book.splice(start..end, next(6));
                }
                _ if len > 0 => book.record(next(len), px(next(90) as f32)),
                _ => book.splice(0..0, 3),
            }
            let known: Vec<f32> = book
                .rows
                .iter()
                .filter_map(|r| r.height)
                .map(Pixels::as_f32)
                .collect();
            let mean = if known.is_empty() {
                UNMEASURED_ROW.as_f32()
            } else {
                known.iter().sum::<f32>() / known.len() as f32
            };
            let heights: Vec<f32> = book
                .rows
                .iter()
                .map(|r| r.height.map_or(mean, Pixels::as_f32))
                .collect();
            let ix = next(heights.len() + 1);
            let above: f32 = heights[..ix].iter().sum();
            assert!((book.above(ix).as_f32() - above).abs() < 0.01);
            let y = next(above as usize + 1) as f32;
            let mut top = 0.;
            let mut want = (heights.len(), 0.);
            for (row, h) in heights.iter().enumerate() {
                if y < top + h {
                    want = (row, y - top);
                    break;
                }
                top += h;
            }
            let (row, into) = book.locate(px(y));
            assert_eq!(row, want.0);
            assert!((into.as_f32() - want.1).abs() < 0.01);
        }
    }
}
