use std::time::{Duration, Instant};

use gpui::{App, BorrowAppContext as _};
use loom_android::call;
use loom_core::{Element, ElementKind};
use patchwork_client::{Features, Session};
use patchwork_protocol::messages::{Message, MessageStatus, Part, Role, ToolStatus};
use patchwork_ui::{fs_lg, fs_sm, theme};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::shared::prefs::MobilePrefs;
use crate::shared::{Haptic, agent_kind, haptic};
use crate::shell::Shell;
use crate::ui::markdown::MUTED;
use crate::ui::{Cx, Ui as _, col, color, icon, row, text};

use super::{Device, DictationSession, PendingDictation, State, gate, models, running};

/// How long the microphone must be held for its release to end the turn; a shorter press latches.
const HOLD: Duration = Duration::from_millis(200);
const MIN_STREAM_CHARS: usize = 20;
const MAX_STREAM_RUN: usize = 180;
/// How long a turn thinks before the call says what the agent is doing, and how often after.
const NARRATE_AFTER: Duration = Duration::from_secs(2);
const NARRATE_EVERY: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Talk {
    Listening {
        caption: String,
    },
    Muted,
    Thinking {
        after: Option<String>,
    },
    Speaking {
        reply_id: String,
        spoken_len: usize,
        done: bool,
        /// How far into the reply's prose the phone has read aloud, in bytes.
        said: usize,
    },
}

/// What a live conversation keeps beside its turn: holding the microphone, and the chimes.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of one call"
)]
pub(crate) struct Live {
    /// The ready task owns the GPUI activity guard for exactly this call.
    _screen: Option<gpui::Task<gpui::Result<gpui::ActivityGuard>>>,
    /// Whether the call hears the person only while they hold the microphone.
    pub(crate) hold: bool,
    /// Whether the person has the microphone, held down or latched by a tap.
    pub(crate) talking: bool,
    /// When the microphone went down, to tell a hold from a tap.
    pressed: Option<Instant>,
    /// What the phone heard earlier in this hold, before a pause stopped its recognizer.
    heard: String,
    /// The approval a chime last announced.
    chimed: Option<String>,
    /// Whether replies show as text only, without being read aloud.
    quiet: bool,
    keep_listening: bool,
    /// Whether the microphone has sent nothing but silence while listening.
    silent: bool,
    /// When the agent's turn began thinking.
    since: Option<Instant>,
    /// What the agent is doing while it thinks, as the call last said it.
    doing: Option<&'static str>,
    /// When the call last said what the agent is doing.
    narrated: Option<Instant>,
    /// Whether the phone is reading what the agent is doing aloud.
    voiced: bool,
    /// The active speech recognition session owned by this live call.
    pub(crate) speech_id: Option<u64>,
}

pub(super) fn dictate_placeholder(state: &State) -> Option<&'static str> {
    state.dictating().then_some("Listening")
}

pub(super) fn toggle_dictation(shell: &mut Shell, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    if shell.screens.chat.talk.is_some() {
        end(&mut shell.screens.chat, cx);
    }
    if let Some(active) = shell.screens.chat.dictation.take() {
        let id = active.id;
        shell.screens.chat.pending_dictations.insert(
            id,
            PendingDictation {
                origin_chat: active.origin_chat,
                base: active.base,
                last_applied: active.last_applied,
                edited: active.edited,
            },
        );
        call("speech_stop", &id.to_string());
        shell.refresh();
        return;
    }
    let state = &mut shell.screens.chat;
    let id = state.allocate_speech_id();
    state.dictation = Some(DictationSession {
        id,
        origin_chat: state.chat.clone(),
        base: state.draft.clone(),
        last_applied: state.draft.clone(),
        edited: false,
    });
    call(
        "offline_recognition",
        if MobilePrefs::get(cx).offline_recognition {
            "1"
        } else {
            "0"
        },
    );
    call("speech_pause", "0");
    call("speech_start", &id.to_string());
    shell.refresh();
}

pub(super) fn stop_dictation(state: &mut State, cx: &mut App) {
    let Some(active) = state.dictation.take() else {
        return;
    };
    call("speech_cancel", &active.id.to_string());
    clear_device(Some(active.id), cx);
}

