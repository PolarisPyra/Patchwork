//! One chat: its messages, and a box that sends to it or stops its turn.
//!
//! Messages sit under day stamps, and a run of tool calls folds into one quiet quote, so the
//! agent's replies are what the eye lands on. The chat opens at its newest message and follows new
//! ones while it is scrolled to the bottom. Only the messages near the screen are laid out, so a
//! long chat opens as fast as a short one.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::base::TextSelection;
use gpui::base::input::EditorScrollbarContext;
use gpui::component::attachment::{
    Attachment, AttachmentContent, AttachmentDescription, AttachmentGroup, AttachmentMedia,
    AttachmentStatus, AttachmentTitle,
};
use gpui::component::bubble::{Bubble, BubbleContent, BubbleVariant};
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::input::{InputEvent, Textarea, TextareaState};
use gpui::component::marker::{Marker, MarkerContent, MarkerVariant};
use gpui::component::message::MessageAlignment;
use gpui::component::progress::Progress;
use gpui::component::speech::{SpeechEvent, SpeechState};
use gpui::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui::{
    AnimationExt as _, AnyElement, App, AppContext as _, Autocapitalize, AvailableSpace,
    ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FollowMode, FontWeight,
    Hsla, Image, ImageFormat, ImageSource, InteractiveElement as _, IntoElement, ListAlignment,
    ListOffset, ListState, MouseButton, ParentElement as _, Render, Role as A11yRole, SharedString,
    StatefulInteractiveElement as _, Subscription, Styled as _, Task, TextInputAction, Window,
    canvas, div, img, list, prelude::FluentBuilder as _, px, relative, size,
};
use patchwork_client::{Features, Session};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::icons::{Spinner, icon};
use patchwork_design_theme::text::{format_tokens, full_elapsed};
use patchwork_design_theme::text::markdown::markdown;
use patchwork_design_theme::{Theme, font_mono, fs, fs_md, fs_sm, fs_xs, tabular_figures, theme};
use patchwork_model::goal::{Upkeep, upkeep};
use patchwork_protocol::chats::{Chat, ChatStatus};
use patchwork_protocol::messages::{
    ApprovalState, Message, MessageStatus, Part, PlanStep, PlanStepStatus, Role, ToolStatus,
};
use patchwork_design_theme::chat::image_markdown::without_image_markdown;

use patchwork_mobile_shared::compat;
use patchwork_mobile_shared::{ModelTarget, overlay};
use crate::keyboard::KeyboardFollow;
use crate::overscroll::Overscroll;
use crate::rail::{Rail, turns_of};
use crate::{sphere, voice};
use patchwork_mobile_shared::time::{needs_stamp, now_ms, stamp_ms};
use patchwork_mobile_shared::motion::presets::{DECELERATED, DURATION, STANDARD};
use patchwork_mobile_shared::motion::{Leaving, animated, motion, played, scaled, timed};
use patchwork_mobile_shared::{
    AnimationScale, Haptic, PRESSED, RoundButton, TOUCH, animation_scale, count, haptic,
    lead_button, live_dot, round_button,
};
/// What the empty composer says.
const PLACEHOLDER: &str = "Type or hold to talk";
/// The most a message's files may hold together: the Patchwork takes about 16 MB a message, and
/// sending them as text makes them a third larger.
const MOST_UPLOAD: usize = 10 * 1024 * 1024;
/// How much faster the sphere turns at the loudest voice than in silence.
const SPHERE_SPEED: f32 = 2.;
const RAIL_IDLE: Duration = Duration::from_secs(1);
/// The height of a line of the draft: Claude's 24dp line height.
const LINE: f32 = 24.;
/// The least the draft's height is capped at, however little room the screen leaves.
const DRAFT_LEAST: f32 = 72.;
/// The most the draft grows to before it scrolls.
const DRAFT_MOST: f32 = 200.;
/// The room the draft leaves for the rest of the chat above the keyboard.
const DRAFT_ROOM: f32 = 200.;
/// The size of the composer's round buttons on mobile (matching Claude's 36–38dp discs).
const DISC: f32 = 38.;
/// The height of the composer's button row: a 44dp touch target, with the circle at its center.
const TARGET: f32 = TOUCH;
/// The side of the + and mic glyphs.
const QUIET_GLYPH: f32 = 20.;
/// The side of the send arrow and the talk waveform.
const SEND_GLYPH: f32 = 22.;
/// The size of a sent message's text and its line: Claude's 15 with lines of 1.4.
const BUBBLE_TEXT: f32 = 15.;
const BUBBLE_LINE: f32 = 21.;
/// How strongly a pressed send disc dims, so the press shows under the thumb.
const SEND_PRESSED: f32 = 0.55;
/// The room at either side of the draft when it sits above the buttons.
const FIELD_PAD: f32 = 16.;
/// The composer's corner radius: half a button row, so the bottom corners follow the discs.
const COMPOSER_RADIUS: f32 = TARGET / 2. + INSET;
/// How long the composer takes to settle at a new height: a critically damped spring of
/// stiffness 400, as in the Claude app, is within 1% of its height by then.
const GROW: Duration = Duration::from_millis(330);
/// The share of [`GROW`] the draft waits before it fades in at its new place.
const MORPH_WAIT: f32 = 0.2;
/// The spring's natural frequency, the square root of its stiffness of 400.
const SPRING: f32 = 20.;
const BUBBLE_RADIUS: f32 = 12.;
const BUBBLE_WIDTH: f32 = 0.8;
const DOCK_RADIUS: f32 = 16.;
const STOP_SQUARE: f32 = 10.;
const PLAN_MAX_H: f32 = 240.;
const INSET: f32 = 5.;
const FIELD_PULL: f32 = 6.;
const OVERDRAW: f32 = 800.;
/// How long, in seconds, a streaming reply takes to catch up with the text that has arrived.
const CATCH_UP: f32 = 0.3;
/// The slowest a streaming reply is revealed, in bytes a second, so its last words don't trail.
const LEAST_RATE: f32 = 240.;
/// The longest step, in seconds, one frame moves a reveal, so text that comes after a pause
/// still flows in instead of landing at once.
const MOST_STEP: f32 = 0.05;
const BLOCK_RISE: f32 = 6.;
const CHIP_RISE: f32 = 6.;
const SEND_PULSE: Duration = Duration::from_millis(180);
const DOCK_ROW: Duration = Duration::from_millis(180);
const TOOL_OUTPUT_MAX: usize = 4000;
const HEADER_HEIGHT: f32 = TOUCH + 16.;
const HEADER_FILL: f32 = 0.88;

/// What the chat asks the app for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatEvent {
    /// Go back to the chat list.
    Back,
    /// Open the app's menu, when the chat is the first screen.
    Menu,
}

/// The open chat, drawn from [`Session`].
#[expect(
    clippy::struct_excessive_bools,
    reason = "each tray and mode opens on its own"
)]
pub struct ChatScreen {
    /// The composer's text, a gpui-kit text area that sends on Enter.
    draft: Entity<TextareaState>,
    /// The messages, laid out only near the screen. It keeps each row's height until the row
    /// changes.
    list: ListState,
    /// The chat the list shows, and each row's fingerprint as it was last laid out.
    shown: (Option<String>, Vec<u64>),
    rows_scratch: Vec<u64>,
    /// The turn rail at the transcript's right edge.
    rail: Rail,
    overscroll: Overscroll,
    /// Holds the row being read above the composer while the keyboard moves.
    keyboard: KeyboardFollow,
    /// What the rows draw beyond the messages, shared with the list, which draws them.
    view: Rc<RefCell<RowsView>>,
    /// The reply streaming in, revealed a little each frame.
    reveal: Option<Reveal>,
    /// The draft's height, easing to that of its lines.
    grow: Rc<Cell<Grow>>,
    /// How many lines the draft grows to before it scrolls, from the room above the keyboard.
    draft_lines: usize,
    /// Holds the draft at its least height for one layout, so it opens and empties at once.
    hold: Rc<Cell<bool>>,
    arrival: Option<(String, usize, Instant)>,
    arrival_height: Rc<Cell<Option<f32>>>,
    slide: Option<(f32, Instant)>,
    /// Whether the composer was the idle pill when last drawn.
    was_pill: Cell<bool>,
    /// When the composer last turned from the pill to the open box or back, so its draft fades
    /// in at its new place while the box eases to its new height.
    morph: Cell<Option<Instant>>,
    /// The send or talk glyph the button shows, and the one fading out of it.
    swap: Cell<Swap>,
    dock_grow: Rc<Cell<Grow>>,
    jump_anim: Cell<(bool, u64)>,
    /// The files picked to send with the next message.
    files: Vec<Picked>,
    /// Files taken off the next message, each at its old place, fading out.
    leaving_files: Leaving<(usize, Picked)>,
    /// The queued messages as last drawn, to tell which have left.
    queued_seen: Vec<Message>,
    /// Queued messages that left, each at its old place, fading out of the dock.
    queued_leaving: Leaving<(usize, Message)>,
    next_file_id: u64,
    sent_at: Option<Instant>,
    revealing_in: RevealStart,
    expect_new_chat: bool,
    /// The microphone, through gpui-kit's speech state.
    speech: Entity<SpeechState>,
    /// What the microphone is for just now.
    voice: Voice,
    /// When the sphere was last drawn, and how far through its loop it is.
    sphere: (Instant, f32),
    /// Whether the chat is the first screen, so its top left opens the menu, not goes back.
    menu: bool,
    queue_collapsed: bool,
    plan_open: bool,
    working_open: bool,
    working_tick: Option<Task<()>>,
    rail_idle: Option<Task<()>>,
    /// Redraws the screen whenever the session changes and as the draft is typed in, scrolls to
    /// the turn the rail is moved to, and puts what the microphone hears in the draft.
    _subscriptions: [Subscription; 4],
}

/// A file picked to send with the next message.
#[derive(Debug, Clone)]
struct Picked {
    id: u64,
    /// Its name, such as `photo.jpg`.
    name: String,
    /// What it holds, or why it can't be sent.
    data: Result<Vec<u8>, &'static str>,
    preview: Option<Arc<Image>>,
}

/// What the microphone is listening for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Voice {
    /// Nothing.
    #[default]
    Off,
    /// Words for the draft, while the mic is held, after the draft's text `base`.
    Dictating {
        /// The draft as it was when the mic was pressed.
        base: String,
    },
    /// Voice mode: each phrase is sent as a message, and it listens for the next.
    Talking,
}

impl std::fmt::Debug for ChatScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatScreen")
            .field("shown", &self.shown.0)
            .finish_non_exhaustive()
    }
}

