//! One chat: its messages, and a box that sends to it or stops its turn.
//!
//! Messages sit under day stamps, and a run of tool calls folds into one quiet quote, so the
//! agent's replies are what the eye lands on. The chat opens at its newest message and follows new
//! ones while it is scrolled to the bottom. Only the messages near the screen are laid out, so a
//! long chat opens as fast as a short one.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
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
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, Autocapitalize, ClickEvent,
    Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FollowMode, FontWeight, Hsla,
    Image, ImageFormat, ImageSource, InteractiveElement as _, IntoElement, ListAlignment,
    ListOffset, ListState, MouseButton, ParentElement as _, Render, Role as A11yRole, SharedString,
    StatefulInteractiveElement as _, Subscription, Styled as _, Task, TextInputAction, Window,
    canvas, div, ease_out_quint, img, list, prelude::FluentBuilder as _, px, relative,
};
use patchwork_client::{Features, Session};
use patchwork_design_icons::IconName;
use patchwork_design_icons::{Spinner, icon};
use patchwork_design_text::{format_tokens, full_elapsed};
use patchwork_design_text::markdown::markdown;
use patchwork_design_theme::{Theme, font_mono, fs, fs_md, fs_sm, fs_xs, tabular_figures, theme};
use patchwork_model::goal::{Upkeep, upkeep};
use patchwork_protocol::chats::{Chat, ChatStatus};
use patchwork_protocol::messages::{
    ApprovalState, Message, MessageStatus, Part, PlanStep, PlanStepStatus, Role, ToolStatus,
};
use patchwork_views_chat::image_markdown::without_image_markdown;