pub(super) fn start(shell: &mut Shell, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    if shell.screens.chat.talk.is_some() {
        end(&mut shell.screens.chat, cx);
        shell.refresh();
        return;
    }
    if !Session::get(cx).connection.is_online() {
        shell.toast(
            "Not connected to Patchwork. Try again once you reconnect",
            None,
            cx,
        );
        return;
    }
    if !gate(
        shell,
        "send messages",
        Features::CHATS | Features::STREAMING,
        cx,
    ) {
        return;
    }
    stop_dictation(&mut shell.screens.chat, cx);
    shell.screens.chat.sheet = None;
    shell.screens.chat.closing = false;
    call("keyboard_hide", "");
    if MobilePrefs::get(cx).voice_chimes {
        call("voice_chime", "start");
    }
    let prefs = MobilePrefs::get(cx);
    call(
        "offline_recognition",
        if MobilePrefs::get(cx).offline_recognition {
            "1"
        } else {
            "0"
        },
    );
    call("speech_pause", &prefs.pause_ms.to_string());
    call("speech_rate", &prefs.speech_rate.to_string());
    call("speech_volume", &prefs.speech_volume.to_string());
    call("speak_warm", "");
    shell.screens.chat.live = Live {
        _screen: Some(cx.prevent_idle_sleep("Voice conversation")),
        quiet: !prefs.speak_replies,
        keep_listening: prefs.keep_listening,
        hold: MobilePrefs::get(cx).hold_to_record,
        ..Live::default()
    };
    listen(&mut shell.screens.chat);
    shell.refresh();
}

pub(super) fn end(state: &mut State, cx: &mut App) {
    hang_up(state, "end", cx);
}

/// Preserves any partial or held speech from a listening turn into the composer draft so
/// recognition errors or interruptions never discard what the user already said.
fn preserve_heard_in_draft(state: &mut State, cx: &mut Cx<'_>) -> bool {
    let caption = match &mut state.talk {
        Some(Talk::Listening { caption }) => std::mem::take(caption),
        _ => String::new(),
    };
    let held = std::mem::take(&mut state.live.heard);
    let recovered = if caption.trim().is_empty() {
        held
    } else {
        caption
    };
    if recovered.trim().is_empty() {
        return false;
    }
    let next = super::joined(&state.draft, &recovered);
    if next != state.draft {
        state.draft = next;
        state.seq += 1;
        super::share_draft(state, cx);
    }
    true
}

/// Pauses active voice I/O without dropping the call or showing a TTS error, e.g. when another app
/// takes audio focus, a headset disconnects, or the activity pauses.
pub(super) fn interrupt(state: &mut State, cx: &mut Cx<'_>) {
    if state.talk.is_none() {
        return;
    }
    if matches!(state.talk, Some(Talk::Listening { .. })) {
        preserve_heard_in_draft(state, cx);
    }
    let Some(was) = state.talk.as_ref() else {
        return;
    };
    let session = state.live.speech_id.take();
    if session.is_some() {
        clear_device(session, cx);
    }
    state.live.voiced = false;
    state.live.talking = false;
    state.live.pressed = None;
    state.live.silent = false;
    match was {
        Talk::Listening { .. } | Talk::Speaking { .. } => {
            state.talk = Some(Talk::Muted);
        }
        Talk::Muted | Talk::Thinking { .. } => {}
    }
}

/// Ends the call with `chime`: `end` when the person hangs up, `lost` when the phone can't hear.
fn hang_up(state: &mut State, chime: &str, cx: &mut App) {
    let Some(was) = state.talk.take() else {
        return;
    };
    let voiced = state.live.voiced;
    let speech_id = state.live.speech_id.take();
    state.live = Live::default();
    if MobilePrefs::get(cx).voice_chimes {
        call("voice_chime", chime);
    }
    match was {
        Talk::Listening { .. } => {
            cancel_speech(speech_id, cx);
        }
        Talk::Speaking { .. } => {
            call("speak_stop", "");
        }
        Talk::Thinking { .. } if voiced => call("speak_stop", ""),
        Talk::Muted | Talk::Thinking { .. } => {}
    }
    call("mic_release", "");
}

fn cancel_speech(session: Option<u64>, cx: &mut App) {
    let arg = session.map_or_else(String::new, |id| id.to_string());
    call("speech_cancel", &arg);
    clear_device(session, cx);
}

fn clear_device(session: Option<u64>, cx: &mut App) {
    if cx.has_global::<Device>() {
        cx.update_global::<Device, _>(|device, _| {
            if session.is_none() || device.listening == session {
                device.listening = None;
            }
            if session.is_none()
                || device
                    .hearing
                    .as_ref()
                    .is_some_and(|(id, _)| Some(*id) == session)
            {
                device.hearing = None;
            }
        });
    }
}

