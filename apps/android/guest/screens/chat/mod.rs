//! The open chat, or the one being begun: its messages, the composer, and the tools it ran.
//!
//! Messages sit under day stamps and follow the newest one while the list is at its bottom. The
//! composer sends, queues while a turn runs, stops it, attaches files, dictates, mentions
//! other chats and offers `/goal`. The model picker and the list of turns rise as sheets over the screen.

mod chips;
mod commands;
mod composer;
mod effort;
mod mention;
mod messages;
mod models;
mod projects;
mod rail;
mod talk;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{App, AppContext as _, BorrowAppContext as _, Global, Subscription};
use loom_core::{Element, ElementKind, Keyframes, ViewProperty};
use patchwork_client::{AttachmentLoadError, Features, Session};
use patchwork_ui::{fs_lg, fs_sm, radius_lg, theme};
use loom_android::Speech;
use crate::shared::{TOUCH, UNTITLED, compat, model_name, title_of};
use patchwork_protocol::chats::ChatStatus;
use patchwork_protocol::messages::{MessageStatus, Part, ToolStatus};

use crate::shell::{Screen, Shell};
use crate::ui::{Cx, Ui as _, col, depth, icon, icon_button, row, text};

/// How often the working bar's clock moves on while a turn runs.
const TICK: Duration = Duration::from_secs(1);
/// How far from the bottom of the messages, in dp, the jump to the newest one shows.
const AWAY: f32 = 240.0;
/// How near the top of the messages, in dp, older ones load, and near the bottom, newer ones.
/// Java reports crossing it.
const NEAR_TOP: f32 = 240.0;
/// How many messages a chat opens with, and how many more each load near the top adds.
const PAGE: usize = 20;
/// How many pages the messages hold at most; past it, a page loaded at one end drops one at the
/// other.
const WINDOW: usize = 3;
/// The speech recognizer heard nothing it could match.
const NO_MATCH: i32 = 7;
/// The speech recognizer heard no speech before it gave up.
const SPEECH_TIMEOUT: i32 = 6;
/// The phone has no speech recognizer.
const NO_RECOGNIZER: i32 = -1;
/// The person refused the microphone.
const REFUSED: i32 = -2;
const LANGUAGE_MISSING: i32 = 12;
const LANGUAGE_UNAVAILABLE: i32 = 13;
/// The height of the strip at the top of a sheet that holds its handle.
const HANDLE_ROOM: f32 = 24.0;
/// The width of a sheet's handle.
const HANDLE_WIDE: f32 = 32.0;
/// The thickness of a sheet's handle.
const HANDLE_TALL: f32 = 4.0;
const MAX_CACHED_IMAGES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ImageSource {
    Attachment(usize),
    Tool(String),
}

pub(crate) type AttachmentKey = (String, String, ImageSource);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AttachmentImage {
    Loading,
    Ready {
        key: String,
        width: Option<u32>,
        height: Option<u32>,
        is_thumbnail: bool,
    },
    Failed,
}

/// A file picked for the next message.
#[derive(Debug)]
pub(crate) struct Picked {
    pub(crate) id: u64,
    pub(crate) name: String,
    /// Its bytes, or why it can't be sent.
    pub(crate) data: Result<Vec<u8>, &'static str>,
    /// The key of its preview, given to Java, when it is a picture.
    pub(crate) preview: Option<String>,
    /// Cleared when the picked file is removed or sent so an in-flight decode drops its bitmap.
    pub(crate) preview_alive: Option<Arc<AtomicBool>>,
}

impl Drop for Picked {
    fn drop(&mut self) {
        if let Some(alive) = &self.preview_alive {
            alive.store(false, Ordering::Release);
        }
        if let Some(key) = self.preview.take() {
            loom_android::image(&key, &[]);
        }
    }
}

/// A sheet risen over the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sheet {
    /// The models, of agent `agent`, with the legacy ones on their own page when `legacy`.
    Models {
        agent: String,
        legacy: bool,
    },
    /// The thinking levels of the chat's model.
    Effort,
    /// The chat's turns.
    Turns,
    Project,
    Image {
        key: String,
        name: String,
        caption: Option<String>,
    },
}

#[derive(Debug, Default)]
pub(crate) struct SavedDraft {
    pub(crate) draft: String,
    pub(crate) files: Vec<Picked>,
    pub(crate) picked_chats: Vec<(String, String)>,
}

/// An active dictation recording bound to the chat where it started.
#[derive(Debug, Clone)]
pub(crate) struct DictationSession {
    pub(crate) id: u64,
    pub(crate) origin_chat: Option<String>,
    pub(crate) base: String,
    pub(crate) last_applied: String,
    pub(crate) edited: bool,
}

/// A stopped dictation waiting for its final transcript from Android.
#[derive(Debug, Clone)]
pub(crate) struct PendingDictation {
    pub(crate) origin_chat: Option<String>,
    pub(crate) base: String,
    pub(crate) last_applied: String,
    pub(crate) edited: bool,
}

/// What the screen keeps between frames.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each fold of the screen opens on its own"
)]
pub(crate) struct State {
    /// The chat the rest is about; `None` while one is being begun.
    pub(crate) chat: Option<String>,
    /// The text in the composer.
    pub(crate) draft: String,
    /// Bumped to put `draft` into the field.
    pub(crate) seq: u64,
    /// The files picked for the next message.
    pub(crate) files: Vec<Picked>,
    pub(crate) next_file: u64,
    /// Monotonic token and target chat for each launched file picker.
    pub(crate) next_pick_token: u64,
    pub(crate) pending_picks: HashMap<u64, Option<String>>,
    /// The chats mentioned with their sigil, by name and id.
    pub(crate) picked_chats: Vec<(String, String)>,
    /// Whether a send waits for the briefs of the chats it brings in.
    pub(crate) handoff_held: bool,
    pub(crate) drafts: HashMap<Option<String>, SavedDraft>,
    /// The open chat's draft as the computer and this phone last agreed on it.
    pub(crate) synced: String,
    /// The tool runs and outputs opened, by key.
    pub(crate) open: BTreeSet<String>,
    pub(crate) working_open: bool,
    pub(crate) plan_open: bool,
    pub(crate) queue_collapsed: bool,
    pub(crate) sheet: Option<Sheet>,
    /// Whether the sheet is sliding away, to be dropped once it is gone.
    pub(crate) closing: bool,
    /// Whether the messages are scrolled away from the newest.
    pub(crate) away: bool,
    /// Bumped to scroll the messages to the newest.
    pub(crate) scroll_end: u64,
    /// The row of the turn the messages start at, after a jump from the turns sheet.
    pub(crate) from: Option<usize>,
    /// How many pages above the newest page the shown messages start.
    pub(crate) older: usize,
    pub(crate) next_speech_id: u64,
    pub(crate) dictation: Option<DictationSession>,
    pub(crate) pending_dictations: HashMap<u64, PendingDictation>,
    pub(crate) talk: Option<talk::Talk>,
    /// The live conversation's microphone hold and chimes.
    pub(crate) live: talk::Live,
    /// How far into each reply's prose the phone read aloud before it was cut short, by id.
    pub(crate) said: HashMap<String, usize>,
    /// Whether the composer's field has the keyboard.
    pub(crate) focused: bool,
    pub(crate) attachment_images: HashMap<AttachmentKey, AttachmentImage>,
    attachment_order: Vec<AttachmentKey>,
    next_attachment_image: u64,
    pending_open_image: Option<(AttachmentKey, String, Option<String>)>,
    pub(crate) open_full_image: Option<(AttachmentKey, String, Arc<AtomicBool>)>,
    was_online: bool,
    /// How far the opened image is zoomed; zero before any pinch, one at rest.
    pub(crate) image_zoom: f32,
    /// How far the zoomed image is dragged from centre, in dp.
    pub(crate) image_pan: (f32, f32),
    // The host reports cumulative displacement and scale from gesture start.
    gesture_pan: (f32, f32),
    gesture_zoom: f32,
    pub(crate) open_picked_preview: Option<(String, Arc<AtomicBool>)>,
    pub(crate) deferred_image_evictions: Vec<String>,
    ticking: bool,
}

