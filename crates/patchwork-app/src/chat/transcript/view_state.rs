//! What a transcript keeps while it shows: its scroll, the rows it was cut into, and what is open.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::time::Instant;

use gpui::{App, Entity, FollowMode, ListAlignment, ListState, Pixels, RetainAllImageCache, px};
use lru::LruCache;

use crate::chat::transcript::drag_scroll::DragScroll;
use crate::chat::transcript::message_list::{Pieces, Row};
use crate::chat::transcript::reply::checks::ChecksState;
use crate::chat::transcript::turn_rail::RailState;
use crate::chat::transcript::user_message::UserState;

/// One chat's transcript as drawn: scroll, layout, and the folds and cards opened.
///
/// The workspace holds the open chat's; each pane out of focus holds its own chat's, and the two
/// trade places when the focus moves between panes.
pub struct TranscriptView {
    /// The transcript, drawn a screenful at a time.
    pub list: ListState,
    /// Whether the list was drawn since it took its chat. Until then it lays out only the rows
    /// in view, and those past them wait for the next frame.
    pub(crate) drawn: Rc<Cell<bool>>,
    /// The chat the list last held, and the items it was cut into.
    pub rows: (Option<String>, Vec<Row>),
    /// The pieces each shown message was last cut into, so a frame cuts only what changed.
    pub pieces: Vec<Pieces>,
    /// Where each shown message is in the chat's messages, as of the last sync.
    pub(crate) shown: Vec<usize>,
    /// Replies seen streaming, whose steps start open once they settle.
    pub streamed: HashSet<String>,
    pub(crate) seen_messages: HashSet<String>,
    pub(crate) entered_messages: HashMap<String, Instant>,
    pub(crate) primed: bool,
    pub(crate) expect_new_chat: Option<String>,
    pub(crate) jump_anim: Cell<(bool, u64)>,
    /// Replies whose folded steps are open, and steps whose details are.
    pub open_folds: HashSet<String>,
    pub open_steps: HashSet<String>,
    /// The whole outputs of open steps whose calls the chat holds only part of, by call id.
    pub(crate) whole_outputs: HashMap<String, String>,
    pub open_work: HashSet<String>,
    pub work_toggles: u64,
    /// The reply last drawn as it was read aloud, whose rows are measured again when that ends.
    #[cfg(feature = "voice")]
    pub(crate) spoken: Option<String>,
    /// Runs of subagents listed open, by their first call.
    pub open_agents: HashSet<String>,
    /// Review cards turned from how they first show, by reply.
    pub open_reviews: HashSet<String>,
    pub rail: RailState,
    pub user: UserState,
    pub checks: ChecksState,
    pub(crate) kept: LruCache<String, Kept>,
    /// Scrolls the list while a selection is dragged past its edges.
    pub(crate) drag_scroll: DragScroll,
    /// The pictures this chat's rows decoded, freed with it when another chat takes the list.
    pub(crate) images: Entity<RetainAllImageCache>,
}

pub(crate) struct Kept {
    list: ListState,
    drawn: Rc<Cell<bool>>,
    rows: Vec<Row>,
    pieces: Vec<Pieces>,
    open_folds: HashSet<String>,
    open_steps: HashSet<String>,
    whole_outputs: HashMap<String, String>,
    open_work: HashSet<String>,
    open_agents: HashSet<String>,
    open_reviews: HashSet<String>,
    user_expanded: HashSet<String>,
}

const KEPT: NonZeroUsize = NonZeroUsize::MIN.saturating_add(5);