impl ChatScreen {
    /// Makes the screen, which draws again whenever the session changes.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        // The sphere's frames take a moment to draw, so they start now, not on the first tap.
        let _ = sphere::frames(sphere_size(window).0, cx);
        let draft_lines = draft_lines(chat_room(window));
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(PLACEHOLDER)
                .auto_grow(1, draft_lines)
                .submit_on_enter(true)
                .input_action(TextInputAction::Send)
                .autocorrect(true)
                .autocapitalize(Autocapitalize::Sentences)
        });
        // The draft scrolls under the finger like any list, with no bar to say so.
        draft.update(cx, |draft, _| {
            draft.set_scrollbar_renderer(Some(Rc::new(
                |_: EditorScrollbarContext, _: &mut Window, _: &mut App| div().into_any_element(),
            )));
        });
        let typed = cx.subscribe_in(&draft, window, |this, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.send(window, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let speech = cx.new(voice::speech_state);
        let heard = cx.subscribe_in(&speech, window, |this, _, event, window, cx| {
            this.heard(event, window, cx);
        });
        let rail = Rail::new(cx);
        let scrubbed = cx.subscribe_in(rail.slider(), window, |this, _, event, _, cx| {
            if let Some(row) = this.rail.moved(event) {
                this.list.scroll_to(ListOffset {
                    item_ix: row,
                    offset_in_item: px(0.),
                });
            }
            this.arm_rail_idle(cx);
            cx.notify();
        });
        let list = following(ListState::new(0, ListAlignment::Bottom, px(OVERDRAW)));
        let me = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            let _ = me.update(cx, |_, cx| cx.notify());
        });
        Self {
            draft,
            list,
            shown: (None, Vec::new()),
            rows_scratch: Vec::new(),
            rail,
            overscroll: Overscroll::default(),
            keyboard: KeyboardFollow::default(),
            view: Rc::default(),
            reveal: None,
            grow: Rc::default(),
            draft_lines,
            hold: Rc::default(),
            arrival: None,
            arrival_height: Rc::default(),
            slide: None,
            was_pill: Cell::new(false),
            morph: Cell::new(None),
            swap: Cell::default(),
            dock_grow: Rc::default(),
            jump_anim: Cell::new((false, 0)),
            files: Vec::new(),
            leaving_files: Leaving::default(),
            queued_seen: Vec::new(),
            queued_leaving: Leaving::default(),
            next_file_id: 0,
            sent_at: None,
            revealing_in: RevealStart::default(),
            expect_new_chat: false,
            speech,
            voice: Voice::Off,
            sphere: (Instant::now(), 0.),
            menu: false,
            queue_collapsed: false,
            plan_open: false,
            working_open: false,
            working_tick: None,
            rail_idle: None,
            _subscriptions: [
                cx.observe_global::<Session>(|_, cx| cx.notify()),
                typed,
                scrubbed,
                heard,
            ],
        }
    }

    /// Sends the draft and the files picked, when there are any, and shows the newest message.
    /// Files that can't be sent stay behind, so their chips say why.
    fn send(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let ready = self.files.iter().any(|file| file.data.is_ok());
        let queuing = running(cx);
        let mut required = Features::CHATS | Features::STREAMING;
        if ready {
            required |= Features::ATTACHMENTS;
        }
        if queuing {
            required |= Features::TURN_QUEUE;
        }
        let action = if ready {
            "send attachments"
        } else if queuing {
            "queue messages"
        } else {
            "send messages"
        };
        if !compat::gate(action, required, window, cx) {
            return;
        }
        let text = self.draft.read(cx).value();
        if !text.trim().is_empty() || ready {
            self.draft
                .update(cx, |draft, cx| draft.set_value("", window, cx));
            self.hold.set(true);
            let now = Instant::now();
            let mut files = Vec::new();
            let mut kept = Vec::new();
            for (ix, file) in std::mem::take(&mut self.files).into_iter().enumerate() {
                match &file.data {
                    Ok(data) => {
                        files.push((file.name.clone(), data.clone()));
                        self.leaving_files.push((ix, file), now);
                    }
                    Err(_) => kept.push(file),
                }
            }
            self.files = kept;
            self.sent_at = Some(now);
            self.view.borrow_mut().primed = true;
            if self.shown.0.is_none() {
                self.expect_new_chat = true;
            }
            Session::send(text.trim().to_string(), files, queuing, cx);
            self.list.set_follow_mode(FollowMode::Tail);
        }
        cx.notify();
    }

    /// Adds a file the person picked to the next message. `data` is None when the phone could
    /// not read it whole.
    pub(crate) fn attach(
        &mut self,
        name: String,
        data: Option<Vec<u8>>,
        cx: &mut Context<'_, Self>,
    ) {
        let held: usize = self
            .files
            .iter()
            .filter_map(|file| file.data.as_ref().ok())
            .map(Vec::len)
            .sum();
        let data = match data {
            None => Err("Couldn't read it"),
            Some(data) if held + data.len() > MOST_UPLOAD => Err("Over 10 MB"),
            Some(data) => Ok(data),
        };
        let preview = data.as_ref().ok().and_then(|bytes| {
            let format = image_format_of(&name, bytes)?;
            Some(Arc::new(Image::from_bytes(format, bytes.clone())))
        });
        self.next_file_id = self.next_file_id.wrapping_add(1);
        self.files.push(Picked {
            id: self.next_file_id,
            name,
            data,
            preview,
        });
        cx.notify();
    }

    /// Starts listening for words to add to the draft, while the mic is held.
    fn dictate(&mut self, cx: &mut Context<'_, Self>) {
        if self.voice != Voice::Off {
            return;
        }
        haptic(Haptic::VirtualKey, cx);
        let base = self.draft.read(cx).value().to_string();
        self.voice = Voice::Dictating { base };
        self.speech.update(cx, SpeechState::start);
        cx.notify();
    }

    /// The mic was let go: what was said so far ends the dictation.
    fn stop_dictating(&mut self, cx: &mut Context<'_, Self>) {
        if matches!(self.voice, Voice::Dictating { .. }) {
            self.speech.update(cx, SpeechState::stop);
        }
    }

    /// Starts voice mode, or ends it.
    fn toggle_talking(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        haptic(Haptic::VirtualKey, cx);
        if self.voice == Voice::Talking {
            self.voice = Voice::Off;
            self.speech.update(cx, SpeechState::cancel);
            self.draft
                .update(cx, |draft, cx| draft.set_value("", window, cx));
        } else if self.voice == Voice::Off {
            self.voice = Voice::Talking;
            self.sphere = (Instant::now(), 0.);
            self.speech.update(cx, SpeechState::start);
        }
        cx.notify();
    }

    /// Puts what the microphone heard where it belongs: in the draft while dictating, and sent
    /// as a message in voice mode.
    fn heard(&mut self, event: &SpeechEvent, window: &mut Window, cx: &mut Context<'_, Self>) {
        match (&self.voice, event) {
            (Voice::Dictating { base }, SpeechEvent::Partial(said) | SpeechEvent::Final(said)) => {
                let text = joined(base, said);
                if matches!(event, SpeechEvent::Final(_)) {
                    self.voice = Voice::Off;
                }
                self.draft
                    .update(cx, |draft, cx| draft.set_value(text, window, cx));
            }
            (Voice::Talking, SpeechEvent::Partial(said)) => {
                let said = said.clone();
                self.draft
                    .update(cx, |draft, cx| draft.set_value(said, window, cx));
            }
            (Voice::Talking, SpeechEvent::Final(said)) => {
                self.draft
                    .update(cx, |draft, cx| draft.set_value("", window, cx));
                let queuing = running(cx);
                let mut required = Features::CHATS | Features::STREAMING | Features::VOICE;
                if queuing {
                    required |= Features::TURN_QUEUE;
                }
                if let Some(gap) = compat::check("use voice mode", required, cx) {
                    // Voice mode can't send, so it ends rather than listen on.
                    self.voice = Voice::Off;
                    self.speech.update(cx, SpeechState::cancel);
                    compat::warn(gap, window, cx);
                    cx.notify();
                    return;
                }
                if !said.trim().is_empty() {
                    Session::send(said.trim().to_string(), Vec::new(), queuing, cx);
                    self.list.set_follow_mode(FollowMode::Tail);
                }
                // Listens for the next phrase until the sphere is tapped.
                self.speech.update(cx, SpeechState::start);
            }
            (
                Voice::Dictating { .. } | Voice::Talking,
                SpeechEvent::Cancelled | SpeechEvent::Error(_),
            ) => {
                if self.voice == Voice::Talking {
                    self.draft
                        .update(cx, |draft, cx| draft.set_value("", window, cx));
                }
                self.voice = Voice::Off;
            }
            _ => {}
        }
        cx.notify();
    }

    /// Opens the tool run `key` to list each call, or folds it again.
    fn toggle_tools(&mut self, key: &str, cx: &mut Context<'_, Self>) {
        let mut view = self.view.borrow_mut();
        if !view.open.remove(key) {
            view.open.insert(key.to_owned());
        }
        cx.notify();
    }

    /// Moves the streaming reply's reveal on by the time since the last frame, and returns its id
    /// and how much of it shows, by [`extent`]. A reply already there when chat `open` first
    /// shows its messages shows whole; one that starts while it is open flows in.
    fn advance_reveal(
        &mut self,
        open: Option<&str>,
        running: bool,
        messages: &[Message],
        scale: AnimationScale,
        window: &mut Window,
    ) -> Option<(String, usize)> {
        let now = Instant::now();
        let fresh = self.revealing_in.fresh(open, !messages.is_empty());
        let live = messages
            .last()
            .filter(|m| running && m.role == Role::Assistant);
        if let Some(m) = live
            && self.reveal.as_ref().is_none_or(|r| r.id != m.id)
        {
            let shown = if fresh { extent(&m.parts) as f32 } else { 0. };
            self.reveal = Some(Reveal {
                id: m.id.clone(),
                shown,
                at: now,
            });
        }
        let reveal = self.reveal.as_mut()?;
        let Some(m) = messages.iter().rev().find(|m| m.id == reveal.id) else {
            self.reveal = None;
            return None;
        };
        let target = extent(&m.parts) as f32;
        reveal.shown = advance_scaled(
            scale,
            reveal.shown,
            target,
            now.duration_since(reveal.at).as_secs_f32(),
        );
        reveal.at = now;
        if reveal.shown < target {
            window.request_animation_frame();
        } else if live.is_none_or(|l| l.id != reveal.id) {
            // The turn is over and its reply is all shown: it draws as any other message now.
            self.reveal = None;
            return None;
        }
        Some((reveal.id.clone(), reveal.shown as usize))
    }

    /// Tells the list which rows changed since the last frame, by their fingerprints `rows`, so it
    /// lays those out again. Another chat starts the list over at its newest message.
    fn sync(&mut self, chat: Option<String>, rows: Vec<u64>) {
        if chat == self.shown.0 {
            if let Some((old, count)) = changed(&self.shown.1, &rows) {
                self.list.splice(old, count);
            }
        } else {
            self.list.reset(rows.len());
            self.list.set_follow_mode(FollowMode::Tail);
            self.rail.clear();
            self.overscroll.clear();
            self.queue_collapsed = false;
            self.dock_grow.set(Grow::default());
            self.jump_anim.set((false, 0));
            self.queued_seen.clear();
            self.queued_leaving.clear();
        }
        let (_, old_rows) = std::mem::replace(&mut self.shown, (chat, rows));
        self.rows_scratch = old_rows;
    }

    /// Starts the queued messages missing from `messages` since the last frame fading out of the
    /// dock, drops those done fading, and tells whether any are still on their way out.
    fn track_queue(&mut self, messages: &[Message], now: Instant, cx: &App) -> bool {
        let waiting = messages
            .iter()
            .filter(|m| m.status == MessageStatus::Queued);
        if !waiting.clone().eq(self.queued_seen.iter()) {
            let waiting: Vec<&Message> = waiting.collect();
            for (ix, old) in self.queued_seen.iter().enumerate() {
                if !waiting.iter().any(|m| m.id == old.id) {
                    self.queued_leaving.push((ix, old.clone()), now);
                }
            }
            self.queued_seen = waiting.into_iter().cloned().collect();
        }
        self.queued_leaving
            .prune(animation_scale(cx), DOCK_ROW, now)
    }

    fn sync_working_tick(&mut self, running: bool, cx: &mut Context<'_, Self>) {
        if !running {
            self.working_tick = None;
            return;
        }
        if self.working_tick.is_some() {
            return;
        }
        self.working_tick = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                this.working_tick = None;
                cx.notify();
            });
        }));
    }

    fn arm_rail_idle(&mut self, cx: &mut Context<'_, Self>) {
        if !self.rail.is_out() || self.rail.busy() {
            self.rail_idle = None;
            return;
        }
        self.rail_idle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RAIL_IDLE).await;
            let _ = this.update(cx, |this, cx| {
                this.rail_idle = None;
                if !this.rail.busy() && this.rail.hide() {
                    cx.notify();
                }
            });
        }));
    }

    /// Holds a new last row out of `rows` until it is measured, then slides the transcript up by
    /// its height as it shows, so the rows above move with it instead of jumping. Returns the row
    /// to measure this frame.
    fn arrive(
        &mut self,
        messages: &[Message],
        switched: bool,
        rows: &mut Vec<u64>,
        now: Instant,
        cx: &App,
    ) -> Option<usize> {
        let scale = animation_scale(cx);
        if switched || scale.is_off() {
            self.arrival = None;
            self.slide = None;
            self.arrival_height.set(None);
            return None;
        }
        if self.arrival.is_none() && self.list.is_following_tail() {
            let view = self.view.borrow();
            self.arrival = new_tail_row(messages, self.shown.1.len(), &view.arrived)
                .and_then(|ix| messages.get(ix).map(|m| (m.id.clone(), ix, now)));
        }
        let (id, ix, since) = self.arrival.take()?;
        let same = messages.get(ix).is_some_and(|m| m.id == id);
        match self.arrival_height.take() {
            Some(height) if same => {
                let rest = self
                    .slide
                    .and_then(|(from, at)| {
                        slide_offset(scale, from, now.saturating_duration_since(at))
                    })
                    .unwrap_or(0.);
                self.slide = Some((height + rest, now));
                if let Some(at) = self.view.borrow_mut().arrived.get_mut(&id) {
                    *at = now;
                }
                None
            }
            None if same && now.saturating_duration_since(since) < ARRIVAL_WAIT => {
                rows.truncate(ix);
                self.arrival = Some((id, ix, since));
                Some(ix)
            }
            _ => None,
        }
    }

    /// Lays out row `ix` off screen at the list's width, for [`Self::arrive`] to slide by.
    fn measure_arrival(&self, ix: usize) -> impl IntoElement + use<> {
        let height = Rc::clone(&self.arrival_height);
        let view = Rc::clone(&self.view);
        let toggle: Toggle = Rc::new(|_, _, _| {});
        canvas(
            move |bounds, window, cx| {
                let space = size(
                    AvailableSpace::Definite(bounds.size.width),
                    AvailableSpace::MinContent,
                );
                let row = row(ix, &view.borrow(), &toggle, cx).layout_as_root(space, window, cx);
                height.set(Some(f32::from(row.height)));
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn scroll_to_bottom(&mut self, cx: &mut Context<'_, Self>) {
        self.list.set_follow_mode(FollowMode::Tail);
        self.list.scroll_to_end();
        cx.notify();
    }

    fn pull_queued_to_draft(
        &mut self,
        id: String,
        text: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !compat::gate("unqueue messages", Features::TURN_QUEUE, window, cx) {
            return;
        }
        haptic(Haptic::VirtualKey, cx);
        Session::unqueue(id, cx);
        let text = text.trim();
        if !text.is_empty() {
            let current = self.draft.read(cx).value();
            let next = if current.trim().is_empty() {
                text.to_owned()
            } else {
                format!("{}\n\n{text}", current.trim_end())
            };
            self.draft.update(cx, |draft, cx| {
                draft.set_value(next, window, cx);
                draft.focus(window, cx);
            });
            self.hold.set(true);
        }
        cx.notify();
    }
}

/// The first and last of the `count` message rows that reach into `list`'s view, from its last
/// layout.
fn rows_in_view(list: &ListState, count: usize) -> Option<(usize, usize)> {
    let view = list.viewport_bounds();
    let mut seen: Option<(usize, usize)> = None;
    for row in list.logical_scroll_top().item_ix..count {
        let Some(bounds) = list.bounds_for_item(row) else {
            break;
        };
        if bounds.top() >= view.bottom() {
            break;
        }
        if bounds.bottom().max(bounds.top() + px(1.)) > view.top() {
            seen = Some((seen.map_or(row, |(first, _)| first), row));
        }
    }
    seen
}

/// `list` set to follow its newest row while scrolled to the bottom.
fn following(list: ListState) -> ListState {
    list.set_follow_mode(FollowMode::Tail);
    list
}

/// The rows that changed between fingerprints `old` and `new`: the range of old rows to drop, and
/// how many new rows take their place. `None` when nothing changed.
fn changed(old: &[u64], new: &[u64]) -> Option<(Range<usize>, usize)> {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if same == old.len() && same == new.len() {
        return None;
    }
    let suffix = old[same..]
        .iter()
        .rev()
        .zip(new[same..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    Some((same..old.len() - suffix, new.len() - same - suffix))
}

/// What the rows show beyond the messages themselves.
#[derive(Debug, Default)]
struct RowsView {
    /// The tool runs opened to list each call, by [`tools_key`].
    open: BTreeSet<String>,
    /// The streaming reply's id, and how much of it shows by [`extent`].
    reveal: Option<(String, usize)>,
    seen: HashSet<String>,
    entered: HashSet<String>,
    /// When each message in `entered` came, while it is still easing in.
    arrived: HashMap<String, Instant>,
    primed: bool,
}

fn track_arrivals(view: &mut RowsView, messages: &[Message], switched: bool, expect_new: bool) {
    if switched {
        view.seen.clear();
        view.entered.clear();
        view.arrived.clear();
        view.primed = expect_new;
    }
    let visible = messages
        .iter()
        .filter(|m| m.status != MessageStatus::Queued);
    if !view.primed {
        let mut any = false;
        for m in visible {
            view.seen.insert(m.id.clone());
            any = true;
        }
        if any {
            view.primed = true;
        }
        return;
    }
    let now = Instant::now();
    for m in visible {
        if !view.seen.contains(&m.id) {
            view.seen.insert(m.id.clone());
            view.entered.insert(m.id.clone());
            view.arrived.insert(m.id.clone(), now);
        }
    }
}

/// Forgets the messages done easing in, so one scrolled back to does not ease in again, and
/// tells whether any are still on their way.
fn settle_arrivals(view: &mut RowsView, scale: AnimationScale, now: Instant) -> bool {
    let RowsView {
        entered, arrived, ..
    } = view;
    arrived.retain(|id, at| {
        let going = played(scale, DURATION, now.saturating_duration_since(*at)) < 1.;
        if !going {
            entered.remove(id);
        }
        going
    });
    !arrived.is_empty()
}

/// How long a new last row waits to be measured before it shows without sliding in.
const ARRIVAL_WAIT: Duration = Duration::from_millis(100);

/// The last shown message, when it is new since the list last had `shown` rows and still easing in.
fn new_tail_row(
    messages: &[Message],
    shown: usize,
    arrived: &HashMap<String, Instant>,
) -> Option<usize> {
    if arrived.is_empty() {
        return None;
    }
    let ix = messages
        .iter()
        .rposition(|m| m.status != MessageStatus::Queued)?;
    (ix >= shown
        && messages
            .get(ix)
            .is_some_and(|m| arrived.contains_key(&m.id)))
    .then_some(ix)
}

/// How far below its place the transcript draws, `elapsed` into a slide from `from` dp, or
/// `None` once it has settled.
fn slide_offset(scale: AnimationScale, from: f32, elapsed: Duration) -> Option<f32> {
    let p = played(scale, DURATION, elapsed);
    (p < 1.).then(|| from * (1. - STANDARD.apply(p)))
}

#[derive(Debug, Default)]
struct RevealStart {
    seen: Option<String>,
}

impl RevealStart {
    fn fresh(&mut self, open: Option<&str>, has_messages: bool) -> bool {
        if self.seen.as_deref() == open && open.is_some() {
            return false;
        }
        self.seen = has_messages.then(|| open.map(str::to_owned)).flatten();
        true
    }
}

/// A streaming reply, and how far it is revealed by [`extent`] as of `at`.
#[derive(Debug)]
struct Reveal {
    id: String,
    shown: f32,
    at: Instant,
}

/// Opens or folds a message's tool run, by its [`tools_key`].
type Toggle = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// The key of the tool run that is block `block` of message `message`.
fn tools_key(message: &str, block: usize) -> String {
    format!("{message}:{block}")
}

fn tool_output_key(message: &str, block: usize, call: usize) -> String {
    format!("{message}:{block}:out:{call}")
}

/// How much of `parts` a reveal walks through: each byte of text, and one for each other part.
fn extent(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            Part::Text { text } => text.len(),
            _ => 1,
        })
        .sum()
}

/// `parts` as far as `budget` of their [`extent`] reaches: the text it ends in cut at a
/// character, and nothing after it.
fn revealed(parts: &[Part], mut budget: usize) -> Vec<Part> {
    let mut out = Vec::new();
    for part in parts {
        if budget == 0 {
            break;
        }
        match part {
            Part::Text { text } if text.len() > budget => {
                let end = (0..=budget)
                    .rev()
                    .find(|&i| text.is_char_boundary(i))
                    .unwrap_or(0);
                out.push(Part::Text {
                    text: text[..end].to_owned(),
                });
                break;
            }
            Part::Text { text } => budget -= text.len(),
            _ => budget -= 1,
        }
        out.push(part.clone());
    }
    out
}

fn send_lift(scale: AnimationScale, elapsed: Duration) -> Option<f32> {
    let p = played(scale, SEND_PULSE, elapsed);
    (p < 1.).then(|| (STANDARD.apply(p) * std::f32::consts::PI).sin() * 4.)
}

/// Where a reveal at `shown` of `target` stands `dt` seconds later: closing the gap within
/// [`CATCH_UP`], never slower than [`LEAST_RATE`], and never past `target`.
fn advance(shown: f32, target: f32, dt: f32) -> f32 {
    let gap = target - shown;
    if gap <= 0. {
        return target;
    }
    let rate = (gap / CATCH_UP).max(LEAST_RATE);
    (shown + rate * dt.min(MOST_STEP)).min(target)
}

fn advance_scaled(scale: AnimationScale, shown: f32, target: f32, dt: f32) -> f32 {
    if scale.is_off() {
        return target;
    }
    advance(shown, target, dt / scale.animator().max(f32::EPSILON))
}

/// The parts of `m` that show: those revealed so far when it is the reply streaming in.
fn shown_parts<'a>(m: &'a Message, reveal: Option<&(String, usize)>) -> Cow<'a, [Part]> {
    match reveal {
        Some((id, budget)) if *id == m.id => Cow::Owned(revealed(&m.parts, *budget)),
        _ => Cow::Borrowed(&m.parts),
    }
}

/// What decides message `m`'s height: the `parts` of it shown, whether a day stamp sits above it,
/// and which of its tool runs are `open`. Text is counted by length, so a reply streaming in
/// changes it with each piece.
fn fingerprint(m: &Message, parts: &[Part], stamped: bool, open: &BTreeSet<String>) -> u64 {
    let mut hash = DefaultHasher::new();
    m.id.hash(&mut hash);
    stamped.hash(&mut hash);
    (m.status == MessageStatus::Queued).hash(&mut hash);
    for key in open.range::<str, _>((
        std::ops::Bound::Included(m.id.as_str()),
        std::ops::Bound::Unbounded,
    )) {
        let Some(suffix) = key.strip_prefix(&m.id) else {
            break;
        };
        match suffix.as_bytes().first() {
            Some(b':') => key.hash(&mut hash),
            Some(byte) if *byte > b':' => break,
            _ => {}
        }
    }
    for part in parts {
        std::mem::discriminant(part).hash(&mut hash);
        match part {
            Part::Text { text } => text.len().hash(&mut hash),
            Part::Tool {
                name,
                summary,
                status,
                output,
                ..
            } => {
                name.hash(&mut hash);
                summary.hash(&mut hash);
                std::mem::discriminant(status).hash(&mut hash);
                output.len().hash(&mut hash);
            }
            Part::Approval { title, .. } => title.hash(&mut hash),
            Part::Error { text } => text.hash(&mut hash),
            Part::Unknown { kind } => kind.hash(&mut hash),
            Part::Reasoning { .. } | Part::Plan { .. } => {}
        }
    }
    hash.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Compaction {
    Compacting,
    Compacted,
    Stopped,
}

fn message_text(m: &Message) -> Cow<'_, str> {
    let mut texts = m.parts.iter().filter_map(|p| match p {
        Part::Text { text } => Some(text.as_str()),
        _ => None,
    });
    let Some(first) = texts.next() else {
        return Cow::Borrowed("");
    };
    let Some(second) = texts.next() else {
        return Cow::Borrowed(first);
    };
    let mut joined = String::with_capacity(first.len() + 1 + second.len());
    joined.push_str(first);
    joined.push('\n');
    joined.push_str(second);
    for text in texts {
        joined.push('\n');
        joined.push_str(text);
    }
    Cow::Owned(joined)
}

fn is_compact_message(m: &Message) -> bool {
    m.role == Role::User && upkeep(&message_text(m)) == Some(Upkeep::Compact)
}

fn has_substantive_content(m: &Message) -> bool {
    !m.attachments.is_empty()
        || m.parts.iter().any(|p| match p {
            Part::Text { text } => !text.trim().is_empty(),
            Part::Tool { .. }
            | Part::Approval { .. }
            | Part::Error { .. }
            | Part::Unknown { .. } => true,
            Part::Reasoning { .. } | Part::Plan { .. } => false,
        })
}

fn next_non_queued(messages: &[Message], ix: usize) -> Option<&Message> {
    messages
        .get(ix + 1..)?
        .iter()
        .find(|m| m.status != MessageStatus::Queued)
}

fn prev_non_queued(messages: &[Message], ix: usize) -> Option<&Message> {
    messages
        .get(..ix)?
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)
}

fn compaction_state(next: Option<&Message>, running: bool) -> Compaction {
    let reply = next.filter(|m| m.role == Role::Assistant);
    match reply {
        Some(r) if has_substantive_content(r) => Compaction::Compacted,
        Some(r) if r.status == MessageStatus::Streaming => Compaction::Compacting,
        Some(r)
            if r.interrupted
                || matches!(r.status, MessageStatus::Failed | MessageStatus::Stopped) =>
        {
            Compaction::Stopped
        }
        Some(_) => Compaction::Compacted,
        None if running => Compaction::Compacting,
        None => Compaction::Stopped,
    }
}