impl State {
    pub(crate) fn clear_open_full_image(&mut self) {
        if let Some((_, key, alive)) = self.open_full_image.take() {
            alive.store(false, Ordering::Release);
            loom_android::image(&key, &[]);
        }
    }

    pub(crate) fn clear_open_picked_preview(&mut self) {
        self.clear_open_full_image();
        if let Some((key, alive)) = self.open_picked_preview.take() {
            alive.store(false, Ordering::Release);
            loom_android::image(&key, &[]);
        }
        for key in self.deferred_image_evictions.drain(..) {
            loom_android::image(&key, &[]);
        }
    }

    pub(crate) fn clear_picked_files(&mut self) {
        self.clear_open_picked_preview();
        self.files.clear();
        self.drafts.clear();
    }

    pub(crate) fn dictating(&self) -> bool {
        self.dictation.is_some()
    }

    pub(crate) fn allocate_speech_id(&mut self) -> u64 {
        self.next_speech_id = self.next_speech_id.saturating_add(1).max(1);
        self.next_speech_id
    }

    fn follow(&mut self, chat: Option<String>, keep_draft: bool) {
        let previous = std::mem::replace(&mut self.chat, chat);
        self.open.clear();
        self.working_open = false;
        self.plan_open = false;
        self.queue_collapsed = false;
        self.sheet = None;
        self.clear_open_picked_preview();
        self.closing = false;
        self.away = false;
        self.from = None;
        self.older = 0;
        self.scroll_end += 1;
        self.pending_open_image = None;
        self.handoff_held = false;
        self.attachment_images
            .retain(|_, status| !matches!(status, AttachmentImage::Failed));
        if keep_draft && previous != self.chat {
            if let Some(dictation) = &mut self.dictation
                && dictation.origin_chat == previous
            {
                dictation.origin_chat.clone_from(&self.chat);
            }
            for pending in self.pending_dictations.values_mut() {
                if pending.origin_chat == previous {
                    pending.origin_chat.clone_from(&self.chat);
                }
            }
        }
        if !keep_draft && previous != self.chat {
            self.synced.clear();
            if self.draft.is_empty() && self.files.is_empty() && self.picked_chats.is_empty() {
                self.drafts.remove(&previous);
            } else {
                self.drafts.insert(
                    previous,
                    SavedDraft {
                        draft: std::mem::take(&mut self.draft),
                        files: std::mem::take(&mut self.files),
                        picked_chats: std::mem::take(&mut self.picked_chats),
                    },
                );
            }
            if let Some(saved) = self.drafts.remove(&self.chat) {
                self.draft = saved.draft;
                self.files = saved.files;
                self.picked_chats = saved.picked_chats;
            } else {
                self.draft.clear();
                self.files.clear();
                self.picked_chats.clear();
            }
            self.dictation = None;
            self.seq += 1;
        }
    }

    /// Shows the newest message.
    pub(crate) fn show_newest(&mut self) {
        self.from = None;
        self.older = 0;
        self.away = false;
        self.scroll_end += 1;
    }

    /// Resets transient activity-bound state when a new Android Activity attaches.
    pub(crate) fn reset_for_attach(&mut self, cx: &mut App) {
        self.talk = None;
        self.live = talk::Live::default();
        self.dictation = None;
        self.pending_dictations.clear();
        self.focused = false;
        if cx.has_global::<Device>() {
            cx.update_global::<Device, _>(|device, _| {
                device.listening = None;
                device.hearing = None;
            });
        }
    }

    /// Releases cached attachment images under memory pressure, keeping any open fullscreen image.
    pub(crate) fn trim_memory(&mut self) {
        let open_key = match &self.sheet {
            Some(Sheet::Image { key, .. }) => Some(key.clone()),
            _ => None,
        };
        let mut evicted = Vec::new();
        self.attachment_images.retain(|_, status| match status {
            AttachmentImage::Ready { key, .. } => {
                let keep = open_key.as_deref() == Some(key.as_str());
                if !keep {
                    evicted.push(key.clone());
                }
                keep
            }
            AttachmentImage::Loading | AttachmentImage::Failed => false,
        });
        for key in evicted {
            loom_android::image(&key, &[]);
        }
        let images = &self.attachment_images;
        self.attachment_order.retain(|k| images.contains_key(k));
    }
}

/// Something the phone reported for the composer.
#[derive(Debug)]
enum Arrival {
    /// Dictated words, final.
    Words { session: u64, words: String },
    /// A picked file; `None` when the phone could not read it whole.
    File {
        token: u64,
        name: String,
        data: Option<Vec<u8>>,
    },
    Ended {
        session: u64,
        notice: Option<&'static str>,
        fatal: bool,
    },
    /// The phone finished reading a reply aloud; false when it had no voice to read it.
    Spoken(bool),
    /// The phone began reading this word of the reply aloud.
    Word(String),
    /// Hold to record was turned on or off from the microphone picker.
    Hold(bool),
    /// Speak replies was turned on or off from the microphone picker.
    Speak(bool),
    /// The microphone began or stopped sending only silence.
    Silent { session: u64, silent: bool },
    /// Voice input or playback was interrupted by Android audio focus, route change, or pause.
    Interrupted,
}

/// What the microphone and the file picker reported, waiting for the chat to take it.
#[derive(Debug, Default)]
struct Device {
    listening: Option<u64>,
    hearing: Option<(u64, String)>,
    arrived: Vec<Arrival>,
}

impl Global for Device {}

