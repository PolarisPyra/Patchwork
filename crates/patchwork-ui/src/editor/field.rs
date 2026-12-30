//! The text field itself: its text, its selection, and where each offset is drawn.

use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    Bounds, EventEmitter, FocusHandle, Hsla, KeyBinding, Pixels, Point, ScrollHandle, SharedString,
    Task, Window, WrappedLine, actions, point, prelude::*, px,
};
use unicode_segmentation::UnicodeSegmentation;

use super::element::ShapeCache;
use super::history::History;
use super::markdown;
use super::mouse::Grain;
use crate::text::{selection::Owner, selection::claim, selection::owner, selection::to_primary};

/// Cached Markdown and chip styling for [`TextArea::content`], plus the drawn-text styles and
/// hidden-byte places derived from it.
#[derive(Debug, Default)]
pub(crate) struct Styled {
    pub(crate) text: String,
    pub(crate) markdown: bool,
    pub(crate) chips: bool,
    pub(crate) valid: bool,
    pub(crate) rev: u64,
    pub(crate) styles: Rc<[u8]>,
    pub(crate) places: Rc<[(usize, usize)]>,
    pub(crate) shown_styles: Rc<[u8]>,
}

actions!(
    text_area,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        Paste,
        PastePlain,
        Cut,
        Copy,
        Newline,
        Submit,
        CtrlSubmit,
        Tab,
        Undo,
        Redo,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        SelectHome,
        SelectEnd,
        Top,
        Bottom,
        SelectTop,
        SelectBottom,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
    ]
);

/// The keys the field answers to.
#[must_use]
pub fn bindings() -> Vec<KeyBinding> {
    let context = Some("TextArea");
    vec![
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new("ctrl-a", SelectAll, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("ctrl-v", Paste, context),
        KeyBinding::new("ctrl-shift-v", PastePlain, context),
        KeyBinding::new("ctrl-shift-z", Redo, context),
        KeyBinding::new("ctrl-x", Cut, context),
        KeyBinding::new("ctrl-c", Copy, context),
        KeyBinding::new("shift-enter", Newline, context),
        KeyBinding::new("enter", Submit, context),
        KeyBinding::new("ctrl-enter", CtrlSubmit, context),
        KeyBinding::new("tab", Tab, context),
        KeyBinding::new("ctrl-z", Undo, context),
        KeyBinding::new("ctrl-y", Redo, context),
        KeyBinding::new("ctrl-left", WordLeft, context),
        KeyBinding::new("ctrl-right", WordRight, context),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, context),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, context),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, context),
        KeyBinding::new("ctrl-delete", DeleteWordRight, context),
        KeyBinding::new("shift-home", SelectHome, context),
        KeyBinding::new("shift-end", SelectEnd, context),
        KeyBinding::new("ctrl-home", Top, context),
        KeyBinding::new("ctrl-end", Bottom, context),
        KeyBinding::new("ctrl-shift-home", SelectTop, context),
        KeyBinding::new("ctrl-shift-end", SelectBottom, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("shift-pageup", SelectPageUp, context),
        KeyBinding::new("shift-pagedown", SelectPageDown, context),
    ]
}

/// Enter was pressed: the owner sends the text.
#[derive(Debug)]
pub struct Submitted;

/// The text changed, by typing or by a button.
#[derive(Debug)]
pub struct Changed;

/// Up (-1) or Down (1) in a one-line field, which has no lines to move between: its owner moves a
/// list's highlight instead.
#[derive(Debug)]
pub struct Arrow(pub isize);

/// Up on the first row (-1) or Down on the last (1) of a field with lines, after the caret has
/// moved to the start or the end: its owner may bring back an earlier message.
#[derive(Debug)]
pub struct Edge(pub isize);

/// Tab while a menu has the keys: its owner picks the highlighted entry.
#[derive(Debug)]
pub struct Tabbed;