fn is_hidden_compaction_reply(messages: &[Message], ix: usize) -> bool {
    let Some(m) = messages.get(ix) else {
        return false;
    };
    if m.role != Role::Assistant || has_substantive_content(m) {
        return false;
    }
    prev_non_queued(messages, ix).is_some_and(is_compact_message)
}

fn hidden_after(m: &Message, previous: Option<&Message>) -> bool {
    m.role == Role::Assistant
        && previous.is_some_and(is_compact_message)
        && !has_substantive_content(m)
}

fn context_before(messages: &[Message], ix: usize) -> Option<u64> {
    for m in messages.get(..ix)?.iter().rev() {
        if m.status == MessageStatus::Queued {
            continue;
        }
        if is_compact_message(m) {
            return None;
        }
        if let Some(tokens) = m.usage.as_ref().map(|u| u.context).filter(|&c| c > 0) {
            return Some(tokens);
        }
    }
    None
}

fn is_scrolled_away(
    has_messages: bool,
    following_tail: bool,
    at_end: Option<bool>,
    seen_last: Option<usize>,
    last_visible: Option<usize>,
) -> bool {
    if !has_messages || following_tail {
        return false;
    }
    if let Some(end) = at_end {
        return !end;
    }
    match (seen_last, last_visible) {
        (Some(seen), Some(last)) => seen < last,
        _ => false,
    }
}

fn row_fingerprint(
    messages: &[Message],
    ix: usize,
    parts: &[Part],
    stamped: bool,
    open: &BTreeSet<String>,
    running: bool,
    hidden: bool,
) -> u64 {
    let m = &messages[ix];
    let mut hash = DefaultHasher::new();
    fingerprint(m, parts, stamped, open).hash(&mut hash);
    if is_compact_message(m) {
        true.hash(&mut hash);
        compaction_state(next_non_queued(messages, ix), running).hash(&mut hash);
        context_before(messages, ix).hash(&mut hash);
    } else if hidden {
        2u8.hash(&mut hash);
    }
    hash.finish()
}

fn compacted_divider(
    id: SharedString,
    state: Compaction,
    before: Option<u64>,
    t: &Theme,
) -> Marker {
    let text = match state {
        Compaction::Compacting => "Compacting context".to_string(),
        Compaction::Stopped => {
            "Compaction stopped · context unchanged, send /compact to try again".to_string()
        }
        Compaction::Compacted => match before {
            Some(was) => format!("Context compacted · was {} tokens", format_tokens(was)),
            None => "Context compacted".to_string(),
        },
    };
    Marker::new()
        .id(id)
        .role(A11yRole::Status)
        .with_variant(MarkerVariant::Separator)
        .loading(state == Compaction::Compacting)
        .text_size(px(fs_xs()))
        .text_color(t.text_muted)
        .content(MarkerContent::new().text(text))
}

fn row(ix: usize, view: &RowsView, toggle: &Toggle, cx: &App) -> AnyElement {
    let t = *theme(cx);
    let session = Session::get(cx);
    let messages = &session.messages.list;
    let Some(m) = messages.get(ix) else {
        return div().into_any_element();
    };
    if m.status == MessageStatus::Queued || is_hidden_compaction_reply(messages, ix) {
        return div().into_any_element();
    }
    let before = prev_non_queued(messages, ix).map(|b| b.created_at);
    let content = if is_compact_message(m) {
        let running = session
            .chats
            .open_chat()
            .is_some_and(|c| c.status == ChatStatus::Running);
        let state = compaction_state(next_non_queued(messages, ix), running);
        let was = context_before(messages, ix);
        div()
            .py_1()
            .child(compacted_divider(
                SharedString::from(format!("message.compact:{}", m.id)),
                state,
                was,
                &t,
            ))
            .into_any_element()
    } else {
        message(
            m,
            &shown_parts(m, view.reveal.as_ref()),
            &Look {
                open: &view.open,
                toggle,
                live: view.reveal.as_ref().is_some_and(|(id, _)| *id == m.id),
                entered: view.entered.contains(&m.id),
            },
            &t,
        )
        .into_any_element()
    };
    // The person's message fades in from the frame it arrives in, so it never shows whole first.
    let entering = (m.role == Role::User)
        .then(|| view.arrived.get(&m.id))
        .flatten()
        .map(|at| STANDARD.apply(played(animation_scale(cx), DURATION, at.elapsed())));
    let content = match entering {
        Some(p) => div()
            .relative()
            .opacity(p)
            .child(content)
            .into_any_element(),
        None => content,
    };
    let body = v_flex()
        .gap_3()
        .when(needs_stamp(before, m.created_at), |row| {
            row.child(day_stamp(stamp_ms(m.created_at, now_ms()), &t))
        })
        .child(content);
    div().px_4().pt_3().child(body).into_any_element()
}

impl ChatScreen {
    /// Makes the button at the top left open the app's menu, when `menu`, or go back.
    pub fn set_menu(&mut self, menu: bool, cx: &mut Context<'_, Self>) {
        if self.menu != menu {
            self.menu = menu;
            cx.notify();
        }
    }
}

impl EventEmitter<ChatEvent> for ChatScreen {}

impl Focusable for ChatScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.draft.focus_handle(cx)
    }
}

impl Render for ChatScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        patchwork_mobile_shared::pwperf(0);
        self.advance_sphere(window, cx);
        let lines = draft_lines(chat_room(window));
        if lines != self.draft_lines {
            self.draft_lines = lines;
            self.draft
                .update(cx, |draft, cx| draft.set_auto_grow(1, lines, cx));
        }
        let t = *theme(cx);
        if Session::get(cx).chats.open != self.shown.0 {
            TextSelection::clear(window, cx);
        }
        let session = Session::get(cx);
        let chat = session.chats.open_chat();
        // A chat begun here and not sent yet is titled as the lists title it.
        let drafting = session.chats.draft.is_some();
        let title = chat.map_or_else(
            || {
                if drafting {
                    patchwork_mobile_shared::actions::UNTITLED.to_string()
                } else {
                    String::new()
                }
            },
            patchwork_mobile_shared::actions::title_of,
        );
        let running = chat.is_some_and(|c| c.status == ChatStatus::Running);
        let choice = model_choice(cx);
        let subtitle = header_subtitle(chat).or_else(|| {
            let (_, agent, model, _) = choice.as_ref()?;
            Some(
                model
                    .as_deref()
                    .map(short_model)
                    .filter(|m| !m.is_empty())
                    .map_or_else(
                        || patchwork_mobile_shared::agent_title(agent),
                        str::to_owned,
                    ),
            )
        });
        let pick = choice.map(|choice| {
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let (target, agent, model, locked) = choice.clone();
                haptic(Haptic::VirtualKey, cx);
                overlay::models(target, agent, model, locked, window, cx);
            }
        });
        let safe_top = window.insets().effective().top;
        let messages = &session.messages.list;
        let open = session.chats.open.clone();
        let switched = open != self.shown.0;
        let expect_new = if switched {
            std::mem::take(&mut self.expect_new_chat)
        } else {
            false
        };
        let reveal = self.advance_reveal(
            open.as_deref(),
            running,
            messages,
            animation_scale(cx),
            window,
        );
        let mut before = None;
        let mut previous_non_queued = None;
        let mut last_visible = None;
        let mut queued_count = 0u8;
        let mut rows = std::mem::take(&mut self.rows_scratch);
        rows.clear();
        rows.reserve(messages.len());
        {
            let mut view = self.view.borrow_mut();
            track_arrivals(&mut view, messages, switched, expect_new);
            if settle_arrivals(&mut view, animation_scale(cx), Instant::now()) {
                window.request_animation_frame();
            }
            view.reveal = reveal;
            for (ix, m) in messages.iter().enumerate() {
                if m.status == MessageStatus::Queued {
                    queued_count = (queued_count + 1).min(2);
                }
                let stamped = needs_stamp(before, m.created_at);
                let hidden = hidden_after(m, previous_non_queued);
                rows.push(row_fingerprint(
                    messages, ix, &m.parts, stamped, &view.open, running, hidden,
                ));
                if m.status != MessageStatus::Queued && !hidden {
                    before = Some(m.created_at);
                    last_visible = Some(ix);
                }
                if m.status != MessageStatus::Queued {
                    previous_non_queued = Some(m);
                }
            }
        }
        if queued_count < 2 {
            self.queue_collapsed = false;
        }
        let now = Instant::now();
        let measuring = self.arrive(messages, switched, &mut rows, now, cx);
        let slide = self.slide.and_then(|(from, at)| {
            slide_offset(animation_scale(cx), from, now.saturating_duration_since(at))
        });
        if slide.is_none() {
            self.slide = None;
        }
        if slide.is_some() || measuring.is_some() {
            window.request_animation_frame();
        }
        self.sync(open, rows);
        let queue_leaving = self.track_queue(messages, now, cx);
        let files_leaving = self.leaving_files.prune(animation_scale(cx), DURATION, now);
        if queue_leaving || files_leaving {
            window.request_animation_frame();
        }
        let view = f32::from(self.list.viewport_bounds().size.height);
        let seen = rows_in_view(&self.list, messages.len());
        let scrolled_away = is_scrolled_away(
            last_visible.is_some(),
            self.list.is_following_tail(),
            self.list.is_scrolled_to_end(),
            seen.map(|(_, last)| last),
            last_visible,
        );
        let (was_away, seq) = self.jump_anim.get();
        let jump_seq = if scrolled_away && !was_away {
            let next = seq.wrapping_add(1);
            self.jump_anim.set((true, next));
            next
        } else {
            if !scrolled_away && was_away {
                self.jump_anim.set((false, seq));
            }
            seq
        };
        let jump = scrolled_away.then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_3()
                .flex()
                .justify_center()
                .child(
                    div()
                        .relative()
                        .child(
                            Button::new("chat.jump_latest")
                                .custom(
                                    ButtonCustomVariant::new(cx)
                                        .color(t.bg_panel)
                                        .foreground(t.text)
                                        .hover(t.bg_hover)
                                        .active(t.bg_selected_muted),
                                )
                                .border_1()
                                .border_color(t.border_strong)
                                .size(px(36.))
                                .p_0()
                                .rounded_full()
                                .shadow_md()
                                .accessibility_label("Jump to latest")
                                .child(icon(IconName::ArrowDown, 16.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    haptic(Haptic::VirtualKey, cx);
                                    this.scroll_to_bottom(cx);
                                })),
                        )
                        .with_animation(
                            ("chat.jump.in", jump_seq),
                            motion(DURATION, STANDARD, cx),
                            |el, d| el.opacity(d).top(px(8. * (1. - d))),
                        ),
                )
        });
        let (rail, card) = self
            .rail
            .render(&turns_of(messages), seen, view, &t)
            .map_or((None, None), |(rail, card)| (Some(rail), card));
        if rail.is_none() {
            patchwork_mobile_shared::exclude_system_gesture(None, cx);
        }
        let rail_sweep = rail.is_some().then(|| {
            let on_update = cx.entity().downgrade();
            let on_open = cx.entity().downgrade();
            let on_close = cx.entity().downgrade();
            self.rail.sweep(
                move |_, cx| {
                    let _ = on_update.update(cx, |this, cx| {
                        this.arm_rail_idle(cx);
                        cx.notify();
                    });
                },
                move |_, cx| {
                    let _ = on_open.update(cx, |this, cx| {
                        this.rail.show();
                        this.arm_rail_idle(cx);
                        cx.notify();
                    });
                },
                move |_, cx| {
                    let _ = on_close.update(cx, |this, cx| {
                        this.rail.dismiss();
                        cx.notify();
                    });
                },
            )
        });
        // The turns button in the top bar brings the rail out, and the rail stays until the button
        // puts it away. It shows once there are turns enough for a rail.
        let turns = rail.is_some().then(|| {
            round_button("chat.turns", IconName::ListNumbers, "Turns", &t, cx).on_click(
                cx.listener(|this, _, _, cx| {
                    if this.rail.is_out() {
                        this.rail.hide();
                    } else {
                        this.rail.show();
                        this.arm_rail_idle(cx);
                    }
                    cx.notify();
                }),
            )
        });
        self.rail.sync(cx);
        self.sync_working_tick(running, cx);
        // The menu leaves the chat open behind it; going back closes it.
        let back =
            lead_button("chat.back", self.menu, &t, cx).on_click(cx.listener(|this, _, _, cx| {
                if this.menu {
                    cx.emit(ChatEvent::Menu);
                } else {
                    Session::close(cx);
                    cx.emit(ChatEvent::Back);
                }
            }));
        let (overscroll_offset, overscroll_moving) = self.overscroll.offset(Instant::now());
        if overscroll_moving || overscroll_offset != 0. {
            window.request_animation_frame();
        }
        let overscroll_edge = Overscroll::edge_band(overscroll_offset, &t);
        self.keyboard.hold_anchor(&self.list, window);
        let overscroll_listener = {
            let me = cx.entity().downgrade();
            self.overscroll.listener(self.list.clone(), move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.notify());
            })
        };
        v_flex()
            .relative()
            .size_full()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .top(px(overscroll_offset + slide.unwrap_or(0.)))
                            .children(measuring.map(|ix| self.measure_arrival(ix)))
                            .child(
                                list(self.list.clone(), {
                                    let view = Rc::clone(&self.view);
                                    let me = cx.entity().downgrade();
                                    let toggle: Toggle = Rc::new(move |key, _, cx| {
                                        // The screen may have closed since the row was drawn.
                                        let _ =
                                            me.update(cx, |this, cx| this.toggle_tools(key, cx));
                                    });
                                    move |ix, _, cx| row(ix, &view.borrow(), &toggle, cx)
                                })
                                .size_full()
                                .pt(px(HEADER_HEIGHT) + safe_top)
                                .pb_4(),
                            ),
                    )
                    .children(overscroll_edge)
                    .children(drafting.then(|| greeting(&t)))
                    .children(jump)
                    .children(rail_sweep)
                    .child(self.keyboard.listener())
                    .child(overscroll_listener)
                    .children(rail)
                    .children(card),
            )
            .child(self.composer(running, &t, window, cx))
            .child(header(back, &title, subtitle, pick, turns, safe_top, &t))
    }
}

/// What a new chat shows before its first message, as the Claude app greets one.
fn greeting(t: &Theme) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .px_8()
        .text_center()
        .text_size(px(patchwork_design_theme::fs_xl()))
        .text_color(t.text_muted)
        .child("How can I help?")
}

/// The chat the model sheet picks for, its agent and model now, and whether only its own agent
/// can be picked, as once its first turn ran. None with no chat open or drafted.
fn model_choice(cx: &App) -> Option<(ModelTarget, String, Option<String>, bool)> {
    let session = Session::get(cx);
    if let Some(chat) = session.chats.open_chat() {
        return Some((
            ModelTarget::Chat(chat.id.clone()),
            chat.agent.clone(),
            chat.model.clone(),
            !session.messages.list.is_empty(),
        ));
    }
    let draft = session.chats.draft.as_ref()?;
    let agent = draft
        .agent
        .clone()
        .or_else(|| session.agents.fallback().map(str::to_owned))?;
    Some((ModelTarget::Draft, agent, draft.model.clone(), false))
}

fn short_model(model: &str) -> &str {
    let model = model.trim();
    model.rsplit_once('/').map_or(model, |(_, tail)| tail)
}

fn header_subtitle(chat: Option<&Chat>) -> Option<String> {
    let chat = chat?;
    let base = match chat
        .model
        .as_deref()
        .map(short_model)
        .filter(|m| !m.is_empty())
    {
        Some(model) => model.to_owned(),
        None => patchwork_mobile_shared::agent_name(&chat.agent),
    };
    (!base.is_empty()).then_some(base)
}

/// The chat's top bar: a round back button, and the chat's title in the middle.
fn header(
    back: RoundButton,
    title: &str,
    subtitle: Option<String>,
    pick: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    end: Option<RoundButton>,
    top: gpui::Pixels,
    t: &Theme,
) -> impl IntoElement {
    let slot = || div().flex_none().w(px(TOUCH));
    let sub = subtitle.map(|text| {
        div()
            .min_w_0()
            .max_w_full()
            .truncate()
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(text)
    });
    let bar = h_flex()
        .h(px(HEADER_HEIGHT))
        .px_4()
        .pt_2()
        .gap_2()
        .items_center()
        .child(slot().child(back))
        .child(
            v_flex()
                .id("chat.header.model")
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .truncate()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(title.to_string()),
                )
                .children(sub)
                .when_some(pick, gpui::StatefulInteractiveElement::on_click),
        )
        .child(slot().children(end));
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .pt(top)
        .occlude()
        .bg(t.bg_app.opacity(HEADER_FILL))
        .child(bar)
}

/// The time above a group of messages, centered and quiet.
fn day_stamp(text: String, t: &Theme) -> Div {
    div()
        .w_full()
        .pt_2()
        .flex()
        .justify_center()
        .text_size(px(fs_xs()))
        .text_color(t.text_subtle)
        .child(text)
}

/// The most the draft grows to, in dp, with `available` dp of chat above the keyboard: what
/// leaves [`DRAFT_ROOM`] for the chat, between [`DRAFT_LEAST`] and [`DRAFT_MOST`].
fn draft_cap(available: f32) -> f32 {
    (available - DRAFT_ROOM).clamp(DRAFT_LEAST, DRAFT_MOST)
}

/// How many lines of the draft fit under its [`draft_cap`] for `available` dp of chat.
fn draft_lines(available: f32) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cap between 72 and 200 over a 24dp line"
    )]
    let lines = (draft_cap(available) / LINE).floor() as usize;
    lines.max(1)
}

/// The height of the chat above the keyboard: the window less its bars and the keyboard.
fn chat_room(window: &Window) -> f32 {
    let insets = window.insets().effective();
    f32::from(window.viewport_size().height - insets.top - insets.bottom)
}

/// How far the draft has faded in at its new place `elapsed` after the composer opened or
/// closed: it waits for the box to make some room, then eases in over the rest of the span.
fn morph_fade(scale: AnimationScale, elapsed: Duration) -> f32 {
    let Some(span) = timed(scale, GROW) else {
        return 1.;
    };
    let p = elapsed.as_secs_f32() / span.as_secs_f32();
    STANDARD.apply(((p - MORPH_WAIT) / (1. - MORPH_WAIT)).clamp(0., 1.))
}