/// Whether the open chat's turn is running.
pub(crate) fn running(cx: &App) -> bool {
    Session::get(cx)
        .chats
        .open_chat()
        .is_some_and(|chat| chat.status == ChatStatus::Running)
}

/// Whether the open chat is currently compacting its context.
pub(crate) fn compacting(cx: &App) -> bool {
    messages::is_compacting_now(&Session::get(cx).messages.list, running(cx))
}

pub(crate) fn has_live_work(cx: &App) -> bool {
    running(cx)
        || Session::get(cx)
            .messages
            .list
            .iter()
            .any(|m| m.status != MessageStatus::Queued && !m.background.is_empty())
}

/// Whether `action` can run against the paired Patchwork, which needs `feature`. Says why not
/// at the bottom when it cannot.
pub(crate) fn gate(shell: &mut Shell, action: &str, feature: Features, cx: &mut Cx<'_>) -> bool {
    if compat::check(action, feature, cx).is_none() {
        return true;
    }
    if Session::get(cx).server.is_none() {
        Session::load_server_info(cx);
        shell.toast(
            "Couldn't check Patchwork on your computer yet. Try again.",
            None,
            cx,
        );
    } else {
        shell.toast(format!("Update Patchwork to {action}"), None, cx);
    }
    false
}

/// `base` with `words` after it, a space between.
fn joined(base: &str, words: &str) -> String {
    let words = words.trim();
    if base.trim().is_empty() {
        words.to_string()
    } else if base.ends_with(char::is_whitespace) || words.is_empty() {
        format!("{base}{words}")
    } else {
        format!("{base} {words}")
    }
}

/// What to say when dictation ended with recognizer error `code`; nothing for silence.
fn voice_notice(code: i32) -> Option<&'static str> {
    match code {
        NO_MATCH | SPEECH_TIMEOUT => None,
        NO_RECOGNIZER => Some("Voice isn't available on this phone"),
        REFUSED => Some("Allow the microphone to use voice"),
        LANGUAGE_MISSING | LANGUAGE_UNAVAILABLE => {
            Some("Download offline speech for your language in your phone's settings")
        }
        _ => Some("Couldn't hear that. Try again."),
    }
}

/// Takes what speech recognition reported.
pub(crate) fn heard(heard: Speech, cx: &mut App) {
    if matches!(heard, Speech::Level(_)) {
        return;
    }
    cx.default_global::<Device>();
    cx.update_global::<Device, _>(|device, _| match heard {
        Speech::Ready { session } => device.listening = Some(session),
        Speech::Partial { session, text } => {
            device.listening = Some(session);
            device.hearing = Some((session, text));
        }
        Speech::Final { session, text } => {
            if device.listening == Some(session) {
                device.listening = None;
            }
            if device
                .hearing
                .as_ref()
                .is_some_and(|(id, _)| *id == session)
            {
                device.hearing = None;
            }
            device.arrived.push(Arrival::Words {
                session,
                words: text,
            });
        }
        Speech::Error { session, code } => {
            if device.listening == Some(session) {
                device.listening = None;
            }
            if device
                .hearing
                .as_ref()
                .is_some_and(|(id, _)| *id == session)
            {
                device.hearing = None;
            }
            device.arrived.push(Arrival::Ended {
                session,
                notice: voice_notice(code),
                fatal: matches!(code, NO_RECOGNIZER | REFUSED),
            });
        }
        Speech::Spoken(voiced) => device.arrived.push(Arrival::Spoken(voiced)),
        Speech::Word(word) => device.arrived.push(Arrival::Word(word)),
        Speech::Hold(on) => device.arrived.push(Arrival::Hold(on)),
        Speech::Speak(on) => device.arrived.push(Arrival::Speak(on)),
        Speech::Silent { session, silent } => {
            device.arrived.push(Arrival::Silent { session, silent });
        }
        Speech::Interrupted => {
            device.listening = None;
            device.hearing = None;
            device.arrived.push(Arrival::Interrupted);
        }
        Speech::Level(_) => {}
    });
}

/// Applies finalized dictation words to `origin_chat`, updating the open composer when it still
/// matches or the saved draft of a surviving chat without triggering auto-send.
fn apply_dictation_final(
    state: &mut State,
    origin_chat: Option<String>,
    base: String,
    last_applied: &str,
    edited: bool,
    words: &str,
    cx: &mut Cx<'_>,
) {
    if state.chat == origin_chat {
        let anchor = if edited || state.draft != last_applied {
            state.draft.clone()
        } else {
            base
        };
        let next = joined(&anchor, words);
        if next != state.draft {
            state.draft = next;
            state.seq += 1;
            share_draft(state, cx);
        }
        return;
    }
    if words.trim().is_empty() {
        return;
    }
    if let Some(chat_id) = origin_chat.as_deref()
        && Session::get(cx).chats.find(chat_id).is_none()
    {
        return;
    }
    let saved = state.drafts.entry(origin_chat).or_default();
    let anchor = if !edited && saved.draft == last_applied {
        base
    } else {
        saved.draft.clone()
    };
    saved.draft = joined(&anchor, words);
}

/// Takes a file the person picked. `data` is `None` when the phone could not read it whole.
pub(crate) fn picked(token: u64, name: String, data: Option<Vec<u8>>, cx: &mut App) {
    cx.default_global::<Device>();
    cx.update_global::<Device, _>(|device, _| {
        device.arrived.push(Arrival::File { token, name, data });
    });
}