impl TranscriptView {
    /// Nothing laid out, scrolled, or opened yet.
    pub fn new(cx: &mut App) -> Self {
        let (list, drawn) = following_end();
        Self {
            list,
            drawn,
            rows: (None, Vec::new()),
            pieces: Vec::new(),
            shown: Vec::new(),
            streamed: HashSet::new(),
            seen_messages: HashSet::new(),
            entered_messages: HashMap::new(),
            primed: false,
            expect_new_chat: None,
            jump_anim: Cell::new((false, 0)),
            open_folds: HashSet::new(),
            open_steps: HashSet::new(),
            whole_outputs: HashMap::new(),
            open_work: HashSet::new(),
            work_toggles: 0,
            #[cfg(feature = "voice")]
            spoken: None,
            open_agents: HashSet::new(),
            open_reviews: HashSet::new(),
            rail: RailState::new(cx),
            user: UserState::default(),
            checks: ChecksState::default(),
            kept: LruCache::new(KEPT),
            drag_scroll: DragScroll::default(),
            images: RetainAllImageCache::new(cx),
        }
    }

    pub(crate) fn resume(&mut self, id: &str) -> bool {
        if let Some(from) = self.rows.0.take()
            && from != id
        {
            let (list, drawn) = following_end();
            self.kept.put(
                from,
                Kept {
                    list: std::mem::replace(&mut self.list, list),
                    drawn: std::mem::replace(&mut self.drawn, drawn),
                    rows: std::mem::take(&mut self.rows.1),
                    pieces: std::mem::take(&mut self.pieces),
                    open_folds: std::mem::take(&mut self.open_folds),
                    open_steps: std::mem::take(&mut self.open_steps),
                    whole_outputs: std::mem::take(&mut self.whole_outputs),
                    open_work: std::mem::take(&mut self.open_work),
                    open_agents: std::mem::take(&mut self.open_agents),
                    open_reviews: std::mem::take(&mut self.open_reviews),
                    user_expanded: std::mem::take(&mut self.user.expanded),
                },
            );
        } else {
            self.open_folds.clear();
            self.open_steps.clear();
            self.whole_outputs.clear();
            self.open_work.clear();
            self.open_agents.clear();
            self.open_reviews.clear();
            self.user.expanded.clear();
        }
        let Some((chat_id, k)) = self.kept.pop_entry(id) else {
            return false;
        };
        self.list = k.list;
        self.drawn = k.drawn;
        self.rows = (Some(chat_id), k.rows);
        self.pieces = k.pieces;
        self.open_folds = k.open_folds;
        self.open_steps = k.open_steps;
        self.whole_outputs = k.whole_outputs;
        self.open_work = k.open_work;
        self.open_agents = k.open_agents;
        self.open_reviews = k.open_reviews;
        self.user.expanded = k.user_expanded;
        true
    }
}

/// A list for a transcript, with no rows yet, that follows new output.
///
/// It lays out only the rows in reach. The transcript has no scrollbar, so nothing needs the
/// heights of the others, and a long chat costs no more to open or resize than a short one.
///
/// Its rows' heights stand once the flag beside it is set, which leaves the rows past the view
/// out of the first frame.
fn following_end() -> (ListState, Rc<Cell<bool>>) {
    let list = ListState::new(0, ListAlignment::Top, OVERDRAW);
    list.set_follow_mode(FollowMode::Tail);
    let drawn = Rc::new(Cell::new(false));
    let ready = Rc::clone(&drawn);
    list.set_item_measurement_readiness(move |_, _| ready.get());
    (list, drawn)
}

/// Whether a transcript is scrolled up from its end.
pub(crate) fn is_scrolled_up(list: &ListState) -> bool {
    let Some(end) = list.item_count().checked_sub(1) else {
        return false;
    };
    !list.is_following_tail()
        && list.logical_scroll_top().item_ix <= end
        && list
            .bounds_for_item(end)
            .is_none_or(|row| row.bottom() > list.viewport_bounds().bottom() + px(1.))
}

/// How far past the view the transcript lays rows out.
///
/// A scroll can only move over rows already measured, so this is the furthest one frame can scroll.
/// Opening a chat and dragging the window's width both lay it all out in one frame, so it is kept
/// to what a fast wheel needs.
const OVERDRAW: Pixels = px(300.);