/// One `\n`-separated line as last drawn: where it starts in the text, its byte length, its
/// wrapped layout, and its top relative to the field.
#[derive(Debug)]
pub(crate) struct DrawnLine {
    pub(crate) start: usize,
    pub(crate) len: usize,
    pub(crate) layout: Rc<WrappedLine>,
    pub(crate) top: Pixels,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate piece of view state"
)]
#[derive(Debug)]
pub struct TextArea {
    pub(crate) focus: FocusHandle,
    pub content: String,
    pub placeholder: SharedString,
    pub(crate) label: SharedString,
    pub(crate) selected: Range<usize>,
    pub(crate) reversed: bool,
    pub(crate) marked: Option<Range<usize>>,
    pub(crate) lines: Rc<Vec<DrawnLine>>,
    pub(crate) bounds: Option<Bounds<Pixels>>,
    pub(crate) line_height: Pixels,
    pub(crate) selecting: bool,
    /// What a drag selects by, and what the press that began it selected.
    pub(crate) grain: Grain,
    pub(crate) anchor: Range<usize>,
    /// Where a press on the selection landed: a drag from it moves the selected text.
    pub(crate) moving: Option<usize>,
    /// Where the moved text would go, while it is dragged.
    pub(crate) drop_at: Option<usize>,
    /// Where the pointer last was in a drag, and the timer that scrolls while it is outside.
    pub(crate) pointer: Option<Point<Pixels>>,
    pub(crate) scrolling: Option<Task<()>>,
    /// The colors its owner draws it in. Each one left unset is the theme's, read as it is
    /// drawn, so the field follows the theme when it changes: the text color, `text_subtle`, and
    /// the accent at 30%.
    pub text_color: Option<Hsla>,
    pub placeholder_color: Option<Hsla>,
    pub selection_color: Option<Hsla>,
    /// One line, as a search field: Enter submits, and Up and Down are the owner's.
    pub single_line: bool,
    /// Enter starts a new line and Ctrl+Enter submits, as the commit message box does.
    pub enter_newline: bool,
    /// Drawn as dots, as a secret is, rather than as what was typed.
    pub masked: bool,
    /// Markdown is styled as it is typed, with its marks dimmed.
    pub markdown: bool,
    /// `/goal`, `$skill`, `&agent`, `@path` and the chats named with `#` are drawn as chips.
    pub chips: bool,
    /// A form field, as [`TextArea::input`] and [`TextArea::textarea`] build: drawn in the form
    /// colors, reporting [`InputEvent`](super::InputEvent)s and passing Enter on when it starts no line.
    pub form: bool,
    /// The rows a field with lines shows at the least and at the most, set by `auto_grow`.
    pub(crate) rows: (usize, usize),
    /// A menu above the field has Up, Down and Tab, which go to the owner as [`Arrow`] and
    /// [`Tabbed`].
    pub menu_keys: bool,
    /// The box the field scrolls in, when its owner tracks one: it follows the caret.
    pub scroll: ScrollHandle,
    /// The caret and text length the box last followed, so it moves only when they change.
    pub(crate) revealed: (usize, usize),
    /// How far a single-line field's text is scrolled left, so the caret stays in view.
    pub(crate) scroll_x: Pixels,
    /// What Undo and Redo step through.
    pub(crate) history: History,
    /// Whether the caret shows, and the timer that blinks it.
    pub(crate) blink: crate::editor::blink::Blink,
    /// The text last styled as Markdown, its styles and its places (see `TextArea::places`), so a
    /// frame that changes nothing parses nothing.
    pub(crate) styled: std::cell::RefCell<Styled>,
    /// Cached shaped lines reused between layout measurement, prepaint, idle repaints, and
    /// unchanged lines across edits.
    pub(crate) shape_cache: std::cell::RefCell<ShapeCache>,
    /// The chats named in the text, each as `# Title`, drawn as chips.
    pub(crate) mentions: Vec<String>,
    /// Incremented on every non-blink state change so observers can ignore pure caret-blink ticks.
    state_rev: u64,
    /// Incremented whenever `content` is mutated so observers can detect text edits cheaply.
    content_rev: u64,
}