/// Brings what the phone reported into the composer.
fn device_changed(shell: &mut Shell, cx: &mut Cx<'_>) {
    let (listening, hearing) = cx.try_global::<Device>().map_or((None, None), |device| {
        (device.listening, device.hearing.clone())
    });
    let arrived = if cx
        .try_global::<Device>()
        .is_some_and(|device| !device.arrived.is_empty())
    {
        cx.update_global::<Device, _>(|device, _| std::mem::take(&mut device.arrived))
    } else {
        Vec::new()
    };
    let state = &mut shell.screens.chat;
    if let (Some(listening_id), Some((hearing_id, hearing))) = (listening, hearing)
        && listening_id == hearing_id
    {
        if state.talk.is_some() && state.live.speech_id == Some(hearing_id) {
            talk::partial(state, &hearing);
        } else if let Some(dictation) = &mut state.dictation
            && dictation.id == hearing_id
            && dictation.origin_chat == state.chat
            && !dictation.edited
        {
            let next = joined(&dictation.base, &hearing);
            if next != state.draft {
                state.draft.clone_from(&next);
                dictation.last_applied = next;
                state.seq += 1;
            }
        }
    }
    for arrival in arrived {
        match arrival {
            Arrival::Words { session, words } => {
                if shell.screens.chat.talk.is_some()
                    && shell.screens.chat.live.speech_id == Some(session)
                {
                    shell.screens.chat.live.speech_id = None;
                    talk::heard(shell, &words, cx);
                } else if shell
                    .screens
                    .chat
                    .dictation
                    .as_ref()
                    .is_some_and(|dictation| dictation.id == session)
                {
                    if let Some(dictation) = shell.screens.chat.dictation.take() {
                        apply_dictation_final(
                            &mut shell.screens.chat,
                            dictation.origin_chat,
                            dictation.base,
                            &dictation.last_applied,
                            dictation.edited,
                            &words,
                            cx,
                        );
                    }
                } else if let Some(pending) = shell.screens.chat.pending_dictations.remove(&session)
                {
                    apply_dictation_final(
                        &mut shell.screens.chat,
                        pending.origin_chat,
                        pending.base,
                        &pending.last_applied,
                        pending.edited,
                        &words,
                        cx,
                    );
                }
            }
            Arrival::File { token, name, data } => {
                composer::attach(&mut shell.screens.chat, token, name, data, cx);
            }
            Arrival::Ended {
                session,
                notice,
                fatal,
            } => {
                if shell.screens.chat.talk.is_some()
                    && shell.screens.chat.live.speech_id == Some(session)
                {
                    shell.screens.chat.live.speech_id = None;
                    talk::ended(shell, notice, fatal, cx);
                } else if shell
                    .screens
                    .chat
                    .dictation
                    .as_ref()
                    .is_some_and(|dictation| dictation.id == session)
                {
                    shell.screens.chat.dictation = None;
                    if let Some(notice) = notice {
                        shell.toast(notice, None, cx);
                    }
                } else if let Some(pending) = shell.screens.chat.pending_dictations.remove(&session)
                    && shell.screens.chat.chat == pending.origin_chat
                    && let Some(notice) = notice
                {
                    shell.toast(notice, None, cx);
                }
            }
            Arrival::Spoken(voiced) => talk::spoken(shell, voiced, cx),
            Arrival::Word(word) => talk::word(&mut shell.screens.chat, &word, cx),
            Arrival::Hold(on) => talk::set_hold(shell, on, cx),
            Arrival::Speak(on) => talk::set_speak(shell, on),
            Arrival::Silent { session, silent } => {
                if shell.screens.chat.talk.is_some()
                    && shell.screens.chat.live.speech_id == Some(session)
                {
                    talk::set_silent(&mut shell.screens.chat, silent);
                }
            }
            Arrival::Interrupted => {
                shell.screens.chat.dictation = None;
                shell.screens.chat.pending_dictations.clear();
                talk::interrupt(&mut shell.screens.chat, cx);
            }
        }
    }
    shell.refresh();
}

/// Takes the open chat's draft from the computer into the composer, with the chats it brings
/// in, unless the composer changed here since they last agreed.
fn adopt_draft(state: &mut State, cx: &mut App) {
    let session = Session::get(cx);
    let (theirs, mentions) = state
        .chat
        .as_deref()
        .and_then(|id| session.chats.find(id))
        .map(|chat| {
            (
                chat.draft.clone().unwrap_or_default(),
                chat.draft_mentions.clone(),
            )
        })
        .unwrap_or_default();
    if theirs == state.synced {
        return;
    }
    let ours = if state.draft.trim().is_empty() {
        ""
    } else {
        state.draft.as_str()
    };
    let adopt = ours == state.synced;
    state.synced = theirs;
    if adopt {
        state.draft.clone_from(&state.synced);
        state.seq += 1;
        mention::adopt_mentions(state, &mentions, cx);
    }
}

/// Shares what the composer holds now with the computer.
pub(crate) fn share_draft(state: &mut State, cx: &mut Cx<'_>) {
    state.synced = if state.draft.trim().is_empty() {
        String::new()
    } else {
        state.draft.clone()
    };
    Session::set_draft(state.draft.clone(), mention::draft_mentions(state), cx);
}

/// Follows a change of chat, and keeps the clock going while a turn runs.
fn session_changed(shell: &mut Shell, cx: &mut Cx<'_>) {
    if shell.nav.shown != Screen::Chat {
        return;
    }
    let session = Session::get(cx);
    let open = session.chats.open.clone();
    let online = session.connection.is_online();
    let state = &mut shell.screens.chat;
    let reconnected = online && !state.was_online;
    if reconnected {
        state
            .attachment_images
            .retain(|_, status| !matches!(status, AttachmentImage::Failed));
    }
    state.was_online = online;
    let chat_changed = state.chat != open;
    if chat_changed {
        let keep = state.chat.is_none();
        if !keep {
            talk::end(state, cx);
            talk::stop_dictation(state, cx);
        }
        state.follow(open, keep);
    }
    adopt_draft(state, cx);
    models::ensure_loaded(cx, reconnected || chat_changed);
    talk::follow_reply(shell, cx);
    load_visible_images(shell, cx);
    mention::resume_held(shell, cx);
    tick(shell, cx);
}

fn store_attachment_image(
    state: &mut State,
    att_key: AttachmentKey,
    image_key: String,
    width: Option<u32>,
    height: Option<u32>,
    is_thumbnail: bool,
) {
    state.attachment_order.retain(|k| k != &att_key);
    state.attachment_order.push(att_key.clone());
    state.attachment_images.insert(
        att_key,
        AttachmentImage::Ready {
            key: image_key,
            width,
            height,
            is_thumbnail,
        },
    );
    let open_key = match &state.sheet {
        Some(Sheet::Image { key, .. }) => Some(key.clone()),
        _ => None,
    };
    while state.attachment_order.len() > MAX_CACHED_IMAGES {
        let Some(pos) =
            state
                .attachment_order
                .iter()
                .position(|k| match state.attachment_images.get(k) {
                    Some(AttachmentImage::Ready { key, .. }) => {
                        open_key.as_deref() != Some(key.as_str())
                    }
                    _ => true,
                })
        else {
            break;
        };
        let oldest = state.attachment_order.remove(pos);
        if let Some(AttachmentImage::Ready { key, .. }) = state.attachment_images.remove(&oldest) {
            loom_android::image(&key, &[]);
        }
    }
}

