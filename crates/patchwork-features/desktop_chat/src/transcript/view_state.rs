//! What a transcript keeps while it shows: its scroll, the rows it was cut into, and what is open.

// Rust guideline compliant 2026-11-27

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use gpui::{App, Pixels, px};
use patchwork_design_theme::MeasuredList;

use crate::transcript::message_list::{Pieces, Row};
use crate::transcript::reply::checks::ChecksState;
use crate::transcript::turn_rail::RailState;
use crate::transcript::user_message::UserState;

/// One chat's transcript as drawn: scroll, layout, and the folds and cards opened.
///
/// The workspace holds the open chat's; each pane out of focus holds its own chat's, and the two
/// trade places when the focus moves between panes.
pub struct TranscriptView {
    /// The transcript, drawn a screenful at a time.
    pub list: TranscriptList,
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
    pub open_work: HashSet<String>,
    pub work_toggles: u64,
    /// Runs of subagents listed open, by their first call.
    pub open_agents: HashSet<String>,
    /// Review cards turned from how they first show, by reply.
    pub open_reviews: HashSet<String>,
    pub rail: RailState,
    pub user: UserState,
    pub checks: ChecksState,
    pub(crate) kept: Vec<Kept>,
    pub(crate) keep_out: bool,
}

pub(crate) struct Kept {
    chat_id: String,
    list: TranscriptList,
    rows: Vec<Row>,
    pieces: Vec<Pieces>,
}

const KEPT: usize = 6;

impl TranscriptView {
    /// Nothing laid out, scrolled, or opened yet.
    pub fn new(cx: &mut App) -> Self {
        Self {
            list: TranscriptList::following_tail(OVERDRAW),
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
            open_work: HashSet::new(),
            work_toggles: 0,
            open_agents: HashSet::new(),
            open_reviews: HashSet::new(),
            rail: RailState::new(cx),
            user: UserState::default(),
            checks: ChecksState::default(),
            kept: Vec::new(),
            keep_out: false,
        }
    }

    pub(crate) fn resume(&mut self, id: &str) -> bool {
        let keep = !std::mem::take(&mut self.keep_out);
        if let Some(from) = self.rows.0.take()
            && keep
            && from != id
        {
            self.kept.retain(|k| k.chat_id != from);
            self.kept.push(Kept {
                chat_id: from,
                list: std::mem::replace(&mut self.list, TranscriptList::following_tail(OVERDRAW)),
                rows: std::mem::take(&mut self.rows.1),
                pieces: std::mem::take(&mut self.pieces),
            });
            if self.kept.len() > KEPT {
                self.kept.remove(0);
            }
        }
        let Some(i) = self.kept.iter().position(|k| k.chat_id == id) else {
            return false;
        };
        let k = self.kept.remove(i);
        self.list = k.list;
        self.rows = (Some(k.chat_id), k.rows);
        self.pieces = k.pieces;
        true
    }
}

/// The transcript's scroll: a list that follows new output, with every row's height on record
/// so the scrollbar shows the transcript's real length.
pub type TranscriptList = MeasuredList;

/// How far past the view the transcript lays rows out, so a scroll has rows ready.
const OVERDRAW: Pixels = px(800.);