/// Gives the person the turn: the phone listens, unless the call waits for the microphone to be
/// held.
fn listen(state: &mut State) {
    let live = &mut state.live;
    if std::mem::take(&mut live.voiced) {
        call("speak_stop", "");
    }
    live.silent = false;
    live.since = None;
    live.doing = None;
    live.speech_id = None;
    if state.live.hold && !state.live.talking {
        state.talk = Some(Talk::Muted);
        return;
    }
    let id = state.allocate_speech_id();
    state.live.speech_id = Some(id);
    state.talk = Some(Talk::Listening {
        caption: String::new(),
    });
    let arg = if state.live.hold {
        format!("{id}:hold")
    } else {
        id.to_string()
    };
    call("speech_start", &arg);
}

pub(super) fn partial(state: &mut State, words: &str) {
    if let Some(Talk::Listening { caption }) = &mut state.talk {
        let joined = joined(&state.live.heard, words.trim());
        let next = joined.as_str();
        if caption != next {
            caption.clear();
            caption.push_str(next);
        }
    }
}

pub(super) fn heard(shell: &mut Shell, words: &str, cx: &mut Cx<'_>) {
    if !matches!(shell.screens.chat.talk, Some(Talk::Listening { .. })) {
        return;
    }
    let live = &mut shell.screens.chat.live;
    let text = joined(&std::mem::take(&mut live.heard), words.trim());
    if live.hold && live.talking {
        // The recognizer stopped for a pause while the microphone is still held.
        live.heard = text;
        listen(&mut shell.screens.chat);
        return;
    }
    if text.is_empty() {
        listen(&mut shell.screens.chat);
        return;
    }
    if !Session::get(cx).connection.is_online() {
        shell.toast("Not connected to Patchwork", None, cx);
        shell.screens.chat.talk = Some(Talk::Muted);
        shell.refresh();
        return;
    }
    let after = last_reply_id(cx);
    let queuing = running(cx);
    let weak = cx.entity().downgrade();
    let sent = Session::send_checked(text, Vec::new(), queuing, cx, move |err, cx| {
        let _ = weak.update(cx, |shell, cx| {
            shell.toast(format!("Couldn't send: {err}"), None, cx);
            if matches!(shell.screens.chat.talk, Some(Talk::Thinking { .. })) {
                listen(&mut shell.screens.chat);
                shell.refresh();
            }
        });
    });
    if !sent {
        listen(&mut shell.screens.chat);
        return;
    }
    let state = &mut shell.screens.chat;
    think(state, after);
    state.show_newest();
    shell.refresh();
}

pub(super) fn ended(shell: &mut Shell, notice: Option<&'static str>, fatal: bool, cx: &mut Cx<'_>) {
    if !matches!(shell.screens.chat.talk, Some(Talk::Listening { .. })) {
        return;
    }
    if notice.is_none() {
        let live = &shell.screens.chat.live;
        if live.hold && !live.talking {
            // Let go with nothing more heard: send what the hold heard before, including any
            // unfinalized partial caption when `live.heard` is still empty.
            let partial = if live.heard.trim().is_empty() {
                match &shell.screens.chat.talk {
                    Some(Talk::Listening { caption }) => caption.clone(),
                    _ => String::new(),
                }
            } else {
                String::new()
            };
            heard(shell, &partial, cx);
        } else {
            listen(&mut shell.screens.chat);
        }
        return;
    }
    preserve_heard_in_draft(&mut shell.screens.chat, cx);
    if fatal {
        hang_up(&mut shell.screens.chat, "lost", cx);
    } else {
        shell.screens.chat.talk = Some(Talk::Muted);
    }
    if let Some(notice) = notice {
        shell.toast(notice, None, cx);
    }
}

fn after_reply(state: &mut State) {
    if state.live.keep_listening {
        listen(state);
    } else {
        if std::mem::take(&mut state.live.voiced) {
            call("speak_stop", "");
        }
        state.talk = Some(Talk::Muted);
    }
}

pub(super) fn spoken(shell: &mut Shell, voiced: bool, cx: &mut Cx<'_>) {
    let Some(Talk::Speaking { done, .. }) = &shell.screens.chat.talk else {
        return;
    };
    if !*done && voiced {
        return;
    }
    if voiced {
        // Read to the end, so nothing is left to mute.
        if let Some(Talk::Speaking { reply_id, .. }) = &shell.screens.chat.talk {
            let reply_id = reply_id.clone();
            shell.screens.chat.said.remove(&reply_id);
        }
        after_reply(&mut shell.screens.chat);
    } else {
        call("speak_stop", "");
        shell.screens.chat.talk = Some(Talk::Muted);
        shell.toast(
            "Couldn't read the reply aloud. Check your phone's text-to-speech settings",
            None,
            cx,
        );
    }
    shell.refresh();
}