fn fetch_attachment_thumbnail(
    shell: &mut Shell,
    chat_id: String,
    message_id: String,
    source: ImageSource,
    cx: &mut Cx<'_>,
) {
    let key = (chat_id.clone(), message_id.clone(), source.clone());
    if shell.screens.chat.attachment_images.contains_key(&key) {
        return;
    }

    let weak = cx.entity().downgrade();
    let cb_key = key.clone();
    let on_done = move |result: Result<patchwork_client::LoadedAttachment, AttachmentLoadError>,
                        cx: &mut App| match result {
        Ok(loaded) => {
            let image_key = weak
                .update(cx, |shell, _| {
                    shell.screens.chat.next_attachment_image =
                        shell.screens.chat.next_attachment_image.wrapping_add(1);
                    let prefix = if loaded.is_thumbnail {
                        "chat-att-thumb"
                    } else {
                        "chat-att"
                    };
                    format!("{prefix}-{}", shell.screens.chat.next_attachment_image)
                })
                .ok();
            let Some(image_key) = image_key else {
                return;
            };
            let bg_key = image_key.clone();
            let bytes = loaded.bytes;
            let width = loaded.width;
            let height = loaded.height;
            let is_thumbnail = loaded.is_thumbnail;
            let decode = cx.background_spawn(async move {
                loom_android::image(&bg_key, &bytes);
            });
            cx.spawn(async move |cx| {
                decode.await;
                let updated = weak.update(cx, |shell, _| {
                    let state = &mut shell.screens.chat;
                    store_attachment_image(
                        state,
                        cb_key.clone(),
                        image_key.clone(),
                        width,
                        height,
                        is_thumbnail,
                    );
                    if let Some((pending_key, name, caption)) = state.pending_open_image.as_ref()
                        && pending_key == &cb_key
                        && state.sheet.is_none()
                    {
                        loom_android::call("keyboard_hide", "");
                        state.image_zoom = 0.0;
                        state.image_pan = (0.0, 0.0);
                        state.sheet = Some(Sheet::Image {
                            key: image_key.clone(),
                            name: name.clone(),
                            caption: caption.clone(),
                        });
                        if !is_thumbnail {
                            state.pending_open_image = None;
                        }
                    }
                    shell.refresh();
                });
                if updated.is_err() {
                    loom_android::image(&image_key, &[]);
                }
            })
            .detach();
        }
        Err(AttachmentLoadError::Disconnected) => {
            let _ = weak.update(cx, |shell, _| {
                shell.screens.chat.attachment_images.remove(&cb_key);
                shell.refresh();
            });
        }
        Err(AttachmentLoadError::Failed(_)) => {
            let _ = weak.update(cx, |shell, _| {
                shell
                    .screens
                    .chat
                    .attachment_images
                    .insert(cb_key.clone(), AttachmentImage::Failed);
                shell.refresh();
            });
        }
    };
    let started = match source {
        ImageSource::Attachment(index) => Session::load_attachment_thumbnail(
            chat_id,
            message_id,
            index,
            patchwork_client::INLINE_THUMBNAIL_MAX_DIMENSION,
            cx,
            on_done,
        ),
        ImageSource::Tool(tool_id) => Session::load_tool_image_thumbnail(
            chat_id,
            message_id,
            tool_id,
            patchwork_client::INLINE_THUMBNAIL_MAX_DIMENSION,
            cx,
            on_done,
        ),
    };
    if started {
        shell
            .screens
            .chat
            .attachment_images
            .insert(key, AttachmentImage::Loading);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "full-image fetch needs target identity, display metadata, and preview state"
)]
fn fetch_attachment_original(
    shell: &mut Shell,
    chat_id: String,
    message_id: String,
    source: ImageSource,
    name: String,
    caption: Option<String>,
    has_preview_open: bool,
    cx: &mut Cx<'_>,
) {
    let key = (chat_id.clone(), message_id.clone(), source.clone());
    let state = &mut shell.screens.chat;
    state.clear_open_full_image();
    state.next_attachment_image = state.next_attachment_image.wrapping_add(1);
    let full_key = format!("chat-att-full-{}", state.next_attachment_image);
    let alive = Arc::new(AtomicBool::new(true));
    state.open_full_image = Some((key.clone(), full_key.clone(), Arc::clone(&alive)));
    if !has_preview_open {
        state.pending_open_image = Some((key.clone(), name.clone(), caption.clone()));
    }

    let weak = cx.entity().downgrade();
    let cb_key = key.clone();
    let cb_full_key = full_key.clone();
    let cb_alive = Arc::clone(&alive);
    let on_done = move |result: Result<patchwork_client::LoadedAttachment, AttachmentLoadError>,
                        cx: &mut App| {
        if !cb_alive.load(Ordering::Acquire) {
            return;
        }
        match result {
            Ok(loaded) => {
                let bg_key = cb_full_key.clone();
                let bg_alive = Arc::clone(&cb_alive);
                let bytes = loaded.bytes;
                let decode = cx.background_spawn(async move {
                    if !bg_alive.load(Ordering::Acquire) {
                        return false;
                    }
                    loom_android::image(&bg_key, &bytes);
                    true
                });
                cx.spawn(async move |cx| {
                    let decoded = decode.await;
                    if !decoded {
                        return;
                    }
                    let updated = weak.update(cx, |shell, _| {
                        let state = &mut shell.screens.chat;
                        let still_active = cb_alive.load(Ordering::Acquire)
                            && state
                                .open_full_image
                                .as_ref()
                                .is_some_and(|(k, img, _)| k == &cb_key && img == &cb_full_key);
                        if !still_active {
                            loom_android::image(&cb_full_key, &[]);
                            return;
                        }
                        let pending_matches = state
                            .pending_open_image
                            .as_ref()
                            .is_some_and(|(k, _, _)| k == &cb_key);
                        let sheet_open = matches!(state.sheet, Some(Sheet::Image { .. }));
                        if pending_matches || sheet_open {
                            if pending_matches {
                                state.pending_open_image = None;
                                state.image_zoom = 0.0;
                                state.image_pan = (0.0, 0.0);
                            }
                            loom_android::call("keyboard_hide", "");
                            state.sheet = Some(Sheet::Image {
                                key: cb_full_key.clone(),
                                name,
                                caption,
                            });
                            shell.refresh();
                        } else {
                            state.clear_open_full_image();
                        }
                    });
                    if updated.is_err() {
                        loom_android::image(&cb_full_key, &[]);
                    }
                })
                .detach();
            }
            Err(AttachmentLoadError::Disconnected) => {
                let _ = weak.update(cx, |shell, cx| {
                    let state = &mut shell.screens.chat;
                    if state
                        .open_full_image
                        .as_ref()
                        .is_some_and(|(_, img, _)| img == &cb_full_key)
                    {
                        state.clear_open_full_image();
                    }
                    let was_pending = state
                        .pending_open_image
                        .as_ref()
                        .is_some_and(|(k, _, _)| k == &cb_key);
                    if was_pending {
                        state.pending_open_image = None;
                        if state.sheet.is_none() {
                            shell.toast("Not connected to Patchwork", None, cx);
                        }
                    }
                    shell.refresh();
                });
            }
            Err(AttachmentLoadError::Failed(_)) => {
                let _ = weak.update(cx, |shell, cx| {
                    let state = &mut shell.screens.chat;
                    if state
                        .open_full_image
                        .as_ref()
                        .is_some_and(|(_, img, _)| img == &cb_full_key)
                    {
                        state.clear_open_full_image();
                    }
                    let was_pending = state
                        .pending_open_image
                        .as_ref()
                        .is_some_and(|(k, _, _)| k == &cb_key);
                    if was_pending {
                        state.pending_open_image = None;
                        if state.sheet.is_none() {
                            shell.toast("Image unavailable", None, cx);
                        }
                    }
                    shell.refresh();
                });
            }
        }
    };
    let started = match source {
        ImageSource::Attachment(index) => {
            Session::load_attachment(chat_id, message_id, index, cx, on_done)
        }
        ImageSource::Tool(tool_id) => {
            Session::load_tool_image(chat_id, message_id, tool_id, cx, on_done)
        }
    };
    if !started {
        let state = &mut shell.screens.chat;
        state.clear_open_full_image();
        if state
            .pending_open_image
            .as_ref()
            .is_some_and(|(k, _, _)| k == &key)
        {
            state.pending_open_image = None;
        }
        if !has_preview_open {
            shell.toast("Not connected to Patchwork", None, cx);
        }
    }
}