use crate::compat;
use crate::overlay;
use crate::overscroll::Overscroll;
use crate::rail::{Rail, turns_of};
use crate::{sphere, voice};
use crate::time::{needs_stamp, now_ms, stamp_ms};
use crate::{PRESSED, RoundButton, TOUCH, count, lead_button, live_dot, round_button, tick};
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
/// The most lines the draft grows to before it scrolls.
const DRAFT_LINES: usize = 8;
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
/// The spring's natural frequency, the square root of its stiffness of 400.
const SPRING: f32 = 20.;
const BUBBLE_RADIUS: f32 = 12.;
const BUBBLE_WIDTH: f32 = 0.8;
const DOCK_RADIUS: f32 = 16.;
const STOP_SQUARE: f32 = 10.;
const PLAN_MAX_H: f32 = 240.;
const INSET: f32 = 5.;
const OVERDRAW: f32 = 800.;
/// How long, in seconds, a streaming reply takes to catch up with the text that has arrived.
const CATCH_UP: f32 = 0.3;
/// The slowest a streaming reply is revealed, in bytes a second, so its last words don't trail.
const LEAST_RATE: f32 = 240.;
/// The longest step, in seconds, one frame moves a reveal, so text that comes after a pause
/// still flows in instead of landing at once.
const MOST_STEP: f32 = 0.05;
/// How long a part new to a streaming reply takes to fade in.
const FADE: Duration = Duration::from_millis(260);
const BUBBLE_ENTER: Duration = Duration::from_millis(240);
const BUBBLE_RISE: f32 = 12.;
const BLOCK_RISE: f32 = 6.;
const CHIP_ENTER: Duration = Duration::from_millis(180);
const CHIP_RISE: f32 = 6.;
const CONTROL_SWAP: Duration = Duration::from_millis(160);
const SEND_PULSE: Duration = Duration::from_millis(180);
const DOCK_ROW_ENTER: Duration = Duration::from_millis(180);
const JUMP_ENTER: Duration = Duration::from_millis(180);
const TOOL_OUTPUT_MAX: usize = 4000;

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
    /// The turn rail at the transcript's right edge.
    rail: Rail,
    overscroll: Overscroll,
    /// What the rows draw beyond the messages, shared with the list, which draws them.
    view: Rc<RefCell<RowsView>>,
    /// The reply streaming in, revealed a little each frame.
    reveal: Option<Reveal>,
    /// The draft's height, easing to that of its lines.
    grow: Rc<Cell<Grow>>,
    dock_grow: Rc<Cell<Grow>>,
    jump_anim: Cell<(bool, u64)>,
    /// The files picked to send with the next message.
    files: Vec<Picked>,
    next_file_id: u64,
    send_seq: u64,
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
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(PLACEHOLDER)
                .auto_grow(1, DRAFT_LINES)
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
            rail,
            overscroll: Overscroll::default(),
            view: Rc::default(),
            reveal: None,
            grow: Rc::default(),
            dock_grow: Rc::default(),
            jump_anim: Cell::new((false, 0)),
            files: Vec::new(),
            next_file_id: 0,
            send_seq: 0,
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
            let (ready, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.files)
                .into_iter()
                .partition(|file| file.data.is_ok());
            self.files = kept;
            let files = ready
                .into_iter()
                .filter_map(|file| Some((file.name, file.data.ok()?)))
                .collect();
            self.send_seq = self.send_seq.wrapping_add(1);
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
        tick(cx);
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
        tick(cx);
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
    /// and how much of it shows, by [`extent`]. A reply already there when the chat `opened` shows
    /// whole; one that starts while it is open flows in.
    fn advance_reveal(
        &mut self,
        opened: bool,
        running: bool,
        messages: &[Message],
        window: &mut Window,
    ) -> Option<(String, usize)> {
        let now = Instant::now();
        let live = messages
            .last()
            .filter(|m| running && m.role == Role::Assistant);
        if let Some(m) = live
            && self.reveal.as_ref().is_none_or(|r| r.id != m.id)
        {
            let shown = if opened { extent(&m.parts) as f32 } else { 0. };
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
        reveal.shown = advance(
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
        }
        self.shown = (chat, rows);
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
        tick(cx);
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
    (same < old.len() || same < new.len()).then(|| (same..old.len(), new.len() - same))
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
    primed: bool,
}

fn track_arrivals(view: &mut RowsView, messages: &[Message], switched: bool, expect_new: bool) {
    if switched {
        view.seen.clear();
        view.entered.clear();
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
    for m in visible {
        if view.seen.insert(m.id.clone()) {
            view.entered.insert(m.id.clone());
        }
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
    let mine = tools_key(&m.id, 0);
    let prefix = &mine[..=m.id.len()];
    for key in open.range(prefix.to_owned()..) {
        if !key.starts_with(prefix) {
            break;
        }
        key.hash(&mut hash);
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

fn message_text(m: &Message) -> String {
    m.parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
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

fn visible_tail(messages: &[Message]) -> Option<usize> {
    (0..messages.len()).rev().find(|&ix| {
        messages[ix].status != MessageStatus::Queued && !is_hidden_compaction_reply(messages, ix)
    })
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
) -> u64 {
    let m = &messages[ix];
    let mut hash = DefaultHasher::new();
    fingerprint(m, parts, stamped, open).hash(&mut hash);
    if is_compact_message(m) {
        true.hash(&mut hash);
        compaction_state(next_non_queued(messages, ix), running).hash(&mut hash);
        context_before(messages, ix).hash(&mut hash);
    } else if is_hidden_compaction_reply(messages, ix) {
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
        self.advance_sphere(window, cx);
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
                    crate::actions::UNTITLED.to_string()
                } else {
                    String::new()
                }
            },
            crate::actions::title_of,
        );
        let running = chat.is_some_and(|c| c.status == ChatStatus::Running);
        let pending_approvals = chat.map_or(0, |c| {
            session
                .approvals
                .list
                .iter()
                .filter(|a| a.chat_id == c.id)
                .count()
        });
        let subtitle = header_subtitle(chat, pending_approvals);
        let messages = &session.messages.list;
        let open = session.chats.open.clone();
        let switched = open != self.shown.0;
        let expect_new = if switched {
            std::mem::take(&mut self.expect_new_chat)
        } else {
            false
        };
        let reveal = self.advance_reveal(switched, running, messages, window);
        let mut before = None;
        let mut rows = Vec::with_capacity(messages.len());
        {
            let mut view = self.view.borrow_mut();
            track_arrivals(&mut view, messages, switched, expect_new);
            view.reveal = reveal;
            for (ix, m) in messages.iter().enumerate() {
                let parts = shown_parts(m, view.reveal.as_ref());
                let stamped = needs_stamp(before, m.created_at);
                rows.push(row_fingerprint(
                    messages, ix, &parts, stamped, &view.open, running,
                ));
                if m.status != MessageStatus::Queued && !is_hidden_compaction_reply(messages, ix) {
                    before = Some(m.created_at);
                }
            }
        }
        if messages
            .iter()
            .filter(|m| m.status == MessageStatus::Queued)
            .count()
            < 2
        {
            self.queue_collapsed = false;
        }
        self.sync(open, rows);
        let view = f32::from(self.list.viewport_bounds().size.height);
        let seen = rows_in_view(&self.list, messages.len());
        let last_visible = visible_tail(messages);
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
                                    tick(cx);
                                    this.scroll_to_bottom(cx);
                                })),
                        )
                        .with_animation(
                            ("chat.jump.in", jump_seq),
                            Animation::new(JUMP_ENTER).with_easing(ease_out_quint()),
                            |el, d| el.opacity(d).top(px(8. * (1. - d))),
                        ),
                )
        });
        let (rail, card) = self
            .rail
            .render(&turns_of(messages), seen, view, &t)
            .map_or((None, None), |(rail, card)| (Some(rail), card));
        if rail.is_none() {
            crate::exclude_system_gesture(None, cx);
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
        let overscroll_listener = {
            let me = cx.entity().downgrade();
            self.overscroll.listener(self.list.clone(), move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.notify());
            })
        };
        v_flex()
            .size_full()
            .child(header(back, &title, subtitle, turns, &t))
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
                            .top(px(overscroll_offset))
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
                                .pb_4(),
                            ),
                    )
                    .children(overscroll_edge)
                    .children(drafting.then(|| greeting(&t)))
                    .children(jump)
                    .children(rail_sweep)
                    .child(overscroll_listener)
                    .children(rail)
                    .children(card),
            )
            .child(self.composer(running, &t, window, cx))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubtitleTone {
    Muted,
    Warning,
    Danger,
}