/// The send or talk glyph in the composer's white button.
#[derive(Debug, Clone, Copy, Default)]
struct Swap {
    /// Whether the glyph shown is send, once there is one.
    shown: Option<bool>,
    /// The glyph fading out, whether it is send, and when it started to go.
    out: Option<(bool, Instant)>,
}

/// A height easing from one value to another.
#[derive(Debug, Clone, Copy)]
struct Grow {
    from: f32,
    to: f32,
    /// When it set out for `to`; none once it has never moved.
    since: Option<Instant>,
    span: Option<Duration>,
}

impl Default for Grow {
    fn default() -> Self {
        Self {
            from: 0.,
            to: 0.,
            since: None,
            span: Some(GROW),
        }
    }
}

impl Grow {
    fn scale(&mut self, scale: AnimationScale) {
        self.span = timed(scale, GROW);
    }

    /// The height to draw at `now`, and whether it is still on its way.
    fn at(self, now: Instant) -> (f32, bool) {
        let (Some(since), Some(span)) = (self.since, self.span) else {
            return (self.to, false);
        };
        let elapsed = now.duration_since(since);
        if elapsed >= span {
            return (self.to, false);
        }
        // A critically damped spring let go from rest: no bounce past the new height.
        let wt = SPRING * elapsed.as_secs_f32() * GROW.as_secs_f32() / span.as_secs_f32();
        let left = |wt: f32| (1. + wt) * (-wt).exp();
        let tail = left(SPRING * GROW.as_secs_f32());
        let left = ((left(wt) - tail) / (1. - tail)).clamp(0., 1.);
        (self.to + (self.from - self.to) * left, true)
    }

    /// Sets out for `to` from the height drawn at `now`; the first height is taken at once.
    fn toward(&mut self, to: f32, now: Instant) {
        if self.to <= 0. {
            self.to = to;
            self.from = to;
            return;
        }
        let (shown, _) = self.at(now);
        *self = Self {
            from: shown,
            to,
            since: Some(now),
            ..*self
        };
    }

    /// Stands at `to` at once, with nothing to ease.
    fn settle(&mut self, to: f32) {
        *self = Self {
            from: to,
            to,
            since: None,
            ..*self
        };
    }

    fn ease_to(&mut self, to: f32, now: Instant) {
        let (shown, _) = self.at(now);
        *self = Self {
            from: shown,
            to,
            since: Some(now),
            ..*self
        };
    }

    fn open_alpha(self, shown: f32) -> f32 {
        if self.from < 1. && self.to > 1. {
            (shown / self.to).clamp(0., 1.)
        } else {
            1.
        }
    }
}

impl ChatScreen {
    /// The box a reply is typed into, with + to pick files, the mic to hold while talking, and a
    /// white button that starts voice mode, or sends once there is something to send. In voice
    /// mode that button is the sphere, and Stop shows while the agent runs.
    ///
    /// As in the Claude app, an idle, empty composer is one pill with the placeholder between +
    /// and the buttons; once it is focused or holds something, the draft moves to its own line
    /// above a row of buttons, and the box eases to each new height.
    fn composer(
        &self,
        running: bool,
        t: &Theme,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let focused = self.draft.focus_handle(cx).is_focused(window);
        let phone = voice::has_phone(cx);
        let scale = animation_scale(cx);
        let still = scale.is_off();
        for grow in [&self.grow, &self.dock_grow] {
            let mut eased = grow.get();
            eased.scale(scale);
            grow.set(eased);
        }
        let pill = !focused && self.files.is_empty() && self.draft.read(cx).value().is_empty();
        if self.was_pill.replace(pill) != pill {
            self.morph.set((!still).then(Instant::now));
        }
        let fade = self.morph.get().map_or(1., |since| {
            morph_fade(scale, Instant::now().saturating_duration_since(since))
        });
        if fade < 1. {
            window.request_animation_frame();
        } else {
            self.morph.set(None);
        }
        let pinned = self.hold.get();
        // The composer lays out at its own height, which is measured, inside a box drawn at the
        // eased one and pinned to its bottom, so it opens upward like the Claude app's. A held
        // draft takes its new height at once, and grows to its text from the next layout on.
        let grow = Rc::clone(&self.grow);
        let hold = Rc::clone(&self.hold);
        let measure = canvas(
            move |bounds, window, _| {
                let natural = f32::from(bounds.size.height);
                let mut eased = grow.get();
                let moved = (natural - eased.to).abs() > 0.5;
                let snap = hold.replace(false);
                if snap || (still && moved) {
                    eased.settle(natural);
                    grow.set(eased);
                    window.refresh();
                } else if moved {
                    eased.toward(natural, Instant::now());
                    grow.set(eased);
                    window.refresh();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let measured = self.grow.get().to > 0.;
        let (height, easing) = self.grow.get().at(Instant::now());
        if easing {
            window.request_animation_frame();
        }
        let field = || {
            Textarea::new(&self.draft)
                .appearance(false)
                .p_0()
                .text_size(px(fs(16.)))
                .line_height(px(LINE))
                .text_color(t.text)
        };
        let quiet = |id: &'static str, glyph: IconName, cx: &mut Context<'_, Self>| {
            Button::new(id)
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(t.text)
                        .hover(t.bg_selected_muted)
                        .active(t.text.opacity(PRESSED)),
                )
                .size(px(DISC))
                .p_0()
                .flex_none()
                .rounded_full()
                .bg(t.bg_selected_muted)
                .child(icon(glyph, QUIET_GLYPH))
        };
        let add = phone.then(|| {
            quiet("composer.add", IconName::PlusBold, cx)
                .accessibility_label("Add files")
                .on_click(cx.listener(|_, _, window, cx| {
                    if !compat::gate("send attachments", Features::ATTACHMENTS, window, cx) {
                        return;
                    }
                    haptic(Haptic::VirtualKey, cx);
                    voice::pick_files(cx.weak_entity(), cx);
                }))
        });
        let model = model_choice(cx).map(|(target, agent, model, locked)| {
            let mark = patchwork_mobile_shared::agent_mark(&agent, model.as_deref(), QUIET_GLYPH);
            Button::new("composer.model")
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(t.text)
                        .hover(t.bg_selected_muted)
                        .active(t.text.opacity(PRESSED)),
                )
                .size(px(DISC))
                .p_0()
                .flex_none()
                .rounded_full()
                .bg(t.bg_selected_muted)
                .children(mark)
                .accessibility_label("Choose model")
                .on_click(move |_, window, cx| {
                    haptic(Haptic::VirtualKey, cx);
                    overlay::models(
                        target.clone(),
                        agent.clone(),
                        model.clone(),
                        locked,
                        window,
                        cx,
                    );
                })
        });
        let dictating = matches!(self.voice, Voice::Dictating { .. });
        // Held, not tapped: it listens from the press until the finger lifts, wherever it lifts.
        let something = !self.draft.read(cx).value().trim().is_empty()
            || self.files.iter().any(|file| file.data.is_ok());
        let mic = phone.then(|| {
            div()
                .flex_none()
                .rounded_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.dictate(cx)),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.stop_dictating(cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.stop_dictating(cx)),
                )
                .child(
                    quiet("composer.mic", IconName::MicrophoneBold, cx)
                        .accessibility_label("Hold to talk")
                        .when(dictating, |b| b.bg(t.text).text_color(t.bg_editor)),
                )
        });
        let talking = self.voice == Voice::Talking;
        let main = (!talking).then(|| {
            let (fill, glyph) = (t.text, t.bg_editor);
            let is_send = something || !phone;
            let (arrow, label, mode_id) = if is_send {
                (IconName::ArrowUpBold, "Send message", "send")
            } else {
                (IconName::WaveformBold, "Talk", "talk")
            };
            let blocked = !something && !phone;
            let glyph_el = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(arrow, SEND_GLYPH));
            let glyph_el = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(glyph_el)
                .with_animation(
                    SharedString::from(format!("composer.mode:{mode_id}")),
                    scaled(scale, DURATION, STANDARD),
                    |el, d| el.opacity(d).top(px(3. * (1. - d))),
                );
            let now = Instant::now();
            let mut swap = self.swap.get();
            if swap.shown.is_some_and(|was| was != is_send) {
                swap.out = Some((!is_send, now));
            }
            swap.shown = Some(is_send);
            let leaving = swap.out.and_then(|(was_send, since)| {
                let p = played(scale, DURATION, now.saturating_duration_since(since));
                (p < 1.).then(|| (was_send, STANDARD.apply(p)))
            });
            if leaving.is_none() {
                swap.out = None;
            } else {
                window.request_animation_frame();
            }
            self.swap.set(swap);
            let leaving = leaving.map(|(was_send, e)| {
                div()
                    .absolute()
                    .left_0()
                    .top(px(-3. * e))
                    .size(px(SEND_GLYPH))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(1. - e)
                    .child(icon(
                        if was_send {
                            IconName::ArrowUpBold
                        } else {
                            IconName::WaveformBold
                        },
                        SEND_GLYPH,
                    ))
            });
            let lift = self
                .sent_at
                .and_then(|at| send_lift(scale, now.saturating_duration_since(at)));
            if lift.is_some() {
                window.request_animation_frame();
            }
            let glyph_el = div()
                .relative()
                .size(px(SEND_GLYPH))
                .when_some(lift, |d, lift| d.top(px(-lift)))
                .child(glyph_el)
                .children(leaving);
            Button::new("composer.send")
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(glyph)
                        .hover(fill)
                        .active(fill.opacity(SEND_PRESSED)),
                )
                .size(px(DISC))
                .p_0()
                .flex_none()
                .rounded_full()
                .child(glyph_el)
                .disabled(blocked)
                .map(|b| {
                    if blocked {
                        b.bg(t.bg_selected_muted).text_color(t.text_subtle)
                    } else {
                        b.bg(fill).text_color(glyph)
                    }
                })
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if something || !phone {
                        haptic(Haptic::VirtualKey, cx);
                        this.send(window, cx);
                    } else {
                        this.toggle_talking(window, cx);
                    }
                }))
        });
        let sphere = talking.then(|| self.sphere_button(window, cx));
        let inline = div().flex_1().min_w_0().map(|d| {
            if phone {
                d.ml(px(-FIELD_PULL))
            } else {
                d.pl(px(FIELD_PAD - INSET))
            }
        });
        let row = h_flex()
            .items_center()
            .gap_2()
            .min_h(px(TARGET + 2. * INSET))
            .px(px(INSET + (TARGET - DISC) / 2.))
            .children(add)
            .children(model)
            .child(if pill {
                inline.opacity(fade).child(field())
            } else {
                div().flex_1()
            })
            .children(mic)
            .children(main)
            .children(sphere);
        let body = v_flex()
            .w_full()
            .child(measure)
            .when(
                !self.files.is_empty() || !self.leaving_files.is_empty(),
                |c| c.pt_3().child(self.chips(scale, cx)),
            )
            .map(|c| {
                if pill {
                    c
                } else if pinned {
                    c.child(
                        div()
                            .px(px(FIELD_PAD))
                            .pt_3()
                            .opacity(fade)
                            .child(div().h(px(LINE)).overflow_hidden().child(field())),
                    )
                } else {
                    c.child(div().px(px(FIELD_PAD)).pt_3().opacity(fade).child(field()))
                }
            })
            .child(row);
        let dock = self.dock(running, talking, t, cx);
        let now = Instant::now();
        if dock.is_none() {
            let mut eased = self.dock_grow.get();
            if eased.to > 0.5 {
                if still {
                    eased.settle(0.);
                } else {
                    eased.ease_to(0., now);
                }
                self.dock_grow.set(eased);
            }
        }
        let dock_state = self.dock_grow.get();
        let (dock_height, dock_easing) = dock_state.at(now);
        if dock_easing {
            window.request_animation_frame();
        }
        let dock_el = match dock {
            Some(sheet) => {
                let dock_grow = Rc::clone(&self.dock_grow);
                let measure_dock = canvas(
                    move |bounds, window, _| {
                        let natural = f32::from(bounds.size.height);
                        let mut eased = dock_grow.get();
                        if (natural - eased.to).abs() > 0.5 {
                            if still {
                                eased.settle(natural);
                            } else {
                                eased.ease_to(natural, Instant::now());
                            }
                            dock_grow.set(eased);
                            window.refresh();
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full();
                let inner = div()
                    .w_full()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(measure_dock)
                    .child(sheet);
                Some(
                    div()
                        .w_full()
                        .relative()
                        .overflow_hidden()
                        .h(px(dock_height.max(0.)))
                        .opacity(dock_state.open_alpha(dock_height))
                        .child(inner),
                )
            }
            None if dock_height > 0.5 || dock_easing => {
                Some(div().w_full().overflow_hidden().h(px(dock_height.max(0.))))
            }
            None => None,
        };
        div()
            .flex_none()
            .px_3()
            .pt_2()
            .pb_3()
            .children(dock_el)
            .child(
                div()
                    .id("composer")
                    .relative()
                    .overflow_hidden()
                    .rounded(px(COMPOSER_RADIUS))
                    .border_1()
                    .border_color(if focused {
                        t.border_strong
                    } else {
                        t.border_tint()
                    })
                    .bg(t.bg_tint())
                    .map(|c| {
                        if measured {
                            c.h(px(height + 2.))
                                .child(body.absolute().left_0().right_0().bottom_0())
                        } else {
                            c.child(body)
                        }
                    }),
            )
    }

    fn dock(
        &self,
        running: bool,
        talking: bool,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> Option<Div> {
        let messages = &Session::get(cx).messages.list;
        let now = now_ms();
        let activity = running.then(|| working_activity(messages, now));
        let items = if running && self.working_open {
            working_items(messages, now)
        } else {
            Vec::new()
        };
        let item_count = if running && !self.working_open {
            working_item_count(messages)
        } else {
            items.len()
        };
        let plan = running.then(|| plan_of(messages)).flatten();
        let waiting: Vec<&Message> = messages
            .iter()
            .filter(|m| m.status == MessageStatus::Queued)
            .collect();
        if activity.is_none() && waiting.is_empty() && self.queued_leaving.is_empty() {
            return None;
        }
        let leaving: Vec<(usize, &Message)> = self
            .queued_leaving
            .iter()
            .map(|((ix, m), _)| (*ix, m))
            .collect();
        let scroll: DockTap = {
            let me = cx.entity().downgrade();
            Rc::new(move |_, cx| {
                let _ = me.update(cx, ChatScreen::scroll_to_bottom);
            })
        };
        let stop: DockTap = Rc::new(|window, cx| {
            if !compat::gate("stop replies", Features::STREAMING, window, cx) {
                return;
            }
            haptic(Haptic::VirtualKey, cx);
            Session::stop(cx);
        });
        let toggle: DockTap = {
            let me = cx.entity().downgrade();
            Rc::new(move |_, cx| {
                haptic(Haptic::VirtualKey, cx);
                let _ = me.update(cx, |this, cx| {
                    this.queue_collapsed = !this.queue_collapsed;
                    cx.notify();
                });
            })
        };
        let work_toggle: DockTap = {
            let me = cx.entity().downgrade();
            Rc::new(move |_, cx| {
                haptic(Haptic::VirtualKey, cx);
                let _ = me.update(cx, |this, cx| {
                    this.working_open = !this.working_open;
                    cx.notify();
                });
            })
        };
        let plan_toggle: DockTap = {
            let me = cx.entity().downgrade();
            Rc::new(move |_, cx| {
                haptic(Haptic::VirtualKey, cx);
                let _ = me.update(cx, |this, cx| {
                    this.plan_open = !this.plan_open;
                    cx.notify();
                });
            })
        };
        let edit: QueuedEdit = {
            let me = cx.entity().downgrade();
            Rc::new(move |id, text, window, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.pull_queued_to_draft(id, &text, window, cx);
                });
            })
        };
        let work = activity.as_ref().map(|activity| ShownWork {
            activity,
            items: &items,
            item_count,
            open: self.working_open,
            plan: plan.map(|steps| (steps, self.plan_open)),
        });
        dock_sheet(
            work.as_ref(),
            !talking,
            &waiting,
            &leaving,
            self.queue_collapsed,
            running,
            DockHandlers {
                scroll: Some(scroll),
                work: Some(work_toggle),
                stop: Some(stop),
                toggle: Some(toggle),
                plan: Some(plan_toggle),
                edit: Some(edit),
            },
            t,
        )
    }

    /// The files picked for the next message, each with a remove control, in a row that scrolls.
    fn chips(&self, scale: AnimationScale, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let mut shown: Vec<(&Picked, Option<Instant>)> =
            self.files.iter().map(|file| (file, None)).collect();
        for ((ix, file), since) in self.leaving_files.iter() {
            shown.insert((*ix).min(shown.len()), (file, Some(*since)));
        }
        let now = Instant::now();
        let chips = shown.into_iter().map(|(file, leaving)| {
            let file_id = file.id;
            let (status, about) = match &file.data {
                Ok(data) => (AttachmentStatus::Complete, size_of(data.len())),
                Err(why) => (AttachmentStatus::Failed, (*why).to_string()),
            };
            let media = match &file.preview {
                Some(preview) => {
                    AttachmentMedia::new().src(ImageSource::Image(Arc::clone(preview)))
                }
                None => AttachmentMedia::new().child(icon(IconName::File, 16.)),
            };
            let preview_click = file
                .preview
                .clone()
                .filter(|_| leaving.is_none())
                .map(|preview| {
                    let title = file.name.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        haptic(Haptic::VirtualKey, cx);
                        overlay::image(title.clone(), Arc::clone(&preview), window, cx);
                    }
                });
            let chip = Attachment::new()
                .id(SharedString::from(format!("composer.file:{file_id}")))
                .status(status)
                .media(media)
                .content(
                    AttachmentContent::new()
                        .title(AttachmentTitle::new(file.name.clone()))
                        .description(AttachmentDescription::new(about).status(status)),
                )
                .when_some(preview_click, Attachment::on_click)
                .on_remove(cx.listener(move |this, _, _, cx| {
                    if let Some(ix) = this.files.iter().position(|f| f.id == file_id) {
                        let file = this.files.remove(ix);
                        this.leaving_files.push((ix, file), Instant::now());
                    }
                    cx.notify();
                }));
            let place = div().relative().flex_none().child(chip);
            match leaving {
                Some(since) => {
                    let e = STANDARD.apply(played(
                        scale,
                        DURATION,
                        now.saturating_duration_since(since),
                    ));
                    place
                        .opacity(1. - e)
                        .top(px(CHIP_RISE * e))
                        .into_any_element()
                }
                None => place
                    .with_animation(
                        ("composer.chip.in", file_id),
                        scaled(scale, DURATION, STANDARD),
                        |el, d| el.opacity(d).top(px(CHIP_RISE * (1. - d))),
                    )
                    .into_any_element(),
            }
        });
        AttachmentGroup::new("composer.files")
            .px(px(INSET + 4.))
            .children(chips)
    }

    /// The sphere that stands for the white button in voice mode: it turns faster as the voice
    /// gets louder, and a tap ends voice mode. Its frames are as many pixels across as it is on
    /// screen, so nothing resizes them.
    fn sphere_button(&self, window: &Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let (pixels, side) = sphere_size(window);
        let frames = sphere::frames(pixels, cx);
        let drawn = frames.map(|frames| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "a loop fraction times a small frame count"
            )]
            let at = ((self.sphere.1 * sphere::FRAMES as f32) as usize).min(frames.len() - 1);
            img(ImageSource::Render(Arc::clone(&frames[at])))
                .absolute()
                .size(px(side))
                .top(px((DISC - side) / 2.))
                .left(px((DISC - side) / 2.))
        });
        div()
            .id("composer.sphere")
            .relative()
            .flex_none()
            .size(px(DISC))
            .rounded_full()
            .children(drawn)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_talking(window, cx)))
            .with_animation(
                "composer.sphere.in",
                motion(DURATION, STANDARD, cx),
                |el, d| el.opacity(d).top(px(4. * (1. - d))),
            )
    }

    /// Moves the sphere on by the time since its last frame, faster as the voice gets louder,
    /// and asks for the next frame while voice mode lasts.
    fn advance_sphere(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.voice != Voice::Talking {
            return;
        }
        let now = Instant::now();
        let level = self.speech.read(cx).levels().last().unwrap_or(0.);
        let step = now
            .duration_since(self.sphere.0)
            .as_secs_f32()
            .min(MOST_STEP);
        let turn = step * (1. + (SPHERE_SPEED - 1.) * level) / sphere::LOOP_SECS;
        self.sphere = (now, (self.sphere.1 + turn).fract());
        window.request_animation_frame();
    }
}

