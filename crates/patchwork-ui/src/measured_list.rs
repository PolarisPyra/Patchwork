//! A list of rows of any height whose scrollbar shows its real length.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Global, ListAlignment, ListOffset, ListState, Pixels,
    Point, Size, Window, point, px, size,
};
use quilt_seam::ScrollbarHandle;

/// Where the scrollbar last showed the list: its offset, and how far the list could scroll.
type Shown = (Point<Pixels>, Pixels);

/// When the window began to draw the present frame.
struct FrameBegan(Instant);

impl Global for FrameBegan {}

/// Notes that a window begins to draw a frame, so that rows are measured only in what is left of
/// it. The window's root view calls this first thing as it renders.
pub fn frame_began(cx: &mut App) {
    cx.set_global(FrameBegan(Instant::now()));
}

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
/// is left, and Quilt's scrollbar reads this, as its handle, in place of the list.
#[derive(Clone)]
pub struct MeasuredList {
    state: ListState,
    heights: Rc<RefCell<Heights>>,
    moved: Rc<Cell<bool>>,
    shown: Rc<Cell<Option<Shown>>>,
    held: Rc<Cell<bool>>,
    /// Whether the last frame had no time left to measure rows in.
    waited: Rc<Cell<bool>>,
}

impl std::fmt::Debug for MeasuredList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeasuredList")
            .field("rows", &self.state.item_count())
            .field("unmeasured", &self.heights.borrow().pending)
            .field("moved", &self.moved.get())
            .field("shown", &self.shown.get())
            .field("held", &self.held.get())
            .field("waited", &self.waited.get())
            .finish()
    }
}

impl MeasuredList {
    /// No rows, starting at the top, with rows laid out `overdraw` past the view.
    #[must_use]
    pub fn new(overdraw: Pixels) -> Self {
        let state = ListState::new(0, ListAlignment::Top, overdraw);
        let moved = Rc::new(Cell::new(false));
        state.set_scroll_handler({
            let moved = Rc::clone(&moved);
            move |_, _, _| moved.set(true)
        });
        Self {
            state,
            heights: Rc::default(),
            moved,
            shown: Rc::default(),
            held: Rc::default(),
            waited: Rc::default(),
        }
    }

    /// The list itself, for the element that draws it.
    #[must_use]
    pub fn state(&self) -> &ListState {
        &self.state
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

    /// Scrolls so that `offset` is at the top of the view.
    pub fn scroll_to(&self, offset: ListOffset) {
        self.moved.set(true);
        self.state.scroll_to(offset);
    }

    /// How far the list can scroll: its rows' whole height less the view's.
    fn max_offset(&self) -> Pixels {
        (self.heights.borrow().total() - self.state.viewport_bounds().size.height).max(px(0.))
    }

    /// Brings the rows' heights up to date, after the list has laid out its own for the frame.
    ///
    /// The rows the list drew report their heights. Of the rest, those not measured at `width`
    /// are drawn with `render` and laid out off screen until the frame is [`FRAME_SHARE`] old or
    /// [`MEASURE_ROWS`] are, and another frame is asked for while any are left. A frame that took
    /// longer than that to draw measures none, and the next one at least one, so a busy list still
    /// gets there. A frame whose width differs from the last measures nothing: a resize changes it
    /// every frame, and each would only undo the last.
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
        let began = cx
            .try_global::<FrameBegan>()
            .map_or_else(Instant::now, |frame| frame.0);
        let spent = || began.elapsed() >= FRAME_SHARE;
        if self.heights.borrow().pending > 0 && spent() && !self.waited.replace(true) {
            window.request_animation_frame();
            return;
        }
        self.waited.set(false);
        for _ in 0..MEASURE_ROWS {
            // The book is not borrowed while a row draws: drawing one can reach back here.
            let Some(ix) = self.heights.borrow_mut().next_stale() else {
                return;
            };
            let height = render(ix, window, cx)
                .layout_as_root(space, window, cx)
                .height;
            self.heights.borrow_mut().record(ix, height);
            if spent() {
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

/// Quilt's scrollbar reads the list's length and place from the rows' recorded heights,
/// and a drag of its thumb scrolls the list to the row at that height.
impl ScrollbarHandle for MeasuredList {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.state.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        let max = self.max_offset();
        let top = self.state.logical_scroll_top();
        let scrolled = (self.heights.borrow().above(top.item_ix) + top.offset_in_item).min(max);
        let offset = point(px(0.), -scrolled);
        let moved = self.moved.replace(false);
        let held = !moved && !self.state.is_scrollbar_dragging();
        self.held.set(held);
        if held {
            return self
                .shown
                .get()
                .map_or_else(Point::default, |(shown, _)| shown);
        }
        self.shown.set(Some((offset, max)));
        offset
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.moved.set(true);
        let scrolled = -offset.y;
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
        let max = match self.shown.get() {
            None if self.held.get() => px(0.),
            _ => self.max_offset(),
        };
        size(view.width, view.height + max)
    }

    fn start_drag(&self) {
        self.state.scrollbar_drag_started();
    }

    fn end_drag(&self) {
        self.state.scrollbar_drag_ended();
    }
}

/// How old a frame may be and still lay out another row out of sight for its height. The rest of
/// the 8.3 ms a 120 Hz frame has is for that row, for painting, and for sending the frame out.
const FRAME_SHARE: Duration = Duration::from_millis(5);

/// The most rows out of sight one frame lays out for their heights. Their elements share the
/// frame's layout with the rows drawn, and the window keeps room for as many as its busiest frame
/// held, so a fast machine filling the time budget would leave the window holding megabytes
/// of layout it never draws. Eight rows take about as long as a frame can spare on a slow one.
const MEASURE_ROWS: usize = 8;

/// What a row counts for until it has been measured, when no other row has been either.
const UNMEASURED_ROW: Pixels = px(96.);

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