fn short_model(model: &str) -> &str {
    let model = model.trim();
    model.rsplit_once('/').map_or(model, |(_, tail)| tail)
}

fn header_subtitle(
    chat: Option<&Chat>,
    pending_approvals: usize,
) -> Option<(String, SubtitleTone)> {
    let chat = chat?;
    let base = match chat
        .model
        .as_deref()
        .map(short_model)
        .filter(|m| !m.is_empty())
    {
        Some(model) => model.to_owned(),
        None => crate::chats::agent_name(&chat.agent),
    };
    let (status, tone) = if pending_approvals > 0 {
        (
            Some(if pending_approvals == 1 {
                "Waiting for approval".to_owned()
            } else {
                format!("{pending_approvals} approvals waiting")
            }),
            SubtitleTone::Warning,
        )
    } else {
        match chat.status {
            ChatStatus::Running => (Some("Working…".to_owned()), SubtitleTone::Muted),
            ChatStatus::Error => (Some("Failed".to_owned()), SubtitleTone::Danger),
            ChatStatus::Idle => (None, SubtitleTone::Muted),
        }
    };
    let text = match (base.is_empty(), status) {
        (false, Some(s)) => format!("{base} · {s}"),
        (false, None) => base,
        (true, Some(s)) => s,
        (true, None) => return None,
    };
    Some((text, tone))
}