/// Whether the open chat's agent is working, so a message sent now waits for it.
fn running(cx: &App) -> bool {
    Session::get(cx)
        .chats
        .open_chat()
        .is_some_and(|c| c.status == ChatStatus::Running)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivityTone {
    Working,
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkingActivity {
    label: String,
    tone: ActivityTone,
    elapsed: Option<String>,
}

type DockTap = Rc<dyn Fn(&mut Window, &mut App)>;
type ShownPlan<'a> = (&'a [PlanStep], bool);

struct ShownWork<'a> {
    activity: &'a WorkingActivity,
    items: &'a [WorkingItem],
    item_count: usize,
    open: bool,
    plan: Option<ShownPlan<'a>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkingItem {
    label: String,
    detail: Option<String>,
    tone: ActivityTone,
    elapsed: Option<String>,
    background: bool,
}
type QueuedEdit = Rc<dyn Fn(String, String, &mut Window, &mut App)>;

#[derive(Default)]
struct DockHandlers {
    scroll: Option<DockTap>,
    work: Option<DockTap>,
    stop: Option<DockTap>,
    toggle: Option<DockTap>,
    plan: Option<DockTap>,
    edit: Option<QueuedEdit>,
}

fn single_line(text: &str) -> String {
    let mut words = text.split_whitespace();
    let Some(first) = words.next() else {
        return String::new();
    };
    let mut line = String::with_capacity(text.len());
    line.push_str(first);
    for word in words {
        line.push(' ');
        line.push_str(word);
    }
    line
}

fn working_activity(messages: &[Message], now: u64) -> WorkingActivity {
    let latest = messages
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued);
    let started_at = latest
        .map(|m| m.created_at)
        .filter(|&ts| ts > 0)
        .or_else(|| {
            messages
                .iter()
                .rev()
                .find(|m| m.status != MessageStatus::Queued && m.created_at > 0)
                .map(|m| m.created_at)
        });
    let elapsed = started_at
        .filter(|&ts| now >= ts)
        .map(|ts| full_elapsed(now - ts));
    let (label, tone) = match latest {
        Some(m) if m.role == Role::Assistant => {
            if let Some(questions) = m.parts.iter().rev().find_map(|p| match p {
                Part::Approval {
                    state: ApprovalState::Pending,
                    questions,
                    ..
                } => Some(!questions.is_empty()),
                _ => None,
            }) {
                let label = if questions {
                    "Waiting for answer…"
                } else {
                    "Waiting for approval…"
                };
                (label.to_string(), ActivityTone::Waiting)
            } else if m.parts.iter().any(|p| {
                matches!(
                    p,
                    Part::Tool {
                        status: ToolStatus::Running,
                        ..
                    }
                )
            }) {
                ("Working…".to_string(), ActivityTone::Working)
            } else {
                let label = match m.parts.last() {
                    Some(Part::Reasoning { .. }) => "Thinking…",
                    Some(Part::Text { text }) if !text.trim().is_empty() => "Responding…",
                    _ => "Working…",
                };
                (label.to_string(), ActivityTone::Working)
            }
        }
        Some(_) => ("Thinking…".to_string(), ActivityTone::Working),
        None => ("Working…".to_string(), ActivityTone::Working),
    };
    WorkingActivity {
        label,
        tone,
        elapsed,
    }
}

fn tool_label(name: &str, summary: &str) -> String {
    let s = single_line(summary);
    if !s.is_empty() {
        return s;
    }
    let n = single_line(name);
    if n.is_empty() {
        "Running tool…".to_string()
    } else {
        n
    }
}

fn working_item_count(messages: &[Message]) -> usize {
    let tools = messages
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)
        .filter(|m| m.role == Role::Assistant)
        .map_or(0, |m| {
            m.parts
                .iter()
                .filter(|p| {
                    matches!(
                        p,
                        Part::Tool {
                            status: ToolStatus::Running,
                            ..
                        }
                    )
                })
                .count()
        });
    tools
        + messages
            .iter()
            .filter(|m| m.status != MessageStatus::Queued)
            .map(|m| m.background.len())
            .sum::<usize>()
}

fn working_items(messages: &[Message], now: u64) -> Vec<WorkingItem> {
    let latest = messages
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)
        .filter(|m| m.role == Role::Assistant);
    let mut items: Vec<WorkingItem> = latest
        .map(|m| {
            m.parts
                .iter()
                .filter_map(|p| match p {
                    Part::Tool {
                        status: ToolStatus::Running,
                        name,
                        summary,
                        ..
                    } => Some(WorkingItem {
                        label: tool_label(name, summary),
                        detail: None,
                        tone: ActivityTone::Working,
                        elapsed: None,
                        background: false,
                    }),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    items.extend(
        messages
            .iter()
            .filter(|m| m.status != MessageStatus::Queued)
            .flat_map(|m| &m.background)
            .map(|task| {
                let label = single_line(&task.description);
                WorkingItem {
                    label: if label.is_empty() {
                        "Background task".to_string()
                    } else {
                        label
                    },
                    detail: task
                        .summary
                        .as_deref()
                        .map(single_line)
                        .filter(|s| !s.is_empty()),
                    tone: if task.waiting {
                        ActivityTone::Waiting
                    } else {
                        ActivityTone::Working
                    },
                    elapsed: (task.started_at > 0 && now >= task.started_at)
                        .then(|| full_elapsed(now - task.started_at)),
                    background: true,
                }
            }),
    );
    items
}

fn queued_display(m: &Message) -> (String, usize) {
    let mut parts = m.parts.iter().filter_map(|p| match p {
        Part::Text { text } => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        }
        _ => None,
    });
    let mut text = parts.next().unwrap_or_default().to_string();
    for part in parts {
        text.push('\n');
        text.push_str(part);
    }
    (text, m.attachments.len())
}

fn working_bar(
    work: &ShownWork<'_>,
    show_stop: bool,
    handlers: (Option<DockTap>, Option<DockTap>, Option<DockTap>),
    t: &Theme,
) -> Div {
    let (on_work, on_scroll, on_stop) = handlers;
    let activity = work.activity;
    let more = work.item_count;
    let open = work.open && more > 0;
    let on_status = if more > 0 { on_work } else { on_scroll.clone() };
    let dot = match activity.tone {
        ActivityTone::Working => live_dot("working.dot", t).into_any_element(),
        ActivityTone::Waiting => div()
            .flex_none()
            .size(px(6.))
            .rounded_full()
            .bg(t.warning)
            .into_any_element(),
    };
    let label_color = match activity.tone {
        ActivityTone::Working => t.text,
        ActivityTone::Waiting => t.warning,
    };
    let status = h_flex()
        .id("working.status")
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .py_0p5()
        .rounded(px(8.))
        .cursor_pointer()
        .active(|s| s.opacity(0.75))
        .when_some(on_status, |d, f| {
            d.on_click(move |_, window, cx| f(window, cx))
        })
        .child(
            div()
                .flex_none()
                .w(px(14.))
                .flex()
                .justify_center()
                .child(dot),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(fs_sm()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(label_color)
                .child(activity.label.clone()),
        )
        .when(more > 0, |d| {
            d.child(
                div()
                    .flex_none()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
                    .font_features(tabular_figures())
                    .child(format!("+{more}")),
            )
        })
        .when(more > 0, |d| {
            d.child(
                icon(
                    if open {
                        IconName::CaretUp
                    } else {
                        IconName::CaretDown
                    },
                    13.,
                )
                .flex_none()
                .text_color(t.text_muted),
            )
        });
    let stop = show_stop.then(|| {
        h_flex()
            .id("working.stop")
            .flex_none()
            .h(px(28.))
            .px_2p5()
            .gap_1p5()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(t.danger_soft)
            .text_color(t.danger)
            .cursor_pointer()
            .hover(|s| s.bg(t.danger.opacity(0.22)))
            .active(|s| s.bg(t.danger.opacity(0.3)))
            .when_some(on_stop, |d, f| {
                d.on_click(move |_, window, cx| f(window, cx))
            })
            .child(div().size(px(STOP_SQUARE)).rounded(px(2.)).bg(t.danger))
            .child(
                div()
                    .text_size(px(fs_xs()))
                    .line_height(px(fs_xs()))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Stop"),
            )
    });
    let bar = h_flex()
        .w_full()
        .min_h(px(40.))
        .px_3()
        .py_1p5()
        .gap_2()
        .items_center()
        .child(status)
        .child(
            h_flex()
                .flex_none()
                .items_center()
                .gap_2()
                .children(activity.elapsed.as_ref().map(|elapsed| {
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .font_features(tabular_figures())
                        .child(elapsed.clone())
                }))
                .children(stop),
        );
    let list = open.then(|| {
        v_flex()
            .id("working.items")
            .relative()
            .w_full()
            .max_h(px(PLAN_MAX_H))
            .overflow_y_scroll()
            .gap_1p5()
            .px_3()
            .pb_2p5()
            .text_size(px(fs_sm()))
            .children(work.items.iter().enumerate().map(|(i, item)| {
                let mark = div().flex_none().mt_0p5().child(match item.tone {
                    ActivityTone::Working => Spinner::new()
                        .with_size(px(14.))
                        .color(t.accent_text)
                        .into_any_element(),
                    ActivityTone::Waiting => div()
                        .size(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(6.)).rounded_full().bg(t.warning))
                        .into_any_element(),
                });
                let tap = (!item.background).then(|| on_scroll.clone()).flatten();
                h_flex()
                    .id(("working.item", i))
                    .items_start()
                    .gap_2()
                    .when_some(tap, |d, f| {
                        d.cursor_pointer()
                            .active(|s| s.opacity(0.75))
                            .on_click(move |_, window, cx| f(window, cx))
                    })
                    .child(mark)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(match item.tone {
                                        ActivityTone::Working => t.text,
                                        ActivityTone::Waiting => t.warning,
                                    })
                                    .child(item.label.clone()),
                            )
                            .children(item.detail.as_ref().map(|detail| {
                                div()
                                    .truncate()
                                    .text_size(px(fs_xs()))
                                    .text_color(t.text_muted)
                                    .child(detail.clone())
                            })),
                    )
                    .children(item.elapsed.as_ref().map(|elapsed| {
                        div()
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_subtle)
                            .font_features(tabular_figures())
                            .child(elapsed.clone())
                    }))
            }))
            .map(|items| {
                animated("working.items.in", items, DOCK_ROW, DECELERATED, |el, d| {
                    el.opacity(d).top(px(4. * (1. - d)))
                })
            })
    });
    v_flex().w_full().child(bar).children(list)
}

fn plan_of(messages: &[Message]) -> Option<&[PlanStep]> {
    let last = messages
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)?;
    if last.role != Role::Assistant {
        return None;
    }
    last.parts
        .iter()
        .rev()
        .find_map(|p| match p {
            Part::Plan { steps } => Some(steps.as_slice()),
            _ => None,
        })
        .filter(|steps| !steps.is_empty())
}

fn plan_done(steps: &[PlanStep]) -> usize {
    steps
        .iter()
        .filter(|s| s.status == PlanStepStatus::Completed)
        .count()
}

fn plan_current(steps: &[PlanStep]) -> Option<&PlanStep> {
    steps
        .iter()
        .rev()
        .find(|s| s.status == PlanStepStatus::InProgress)
        .or_else(|| steps.iter().find(|s| s.status == PlanStepStatus::Pending))
}

fn plan_step_icon(status: PlanStepStatus, t: &Theme) -> AnyElement {
    let slot = div().flex_none().mt_0p5();
    match status {
        PlanStepStatus::Completed => slot
            .child(icon(IconName::Check, 14.).text_color(t.accent_text))
            .into_any_element(),
        PlanStepStatus::InProgress => slot
            .child(Spinner::new().with_size(px(14.)).color(t.accent_text))
            .into_any_element(),
        PlanStepStatus::Pending | PlanStepStatus::Unknown => slot
            .child(icon(IconName::Circle, 14.).text_color(t.text_subtle))
            .into_any_element(),
    }
}