pub(super) fn load_visible_images(shell: &mut Shell, cx: &mut Cx<'_>) {
    let needed: Vec<AttachmentKey> = {
        let session = Session::get(cx);
        if !session.connection.is_online() {
            return;
        }
        let messages = &session.messages.list;
        let range = messages::visible_range(&shell.screens.chat, messages.len());
        let mut keys = Vec::new();
        for m in &messages[range] {
            if m.status == MessageStatus::Queued {
                continue;
            }
            for (ix, name) in m.attachments.iter().enumerate() {
                if name.ends_with(" chat.md") || !messages::is_image_name(name) {
                    continue;
                }
                let key = (m.chat_id.clone(), m.id.clone(), ImageSource::Attachment(ix));
                if !shell.screens.chat.attachment_images.contains_key(&key) {
                    keys.push(key);
                }
            }
            for part in &m.parts {
                if let Part::Tool {
                    id,
                    status: ToolStatus::Done,
                    image: Some(_),
                    ..
                } = part
                {
                    let key = (
                        m.chat_id.clone(),
                        m.id.clone(),
                        ImageSource::Tool(id.clone()),
                    );
                    if !shell.screens.chat.attachment_images.contains_key(&key) {
                        keys.push(key);
                    }
                }
            }
        }
        keys
    };
    for (chat_id, message_id, source) in needed {
        fetch_attachment_thumbnail(shell, chat_id, message_id, source, cx);
    }
}

pub(super) fn open_attachment_image(
    shell: &mut Shell,
    chat_id: String,
    message_id: String,
    index: usize,
    name: String,
    cx: &mut Cx<'_>,
) {
    open_image(
        shell,
        chat_id,
        message_id,
        ImageSource::Attachment(index),
        name,
        None,
        cx,
    );
}

pub(super) fn open_tool_image(
    shell: &mut Shell,
    chat_id: String,
    message_id: String,
    tool_id: String,
    name: String,
    caption: Option<String>,
    cx: &mut Cx<'_>,
) {
    open_image(
        shell,
        chat_id,
        message_id,
        ImageSource::Tool(tool_id),
        name,
        caption,
        cx,
    );
}

fn open_image(
    shell: &mut Shell,
    chat_id: String,
    message_id: String,
    source: ImageSource,
    name: String,
    caption: Option<String>,
    cx: &mut Cx<'_>,
) {
    let key = (chat_id.clone(), message_id.clone(), source.clone());
    if matches!(
        shell.screens.chat.attachment_images.get(&key),
        Some(AttachmentImage::Failed)
    ) {
        shell.screens.chat.attachment_images.remove(&key);
        fetch_attachment_thumbnail(
            shell,
            chat_id.clone(),
            message_id.clone(),
            source.clone(),
            cx,
        );
    }
    if let Some(AttachmentImage::Ready {
        key: img_key,
        is_thumbnail,
        ..
    }) = shell.screens.chat.attachment_images.get(&key).cloned()
    {
        loom_android::call("keyboard_hide", "");
        shell.screens.chat.pending_open_image = None;
        shell.screens.chat.image_zoom = 0.0;
        shell.screens.chat.image_pan = (0.0, 0.0);
        shell.screens.chat.sheet = Some(Sheet::Image {
            key: img_key,
            name: name.clone(),
            caption: caption.clone(),
        });
        shell.refresh();
        if is_thumbnail {
            fetch_attachment_original(shell, chat_id, message_id, source, name, caption, true, cx);
        } else {
            shell.screens.chat.clear_open_full_image();
        }
        return;
    }
    fetch_attachment_original(shell, chat_id, message_id, source, name, caption, false, cx);
}

/// Redraws the screen each second while the open chat's turn runs or a handoff brief is being
/// written, so their clocks move on.
fn tick(shell: &mut Shell, cx: &mut Cx<'_>) {
    if shell.screens.chat.ticking || !(has_live_work(cx) || Session::get(cx).handoffs.any_writing())
    {
        return;
    }
    shell.screens.chat.ticking = true;
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            let going = this
                .update(cx, |shell, cx| {
                    let going = shell.nav.shown == Screen::Chat
                        && (has_live_work(cx) || Session::get(cx).handoffs.any_writing());
                    if going {
                        shell.refresh();
                    } else {
                        shell.screens.chat.ticking = false;
                    }
                    going
                })
                .unwrap_or(false);
            if !going {
                break;
            }
        }
    })
    .detach();
}

/// Opens chat `chat_id` in place of the one shown.
pub(crate) fn switch_to(shell: &mut Shell, chat_id: String, cx: &mut Cx<'_>) {
    shell.open_chat(chat_id.clone(), cx);
    shell.screens.chat.follow(Some(chat_id), false);
    adopt_draft(&mut shell.screens.chat, cx);
    shell.refresh();
}

/// A sheet over the screen holding `rows`, with a scrim above it that closes it.
/// Slides the sheet away, then drops it; a picture goes at once.
pub(crate) fn close_sheet(shell: &mut Shell) {
    let state = &mut shell.screens.chat;
    match state.sheet {
        Some(Sheet::Image { .. }) => {
            state.sheet = None;
            state.pending_open_image = None;
            state.image_zoom = 0.0;
            state.image_pan = (0.0, 0.0);
            state.clear_open_picked_preview();
        }
        Some(_) => state.closing = true,
        None => {}
    }
    shell.refresh();
}