/// The chat's top bar: a round back button, and the chat's title in the middle.
fn header(
    back: RoundButton,
    title: &str,
    subtitle: Option<(String, SubtitleTone)>,
    end: Option<RoundButton>,
    t: &Theme,
) -> impl IntoElement {
    let slot = || div().flex_none().w(px(TOUCH));
    let sub = subtitle.map(|(text, tone)| {
        let color = match tone {
            SubtitleTone::Muted => t.text_muted,
            SubtitleTone::Warning => t.warning,
            SubtitleTone::Danger => t.danger,
        };
        div()
            .min_w_0()
            .max_w_full()
            .truncate()
            .text_size(px(fs_xs()))
            .text_color(color)
            .child(text)
    });
    h_flex()
        .flex_none()
        .h(px(TOUCH + 16.))
        .px_4()
        .pt_2()
        .gap_2()
        .items_center()
        .child(slot().child(back))
        .child(
            v_flex()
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
                .children(sub),
        )
        .child(slot().children(end))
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

/// A height easing from one value to another.
#[derive(Debug, Clone, Copy, Default)]
struct Grow {
    from: f32,
    to: f32,
    /// When it set out for `to`; none once it has never moved.
    since: Option<Instant>,
}

impl Grow {
    /// The height to draw at `now`, and whether it is still on its way.
    fn at(self, now: Instant) -> (f32, bool) {
        let Some(since) = self.since else {
            return (self.to, false);
        };
        let elapsed = now.duration_since(since);
        if elapsed >= GROW {
            return (self.to, false);
        }
        // A critically damped spring let go from rest: no bounce past the new height.
        let wt = SPRING * elapsed.as_secs_f32();
        let left = (1. + wt) * (-wt).exp();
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
        };
    }

    fn ease_to(&mut self, to: f32, now: Instant) {
        let (shown, _) = self.at(now);
        *self = Self {
            from: shown,
            to,
            since: Some(now),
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
        // The composer lays out at its own height, which is measured, inside a box drawn at the
        // eased one and pinned to its bottom, so it opens upward like the Claude app's.
        let grow = Rc::clone(&self.grow);
        let measure = canvas(
            move |bounds, window, _| {
                let natural = f32::from(bounds.size.height);
                let mut eased = grow.get();
                if (natural - eased.to).abs() > 0.5 {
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
        let pill = !focused && self.files.is_empty() && self.draft.read(cx).value().is_empty();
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
                    tick(cx);
                    voice::pick_files(cx.weak_entity(), cx);
                }))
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
            let glyph_el = if is_send && self.send_seq > 0 {
                glyph_el
                    .with_animation(
                        ("composer.send.pulse", self.send_seq),
                        Animation::new(SEND_PULSE).with_easing(ease_out_quint()),
                        |el, d| el.top(px(-(d * std::f32::consts::PI).sin() * 4.)),
                    )
                    .into_any_element()
            } else {
                glyph_el.into_any_element()
            };
            let glyph_el = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(glyph_el)
                .with_animation(
                    SharedString::from(format!("composer.mode:{mode_id}")),
                    Animation::new(CONTROL_SWAP).with_easing(ease_out_quint()),
                    |el, d| el.opacity(d).top(px(3. * (1. - d))),
                );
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
                        tick(cx);
                        this.send(window, cx);
                    } else {
                        this.toggle_talking(window, cx);
                    }
                }))
        });
        let sphere = talking.then(|| self.sphere_button(window, cx));
        let inline = div().flex_1().min_w_0().map(|d| {
            if phone {
                d.pl_1()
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
            .child(if pill {
                inline.child(field())
            } else {
                div().flex_1()
            })
            .children(mic)
            .children(main)
            .children(sphere);
        let body = v_flex()
            .w_full()
            .child(measure)
            .when(!self.files.is_empty(), |c| c.pt_3().child(self.chips(cx)))
            .map(|c| {
                if pill {
                    c
                } else {
                    c.child(div().px(px(FIELD_PAD)).pt_3().child(field()))
                }
            })
            .child(row);
        let dock = self.dock(running, talking, t, cx);
        let now = Instant::now();
        if dock.is_none() {
            let mut eased = self.dock_grow.get();
            if eased.to > 0.5 {
                eased.ease_to(0., now);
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
                            eased.ease_to(natural, Instant::now());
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
        let items = if running {
            working_items(messages, now)
        } else {
            Vec::new()
        };
        let plan = running.then(|| plan_of(messages)).flatten();
        let waiting: Vec<&Message> = messages
            .iter()
            .filter(|m| m.status == MessageStatus::Queued)
            .collect();
        if activity.is_none() && waiting.is_empty() {
            return None;
        }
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
            tick(cx);
            Session::stop(cx);
        });
        let toggle: DockTap = {
            let me = cx.entity().downgrade();
            Rc::new(move |_, cx| {
                tick(cx);
                let _ = me.update(cx, |this, cx| {
                    this.queue_collapsed = !this.queue_collapsed;
                    cx.notify();
                });
            })
        };
        let work_toggle: DockTap = {
            let me = cx.entity().downgrade();
            Rc::new(move |_, cx| {
                tick(cx);
                let _ = me.update(cx, |this, cx| {
                    this.working_open = !this.working_open;
                    cx.notify();
                });
            })
        };
        let plan_toggle: DockTap = {
            let me = cx.entity().downgrade();
            Rc::new(move |_, cx| {
                tick(cx);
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
            open: self.working_open,
            plan: plan.map(|steps| (steps, self.plan_open)),
        });
        dock_sheet(
            work.as_ref(),
            !talking,
            &waiting,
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
    fn chips(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let chips = self.files.iter().map(|file| {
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
            let preview_click = file.preview.clone().map(|preview| {
                let title = file.name.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    tick(cx);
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
                    this.files.retain(|f| f.id != file_id);
                    cx.notify();
                }));
            div().relative().flex_none().child(chip).with_animation(
                ("composer.chip.in", file_id),
                Animation::new(CHIP_ENTER).with_easing(ease_out_quint()),
                |el, d| el.opacity(d).top(px(CHIP_RISE * (1. - d))),
            )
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
                Animation::new(CONTROL_SWAP).with_easing(ease_out_quint()),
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
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
    let text = m
        .parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => {
                let trimmed = text.trim();
                (!trimmed.is_empty()).then_some(trimmed)
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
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
    let more = work.items.len();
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
            .with_animation(
                "working.items.in",
                Animation::new(DOCK_ROW_ENTER).with_easing(ease_out_quint()),
                |el, d| el.opacity(d).top(px(4. * (1. - d))),
            )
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
            .with_animation(
                "plan.steps.in",
                Animation::new(DOCK_ROW_ENTER).with_easing(ease_out_quint()),
                |el, d| el.opacity(d).top(px(4. * (1. - d))),
            )
    });
    v_flex().w_full().child(header).children(list)
}

fn queued_tray(
    waiting: &[&Message],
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
    let visible = if multi && collapsed {
        &waiting[..1]
    } else {
        waiting
    };
    let mut rows = v_flex().w_full();
    for (i, m) in visible.iter().enumerate() {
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
            .when_some(on_edit.cloned(), |d, f| {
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
                .on_click(move |_, window, cx| {
                    if !compat::gate("steer queued messages", Features::TURN_QUEUE, window, cx) {
                        return;
                    }
                    tick(cx);
                    Session::steer(steer_id.clone(), cx);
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
                .on_click(move |_, window, cx| f(id.clone(), raw.clone(), window, cx))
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
            .on_click(move |_, window, cx| {
                if !compat::gate("unqueue messages", Features::TURN_QUEUE, window, cx) {
                    return;
                }
                tick(cx);
                Session::unqueue(drop_id.clone(), cx);
            })
            .child(icon(IconName::X, 14.));
        rows = rows.child(
            h_flex()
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
                )
                .with_animation(
                    SharedString::from(format!("dock.queued.in:{}", m.id)),
                    Animation::new(DOCK_ROW_ENTER).with_easing(ease_out_quint()),
                    |el, d| el.opacity(d).top(px(6. * (1. - d))),
                ),
        );
    }
    v_flex().w_full().children(header).child(rows)
}

fn dock_sheet(
    working: Option<&ShownWork<'_>>,
    show_stop: bool,
    waiting: &[&Message],
    queue_collapsed: bool,
    show_steer: bool,
    handlers: DockHandlers,
    t: &Theme,
) -> Option<Div> {
    let plan = working.and_then(|w| w.plan);
    let activity = working.map(|w| w.activity);
    if activity.is_none() && waiting.is_empty() {
        return None;
    }
    let divider = || div().h(px(1.)).w_full().bg(t.border.opacity(0.6));
    let plan_after_activity = activity.is_some() && plan.is_some();
    let queue_after = (activity.is_some() || plan.is_some()) && !waiting.is_empty();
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
            .when(!waiting.is_empty(), |d| {
                d.child(queued_tray(
                    waiting,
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
    let lines = rich_blocks(parts)
        .into_iter()
        .enumerate()
        .map(|(i, block)| match block {
            RichBlock::Text(text) => div()
                .text_color(t.text)
                .child(markdown(
                    without_image_markdown(text),
                    format!("message.text:{}:{i}", message.id),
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
        })
        .enumerate()
        .map(|(i, line)| {
            if animate_blocks {
                div()
                    .relative()
                    .child(line)
                    .with_animation(
                        SharedString::from(format!("message.fade:{}:{i}", message.id)),
                        Animation::new(FADE).with_easing(ease_out_quint()),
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
    if message.role == Role::User && look.entered {
        bubble
            .with_animation(
                SharedString::from(format!("message.enter:{}", message.id)),
                Animation::new(BUBBLE_ENTER).with_easing(ease_out_quint()),
                |el, d| el.opacity(d).top(px(BUBBLE_RISE * (1. - d))),
            )
            .into_any_element()
    } else {
        bubble.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::rc::Rc;
    use std::time::Duration;

    use super::{
        ActivityTone, Block, Compaction, GROW, Grow, Look, RichBlock, RowsView, SubtitleTone,
        Toggle, ToolCall, advance, blocks, changed, compaction_state, context_before, extent,
        fingerprint, header_subtitle, image_format_of, is_compact_message,
        is_hidden_compaction_reply, is_image_name, is_scrolled_away, message, plan_current,
        plan_done, plan_of, queued, queued_display, revealed, rich_blocks, tool_output_key,
        tools_key, track_arrivals, working_activity, working_items,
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

    fn sent(role: Role, text: &str) -> Message {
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
    fn only_rows_from_the_first_change_are_laid_out_again() {
        assert_eq!(changed(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(changed(&[1, 2, 3], &[1, 2, 4]), Some((2..3, 1)));
        assert_eq!(changed(&[1, 2], &[1, 2, 3, 4]), Some((2..2, 2)));
        assert_eq!(changed(&[1, 2, 3], &[1, 2]), Some((2..3, 0)));
        assert_eq!(changed(&[], &[1]), Some((0..0, 1)));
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
    fn header_subtitle_shows_model_and_status() {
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
        };
        assert_eq!(
            header_subtitle(Some(&chat), 0),
            Some(("claude-sonnet-4".into(), SubtitleTone::Muted))
        );
        chat.status = ChatStatus::Running;
        assert_eq!(
            header_subtitle(Some(&chat), 0),
            Some(("claude-sonnet-4 · Working…".into(), SubtitleTone::Muted))
        );
        assert_eq!(
            header_subtitle(Some(&chat), 1),
            Some((
                "claude-sonnet-4 · Waiting for approval".into(),
                SubtitleTone::Warning
            ))
        );
        chat.model = None;
        chat.status = ChatStatus::Error;
        assert_eq!(
            header_subtitle(Some(&chat), 0),
            Some(("Claude · Failed".into(), SubtitleTone::Danger))
        );
        assert_eq!(header_subtitle(None, 0), None);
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