pub(super) fn follow_reply(shell: &mut Shell, cx: &mut Cx<'_>) {
    announce_approval(&mut shell.screens.chat, cx);
    let is_running = running(cx);
    match shell.screens.chat.talk.clone() {
        Some(Talk::Thinking { after, .. }) => {
            let Some(reply) = last_reply(&Session::get(cx).messages.list).cloned() else {
                return;
            };
            if after.as_deref() == Some(reply.id.as_str()) {
                return;
            }
            let finished = match reply.status {
                MessageStatus::Complete => true,
                MessageStatus::Failed | MessageStatus::Stopped => {
                    if !is_running {
                        after_reply(&mut shell.screens.chat);
                        shell.refresh();
                    }
                    return;
                }
                _ => false,
            };
            if shell.screens.chat.live.quiet {
                if finished {
                    after_reply(&mut shell.screens.chat);
                    shell.refresh();
                } else if narrate(&mut shell.screens.chat.live, &reply) {
                    shell.refresh();
                }
                return;
            }
            let full = prose(&reply);
            let ready = if finished {
                None
            } else {
                take_ready_sentences(&full, 0)
            };
            if (finished || ready.is_some()) && std::mem::take(&mut shell.screens.chat.live.voiced)
            {
                // The reply's words take over from what the agent was doing.
                call("speak_stop", "");
            }
            if finished {
                let clean = full.trim();
                if clean.is_empty() {
                    after_reply(&mut shell.screens.chat);
                } else {
                    shell.screens.chat.talk = Some(Talk::Speaking {
                        reply_id: reply.id,
                        spoken_len: full.len(),
                        done: true,
                        said: 0,
                    });
                    call("speak_chunk", clean);
                    call("speak_done", "");
                }
                shell.refresh();
            } else if let Some((chunk, next_len)) = ready {
                shell.screens.chat.talk = Some(Talk::Speaking {
                    reply_id: reply.id,
                    spoken_len: next_len,
                    done: false,
                    said: 0,
                });
                call("speak_chunk", &chunk);
                shell.refresh();
            } else if narrate(&mut shell.screens.chat.live, &reply) {
                shell.refresh();
            }
        }
        Some(Talk::Speaking {
            reply_id,
            spoken_len,
            done: false,
            said,
        }) => {
            let Some(reply) = Session::get(cx)
                .messages
                .list
                .iter()
                .rev()
                .find(|m| m.id == reply_id)
                .cloned()
            else {
                return;
            };
            let full = prose(&reply);
            let finished = matches!(
                reply.status,
                MessageStatus::Complete | MessageStatus::Failed | MessageStatus::Stopped
            );
            if finished {
                let tail = slice_from(&full, spoken_len).trim();
                if !tail.is_empty() {
                    call("speak_chunk", tail);
                }
                call("speak_done", "");
                shell.screens.chat.talk = Some(Talk::Speaking {
                    reply_id,
                    spoken_len: full.len(),
                    done: true,
                    said,
                });
                shell.refresh();
            } else if let Some((chunk, next_len)) = take_ready_sentences(&full, spoken_len) {
                call("speak_chunk", &chunk);
                shell.screens.chat.talk = Some(Talk::Speaking {
                    reply_id,
                    spoken_len: next_len,
                    done: false,
                    said,
                });
                shell.refresh();
            }
        }
        _ => {}
    }
}

/// Lights the reply up to `word`, which the phone just began reading aloud.
pub(super) fn word(state: &mut State, word: &str, cx: &App) {
    let word = word.trim();
    let Some(Talk::Speaking { reply_id, said, .. }) = &mut state.talk else {
        return;
    };
    if word.is_empty() {
        return;
    }
    let Some(reply) = Session::get(cx)
        .messages
        .list
        .iter()
        .rev()
        .find(|m| m.id == *reply_id)
    else {
        return;
    };
    let full = prose(reply);
    if let Some(at) = full.get(*said..).and_then(|rest| rest.find(word)) {
        *said += at + word.len();
        // Kept so that the words left unsaid stay muted if the reply is cut short.
        state.said.insert(reply_id.clone(), *said);
    }
}