fn plan_tray(steps: &[PlanStep], open: bool, on_toggle: Option<DockTap>, t: &Theme) -> Div {
    let done = plan_done(steps);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a plan has far fewer steps than an f32 holds exactly"
    )]
    let percent = done as f32 * 100. / steps.len() as f32;
    let header = h_flex()
        .id("plan.toggle")
        .w_full()
        .min_h(px(40.))
        .px_3()
        .py_1p5()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .active(|s| s.opacity(0.75))
        .when_some(on_toggle, |d, f| {
            d.on_click(move |_, window, cx| f(window, cx))
        })
        .child(
            div()
                .flex_none()
                .text_size(px(fs_sm()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text)
                .font_features(tabular_figures())
                .child(format!("Tasks {done}/{}", steps.len())),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .children(plan_current(steps).map(|s| single_line(&s.text))),
        )
        .child(
            Progress::new("plan.progress")
                .small()
                .value(percent)
                .color(t.accent_text)
                .flex_none()
                .w_16(),
        )
        .child(
            icon(
                if open {
                    IconName::CaretUp
                } else {
                    IconName::CaretDown
                },
                13.,
            )
            .flex_none()
            .text_color(t.text_muted),
        );
    let list = open.then(|| {
        v_flex()
            .id("plan.steps")
            .relative()
            .w_full()
            .max_h(px(PLAN_MAX_H))
            .overflow_y_scroll()
            .gap_1p5()
            .px_3()
            .pb_2p5()
            .text_size(px(fs_sm()))
            .children(steps.iter().map(|step| {
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(plan_step_icon(step.status, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(if step.status == PlanStepStatus::Completed {
                                t.text_muted
                            } else {
                                t.text
                            })
                            .child(step.text.clone()),
                    )
            }))
            .map(|steps| {
                animated("plan.steps.in", steps, DOCK_ROW, DECELERATED, |el, d| {
                    el.opacity(d).top(px(4. * (1. - d)))
                })
            })
    });
    v_flex().w_full().child(header).children(list)
}

fn queued_tray(
    waiting: &[&Message],
    leaving: &[(usize, &Message)],
    collapsed: bool,
    show_steer: bool,
    on_toggle: Option<DockTap>,
    on_edit: Option<&QueuedEdit>,
    t: &Theme,
) -> Div {
    let multi = waiting.len() > 1;
    let header = multi.then(|| {
        h_flex()
            .id("queued.toggle")
            .w_full()
            .px_3()
            .py_1p5()
            .items_center()
            .justify_between()
            .bg(t.bg_editor.opacity(0.35))
            .cursor_pointer()
            .hover(|s| s.bg(t.bg_hover.opacity(0.35)))
            .active(|s| s.bg(t.bg_hover.opacity(0.5)))
            .when_some(on_toggle, |d, f| {
                d.on_click(move |_, window, cx| f(window, cx))
            })
            .child(
                div()
                    .text_size(px(fs_xs()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_muted)
                    .child(format!("Up next · {} queued", waiting.len())),
            )
            .child(
                icon(
                    if collapsed {
                        IconName::CaretDown
                    } else {
                        IconName::CaretUp
                    },
                    13.,
                )
                .text_color(t.text_muted),
            )
    });
    let folded = multi && collapsed;
    let visible = if folded { &waiting[..1] } else { waiting };
    let mut shown: Vec<(&Message, bool)> = visible.iter().map(|m| (*m, false)).collect();
    for (ix, m) in leaving {
        if !folded || *ix == 0 {
            shown.insert((*ix).min(shown.len()), (*m, true));
        }
    }
    let mut rows = v_flex().w_full();
    for (i, (m, gone)) in shown.into_iter().enumerate() {
        if i > 0 {
            rows = rows.child(div().h(px(1.)).w_full().bg(t.border.opacity(0.45)));
        }
        let (text, attachments) = queued_display(m);
        let edit_text = text.clone();
        let (steer_id, drop_id) = (m.id.clone(), m.id.clone());
        let body = v_flex()
            .id(SharedString::from(format!("queued.edit:{}", m.id)))
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .rounded(px(6.))
            .cursor_pointer()
            .active(|s| s.opacity(0.7))
            .when_some(on_edit.filter(|_| !gone).cloned(), |d, f| {
                let id = m.id.clone();
                let raw = text.clone();
                d.on_click(move |_, window, cx| f(id.clone(), raw.clone(), window, cx))
            })
            .when(!multi, |d| {
                d.child(
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child("Up next"),
                )
            })
            .map(|d| {
                if !text.is_empty() {
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_size(px(fs_sm()))
                            .text_color(t.text)
                            .child(text),
                    )
                    .when(attachments > 0, |d| {
                        d.child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_subtle)
                                .child(icon(IconName::Paperclip, 12.))
                                .child(count(attachments, "attachment", "attachments")),
                        )
                    })
                } else if attachments > 0 {
                    d.child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child(icon(IconName::Paperclip, 13.))
                            .child(count(attachments, "attachment", "attachments")),
                    )
                } else {
                    d.child(
                        div()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child("Queued message"),
                    )
                }
            });
        let steer = show_steer.then(|| {
            h_flex()
                .id(SharedString::from(format!("queued.steer:{}", m.id)))
                .flex_none()
                .h(px(30.))
                .px_2p5()
                .gap_1()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(t.bg_accent_soft)
                .text_color(t.accent_text)
                .cursor_pointer()
                .hover(|s| s.bg(t.accent.opacity(0.24)))
                .active(|s| s.bg(t.accent.opacity(0.32)))
                .when(!gone, |d| {
                    d.on_click(move |_, window, cx| {
                        if !compat::gate("steer queued messages", Features::TURN_QUEUE, window, cx)
                        {
                            return;
                        }
                        haptic(Haptic::VirtualKey, cx);
                        Session::steer(steer_id.clone(), cx);
                    })
                })
                .child(icon(IconName::ArrowRight, 12.))
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .font_weight(FontWeight::MEDIUM)
                        .child("Steer"),
                )
        });
        let edit = on_edit.cloned().map(|f| {
            let id = m.id.clone();
            let raw = edit_text;
            div()
                .id(SharedString::from(format!("queued.edit_button:{}", m.id)))
                .flex()
                .flex_none()
                .size(px(30.))
                .items_center()
                .justify_center()
                .rounded_full()
                .text_color(t.text_muted)
                .cursor_pointer()
                .hover(|s| s.bg(t.bg_hover).text_color(t.text))
                .active(|s| s.bg(t.text.opacity(PRESSED)))
                .when(!gone, |d| {
                    d.on_click(move |_, window, cx| f(id.clone(), raw.clone(), window, cx))
                })
                .child(icon(IconName::PencilSimple, 14.))
        });
        let drop = div()
            .id(SharedString::from(format!("queued.drop:{}", m.id)))
            .flex()
            .flex_none()
            .size(px(30.))
            .items_center()
            .justify_center()
            .rounded_full()
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover(|s| s.bg(t.bg_hover).text_color(t.text))
            .active(|s| s.bg(t.text.opacity(PRESSED)))
            .when(!gone, |d| {
                d.on_click(move |_, window, cx| {
                    if !compat::gate("unqueue messages", Features::TURN_QUEUE, window, cx) {
                        return;
                    }
                    haptic(Haptic::VirtualKey, cx);
                    Session::unqueue(drop_id.clone(), cx);
                })
            })
            .child(icon(IconName::X, 14.));
        let row = h_flex()
            .relative()
            .w_full()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .child(body)
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap_1p5()
                    .children(edit)
                    .children(steer)
                    .child(drop),
            );
        rows = rows.child(if gone {
            animated(
                SharedString::from(format!("dock.queued.out:{}", m.id)),
                row,
                DOCK_ROW,
                STANDARD,
                |el, d| el.opacity(1. - d).top(px(-6. * d)),
            )
        } else {
            animated(
                SharedString::from(format!("dock.queued.in:{}", m.id)),
                row,
                DOCK_ROW,
                DECELERATED,
                |el, d| el.opacity(d).top(px(6. * (1. - d))),
            )
        });
    }
    v_flex().w_full().children(header).child(rows)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the dock's parts, each drawn as the screen holds it"
)]
fn dock_sheet(
    working: Option<&ShownWork<'_>>,
    show_stop: bool,
    waiting: &[&Message],
    leaving: &[(usize, &Message)],
    queue_collapsed: bool,
    show_steer: bool,
    handlers: DockHandlers,
    t: &Theme,
) -> Option<Div> {
    let plan = working.and_then(|w| w.plan);
    let activity = working.map(|w| w.activity);
    let queue = !waiting.is_empty() || !leaving.is_empty();
    if activity.is_none() && !queue {
        return None;
    }
    let divider = || div().h(px(1.)).w_full().bg(t.border.opacity(0.6));
    let plan_after_activity = activity.is_some() && plan.is_some();
    let queue_after = (activity.is_some() || plan.is_some()) && queue;
    Some(
        v_flex()
            .w_full()
            .mb_2()
            .rounded(px(DOCK_RADIUS))
            .border_1()
            .border_color(t.border_tint())
            .bg(t.bg_panel)
            .overflow_hidden()
            .children(working.map(|w| {
                working_bar(
                    w,
                    show_stop,
                    (handlers.work, handlers.scroll, handlers.stop),
                    t,
                )
            }))
            .when(plan_after_activity, |d| d.child(divider()))
            .children(plan.map(|(steps, open)| plan_tray(steps, open, handlers.plan, t)))
            .when(queue_after, |d| d.child(divider()))
            .when(queue, |d| {
                d.child(queued_tray(
                    waiting,
                    leaving,
                    queue_collapsed,
                    show_steer,
                    handlers.toggle,
                    handlers.edit.as_ref(),
                    t,
                ))
            }),
    )
}

#[cfg(test)]
fn queued(messages: &[Message], t: &Theme) -> Option<impl IntoElement> {
    let waiting: Vec<&Message> = messages
        .iter()
        .filter(|m| m.status == MessageStatus::Queued)
        .collect();
    dock_sheet(
        None,
        false,
        &waiting,
        &[],
        false,
        true,
        DockHandlers::default(),
        t,
    )
}

/// How many pixels across the sphere's frames are on this window's screen, and how wide that is
/// in points: a whole number of pixels, so the frames land on them exactly.
fn sphere_size(window: &Window) -> (usize, f32) {
    let scale = window.scale_factor();
    let pixels = (DISC * scale).round().max(1.);
    // A small whole number after the round.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded, at least 1"
    )]
    (pixels as usize, pixels / scale)
}

fn image_format_of(name: &str, bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.is_empty() {
        return None;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(ImageFormat::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(ImageFormat::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(ImageFormat::Webp);
    }
    if bytes.starts_with(b"BM") {
        return Some(ImageFormat::Bmp);
    }
    if bytes.starts_with(&[b'I', b'I', 42, 0]) || bytes.starts_with(&[b'M', b'M', 0, 42]) {
        return Some(ImageFormat::Tiff);
    }
    if bytes.starts_with(&[0, 0, 1, 0]) {
        return Some(ImageFormat::Ico);
    }
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        "svg" => Some(ImageFormat::Svg),
        "bmp" => Some(ImageFormat::Bmp),
        "tif" | "tiff" => Some(ImageFormat::Tiff),
        "ico" => Some(ImageFormat::Ico),
        _ => None,
    }
}

fn is_image_name(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "svg"
            | "bmp"
            | "tif"
            | "tiff"
            | "ico"
            | "heic"
            | "heif"
            | "avif"
    )
}

/// The names of the files a message was sent with, each after a paperclip.
fn sent_files(names: &[String], t: &Theme) -> Div {
    v_flex()
        .gap_1()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .children(names.iter().map(|name| {
            let glyph = if is_image_name(name) {
                IconName::Image
            } else {
                IconName::Paperclip
            };
            h_flex()
                .gap_1p5()
                .min_w_0()
                .child(icon(glyph, 14.))
                .child(div().min_w_0().truncate().child(name.clone()))
        }))
}

/// `said` after the draft's `base`, with a space between when both have words.
fn joined(base: &str, said: &str) -> String {
    let said = said.trim();
    if base.trim().is_empty() {
        said.to_owned()
    } else if said.is_empty() {
        base.to_owned()
    } else if base.ends_with(char::is_whitespace) {
        format!("{base}{said}")
    } else {
        format!("{base} {said}")
    }
}

/// `bytes` as a short size, such as `2.4 MB` or `812 KB`.
fn size_of(bytes: usize) -> String {
    const KB: f64 = 1024.;
    #[expect(clippy::cast_precision_loss, reason = "a file's size, shown rounded")]
    let bytes = bytes as f64;
    if bytes >= KB * KB {
        format!("{:.1} MB", bytes / KB / KB)
    } else {
        format!("{:.0} KB", (bytes / KB).ceil())
    }
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum Block<'a> {
    Text(&'a str),
    Tools(Vec<&'a str>),
    Approval(&'a str),
    Error(&'a str),
    Unsupported,
}

#[cfg(test)]
fn blocks(parts: &[Part]) -> Vec<Block<'_>> {
    rich_blocks(parts)
        .into_iter()
        .map(|block| match block {
            RichBlock::Text(text) => Block::Text(text),
            RichBlock::Tools(calls) => Block::Tools(calls.into_iter().map(|c| c.summary).collect()),
            RichBlock::Approval(title) => Block::Approval(title),
            RichBlock::Error(text) => Block::Error(text),
            RichBlock::Unsupported => Block::Unsupported,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ToolCall<'a> {
    name: &'a str,
    summary: &'a str,
    status: ToolStatus,
    output: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RichBlock<'a> {
    Text(&'a str),
    Tools(Vec<ToolCall<'a>>),
    Approval(&'a str),
    Error(&'a str),
    Unsupported,
}

fn rich_blocks(parts: &[Part]) -> Vec<RichBlock<'_>> {
    let mut out: Vec<RichBlock<'_>> = Vec::new();
    for part in parts {
        let block = match part {
            Part::Text { text } => RichBlock::Text(text),
            Part::Tool {
                name,
                summary,
                status,
                output,
                ..
            } => {
                let call = ToolCall {
                    name,
                    summary,
                    status: *status,
                    output,
                };
                if let Some(RichBlock::Tools(calls)) = out.last_mut() {
                    calls.push(call);
                    continue;
                }
                RichBlock::Tools(vec![call])
            }
            Part::Approval { title, .. } => RichBlock::Approval(title),
            Part::Error { text } => RichBlock::Error(text),
            Part::Unknown { .. } => RichBlock::Unsupported,
            Part::Reasoning { .. } | Part::Plan { .. } => continue,
        };
        out.push(block);
    }
    out
}

fn clip_tool_output(output: &str) -> Cow<'_, str> {
    let trimmed = output.trim();
    if trimmed.len() <= TOOL_OUTPUT_MAX {
        return Cow::Borrowed(trimmed);
    }
    let end = (0..=TOOL_OUTPUT_MAX)
        .rev()
        .find(|&i| trimmed.is_char_boundary(i))
        .unwrap_or(0);
    Cow::Owned(format!("{}…", &trimmed[..end]))
}

/// A quote: a thin bar in `bar` down the left, a quiet heading, and a line under it.
fn quote(heading: impl IntoElement, body: impl IntoElement, bar: Hsla, t: &Theme) -> Div {
    h_flex()
        .items_stretch()
        .min_w_0()
        .gap_3()
        .child(div().flex_none().w(px(2.)).rounded_full().bg(bar))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .py_0p5()
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(heading),
                )
                .child(body),
        )
}

fn tools(
    calls: &[ToolCall<'_>],
    message_id: &str,
    block_ix: usize,
    open_keys: &BTreeSet<String>,
    toggle: &Toggle,
    t: &Theme,
) -> impl IntoElement {
    let key = tools_key(message_id, block_ix);
    let open = open_keys.contains(&key);
    let running_count = calls
        .iter()
        .filter(|c| c.status == ToolStatus::Running)
        .count();
    let error_count = calls
        .iter()
        .filter(|c| c.status == ToolStatus::Failed)
        .count();
    let bar = if error_count > 0 {
        t.danger
    } else if running_count > 0 {
        t.accent_text
    } else {
        t.border_strong
    };
    let start = if open {
        0
    } else {
        calls.len().saturating_sub(1)
    };
    let title = if running_count > 0 {
        format!("Running {}", count(calls.len(), "tool", "tools"))
    } else {
        format!("Ran {}", count(calls.len(), "tool", "tools"))
    };
    let heading = h_flex()
        .items_center()
        .gap_1p5()
        .child(title)
        .when(running_count > 0, |h| {
            h.child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .px_1p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(t.bg_accent_soft)
                    .text_color(t.accent_text)
                    .child(Spinner::new().with_size(px(10.)).color(t.accent_text))
                    .child(format!("{running_count} running")),
            )
        })
        .when(error_count > 0, |h| {
            h.child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .px_1p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(t.danger_soft)
                    .text_color(t.danger)
                    .child(icon(IconName::XCircle, 10.))
                    .child(format!("{error_count} failed")),
            )
        })
        .child(icon(
            if open {
                IconName::CaretDown
            } else {
                IconName::CaretRight
            },
            12.,
        ));
    let rows = calls[start..].iter().enumerate().map(|(offset, call)| {
        let call_ix = start + offset;
        let out_key = tool_output_key(message_id, block_ix, call_ix);
        let has_output = !call.output.trim().is_empty();
        let out_open = has_output && open_keys.contains(&out_key);
        let status_icon = match call.status {
            ToolStatus::Running => Spinner::new()
                .with_size(px(12.))
                .color(t.accent_text)
                .into_any_element(),
            ToolStatus::Failed => icon(IconName::XCircle, 12.)
                .text_color(t.danger)
                .into_any_element(),
            ToolStatus::Done | ToolStatus::Unknown => icon(IconName::Check, 12.)
                .text_color(t.text_subtle)
                .into_any_element(),
        };
        let label_color = match call.status {
            ToolStatus::Failed => t.danger,
            ToolStatus::Running => t.text,
            ToolStatus::Done | ToolStatus::Unknown => t.text_muted,
        };
        let header_row = h_flex()
            .id(SharedString::from(format!("message.tool:{out_key}")))
            .items_center()
            .gap_1p5()
            .min_w_0()
            .when(has_output, |r| {
                let toggle = Rc::clone(toggle);
                let out_key = out_key.clone();
                r.cursor_pointer().on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    toggle(&out_key, window, cx);
                })
            })
            .child(div().flex_none().child(status_icon))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(font_mono())
                    .text_size(px(fs_xs()))
                    .text_color(label_color)
                    .child(tool_label(call.name, call.summary)),
            )
            .when(has_output, |r| {
                r.child(
                    icon(
                        if out_open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretRight
                        },
                        11.,
                    )
                    .flex_none()
                    .text_color(t.text_subtle),
                )
            });
        v_flex()
            .min_w_0()
            .gap_1()
            .child(header_row)
            .when(out_open, |d| {
                let out_color = if call.status == ToolStatus::Failed {
                    t.danger
                } else {
                    t.text_muted
                };
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .max_h(px(220.))
                        .overflow_hidden()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.bg_editor)
                        .p_2()
                        .font_family(font_mono())
                        .text_size(px(fs_xs()))
                        .text_color(out_color)
                        .child(clip_tool_output(call.output).into_owned()),
                )
            })
    });
    let toggle = Rc::clone(toggle);
    div()
        .id(SharedString::from(format!("message.tools:{key}")))
        .w_full()
        .py_1()
        .cursor_pointer()
        .on_click(move |_, window, cx| toggle(&key, window, cx))
        .child(quote(heading, v_flex().gap_1p5().children(rows), bar, t))
}

/// How a message's blocks draw beyond its parts.
struct Look<'a> {
    /// The tool runs opened, by [`tools_key`].
    open: &'a BTreeSet<String>,
    /// Opens or folds a tool run.
    toggle: &'a Toggle,
    /// Whether this is the reply streaming in, whose new blocks fade in.
    live: bool,
    entered: bool,
}

/// One message, drawn from `parts` of it: its text as markdown, a quote for each run of tool
/// calls, and any approval or error.
fn message(
    message: &Message,
    parts: &[Part],
    look: &Look<'_>,
    t: &Theme,
) -> impl IntoElement + use<> {
    let animate_blocks = message.role != Role::User && (look.live || look.entered);
    let draw = |i: usize, block: RichBlock<'_>, key: &str| match block {
        RichBlock::Text(text) => div()
            .text_color(t.text)
            .child(markdown(
                without_image_markdown(text),
                format!("{key}:{}:{i}", message.id),
            ))
            .into_any_element(),
        RichBlock::Tools(calls) => {
            tools(&calls, &message.id, i, look.open, look.toggle, t).into_any_element()
        }
        RichBlock::Approval(title) => quote(
            "Waiting for approval".to_string(),
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text)
                .child(title.to_string()),
            t.warning,
            t,
        )
        .into_any_element(),
        RichBlock::Error(text) => quote(
            "Error".to_string(),
            div()
                .text_size(px(fs_sm()))
                .text_color(t.danger)
                .child(text.to_string()),
            t.danger,
            t,
        )
        .into_any_element(),
        RichBlock::Unsupported => div()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child("Unsupported content · update Patchwork to view")
            .into_any_element(),
    };
    // A reply streaming in lays out all the text that has come, and draws only what the reveal
    // has reached over it, so its lines and height hold still as the reveal moves on.
    let full = rich_blocks(&message.parts);
    let shown = showing(&full, rich_blocks(parts));
    let lines = full
        .into_iter()
        .zip(shown)
        .enumerate()
        .map(|(i, (block, shows))| {
            let hidden = |line: AnyElement| {
                div()
                    .id(SharedString::from(format!(
                        "message.hidden:{}:{i}",
                        message.id
                    )))
                    .invisible()
                    .child(line)
            };
            let line = match shows {
                Showing::Whole => draw(i, block, "message.text"),
                Showing::Partly(part) => div()
                    .relative()
                    .child(hidden(draw(i, block, "message.full")))
                    .child(div().absolute().top_0().left_0().right_0().child(draw(
                        i,
                        part,
                        "message.text",
                    )))
                    .into_any_element(),
                Showing::Hidden => {
                    return hidden(draw(i, block, "message.full")).into_any_element();
                }
            };
            if animate_blocks {
                animated(
                    SharedString::from(format!("message.fade:{}:{i}", message.id)),
                    div().relative().child(line),
                    DURATION,
                    STANDARD,
                    |el, d| el.opacity(d).top(px(BLOCK_RISE * (1. - d))),
                )
                .into_any_element()
            } else {
                line
            }
        })
        .collect::<Vec<_>>();
    let mut lines = lines;
    if !message.attachments.is_empty() {
        lines.insert(0, sent_files(&message.attachments, t).into_any_element());
    }
    // The person's messages sit at the right in a tinted bubble of at most 80% of the row, as in
    // the Claude app; the agent's fill the row, unboxed.
    let (alignment, variant) = match message.role {
        Role::User => (MessageAlignment::End, BubbleVariant::Muted),
        Role::Assistant => (MessageAlignment::Start, BubbleVariant::Ghost),
    };
    let content = BubbleContent::new()
        .flex()
        .flex_col()
        .gap_3()
        .border_0()
        // The person's text is Claude's 15 with lines of 21; the agent's keeps the window's own
        // text size, which the kit's surface would make smaller.
        .when(variant == BubbleVariant::Muted, |c| {
            c.p_3()
                .rounded(px(BUBBLE_RADIUS))
                .bg(t.bubble)
                .text_size(px(BUBBLE_TEXT))
                .line_height(px(BUBBLE_LINE))
        })
        .when(variant == BubbleVariant::Ghost, |c| {
            c.px_0().py_0().text_base()
        });
    let bubble = div()
        .id(SharedString::from(format!(
            "message.content:{}",
            message.id
        )))
        .relative()
        .flex()
        .child(
            Bubble::new()
                .alignment(alignment)
                .with_variant(variant)
                .when(variant == BubbleVariant::Muted, |b| {
                    b.max_w(relative(BUBBLE_WIDTH))
                })
                .content(content)
                .children(lines),
        );
    bubble.into_any_element()
}