pub(crate) fn sheet(rows: Vec<Element>, closing: bool, cx: &App) -> Element {
    let t = theme(cx);
    col()
        .absolute()
        .prop("top", 0.0_f32)
        .prop("left", 0.0_f32)
        .prop("right", 0.0_f32)
        .prop("bottom", 0.0_f32)
        .with_key("chat-sheet")
        .with_child(
            col()
                .absolute()
                .prop("top", 0.0_f32)
                .prop("left", 0.0_f32)
                .prop("right", 0.0_f32)
                .prop("bottom", 0.0_f32)
                .bg(t.shadow)
                .label("Close")
                .tap(|shell, _| close_sheet(shell)),
        )
        .with_child(
            col()
                .absolute()
                .prop("left", 0.0_f32)
                .prop("right", 0.0_f32)
                .prop("bottom", 0.0_f32)
                .prop("sheet", true)
                .prop("closing", closing)
                .bg(t.bg_elevated)
                .radius(radius_lg())
                .flat_bottom()
                .pad_bottom(16.0)
                .on_key("dismiss", |shell, _| {
                    shell.screens.chat.sheet = None;
                    shell.screens.chat.closing = false;
                    shell.refresh();
                })
                .with_child(
                    col()
                        .fill_w()
                        .h(HANDLE_ROOM)
                        .align("center")
                        .justify("center")
                        .with_child(
                            col()
                                .w(HANDLE_WIDE)
                                .h(HANDLE_TALL)
                                .radius(HANDLE_TALL / 2.0)
                                .bg(t.border_strong),
                        ),
                )
                .with_children(rows),
        )
}

/// The bar at the top: back or the menu, the chat's title over its model, and the turns.
fn header(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let session = Session::get(cx);
    let chat = session.chats.open_chat();
    let title = chat.map_or_else(
        || {
            if session
                .chats
                .draft
                .as_ref()
                .is_some_and(|d| d.project_id.is_some())
            {
                "New task".to_string()
            } else {
                UNTITLED.to_string()
            }
        },
        title_of,
    );
    // The model and the thinking level, as the composer's chips show them, "Sonnet 4.5 - High".
    let subtitle = models::choice(cx).map(|(_, agent, model)| {
        let name = model_name(&agent, model.as_deref());
        if effort::levels(cx).is_empty() {
            name
        } else {
            format!("{name} - {}", effort::label(cx))
        }
    });
    let lead = if shell.nav.rooted() {
        icon_button(
            "list-bullets",
            crate::ui::menu_label(cx),
            crate::ui::menu_tint(cx),
            cx,
            |shell, cx| {
                shell.open_drawer(cx);
            },
        )
    } else {
        icon_button("arrow-left", "Back", t.text, cx, |shell, cx| {
            shell.leave(cx);
        })
    };
    let label = subtitle
        .as_ref()
        .filter(|s| !s.is_empty())
        .map(|subtitle| format!("{title}, {subtitle}. Choose model"));
    let mut middle = col()
        .grow(1.0)
        .min_h(TOUCH)
        .justify("center")
        .with_child(text(title).size(fs_lg()).bold().fg(t.text).lines(1));
    if let Some(subtitle) = subtitle.filter(|s| !s.is_empty()) {
        middle = middle.with_child(text(subtitle).size(fs_sm()).fg(t.text_muted).lines(1));
    }
    if let Some(label) = label {
        middle = middle
            .press(t.bg_hover)
            .radius(radius_lg())
            .label(&label)
            .tap(models::open);
    }
    let mut bar = row()
        .h(56.0)
        .pad_h(4.0)
        .gap(4.0)
        .with_child(lead)
        .with_child(middle)
        .with_child(icon_button(
            "waveform-bold",
            "Live voice conversation",
            t.text,
            cx,
            talk::start,
        ));
    if rail::has_turns(&session.messages.list) {
        bar = bar.with_child(icon_button(
            "list-numbers",
            "Show turns",
            t.text,
            cx,
            |shell, _| {
                loom_android::call("keyboard_hide", "");
                shell.screens.chat.closing = false;
                shell.screens.chat.sheet = Some(Sheet::Turns);
                shell.refresh();
            },
        ));
    }
    bar
}

/// The words over an empty chat.
fn greeting(cx: &App) -> Element {
    let t = theme(cx);
    let mut box_ = col()
        .fill_w()
        .fill_h()
        .justify("center")
        .align("center")
        .gap(16.0)
        .pad_h(32.0)
        .with_child(
            text("How can I help?")
                .size(fs_lg())
                .fg(t.text_muted)
                .prop("text_align", "center"),
        );
    if let Some(where_) = projects::label(cx) {
        let has_projects = Session::get(cx)
            .projects
            .list
            .iter()
            .any(|p| p.archived_at.is_none());
        if has_projects {
            let picker = row()
                .with_key("draft-project-picker")
                .h(TOUCH)
                .pad_h(16.0)
                .gap(8.0)
                .radius(TOUCH / 2.0)
                .bg(t.bg_selected_muted)
                .press(t.bg_hover)
                .label(&format!("Project {where_}. Choose project"))
                .with_child(icon("folder-simple", 18.0, t.text_muted))
                .with_child(text(where_).size(fs_sm()).fg(t.text).lines(1))
                .with_child(icon("caret-down", 14.0, t.text_muted))
                .tap(projects::open);
            box_ = box_.with_child(picker);
        }
    }
    box_
}

/// The round button that scrolls to the newest message.
fn jump(cx: &App) -> Element {
    let t = theme(cx);
    let chip = row()
        .absolute()
        .prop("right", 16.0_f32)
        .prop("bottom", 16.0_f32)
        .w(TOUCH)
        .h(TOUCH)
        .justify("center")
        .radius(TOUCH / 2.0)
        .bg(t.bg_elevated)
        .press(t.bg_hover)
        .label("Jump to latest")
        .with_key("jump")
        .with_child(icon("arrow-down", 20.0, t.text))
        .tap(|shell, _| {
            shell.screens.chat.show_newest();
            shell.refresh();
        });
    if crate::shared::host::supports(crate::shared::host::feature::SCHEDULED_KEYFRAMES, cx) {
        // Rises and fades in when it first mounts, scheduled on the host's own clock.
        chip.keyframes(&[
            Keyframes::new(ViewProperty::Opacity, vec![0.0, 1.0]).over(160.0),
            Keyframes::new(ViewProperty::TranslateY, vec![12.0, 0.0]).over(160.0),
        ])
    } else {
        chip
    }
}

fn connection_banner(cx: &App) -> Option<Element> {
    let session = Session::get(cx);
    let online = session.connection.is_online();
    let t = theme(cx);
    let (message, tint) = match session.connection.error.as_deref() {
        Some(err) if err == "Reconnecting" => (err.to_string(), t.text_muted),
        Some(err) if !err.trim().is_empty() => (err.to_string(), t.danger),
        _ if !online => ("Reconnecting".to_string(), t.text_muted),
        _ => return None,
    };
    Some(
        col()
            .with_key("chat-connection-banner")
            .fill_w()
            .pad_h(16.0)
            .pad_top(8.0)
            .with_child(
                row()
                    .fill_w()
                    .pad(12.0)
                    .gap(10.0)
                    .align("start")
                    .bg(t.bg_panel)
                    .radius(radius_lg())
                    .with_child(icon("shield-warning", 18.0, tint))
                    .with_child(text(message).size(fs_sm()).fg(t.text).grow(1.0)),
            ),
    )
}