/// The text parts of `reply` as the phone reads them, each with how many of its bytes are
/// read, while it is the reply being read aloud or after it was cut short with words unsaid.
pub(super) fn reading(state: &State, reply: &Message) -> Option<Vec<(String, usize)>> {
    let said = match &state.talk {
        Some(Talk::Speaking { reply_id, said, .. }) if *reply_id == reply.id => *said,
        _ => {
            let said = *state.said.get(&reply.id)?;
            let unsaid = prose(reply)
                .get(said..)
                .is_some_and(|rest| rest.chars().any(char::is_alphanumeric));
            if !unsaid {
                return None;
            }
            said
        }
    };
    let said = &said;
    let mut start = 0;
    let parts = reply
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Text { text } => Some(part_prose(text)),
            _ => None,
        })
        .map(|words| {
            let lit = said.saturating_sub(start).min(words.len());
            // `prose` ends each part with a line break.
            start += words.len() + 1;
            (words, lit)
        })
        .collect();
    Some(parts)
}

/// A reply's words as the phone reads them, `lit` bytes in full color and the rest muted.
pub(super) fn spoken_text(words: &str, lit: usize, cx: &App) -> Element {
    let t = theme(cx);
    let mut out = col().gap(8.0);
    let mut start = 0;
    for line in words.split('\n') {
        let here = lit.saturating_sub(start).min(line.len());
        start += line.len() + 1;
        if line.trim().is_empty() {
            continue;
        }
        let mut cut = here;
        while !line.is_char_boundary(cut) {
            cut += 1;
        }
        let mut paragraph = text(line.to_string()).size(fs_lg()).fg(t.text);
        if cut < line.len() {
            let from = line[..cut].encode_utf16().count();
            let to = line.encode_utf16().count();
            paragraph = paragraph
                .prop("runs", format!("{from},{to},{MUTED}"))
                .prop("muted_color", color(t.text_muted));
        }
        out = out.with_child(paragraph);
    }
    out
}

/// Chimes once for each approval or question that arrives in the chat during a call.
fn announce_approval(state: &mut State, cx: &App) {
    if state.talk.is_none() {
        return;
    }
    let Some(chat) = state.chat.as_deref() else {
        return;
    };
    let latest = Session::get(cx)
        .approvals
        .list
        .iter()
        .rev()
        .find(|approval| approval.chat_id == chat)
        .map(|approval| approval.id.clone());
    if latest.is_some() && latest != state.live.chimed {
        if MobilePrefs::get(cx).voice_chimes {
            call("voice_chime", "approval");
        }
        state.live.chimed = latest;
    }
}

/// The microphone went down in hold mode: take the turn, or give it back after a tap latched it.
fn press(shell: &mut Shell, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    if shell.screens.chat.live.talking {
        stop_talking(&mut shell.screens.chat);
    } else {
        start_talking(&mut shell.screens.chat, cx);
        shell.screens.chat.live.pressed = Some(Instant::now());
    }
    shell.refresh();
}

/// The microphone came up in hold mode: a hold ends the turn, a tap leaves it latched.
fn release(shell: &mut Shell, _cx: &mut Cx<'_>) {
    let live = &mut shell.screens.chat.live;
    let held = live.pressed.take().is_some_and(|at| at.elapsed() > HOLD);
    if live.talking && held {
        stop_talking(&mut shell.screens.chat);
        shell.refresh();
    }
}

/// Stops the agent if it has the turn, and listens.
fn start_talking(state: &mut State, cx: &mut Cx<'_>) {
    match state.talk {
        Some(Talk::Speaking { .. }) => {
            call("speak_stop", "");
            if running(cx) && !super::compacting(cx) {
                Session::stop(cx);
            }
        }
        Some(Talk::Thinking { .. }) => {
            if running(cx) && !super::compacting(cx) {
                Session::stop(cx);
            }
        }
        Some(Talk::Listening { .. } | Talk::Muted) | None => {}
    }
    state.live.talking = true;
    state.live.heard.clear();
    if !matches!(state.talk, Some(Talk::Listening { .. })) {
        listen(state);
    }
}

/// Lets go of the microphone: what the phone heard goes out once its recognizer finishes.
fn stop_talking(state: &mut State) {
    state.live.talking = false;
    state.live.pressed = None;
    if matches!(state.talk, Some(Talk::Listening { .. })) {
        let arg = state
            .live
            .speech_id
            .map_or_else(String::new, |id| id.to_string());
        call("speech_stop", &arg);
    } else {
        state.talk = Some(Talk::Muted);
    }
}