/// How much of a block of a reply streaming in shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Showing<'a> {
    Whole,
    /// Only this much of it, drawn over the whole block laid out unseen.
    Partly(RichBlock<'a>),
    /// None yet, though it is laid out unseen.
    Hidden,
}

/// How each of the `full` blocks of a message shows when the reveal has reached `shown`.
fn showing<'a>(full: &[RichBlock<'a>], shown: Vec<RichBlock<'a>>) -> Vec<Showing<'a>> {
    let mut shown = shown.into_iter();
    full.iter()
        .map(|block| match shown.next() {
            Some(part) if part == *block => Showing::Whole,
            Some(part) => Showing::Partly(part),
            None => Showing::Hidden,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::rc::Rc;
    use std::time::Duration;

    use super::{
        ActivityTone, Block, Compaction, GROW, Grow, Look, RichBlock, RowsView, Showing, Toggle,
        ToolCall, advance, blocks, changed, draft_cap, draft_lines, showing, compaction_state,
        context_before, extent, fingerprint, header_subtitle, hidden_after, image_format_of,
        is_compact_message, is_hidden_compaction_reply, is_image_name, is_scrolled_away, message,
        plan_current, plan_done, plan_of, queued, queued_display, revealed, rich_blocks,
        tool_output_key, tools_key, track_arrivals, working_activity, working_items,
    };
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{
        AppContext as _, Bounds, Context, ImageFormat, InteractiveElement as _, IntoElement,
        LongPressEvent, ParentElement as _, Pixels, Point, Render, Styled as _, TestAppContext,
        TouchPhase, Window, WindowBounds, WindowOptions, div, px, size,
    };
    use patchwork_design_theme::Theme;
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};
    use patchwork_protocol::messages::{
        ApprovalState, BackgroundTask, Message, MessageStatus, Part, PlanStep, PlanStepStatus,
        Question, Role, ToolStatus, Usage,
    };

    fn tool(summary: &str) -> Part {
        Part::Tool {
            id: summary.into(),
            name: "Bash".into(),
            summary: summary.into(),
            status: ToolStatus::Done,
            output: String::new(),
        }
    }

    fn text(text: &str) -> Part {
        Part::Text { text: text.into() }
    }

    #[test]
    fn unknown_parts_become_an_unsupported_block_instead_of_dropping_the_message() {
        let parts = [
            text("before"),
            Part::Unknown {
                kind: "futureWidget".into(),
            },
            text("after"),
        ];
        assert_eq!(
            blocks(&parts),
            [
                Block::Text("before"),
                Block::Unsupported,
                Block::Text("after"),
            ]
        );
    }

    #[test]
    fn tool_calls_in_a_row_fold_into_one_with_the_last_call() {
        let parts = [text("a"), tool("ls"), tool("cargo test"), text("b")];
        assert_eq!(
            blocks(&parts),
            [
                Block::Text("a"),
                Block::Tools(vec!["ls", "cargo test"]),
                Block::Text("b"),
            ]
        );
    }

    #[test]
    fn text_between_tool_calls_keeps_them_apart() {
        let parts = [tool("ls"), text("found it"), tool("cat x")];
        assert_eq!(
            blocks(&parts),
            [
                Block::Tools(vec!["ls"]),
                Block::Text("found it"),
                Block::Tools(vec!["cat x"]),
            ]
        );
    }

    #[test]
    fn reasoning_between_tool_calls_is_hidden_and_does_not_split_them() {
        let parts = [
            tool("ls"),
            Part::Reasoning { text: "hmm".into() },
            tool("cat x"),
        ];
        assert_eq!(blocks(&parts), [Block::Tools(vec!["ls", "cat x"])]);
    }

    pub(super) fn sent(role: Role, text: &str) -> Message {
        Message {
            id: "m".into(),
            chat_id: "c".into(),
            role,
            parts: vec![Part::Text { text: text.into() }],
            status: MessageStatus::Complete,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
            background: Vec::new(),
        }
    }

    #[test]
    fn the_draft_takes_its_first_height_at_once_and_eases_to_later_ones() {
        let start = std::time::Instant::now();
        let mut grow = Grow::default();
        grow.toward(38., start);
        assert_eq!(grow.at(start), (38., false));
        grow.toward(60., start);
        let (midway, easing) = grow.at(start + GROW / 4);
        assert!(easing && midway > 38. && midway < 60.);
        assert_eq!(grow.at(start + GROW), (60., false));
        // The spring never passes the new height on its way.
        let mut last = 38.;
        for step in 1..=33 {
            let (shown, _) = grow.at(start + Duration::from_millis(step * 10));
            assert!(shown >= last && shown <= 60., "{shown} after {last}");
            last = shown;
        }
        // A new line midway sets out from the height shown, so the box never jumps.
        grow.toward(82., start + GROW / 4);
        let (next, _) = grow.at(start + GROW / 4);
        assert!((next - midway).abs() < 0.01);
    }

    #[test]
    fn only_queued_messages_wait_above_the_composer() {
        let t = Theme::dark();
        let mut waiting = sent(Role::User, "and then this");
        assert!(queued(std::slice::from_ref(&waiting), &t).is_none());
        waiting.status = MessageStatus::Queued;
        assert!(queued(&[sent(Role::User, "hi"), waiting], &t).is_some());
    }

    #[test]
    fn a_message_leaving_the_queue_is_laid_out_again() {
        let mut m = sent(Role::User, "hi");
        m.status = MessageStatus::Queued;
        let open = BTreeSet::new();
        let before = fingerprint(&m, &m.parts, false, &open);
        m.status = MessageStatus::Complete;
        assert_ne!(before, fingerprint(&m, &m.parts, false, &open));
    }

    /// One message in a row 400px wide.
    struct Row(Message);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(400.))
                .flex()
                .flex_col()
                .child(div().id("row").test_support().child(message(
                    &self.0,
                    &self.0.parts,
                    &Look {
                        open: &BTreeSet::new(),
                        toggle: &(Rc::new(|_: &str, _: &mut Window, _: &mut gpui::App| {})
                            as Toggle),
                        live: false,
                        entered: false,
                    },
                    &Theme::dark(),
                )))
        }
    }

    /// The row's bounds and the bounds of the text drawn in it, for a message from `role`.
    fn drawn(cx: &mut TestAppContext, role: Role) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let window = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(300.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, move |_, cx| cx.new(|_| Row(sent(role, "hi"))))
                .expect("a test window")
                .0
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let text = gpui::base::test_support::texts(window)
                .iter()
                .map(gpui::base::test_support::TextSnapshot::bounds)
                .reduce(|a, b| a.union(&b))
                .expect("the message's text is drawn");
            (window.find("row").bounds(), text)
        })
        .expect("the window draws")
    }

    #[gpui::test]
    fn the_persons_message_is_a_bubble_at_the_right(cx: &mut TestAppContext) {
        let (row, text) = drawn(cx, Role::User);
        // A short message hugs the right edge, inside the bubble's padding.
        let inset = row.right() - text.right();
        assert!(
            text.left() > row.center().x && inset > px(8.) && inset < px(24.),
            "text at {text:?} in {row:?}"
        );
    }

    #[gpui::test]
    fn the_agents_message_starts_at_the_left(cx: &mut TestAppContext) {
        let (row, text) = drawn(cx, Role::Assistant);
        assert!(text.left() < row.center().x, "text at {text:?} in {row:?}");
    }

    /// The same long reply twice in a column 400px wide: whole, then streaming in and revealed
    /// only as far as `budget`.
    struct Revealing(Message, Message, usize);

    impl Render for Revealing {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let toggle = Rc::new(|_: &str, _: &mut Window, _: &mut gpui::App| {}) as Toggle;
            let open = BTreeSet::new();
            let look = |live| Look {
                open: &open,
                toggle: &toggle,
                live,
                entered: false,
            };
            div()
                .w(px(400.))
                .flex()
                .flex_col()
                .child(div().id("whole").test_support().child(message(
                    &self.0,
                    &self.0.parts,
                    &look(false),
                    &Theme::dark(),
                )))
                .child(div().id("part").test_support().child(message(
                    &self.1,
                    &revealed(&self.1.parts, self.2),
                    &look(true),
                    &Theme::dark(),
                )))
        }
    }

    #[gpui::test]
    fn a_reveal_lays_out_the_whole_reply_and_draws_only_what_it_reached(cx: &mut TestAppContext) {
        let long = "streaming words ".repeat(40);
        let window = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(1200.)),
                })),
                ..WindowOptions::default()
            };
            let mut whole = sent(Role::Assistant, &long);
            whole.id = "whole".into();
            let mut part = sent(Role::Assistant, &long);
            part.id = "part".into();
            gpui::open_window(options, cx, move |_, cx| {
                cx.new(|_| Revealing(whole, part, "streaming".len()))
            })
            .expect("a test window")
            .0
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let whole = window.find("whole").bounds();
            let part = window.find("part").bounds();
            assert_eq!(whole.size.height, part.size.height);
            let drawn_in = |row: Bounds<Pixels>| {
                gpui::base::test_support::texts(window)
                    .iter()
                    .map(gpui::base::test_support::TextSnapshot::bounds)
                    .filter(|text| row.intersects(text))
                    .reduce(|a, b| a.union(&b))
                    .expect("text is drawn in the row")
            };
            let (whole_text, part_text) = (drawn_in(whole), drawn_in(part));
            assert!(
                part_text.size.height * 3. < whole_text.size.height,
                "{part_text:?} of {whole_text:?}"
            );
        })
        .expect("the window draws");
    }

    #[test]
    fn each_block_of_a_reply_shows_whole_partly_or_not_yet() {
        let parts = [text("first"), tool("ls"), tool("cat"), text("last")];
        let full = rich_blocks(&parts);
        let some = revealed(&parts, 6);
        assert_eq!(
            showing(&full, rich_blocks(&some)),
            [
                Showing::Whole,
                Showing::Partly(rich_blocks(&[tool("ls")]).remove(0)),
                Showing::Hidden,
            ]
        );
        assert!(
            showing(&full, rich_blocks(&parts))
                .iter()
                .all(|shows| *shows == Showing::Whole)
        );
    }

    #[test]
    fn the_draft_is_capped_by_the_room_above_the_keyboard() {
        assert!((draft_cap(1000.) - 200.).abs() < f32::EPSILON);
        assert!((draft_cap(350.) - 150.).abs() < f32::EPSILON);
        assert!((draft_cap(240.) - 72.).abs() < f32::EPSILON);
        assert!((draft_cap(0.) - 72.).abs() < f32::EPSILON);
        assert_eq!(draft_lines(1000.), 8);
        assert_eq!(draft_lines(350.), 6);
        assert_eq!(draft_lines(100.), 3);
    }

    #[test]
    fn a_reveal_cuts_text_at_a_character_and_leaves_out_what_follows() {
        let parts = [text("héllo"), tool("ls"), text("bye")];
        assert_eq!(extent(&parts), 6 + 1 + 3);
        // The cut falls inside "é", so it backs up to the character before.
        assert_eq!(revealed(&parts, 2), [text("h")]);
        assert_eq!(revealed(&parts, 6), [text("héllo")]);
        assert_eq!(revealed(&parts, 7), [text("héllo"), tool("ls")]);
        assert_eq!(revealed(&parts, 8), [text("héllo"), tool("ls"), text("b")]);
        assert_eq!(revealed(&parts, 99), parts);
        assert_eq!(revealed(&parts, 0), []);
    }

    #[test]
    fn a_reveal_catches_up_smoothly_and_stops_at_the_text() {
        // A big gap closes a share of itself each frame, faster than the least rate.
        let step = advance(0., 3000., 1. / 60.);
        assert!(step > 240. / 60. && step < 3000., "{step}");
        // A small gap still moves at the least rate, and never past the end.
        assert!((advance(0., 2., 1. / 60.) - 2.).abs() < f32::EPSILON);
        assert!((advance(10., 10., 1.) - 10.).abs() < f32::EPSILON);
        // A long pause moves it no further than one short step.
        assert!(advance(0., 3000., 5.) < 3000.);
    }

    #[test]
    fn opening_a_tool_run_changes_only_its_messages_fingerprint() {
        let a = Message {
            id: "a".into(),
            ..sent(Role::Assistant, "x")
        };
        let ab = Message {
            id: "ab".into(),
            ..sent(Role::Assistant, "x")
        };
        let closed = BTreeSet::new();
        let open = BTreeSet::from([tools_key("a", 1)]);
        assert_ne!(
            fingerprint(&a, &a.parts, false, &closed),
            fingerprint(&a, &a.parts, false, &open)
        );
        // A message whose id starts with the other's is not taken for it.
        assert_eq!(
            fingerprint(&ab, &ab.parts, false, &closed),
            fingerprint(&ab, &ab.parts, false, &open)
        );
    }

    #[test]
    fn fingerprint_ignores_neighboring_tool_keys() {
        let message = Message {
            id: "a".into(),
            ..sent(Role::Assistant, "x")
        };
        let matching = BTreeSet::from(["a:1".to_owned(), "a:2".to_owned()]);
        let neighbors = BTreeSet::from([
            "a".to_owned(),
            "a/1".to_owned(),
            "a:1".to_owned(),
            "a:2".to_owned(),
            "a;1".to_owned(),
            "ab:1".to_owned(),
        ]);
        assert_eq!(
            fingerprint(&message, &message.parts, false, &matching),
            fingerprint(&message, &message.parts, false, &neighbors)
        );
    }

    #[test]
    fn only_rows_from_the_first_change_are_laid_out_again() {
        assert_eq!(changed(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(changed(&[1, 2, 3], &[1, 2, 4]), Some((2..3, 1)));
        assert_eq!(changed(&[1, 2], &[1, 2, 3, 4]), Some((2..2, 2)));
        assert_eq!(changed(&[1, 2, 3], &[1, 2]), Some((2..3, 0)));
        assert_eq!(changed(&[], &[1]), Some((0..0, 1)));
        assert_eq!(changed(&[1, 2, 3], &[1, 9, 3]), Some((1..2, 1)));
        assert_eq!(changed(&[1, 2, 3], &[1, 7, 8, 3]), Some((1..2, 2)));
        assert_eq!(changed(&[1, 7, 8, 3], &[1, 2, 3]), Some((1..3, 1)));
    }

    #[test]
    fn preserving_suffix_keeps_the_readers_scroll_anchor() {
        let list = gpui::ListState::new(4, gpui::ListAlignment::Top, px(0.));
        list.scroll_to(gpui::ListOffset {
            item_ix: 3,
            offset_in_item: px(5.),
        });
        let (range, count) = changed(&[1, 2, 3, 4], &[1, 7, 8, 3, 4]).expect("a change");
        list.splice(range, count);
        let anchor = list.logical_scroll_top();
        assert_eq!(anchor.item_ix, 4);
        assert_eq!(anchor.offset_in_item, px(5.));
    }

    #[test]
    fn working_items_list_each_live_tool_then_background_tasks() {
        let mut assistant = sent(Role::Assistant, "");
        assistant.created_at = 10_000;
        let running = |id: &str, summary: &str| Part::Tool {
            id: id.into(),
            name: "Bash".into(),
            summary: summary.into(),
            status: ToolStatus::Running,
            output: String::new(),
        };
        assistant.parts = vec![running("t1", "cargo build"), running("t2", "cargo test")];
        let mut earlier = sent(Role::Assistant, "done");
        earlier.background = vec![BackgroundTask {
            description: "npm run dev".into(),
            summary: Some("listening on\n:3000".into()),
            started_at: 4_000,
            waiting: false,
        }];
        let messages = [earlier, assistant.clone()];
        let now = 16_000;
        let items = working_items(&messages, now);
        assert_eq!(super::working_item_count(&messages), items.len());
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["cargo build", "cargo test", "npm run dev"]);
        assert!(!items[1].background && items[2].background);
        assert_eq!(items[2].detail.as_deref(), Some("listening on :3000"));
        assert_eq!(items[2].elapsed.as_deref(), Some("12s"));

        assistant.parts = vec![Part::Reasoning { text: "hmm".into() }];
        let messages = [assistant];
        let items = working_items(&messages, now);
        assert!(items.is_empty());
    }

    #[test]
    fn working_activity_reflects_live_tool_approval_and_elapsed() {
        let mut assistant = sent(Role::Assistant, "");
        assistant.created_at = 10_000;
        assistant.parts = vec![Part::Tool {
            id: "t1".into(),
            name: "Bash".into(),
            summary: "cargo test\n-p patchwork-mobile".into(),
            status: ToolStatus::Running,
            output: String::new(),
        }];
        let mut queued_msg = sent(Role::User, "next");
        queued_msg.status = MessageStatus::Queued;
        queued_msg.created_at = 20_000;

        let act = working_activity(&[assistant.clone(), queued_msg.clone()], 24_500);
        assert_eq!(act.label, "Working…");
        assert_eq!(act.tone, ActivityTone::Working);
        assert_eq!(act.elapsed.as_deref(), Some("14s"));

        assistant.parts = vec![Part::Tool {
            id: "t2".into(),
            name: "Read".into(),
            summary: "   ".into(),
            status: ToolStatus::Running,
            output: String::new(),
        }];
        let act = working_activity(std::slice::from_ref(&assistant), 15_000);
        assert_eq!(act.label, "Working…");
        assert_eq!(act.tone, ActivityTone::Working);

        assistant.parts.push(Part::Approval {
            id: "a1".into(),
            title: "Run command".into(),
            detail: String::new(),
            questions: Vec::new(),
            state: ApprovalState::Pending,
            answers: BTreeMap::new(),
        });
        let act = working_activity(std::slice::from_ref(&assistant), 15_000);
        assert_eq!(act.label, "Waiting for approval…");
        assert_eq!(act.tone, ActivityTone::Waiting);

        assistant.parts = vec![Part::Approval {
            id: "a2".into(),
            title: "Pick one".into(),
            detail: String::new(),
            questions: vec![Question {
                id: "q1".into(),
                header: "Choice".into(),
                question: "Which option?".into(),
                options: Vec::new(),
                multi_select: false,
            }],
            state: ApprovalState::Pending,
            answers: BTreeMap::new(),
        }];
        let act = working_activity(std::slice::from_ref(&assistant), 75_000);
        assert_eq!(act.label, "Waiting for answer…");
        assert_eq!(act.tone, ActivityTone::Waiting);
        assert_eq!(act.elapsed.as_deref(), Some("1m 05s"));

        assistant.parts = vec![Part::Reasoning { text: "hmm".into() }];
        assert_eq!(
            working_activity(std::slice::from_ref(&assistant), 15_000).label,
            "Thinking…"
        );

        assistant.parts = vec![text("Here is the fix")];
        assert_eq!(
            working_activity(std::slice::from_ref(&assistant), 15_000).label,
            "Responding…"
        );

        let mut user = sent(Role::User, "hello");
        user.created_at = 5_000;
        let act = working_activity(&[user, queued_msg], 8_000);
        assert_eq!(act.label, "Thinking…");
        assert_eq!(act.elapsed.as_deref(), Some("3s"));

        let act = working_activity(&[], 8_000);
        assert_eq!(act.label, "Working…");
        assert_eq!(act.elapsed, None);
    }

    #[test]
    fn the_dock_shows_the_plan_of_the_reply_running_now() {
        let step = |text: &str, status| PlanStep {
            text: text.into(),
            status,
        };
        let steps = vec![
            step("Read", PlanStepStatus::Completed),
            step("Edit", PlanStepStatus::InProgress),
            step("Test", PlanStepStatus::Pending),
        ];
        let mut reply = sent(Role::Assistant, "");
        reply.parts = vec![Part::Plan {
            steps: steps.clone(),
        }];
        let mut queued_msg = sent(Role::User, "next");
        queued_msg.status = MessageStatus::Queued;
        let messages = [reply.clone(), queued_msg];
        let shown = plan_of(&messages).expect("the reply's plan");
        assert_eq!(plan_done(shown), 1);
        assert_eq!(plan_current(shown).map(|s| s.text.as_str()), Some("Edit"));
        assert!(plan_of(&[reply, sent(Role::User, "new turn")]).is_none());
        let waiting = [
            step("A", PlanStepStatus::Completed),
            step("B", PlanStepStatus::Pending),
        ];
        assert_eq!(plan_current(&waiting).map(|s| s.text.as_str()), Some("B"));
    }

    #[test]
    fn queued_display_formats_text_and_attachments() {
        let mut m = sent(Role::User, "  first line  ");
        m.parts.push(text("second line"));
        m.attachments = vec!["a.png".into(), "b.png".into()];
        assert_eq!(queued_display(&m), ("first line\nsecond line".into(), 2));

        let mut files_only = sent(Role::User, "   ");
        files_only.attachments = vec!["shot.png".into()];
        assert_eq!(queued_display(&files_only), (String::new(), 1));
    }

    #[test]
    fn ease_to_opens_from_zero_and_fades_only_when_opening() {
        let start = std::time::Instant::now();
        let mut grow = Grow::default();
        grow.ease_to(80., start);
        assert_eq!(grow.at(start), (0., true));
        assert!((grow.open_alpha(0.) - 0.).abs() < 0.001);
        let (mid, easing) = grow.at(start + GROW / 4);
        assert!(easing && mid > 0. && mid < 80.);
        let alpha = grow.open_alpha(mid);
        assert!(alpha > 0. && alpha < 1.);
        assert_eq!(grow.at(start + GROW), (80., false));
        assert!((grow.open_alpha(80.) - 1.).abs() < 0.001);

        grow.ease_to(120., start + GROW);
        let (resized, _) = grow.at(start + GROW + GROW / 4);
        assert!(resized > 80. && resized < 120.);
        assert!((grow.open_alpha(resized) - 1.).abs() < 0.001);

        grow.ease_to(0., start + GROW * 2);
        let (closing, easing) = grow.at(start + GROW * 2 + GROW / 4);
        assert!(easing && closing > 0. && closing < 120.);
        assert!((grow.open_alpha(closing) - 1.).abs() < 0.001);
        assert_eq!(grow.at(start + GROW * 3), (0., false));
    }

    #[test]
    fn track_arrivals_skips_history_and_animates_new_and_unqueued_messages() {
        let mut m1 = sent(Role::User, "hi");
        m1.id = "m1".into();
        let mut m2 = sent(Role::Assistant, "hello");
        m2.id = "m2".into();
        let mut m3 = sent(Role::User, "follow up");
        m3.id = "m3".into();
        m3.status = MessageStatus::Queued;

        let mut view = RowsView::default();
        track_arrivals(&mut view, &[], true, false);
        assert!(!view.primed);
        assert!(view.entered.is_empty());

        track_arrivals(
            &mut view,
            &[m1.clone(), m2.clone(), m3.clone()],
            false,
            false,
        );
        assert!(view.primed);
        assert!(view.entered.is_empty());
        assert!(view.seen.contains("m1"));
        assert!(view.seen.contains("m2"));
        assert!(!view.seen.contains("m3"));

        let mut m4 = sent(Role::Assistant, "working");
        m4.id = "m4".into();
        m3.status = MessageStatus::Complete;
        track_arrivals(&mut view, &[m1.clone(), m2, m3, m4], false, false);
        assert!(!view.entered.contains("m1"));
        assert!(view.entered.contains("m3"));
        assert!(view.entered.contains("m4"));

        track_arrivals(&mut view, &[m1], true, true);
        assert!(view.primed);
        assert!(view.entered.contains("m1"));
    }

    #[test]
    fn is_scrolled_away_tracks_tail_and_end_state() {
        assert!(!is_scrolled_away(
            false,
            false,
            Some(false),
            Some(0),
            Some(5)
        ));
        assert!(!is_scrolled_away(true, true, Some(false), Some(0), Some(5)));
        assert!(!is_scrolled_away(true, false, Some(true), Some(0), Some(5)));
        assert!(is_scrolled_away(true, false, Some(false), Some(5), Some(5)));
        assert!(is_scrolled_away(true, false, None, Some(2), Some(5)));
        assert!(!is_scrolled_away(true, false, None, Some(5), Some(5)));
    }

    #[test]
    fn image_format_detects_magic_bytes_and_extensions() {
        assert_eq!(
            image_format_of("file.bin", b"\x89PNG\r\n\x1a\nxxxx"),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            image_format_of("photo.unknown", &[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(
            image_format_of("anim.bin", b"RIFF1234WEBPxxxx"),
            Some(ImageFormat::Webp)
        );
        assert_eq!(
            image_format_of("vector.SVG", b"<svg/>"),
            Some(ImageFormat::Svg)
        );
        assert_eq!(image_format_of("notes.txt", b"hello"), None);
        assert_eq!(image_format_of("empty.png", b""), None);
        assert!(is_image_name("Photo.JPEG"));
        assert!(!is_image_name("report.pdf"));
    }

    #[test]
    fn rich_blocks_preserve_tool_status_and_output_toggle_invalidates_fingerprint() {
        let parts = [
            Part::Tool {
                id: "t1".into(),
                name: "Bash".into(),
                summary: "cargo check".into(),
                status: ToolStatus::Running,
                output: "compiling...".into(),
            },
            Part::Tool {
                id: "t2".into(),
                name: "Read".into(),
                summary: "src/lib.rs".into(),
                status: ToolStatus::Failed,
                output: "not found".into(),
            },
        ];
        assert_eq!(
            rich_blocks(&parts),
            vec![RichBlock::Tools(vec![
                ToolCall {
                    name: "Bash",
                    summary: "cargo check",
                    status: ToolStatus::Running,
                    output: "compiling...",
                },
                ToolCall {
                    name: "Read",
                    summary: "src/lib.rs",
                    status: ToolStatus::Failed,
                    output: "not found",
                },
            ])]
        );
        let m = Message {
            id: "m1".into(),
            parts: parts.to_vec(),
            ..sent(Role::Assistant, "")
        };
        let closed = BTreeSet::new();
        let opened = BTreeSet::from([tool_output_key("m1", 0, 1)]);
        assert_ne!(
            fingerprint(&m, &m.parts, false, &closed),
            fingerprint(&m, &m.parts, false, &opened)
        );
    }

    #[test]
    fn compact_messages_resolve_divider_state_context_and_hidden_reply() {
        let mut prior = sent(Role::Assistant, "done");
        prior.usage = Some(Usage {
            input: 1000,
            output: 200,
            cache_read: 0,
            cache_write: 0,
            context: 42_000,
            window: None,
        });
        let compact = sent(Role::User, "/compact");
        assert!(is_compact_message(&compact));
        assert!(!is_compact_message(&sent(Role::User, "hello")));
        let mut split = sent(Role::User, "/compact");
        split.parts.push(Part::Text {
            text: "extra".into(),
        });
        assert_eq!(super::message_text(&split), "/compact\nextra");

        let mut empty_reply = sent(Role::Assistant, "");
        empty_reply.parts.clear();
        let messages = [prior, compact, empty_reply.clone()];
        assert_eq!(context_before(&messages, 1), Some(42_000));
        assert!(is_hidden_compaction_reply(&messages, 2));
        assert_eq!(
            compaction_state(Some(&empty_reply), false),
            Compaction::Compacted
        );

        let mut streaming = empty_reply.clone();
        streaming.status = MessageStatus::Streaming;
        assert_eq!(
            compaction_state(Some(&streaming), true),
            Compaction::Compacting
        );
        assert_eq!(compaction_state(None, true), Compaction::Compacting);
        assert_eq!(compaction_state(None, false), Compaction::Stopped);

        let mut interrupted = empty_reply;
        interrupted.interrupted = true;
        assert_eq!(
            compaction_state(Some(&interrupted), false),
            Compaction::Stopped
        );

        let real_reply = sent(Role::Assistant, "Summary text");
        let with_reply = [messages[0].clone(), messages[1].clone(), real_reply.clone()];
        assert!(!is_hidden_compaction_reply(&with_reply, 2));
        assert_eq!(
            compaction_state(Some(&real_reply), false),
            Compaction::Compacted
        );
    }

    #[test]
    fn forward_compaction_visibility_matches_backward_lookup() {
        let mut queued = sent(Role::User, "waiting");
        queued.status = MessageStatus::Queued;
        let mut empty = sent(Role::Assistant, "");
        empty.parts.clear();
        let messages = [
            empty.clone(),
            sent(Role::User, "/compact"),
            queued.clone(),
            empty.clone(),
            queued,
            sent(Role::Assistant, "summary"),
            empty,
        ];
        let mut previous = None;
        for (ix, message) in messages.iter().enumerate() {
            assert_eq!(
                hidden_after(message, previous),
                is_hidden_compaction_reply(&messages, ix)
            );
            if message.status != MessageStatus::Queued {
                previous = Some(message);
            }
        }
    }

    #[test]
    fn header_subtitle_shows_only_the_model() {
        let mut chat = Chat {
            id: "c1".into(),
            project_id: None,
            title: "Fix".into(),
            agent: "claude".into(),
            model: Some("anthropic/claude-sonnet-4".into()),
            access_mode: AccessMode::default(),
            session_id: None,
            effort: None,
            status: ChatStatus::Idle,
            position: 0,
            created_at: 0,
            updated_at: 0,
            archived_at: None,
            pinned: false,
            worktree_path: None,
            branch: None,
            checkpoint_ref: None,
            run_of: None,
        };
        assert_eq!(header_subtitle(Some(&chat)), Some("claude-sonnet-4".into()));
        chat.status = ChatStatus::Running;
        assert_eq!(header_subtitle(Some(&chat)), Some("claude-sonnet-4".into()));
        chat.model = None;
        chat.status = ChatStatus::Error;
        assert_eq!(header_subtitle(Some(&chat)), Some("Claude".into()));
        assert_eq!(header_subtitle(None), None);
    }

    #[gpui::test]
    fn long_press_and_drag_selects_message_text(cx: &mut TestAppContext) {
        let window = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(300.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                let row = cx.new(|_| Row(sent(Role::Assistant, "Hello drag selection world")));
                cx.new(|cx| gpui::component::Root::new(row, window, cx))
            })
            .expect("a test window")
            .0
        });
        cx.run_until_parked();
        let selected = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let bounds = gpui::base::test_support::texts(window)
                    .iter()
                    .map(gpui::base::test_support::TextSnapshot::bounds)
                    .reduce(|a, b| a.union(&b))
                    .expect("message text is drawn");
                let start = Point::new(bounds.left() + px(8.), bounds.center().y);
                let end = Point::new(bounds.right() - px(4.), bounds.center().y);
                window.dispatch_event(
                    gpui::PlatformInput::LongPress(LongPressEvent {
                        phase: TouchPhase::Started,
                        start_position: start,
                        position: start,
                    }),
                    cx,
                );
                window.dispatch_event(
                    gpui::PlatformInput::LongPress(LongPressEvent {
                        phase: TouchPhase::Moved,
                        start_position: start,
                        position: end,
                    }),
                    cx,
                );
                window.dispatch_event(
                    gpui::PlatformInput::LongPress(LongPressEvent {
                        phase: TouchPhase::Ended,
                        start_position: start,
                        position: end,
                    }),
                    cx,
                );
                window.render_frame(cx);
                gpui::base::TextSelection::selected_text(window, cx)
            })
            .expect("window updates");
        assert!(
            selected.contains("Hello"),
            "expected drag selection to contain message text, got {selected:?}"
        );
    }
}