fn bounded_pan((x, y): (f32, f32), (width, height): (f32, f32), zoom: f32) -> (f32, f32) {
    let excess = (zoom - 1.0) / 2.0;
    let (dx, dy) = (width * excess, height * excess);
    (x.clamp(-dx, dx), y.clamp(-dy, dy))
}

fn image_overlay(key: &str, name: &str, caption: Option<&str>, shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chat;
    let zoom = if state.image_zoom > 0.0 {
        state.image_zoom
    } else {
        1.0
    };
    let (pan_x, pan_y) = state.image_pan;
    let image = Element::new(ElementKind::Image)
        .with_prop("src", format!("data:{key}"))
        .fill_w()
        .fill_h()
        .label(name)
        .prop("scale_factor", zoom)
        .prop("translate_x", pan_x)
        .prop("translate_y", pan_y)
        .motion_declare("image-content", "size");
    let mut zoomable = col()
        .grow(1.0)
        .fill_w()
        .align("center")
        .justify("center")
        .pad(16.0)
        .with_child(image)
        .label("Close")
        .tap(|shell, _| close_sheet(shell));
    if crate::shared::host::supports(crate::shared::host::feature::PAN_PINCH, cx) {
        zoomable = zoomable
            .on_pinch(|shell, phase, sample, cx| {
                let state = &mut shell.screens.chat;
                if phase == 1 {
                    state.gesture_zoom = state.image_zoom.max(1.0);
                    state.gesture_pan = state.image_pan;
                } else if phase == 2 {
                    let Some(size) = crate::shared::motion::size("image-content", cx) else {
                        return;
                    };
                    state.image_zoom = (state.gesture_zoom * sample[0]).clamp(1.0, 4.0);
                    state.image_pan = bounded_pan(state.gesture_pan, size, state.image_zoom);
                    shell.refresh();
                }
            })
            .on_pan(|shell, phase, sample, cx| {
                let state = &mut shell.screens.chat;
                if phase == 1 {
                    state.gesture_pan = state.image_pan;
                } else if phase == 2 && state.image_zoom > 1.0 {
                    let Some(size) = crate::shared::motion::size("image-content", cx) else {
                        return;
                    };
                    let (x, y) = state.gesture_pan;
                    state.image_pan =
                        bounded_pan((x + sample[0], y + sample[1]), size, state.image_zoom);
                    shell.refresh();
                }
            });
    }
    let mut content = col()
        .absolute()
        .prop("top", 0.0_f32)
        .prop("left", 0.0_f32)
        .prop("right", 0.0_f32)
        .prop("bottom", 0.0_f32)
        .with_key("chat-image-preview")
        .bg(t.bg_app)
        .tap(|_, _| {})
        .with_child(
            row()
                .h(56.0)
                .pad_h(8.0)
                .gap(8.0)
                .align("center")
                .with_child(
                    text(name.to_string())
                        .size(fs_lg())
                        .bold()
                        .fg(t.text)
                        .lines(1)
                        .grow(1.0)
                        .pad_left(8.0),
                )
                .with_child(icon_button("x", "Close", t.text, cx, |shell, _| {
                    close_sheet(shell);
                })),
        )
        .with_child(zoomable);
    if let Some(caption) = caption.filter(|c| !c.trim().is_empty()) {
        content = content.with_child(
            text(caption.to_string())
                .size(fs_sm())
                .fg(t.text_muted)
                .lines(3)
                .pad_h(16.0)
                .pad_v(12.0)
                .fill_w(),
        );
    }
    if crate::shared::host::supports(crate::shared::host::feature::PORTAL_SLOTS, cx) {
        // Drawn in the host's portal layer, above the composer and outside the screen's clip.
        crate::ui::portal(crate::ui::Slot::full(1), content)
    } else {
        content
    }
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chat;
    let session = Session::get(cx);
    let empty = session.messages.list.is_empty();
    let mut middle = depth().grow(1.0);
    if empty && state.chat.is_none() {
        middle = middle.with_child(greeting(cx));
    } else if !empty {
        middle = middle.with_child(messages::list(shell, cx));
        if state.away || state.from.is_some() {
            middle = middle.with_child(jump(cx));
        }
    }
    let banner = connection_banner(cx);
    let main = col()
        .with_key("chat-main")
        .fill_w()
        .fill_h()
        .with_child(header(shell, cx))
        .with_children(banner)
        .with_child(middle)
        .with_child(composer::bottom(shell, cx));
    let mut screen = depth().bg(t.bg_app).with_child(main);
    let closing = state.closing;
    match &state.sheet {
        Some(Sheet::Models { agent, legacy }) => {
            screen = screen.with_child(sheet(models::rows(agent, *legacy, cx), closing, cx));
        }
        Some(Sheet::Effort) => screen = screen.with_child(sheet(effort::rows(cx), closing, cx)),
        Some(Sheet::Turns) => screen = screen.with_child(sheet(rail::rows(cx), closing, cx)),
        Some(Sheet::Project) => {
            screen = screen.with_child(sheet(projects::rows(cx), closing, cx));
        }
        Some(Sheet::Image { key, name, caption }) => {
            screen = screen.with_child(image_overlay(key, name, caption.as_deref(), shell, cx));
        }
        None => {}
    }
    screen
}

pub(crate) fn back(shell: &mut Shell, cx: &mut Cx<'_>) -> bool {
    if shell.screens.chat.talk.is_some() {
        talk::end(&mut shell.screens.chat, cx);
        shell.refresh();
        return true;
    }
    if shell.screens.chat.sheet.is_some() {
        close_sheet(shell);
        return true;
    }
    false
}

pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.chat.talk.is_some() || shell.screens.chat.sheet.is_some()
}

/// The screen just came up: it follows the chat open now and starts its clock.
pub(crate) fn shown(shell: &mut Shell, cx: &mut Cx<'_>) {
    let open = Session::get(cx).chats.open.clone();
    let state = &mut shell.screens.chat;
    if state.chat == open {
        state.sheet = None;
        state.clear_open_picked_preview();
        state.closing = false;
    } else {
        talk::end(state, cx);
        talk::stop_dictation(state, cx);
        state.follow(open, false);
    }
    adopt_draft(&mut shell.screens.chat, cx);
    models::ensure_loaded(cx, true);
    load_visible_images(shell, cx);
    tick(shell, cx);
}

/// What the chat follows besides the session: the microphone and the file picker, and the
/// session for a change of chat and a running turn's clock.
pub(crate) fn subscribe(cx: &mut Cx<'_>) -> Vec<Subscription> {
    cx.default_global::<Device>();
    vec![
        cx.observe_global::<Device>(device_changed),
        cx.observe_global::<Session>(session_changed),
    ]
}