/// What a masked field draws for each character.
const DOT: char = '•';

impl EventEmitter<Submitted> for TextArea {}
impl EventEmitter<Changed> for TextArea {}
impl EventEmitter<Arrow> for TextArea {}
impl EventEmitter<Tabbed> for TextArea {}
impl EventEmitter<Edge> for TextArea {}

impl TextArea {
    pub fn new(
        placeholder: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Another selection made after this one takes its place: only the caret is left.
        cx.observe_global::<Owner>(|this, cx| {
            if !this.selected.is_empty() && owner(cx) != Owner::Field(cx.entity_id()) {
                let at = this.cursor();
                this.selected = at..at;
                this.reversed = false;
                this.notify(cx);
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.into(),
            label: label.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            lines: Rc::new(Vec::new()),
            bounds: None,
            line_height: px(20.),
            selecting: false,
            grain: Grain::default(),
            anchor: 0..0,
            moving: None,
            drop_at: None,
            pointer: None,
            scrolling: None,
            text_color: None,
            placeholder_color: None,
            selection_color: None,
            single_line: false,
            enter_newline: false,
            masked: false,
            markdown: false,
            chips: false,
            menu_keys: false,
            form: false,
            rows: (1, 1),
            scroll: ScrollHandle::new(),
            revealed: (0, 0),
            scroll_x: px(0.),
            history: History::default(),
            blink: crate::editor::blink::Blink::default(),
            styled: std::cell::RefCell::new(Styled::default()),
            shape_cache: std::cell::RefCell::new(ShapeCache::default()),
            mentions: Vec::new(),
            state_rev: 0,
            content_rev: 0,
        }
    }

    /// Monotonic revision bumped on every non-blink state change (edits, selection, focus/window
    /// activation, formatting). Pure caret-blink visibility toggles do not advance it.
    #[must_use]
    pub fn state_rev(&self) -> u64 {
        self.state_rev
    }

    /// Monotonic revision bumped whenever the field's text content changes.
    #[must_use]
    pub fn content_rev(&self) -> u64 {
        self.content_rev
    }

    pub(crate) fn bump_content(&mut self) {
        self.content_rev = self.content_rev.wrapping_add(1);
    }

    pub(crate) fn notify(&mut self, cx: &mut Context<Self>) {
        self.state_rev = self.state_rev.wrapping_add(1);
        cx.notify();
    }

    /// The text as drawn: the content borrowed directly when no masking or hidden-byte expansion
    /// is active, or an owned string otherwise.
    pub(crate) fn shown_cow(&self) -> Cow<'_, str> {
        if self.masked {
            return Cow::Owned(self.content.chars().map(|_| DOT).collect());
        }
        let places = self.places();
        if places.is_empty() {
            return Cow::Borrowed(&self.content);
        }
        let mut shown = String::with_capacity(self.content.len() + places.len() * 4);
        let mut at = 0;
        for &(pos, len) in places.iter() {
            shown.push_str(&self.content[at..pos]);
            if len > 0 {
                shown.push_str(markdown::PAD);
            }
            at = pos + 1;
        }
        shown.push_str(&self.content[at..]);
        Cow::Owned(shown)
    }

    /// Where content offset `offset` falls in the drawn text.
    pub(crate) fn shown_offset(&self, offset: usize) -> usize {
        if self.masked {
            return self.content[..offset].chars().count() * DOT.len_utf8();
        }
        let mut shown = offset;
        for &(_, len) in self.places().iter().take_while(|(pos, _)| *pos < offset) {
            shown = shown + len - 1;
        }
        shown
    }

    /// The content offset of drawn offset `shown`.
    fn content_offset(&self, shown: usize) -> usize {
        if self.masked {
            return self
                .content
                .char_indices()
                .nth(shown / DOT.len_utf8())
                .map_or(self.content.len(), |(i, _)| i);
        }
        // Content and drawn offsets after the last place passed.
        let (mut content, mut drawn) = (0, 0);
        for &(pos, len) in self.places().iter() {
            let start = drawn + (pos - content);
            if shown < start || (shown == start && len > 0) {
                break;
            }
            // Inside a file's icon: before or after its `@`, whichever is nearer.
            if shown < start + len {
                return if shown - start < len / 2 {
                    pos
                } else {
                    pos + 1
                };
            }
            content = pos + 1;
            drawn = start + len;
        }
        (content + (shown - drawn)).min(self.content.len())
    }

    pub fn clear(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.record(&(0..self.content.len()), "");
        self.content.clear();
        self.bump_content();
        Self::changed(cx);
        self.selected = 0..0;
        self.reversed = false;
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        self.notify(cx);
    }

    /// Replaces the text, with the cursor at its end.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.forget_history();
        self.content = text.to_string();
        self.bump_content();
        self.selected = text.len()..text.len();
        self.reversed = false;
        self.marked = None;
        self.notify(cx);
    }