/// Turns Hold to record on or off, for this call and the next.
pub(super) fn set_hold(shell: &mut Shell, on: bool, cx: &mut Cx<'_>) {
    let mut prefs = MobilePrefs::get(cx);
    if prefs.hold_to_record != on {
        prefs.hold_to_record = on;
        MobilePrefs::set(prefs, cx);
    }
    let state = &mut shell.screens.chat;
    if state.talk.is_none() || state.live.hold == on {
        return;
    }
    state.live.hold = on;
    state.live.talking = false;
    state.live.pressed = None;
    state.live.heard.clear();
    if on && matches!(state.talk, Some(Talk::Listening { .. })) {
        let session = state.live.speech_id.take();
        cancel_speech(session, cx);
        state.talk = Some(Talk::Muted);
    }
    shell.refresh();
}

/// `more` after `before`, with a space between when both have words.
fn joined(before: &str, more: &str) -> String {
    match (before.is_empty(), more.is_empty()) {
        (true, _) => more.to_owned(),
        (_, true) => before.to_owned(),
        _ => format!("{before} {more}"),
    }
}

fn toggle_mute_or_barge(shell: &mut Shell, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    match shell.screens.chat.talk.clone() {
        Some(Talk::Listening { .. }) => {
            let session = shell.screens.chat.live.speech_id.take();
            cancel_speech(session, cx);
            shell.screens.chat.talk = Some(Talk::Muted);
        }
        Some(Talk::Muted) => {
            listen(&mut shell.screens.chat);
        }
        Some(Talk::Speaking { .. }) => {
            call("speak_stop", "");
            if running(cx) && !super::compacting(cx) {
                Session::stop(cx);
            }
            listen(&mut shell.screens.chat);
        }
        Some(Talk::Thinking { .. }) => {
            if running(cx) && !super::compacting(cx) {
                Session::stop(cx);
            }
            listen(&mut shell.screens.chat);
        }
        None => return,
    }
    shell.refresh();
}

/// How wide the End call button is: its dots, its words and the room around them.
const END_W: f32 = 104.0;
/// How wide the arrow beside the microphone that picks which one to use is, and its glyph.
const PICKER_W: f32 = 18.0;
const PICKER_GLYPH: f32 = 12.0;
/// How wide and tall the End call button's dots are.
const DOTS_W: f32 = 16.0;
const DOTS_H: f32 = 4.0;
/// How many of the last words heard the composer's line shows.
const HEARD_CHARS: usize = 70;

/// What the composer's field says while a live conversation runs and nothing is typed, and
/// whether it is the user's words being heard, which show in italics.
pub(super) fn line(state: &State, cx: &App) -> Option<(String, bool)> {
    let talk = state.talk.as_ref()?;
    Some(match talk {
        Talk::Listening { caption } if !caption.trim().is_empty() => (heard_tail(caption), true),
        Talk::Listening { .. } if state.live.silent => {
            ("Connect a microphone, then try again.".to_owned(), false)
        }
        Talk::Listening { .. } => ("Listening... or type a message".to_owned(), false),
        Talk::Muted if state.live.hold => ("Press and hold to record".to_owned(), false),
        Talk::Muted => ("You\u{2019}re muted".to_owned(), false),
        Talk::Thinking { .. } => match state.live.doing {
            Some(doing) => (format!("{doing}..."), false),
            None => ("Thinking...".to_owned(), false),
        },
        Talk::Speaking { .. } => (format!("{} is speaking...", agent_name(cx)), false),
    })
}

/// The last words heard, cut to what fits on the composer's one line.
fn heard_tail(caption: &str) -> String {
    let caption = caption.trim();
    let count = caption.chars().count();
    if count <= HEARD_CHARS {
        return caption.to_owned();
    }
    let tail: String = caption.chars().skip(count - HEARD_CHARS).collect();
    format!("\u{2026}{}", tail.trim_start())
}

/// The name of the agent the chat talks to, as the composer's line says it.
fn agent_name(cx: &App) -> &'static str {
    models::choice(cx)
        .and_then(|(_, agent, _)| agent_kind(&agent))
        .map_or("Agent", |kind| kind.identity().name)
}

/// The microphone, which turns it off and on, or speaks over the agent while it has the turn,
/// with an arrow beside it that picks which microphone the phone listens with.
pub(super) fn mic_button(state: &State, disc: f32, glyph: f32, cx: &App) -> Option<Element> {
    let t = theme(cx);
    let talk = state.talk.as_ref()?;
    let mic = if state.live.hold {
        let talking = state.live.talking;
        row()
            .with_key("call-mic-hold")
            .w(disc)
            .h(disc)
            .justify("center")
            .radius(disc / 2.0)
            .label(if talking {
                "Stop recording"
            } else {
                "Press and hold to record"
            })
            .with_child(icon(
                "microphone",
                glyph,
                if talking { t.text } else { t.text_muted },
            ))
            .hold(press, release)
    } else {
        tap_mic(talk, disc, glyph, cx)
    };
    // The picker's switches: Hold to record, then Speak replies.
    let switches = format!(
        "{}{}",
        u8::from(state.live.hold),
        u8::from(!state.live.quiet)
    );
    let picker = row()
        .with_key("call-mic-picker")
        .w(PICKER_W)
        .h(disc)
        .justify("center")
        .label("Choose microphone")
        .with_child(icon("caret-down", PICKER_GLYPH, t.text_muted))
        .tap(move |_, cx| {
            haptic(Haptic::VirtualKey, cx);
            call("mic_picker", &switches);
        });
    Some(
        row()
            .with_key("call-mic-group")
            .align("center")
            .with_child(mic)
            .with_child(picker),
    )
}