#[cfg(test)]
mod motion_tests {
    use std::time::{Duration, Instant};

    use std::collections::HashMap;

    use patchwork_protocol::messages::{MessageStatus, Role};

    use super::tests::sent;
    use super::{
        AnimationScale, DURATION, GROW, Grow, RevealStart, SEND_PULSE, advance_scaled,
        new_tail_row, send_lift, slide_offset,
    };

    #[test]
    fn only_a_new_last_row_still_easing_in_slides() {
        let mut queued = sent(Role::User, "later");
        queued.status = MessageStatus::Queued;
        let mut old = sent(Role::User, "old");
        old.id = "old".into();
        let mut new = sent(Role::User, "new");
        new.id = "new".into();
        let mut arrived = HashMap::new();
        let list = [old, new.clone(), queued];
        assert_eq!(new_tail_row(&list, 1, &arrived), None);
        arrived.insert(new.id.clone(), Instant::now());
        assert_eq!(new_tail_row(&list, 1, &arrived), Some(1));
        assert_eq!(new_tail_row(&list, 2, &arrived), None);
        assert_eq!(new_tail_row(&[], 0, &arrived), None);
    }

    #[test]
    fn the_slide_starts_a_row_low_and_settles_in_place() {
        let normal = AnimationScale::default();
        assert_eq!(slide_offset(normal, 40., Duration::ZERO), Some(40.));
        let mid = slide_offset(normal, 40., DURATION / 2).unwrap_or_default();
        assert!(mid > 0. && mid < 40., "{mid}");
        assert_eq!(slide_offset(normal, 40., DURATION), None);
        assert_eq!(
            slide_offset(AnimationScale::new(0., 1.), 40., Duration::ZERO),
            None
        );
    }

    #[test]
    fn the_send_pulse_plays_from_the_send_under_the_scale() {
        let normal = AnimationScale::default();
        let slow = AnimationScale::new(2., 1.);
        let off = AnimationScale::new(0., 1.);
        let lift = send_lift(normal, SEND_PULSE / 2).unwrap_or_default();
        assert!(lift > 0. && lift <= 4., "{lift}");
        assert_eq!(send_lift(normal, SEND_PULSE), None);
        assert!(send_lift(slow, SEND_PULSE).is_some());
        assert_eq!(send_lift(off, Duration::ZERO), None);
    }

    #[test]
    fn a_reveal_follows_the_scale_and_shows_whole_with_motion_off() {
        let normal = AnimationScale::default();
        let slow = AnimationScale::new(2., 1.);
        let off = AnimationScale::new(0., 1.);
        let dt = 1. / 60.;
        assert!((advance_scaled(off, 0., 3000., 0.) - 3000.).abs() < f32::EPSILON);
        let fast = advance_scaled(normal, 0., 3000., dt);
        let halved = advance_scaled(slow, 0., 3000., dt);
        assert!((fast - 2. * halved).abs() < 0.01, "{fast} {halved}");
    }

    #[test]
    fn a_reply_shows_whole_when_its_chat_first_shows_messages() {
        let mut start = RevealStart::default();
        assert!(start.fresh(Some("a"), false));
        assert!(start.fresh(Some("a"), true));
        assert!(!start.fresh(Some("a"), true));
        assert!(start.fresh(Some("b"), true));
        assert!(!start.fresh(Some("b"), true));
        assert!(start.fresh(None, false));
        assert!(start.fresh(Some("b"), true));
    }

    #[test]
    fn the_height_eases_over_the_scaled_span_and_snaps_with_motion_off() {
        let start = Instant::now();
        let mut grow = Grow::default();
        grow.scale(AnimationScale::new(2., 1.));
        grow.toward(40., start);
        grow.toward(80., start);
        assert!(grow.at(start + GROW).1);
        assert_eq!(grow.at(start + GROW * 2), (80., false));
        grow.scale(AnimationScale::new(0., 1.));
        grow.ease_to(20., start + GROW * 2);
        assert_eq!(grow.at(start + GROW * 2), (20., false));
    }

    #[test]
    fn the_height_lands_without_a_step_at_the_end_of_its_span() {
        let start = Instant::now();
        let mut grow = Grow::default();
        grow.toward(40., start);
        grow.toward(140., start);
        let (last, easing) = grow.at(start + GROW.mul_f32(0.997));
        assert!(easing);
        assert!(140. - last < 0.05, "{last}");
    }

    #[test]
    fn the_draft_fades_in_at_its_new_place_as_the_composer_opens_or_closes() {
        let scale = AnimationScale::new(1., 1.);
        assert!(super::morph_fade(scale, Duration::ZERO).abs() < f32::EPSILON);
        let mut last = 0.;
        for step in 0..=33 {
            let fade = super::morph_fade(scale, Duration::from_millis(step * 10));
            assert!(fade >= last && fade <= 1., "{fade} after {last}");
            last = fade;
        }
        assert!((super::morph_fade(scale, GROW) - 1.).abs() < f32::EPSILON);
        assert!(
            (super::morph_fade(AnimationScale::new(0., 1.), Duration::ZERO) - 1.).abs()
                < f32::EPSILON
        );
    }
}