    /// Wraps the selection in `before` and `after`, keeping it selected, as the format bar does.
    pub fn surround(&mut self, before: &str, after: &str, window: &Window, cx: &mut Context<Self>) {
        let range = self.selected.clone();
        self.record(&range, before);
        self.content.insert_str(range.end, after);
        self.content.insert_str(range.start, before);
        self.bump_content();
        // Its range was measured before the text moved.
        self.marked = None;
        Self::changed(cx);
        self.selected = range.start + before.len()..range.end + before.len();
        self.reversed = false;
        window.notify_text_input_changed(&self.focus);
        self.notify(cx);
    }

    /// Starts each line the selection touches, or the cursor's line, with `prefix`, as the list
    /// buttons do; when they all start with it already, it comes off them instead. One undo step.
    pub fn prefix_line(&mut self, prefix: &str, window: &Window, cx: &mut Context<Self>) {
        let (from, to) = (self.selected.start, self.selected.end);
        let start = self.content[..from].rfind('\n').map_or(0, |i| i + 1);
        // A selection that ends at the start of a line leaves that line out.
        let last = if to > from && self.content[..to].ends_with('\n') {
            to - 1
        } else {
            to
        };
        let end = self.content[last..]
            .find('\n')
            .map_or(self.content.len(), |i| last + i);
        let block = &self.content[start..end];
        let old_len = block.len();
        let remove = block.split('\n').all(|line| line.starts_with(prefix));
        let lines: Vec<String> = block
            .split('\n')
            .map(|line| match line.strip_prefix(prefix) {
                Some(rest) if remove => rest.to_string(),
                _ if remove => line.to_string(),
                Some(_) => line.to_string(),
                None => format!("{prefix}{line}"),
            })
            .collect();
        let text = lines.join("\n");
        let range = start..end;
        self.record(&range, &text);
        self.content.replace_range(range, &text);
        self.bump_content();
        // Its range was measured before the text moved.
        self.marked = None;
        Self::changed(cx);
        self.selected = if from == to {
            // One line: the caret keeps its place in the line's text.
            let at = if remove {
                from.saturating_sub(prefix.len()).max(start)
            } else {
                from + text.len() - old_len
            };
            at..at
        } else {
            start..start + text.len()
        };
        self.reversed = false;
        window.notify_text_input_changed(&self.focus);
        self.notify(cx);
    }

    /// Where the caret is, unless text is selected.
    #[must_use]
    pub fn caret(&self) -> Option<usize> {
        self.selected.is_empty().then_some(self.selected.end)
    }