/// The microphone that a tap turns off and on, or that speaks over the agent.
fn tap_mic(talk: &Talk, disc: f32, glyph: f32, cx: &App) -> Element {
    let t = theme(cx);
    let (name, label) = match talk {
        Talk::Listening { .. } => ("microphone", "Turn microphone off"),
        Talk::Muted => ("microphone-slash", "Turn microphone on"),
        Talk::Thinking { .. } | Talk::Speaking { .. } => ("microphone", "Interrupt and speak"),
    };
    row()
        .with_key("call-mic")
        .w(disc)
        .h(disc)
        .justify("center")
        .radius(disc / 2.0)
        .label(label)
        .with_child(icon(name, glyph, t.text))
        .tap(toggle_mute_or_barge)
}

/// The button that ends the call, with three dots that follow its sound.
pub(super) fn end_button(height: f32, radius: f32, cx: &App) -> Element {
    let t = theme(cx);
    let dots = Element::new(ElementKind::Canvas)
        .with_key("call-dots")
        .prop("src", "voice_dots")
        .prop("tint", color(t.accent))
        .w(DOTS_W)
        .h(DOTS_H);
    row()
        .with_key("call-end")
        .w(END_W)
        .h(height)
        .justify("center")
        .align("center")
        .gap(6.0)
        .radius(radius)
        .bg(t.bg_hover)
        .label("End call")
        .with_child(dots)
        .with_child(text("End call").size(fs_sm()).fg(t.text).lines(1))
        .tap(|shell, cx| {
            haptic(Haptic::VirtualKey, cx);
            end(&mut shell.screens.chat, cx);
            shell.refresh();
        })
}

/// How much room the call's buttons take at the composer's right.
pub(super) fn controls_width(disc: f32, gap: f32) -> f32 {
    disc + PICKER_W + gap + END_W
}

/// The id of the agent's latest reply, which a new turn's reply comes after.
pub(super) fn last_reply_id(cx: &App) -> Option<String> {
    last_reply(&Session::get(cx).messages.list).map(|reply| reply.id.clone())
}

/// Hands the agent the turn after the person sent a message, its reply to come after `after`.
fn think(state: &mut State, after: Option<String>) {
    state.talk = Some(Talk::Thinking { after });
    state.live.since = Some(Instant::now());
    state.live.doing = None;
    state.live.narrated = None;
}

/// Hands the agent the turn after the person typed during a call, cutting off whoever had it.
pub(super) fn typed(state: &mut State, after: Option<String>, cx: &mut App) {
    match state.talk {
        Some(Talk::Listening { .. }) => {
            let session = state.live.speech_id.take();
            cancel_speech(session, cx);
        }
        Some(Talk::Speaking { .. }) => call("speak_stop", ""),
        Some(Talk::Muted | Talk::Thinking { .. }) => {}
        None => return,
    }
    let live = &mut state.live;
    if std::mem::take(&mut live.voiced) {
        call("speak_stop", "");
    }
    live.talking = false;
    live.pressed = None;
    live.heard.clear();
    live.silent = false;
    think(state, after);
}

/// Turns reading replies aloud on or off for this call, from the microphone picker.
pub(super) fn set_speak(shell: &mut Shell, on: bool) {
    let state = &mut shell.screens.chat;
    if state.talk.is_none() || state.live.quiet != on {
        return;
    }
    state.live.quiet = !on;
    if !on {
        if std::mem::take(&mut state.live.voiced) {
            call("speak_stop", "");
        }
        if let Some(Talk::Speaking { reply_id, done, .. }) = state.talk.clone() {
            call("speak_stop", "");
            state.said.remove(&reply_id);
            if done {
                after_reply(state);
            } else {
                // Shown as text from here, and the person's turn comes once it ends.
                think(state, None);
            }
        }
    }
    shell.refresh();
}