    /// Replaces `range` of the text with `text`, leaving the cursor after it.
    pub fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.record(&range, text);
        self.content.replace_range(range.clone(), text);
        self.bump_content();
        Self::changed(cx);
        let end = range.start + text.len();
        self.selected = end..end;
        self.reversed = false;
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        self.notify(cx);
    }

    pub(crate) fn cursor(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    pub fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.history.typing_at = None;
        self.selected = offset..offset;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        self.notify(cx);
    }

    pub(crate) fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        window.notify_text_selection_changed(&self.focus);
        self.notify(cx);
    }

    /// Selects to `offset` as the user asked, which makes this the latest selection.
    pub(crate) fn select_by_user(
        &mut self,
        offset: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(offset, window, cx);
        self.settle(cx);
    }

    /// Makes a selection the user made the latest, and the primary selection unless it is a
    /// secret.
    pub(crate) fn settle(&self, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        claim(Owner::Field(cx.entity_id()), cx);
        if !self.masked {
            to_primary(&self.content[self.selected.clone()], cx);
        }
    }

    /// The word around `offset`, or the run of blanks or of punctuation it is in.
    pub(crate) fn word_at(&self, offset: usize) -> Range<usize> {
        crate::text::selection::word_at(&self.content, offset)
    }

    /// The line `offset` is on, without its line end.
    pub(crate) fn line_at(&self, offset: usize) -> Range<usize> {
        let offset = offset.min(self.content.len());
        let start = self.content[..offset].rfind('\n').map_or(0, |i| i + 1);
        let end = self.content[offset..]
            .find('\n')
            .map_or(self.content.len(), |i| offset + i);
        start..end
    }

    pub(crate) fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(i, _)| (i < offset).then_some(i))
            .unwrap_or(0)
    }

    pub(crate) fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > offset).then_some(i))
            .unwrap_or(self.content.len())
    }

    /// Where `offset` was drawn, relative to the field.
    pub(crate) fn position_for(&self, offset: usize) -> Option<Point<Pixels>> {
        let offset = self.shown_offset(offset);
        let line = self.lines.iter().rev().find(|line| line.start <= offset)?;
        let at = line
            .layout
            .position_for_index(offset - line.start, self.line_height)?;
        Some(point(at.x, at.y + line.top))
    }

    /// The text offset nearest `position` in the window, if it is over the text.
    #[must_use]
    pub fn offset_in_window(&self, position: Point<Pixels>) -> Option<usize> {
        let bounds = self.bounds?;
        bounds
            .contains(&position)
            .then(|| self.offset_for(position - bounds.origin))
    }

    /// The text offset nearest `position`, relative to the field.
    pub(crate) fn offset_for(&self, position: Point<Pixels>) -> usize {
        let Some(line) = self
            .lines
            .iter()
            .rev()
            .find(|line| line.top <= position.y)
            .or(self.lines.first())
        else {
            return 0;
        };
        let local = point(position.x, position.y - line.top);
        let index = match line
            .layout
            .closest_index_for_position(local, self.line_height)
        {
            Ok(i) | Err(i) => i,
        };
        self.content_offset(line.start + index)
            .min(self.content.len())
    }
}

#[derive(Default)]
pub struct EditorDraft {
    content: String,
    selected: Range<usize>,
    reversed: bool,
    history: History,
    offset: Point<Pixels>,
}

impl EditorDraft {
    #[must_use]
    pub fn from_text(content: String) -> Self {
        let len = content.len();
        Self {
            content,
            selected: len..len,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.content
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }
}

impl TextArea {
    #[must_use]
    pub fn swap_draft(&mut self, next: EditorDraft, cx: &mut Context<Self>) -> EditorDraft {
        let mut previous = EditorDraft {
            content: std::mem::replace(&mut self.content, next.content),
            selected: std::mem::replace(&mut self.selected, next.selected),
            reversed: std::mem::replace(&mut self.reversed, next.reversed),
            history: std::mem::replace(&mut self.history, next.history),
            offset: self.scroll.offset(),
        };
        previous.history.typing_at = None;
        self.scroll.set_offset(next.offset);
        self.revealed = (self.cursor(), self.content.len());
        self.marked = None;
        self.selecting = false;
        self.moving = None;
        self.drop_at = None;
        self.scrolling = None;
        self.pointer = None;
        self.lines = Rc::new(Vec::new());
        self.shape_cache.borrow_mut().clear();
        self.bump_content();
        self.notify(cx);
        previous
    }
}

impl std::fmt::Debug for EditorDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorDraft")
            .field("bytes", &self.content.len())
            .finish_non_exhaustive()
    }
}