/// Notes whether the microphone sends only silence while the phone listens.
pub(super) fn set_silent(state: &mut State, on: bool) {
    if matches!(state.talk, Some(Talk::Listening { .. })) {
        state.live.silent = on;
    }
}

/// Says what the agent is doing while it thinks, once it has thought a while, at most every few
/// seconds. True when the composer's line changes.
fn narrate(live: &mut Live, reply: &Message) -> bool {
    let Some(name) = reply.parts.iter().rev().find_map(|part| match part {
        Part::Tool {
            name,
            status: ToolStatus::Running,
            ..
        } => Some(name.as_str()),
        _ => None,
    }) else {
        return false;
    };
    let phrase = doing(name);
    let now = Instant::now();
    let early = live.since.is_some_and(|at| now - at < NARRATE_AFTER);
    let recent = live.narrated.is_some_and(|at| now - at < NARRATE_EVERY);
    if live.doing == Some(phrase) || early || recent {
        return false;
    }
    live.doing = Some(phrase);
    live.narrated = Some(now);
    if !live.quiet {
        call("speak_chunk", &format!("{phrase}."));
        live.voiced = true;
    }
    true
}

/// What the agent is doing while tool `name` runs, in a few words.
fn doing(name: &str) -> &'static str {
    match name {
        "Bash" | "BashOutput" | "Shell" | "run_command" => "Running a command",
        "Read" | "NotebookRead" | "view_file" => "Reading files",
        "Edit"
        | "Write"
        | "MultiEdit"
        | "NotebookEdit"
        | "write_to_file"
        | "replace_file_content"
        | "multi_replace_file_content" => "Making changes",
        "Grep" | "Glob" | "LS" | "grep_search" | "find_by_name" | "list_dir" => {
            "Searching the code"
        }
        "WebSearch" | "WebFetch" | "search_web" | "read_url_content" => "Looking on the web",
        "Task" | "Agent" => "Handing part of this to a helper",
        "Skill" => "Loading a skill",
        _ => "Working on it",
    }
}

fn last_reply(messages: &[Message]) -> Option<&Message> {
    messages.iter().rev().find(|m| m.role == Role::Assistant)
}

fn slice_from(text: &str, mut start: usize) -> &str {
    start = start.min(text.len());
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn take_ready_sentences(full: &str, spoken_len: usize) -> Option<(String, usize)> {
    let start = {
        let mut s = spoken_len.min(full.len());
        while s < full.len() && !full.is_char_boundary(s) {
            s += 1;
        }
        s
    };
    let rest = &full[start..];
    if rest.trim().len() < MIN_STREAM_CHARS {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut best_cut: Option<usize> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if (b == b'.' || b == b'!' || b == b'?')
            && i + 1 < bytes.len()
            && (bytes[i + 1] == b' ' || bytes[i + 1] == b'\n' || bytes[i + 1] == b'\r')
        {
            let candidate = i + 1;
            if rest[..candidate].trim().len() >= MIN_STREAM_CHARS {
                best_cut = Some(candidate);
            }
        } else if b == b'\n' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            let candidate = i + 2;
            if rest[..candidate].trim().len() >= MIN_STREAM_CHARS {
                best_cut = Some(candidate);
            }
        }
        i += 1;
    }
    if best_cut.is_none() && rest.len() >= MAX_STREAM_RUN {
        let mut limit = MAX_STREAM_RUN.min(rest.len());
        while limit > 0 && !rest.is_char_boundary(limit) {
            limit -= 1;
        }
        if let Some(pos) = rest[..limit].rfind([',', ';', ':', '\n', ' '])
            && pos >= MIN_STREAM_CHARS
        {
            best_cut = Some(pos + 1);
        }
    }
    let cut = best_cut?;
    let chunk = rest[..cut].trim().to_string();
    if chunk.is_empty() {
        return None;
    }
    Some((chunk, start + cut))
}

fn prose(reply: &Message) -> String {
    let mut out = String::new();
    for part in &reply.parts {
        if let Part::Text { text } = part {
            out.push_str(&part_prose(text));
            out.push('\n');
        }
    }
    out
}

/// The words of one text part that the phone reads aloud, without its code blocks.
fn part_prose(text: &str) -> String {
    let mut out = String::new();
    let mut code = false;
    for event in Parser::new(text) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => code = false,
            Event::Text(s) | Event::Code(s) if !code => out.push_str(&s),
            Event::SoftBreak => out.push(' '),
            Event::HardBreak
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => {
                out.push('\n');
            }
            _ => {}
        }
    }
    out
}
