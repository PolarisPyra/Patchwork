use gpui::{App, BorrowAppContext as _};
use loom_android::call;
use loom_core::{Element, ElementKind};
use patchwork_client::{Features, Session};
use patchwork_protocol::messages::{Message, MessageStatus, Part, Role};
use patchwork_ui::{fs_lg, fs_sm, theme};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::shared::{Haptic, UNTITLED, haptic, model_name, title_of};
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, color, icon, row, text};

use super::{Device, State, gate, models, running};

const ORB_SIZE: f32 = 268.0;
const ACTION_DISC: f32 = 56.0;
const ACTION_GLYPH: f32 = 24.0;
const MIN_STREAM_CHARS: usize = 20;
const MAX_STREAM_RUN: usize = 180;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Talk {
    Listening {
        caption: String,
    },
    Muted,
    Thinking {
        after: Option<String>,
        prompt: String,
    },
    Speaking {
        reply_id: String,
        spoken_len: usize,
        done: bool,
        caption: String,
    },
}

pub(super) fn dictate_placeholder(state: &State) -> Option<&'static str> {
    state.dictating.then_some("Listening")
}

pub(super) fn toggle_dictation(shell: &mut Shell, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    if shell.screens.chat.talk.is_some() {
        end(&mut shell.screens.chat, cx);
    }
    if shell.screens.chat.dictating {
        shell.screens.chat.dictating = false;
        call("speech_stop", "");
        shell.refresh();
        return;
    }
    let state = &mut shell.screens.chat;
    state.dictating = true;
    state.voice_base = Some(state.draft.clone());
    call("speech_start", "");
    shell.refresh();
}

pub(super) fn stop_dictation(state: &mut State, cx: &mut App) {
    if !state.dictating {
        return;
    }
    state.dictating = false;
    state.voice_base = None;
    call("speech_cancel", "");
    clear_device(cx);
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
    call("keep_screen_on", "1");
    listen(&mut shell.screens.chat);
    shell.refresh();
}

pub(super) fn end(state: &mut State, cx: &mut App) {
    let Some(was) = state.talk.take() else {
        return;
    };
    call("keep_screen_on", "0");
    match was {
        Talk::Listening { .. } => {
            call("speech_cancel", "");
            clear_device(cx);
        }
        Talk::Speaking { .. } => {
            call("speak_stop", "");
        }
        Talk::Muted | Talk::Thinking { .. } => {}
    }
}

fn clear_device(cx: &mut App) {
    if cx.has_global::<Device>() {
        cx.update_global::<Device, _>(|device, _| {
            device.listening = false;
            device.hearing = None;
        });
    }
}

fn listen(state: &mut State) {
    state.talk = Some(Talk::Listening {
        caption: String::new(),
    });
    call("speech_start", "");
}

pub(super) fn partial(state: &mut State, words: &str) {
    if let Some(Talk::Listening { caption }) = &mut state.talk {
        let next = words.trim();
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
    let text = words.trim().to_string();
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
    let after = last_reply(&Session::get(cx).messages.list).map(|reply| reply.id.clone());
    let queuing = running(cx);
    let weak = cx.entity().downgrade();
    let prompt = text.clone();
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
    state.talk = Some(Talk::Thinking { after, prompt });
    state.show_newest();
    shell.refresh();
}

pub(super) fn ended(shell: &mut Shell, notice: Option<&'static str>, fatal: bool, cx: &mut Cx<'_>) {
    if !matches!(shell.screens.chat.talk, Some(Talk::Listening { .. })) {
        return;
    }
    if notice.is_none() {
        listen(&mut shell.screens.chat);
        return;
    }
    if fatal {
        end(&mut shell.screens.chat, cx);
    } else {
        shell.screens.chat.talk = Some(Talk::Muted);
    }
    if let Some(notice) = notice {
        shell.toast(notice, None, cx);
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
        listen(&mut shell.screens.chat);
    } else {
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
                        listen(&mut shell.screens.chat);
                        shell.refresh();
                    }
                    return;
                }
                _ => false,
            };
            let full = prose(&reply);
            if finished {
                let clean = full.trim();
                if clean.is_empty() {
                    listen(&mut shell.screens.chat);
                } else {
                    shell.screens.chat.talk = Some(Talk::Speaking {
                        reply_id: reply.id,
                        spoken_len: full.len(),
                        done: true,
                        caption: latest_caption(clean),
                    });
                    call("speak_chunk", clean);
                    call("speak_done", "");
                }
                shell.refresh();
            } else if let Some((chunk, next_len)) = take_ready_sentences(&full, 0) {
                shell.screens.chat.talk = Some(Talk::Speaking {
                    reply_id: reply.id,
                    spoken_len: next_len,
                    done: false,
                    caption: latest_caption(&chunk),
                });
                call("speak_chunk", &chunk);
                shell.refresh();
            }
        }
        Some(Talk::Speaking {
            reply_id,
            spoken_len,
            done: false,
            caption,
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
                let next_caption = if tail.is_empty() {
                    caption
                } else {
                    call("speak_chunk", tail);
                    latest_caption(tail)
                };
                call("speak_done", "");
                shell.screens.chat.talk = Some(Talk::Speaking {
                    reply_id,
                    spoken_len: full.len(),
                    done: true,
                    caption: next_caption,
                });
                shell.refresh();
            } else if let Some((chunk, next_len)) = take_ready_sentences(&full, spoken_len) {
                call("speak_chunk", &chunk);
                shell.screens.chat.talk = Some(Talk::Speaking {
                    reply_id,
                    spoken_len: next_len,
                    done: false,
                    caption: latest_caption(&chunk),
                });
                shell.refresh();
            }
        }
        _ => {}
    }
}

fn toggle_mute_or_barge(shell: &mut Shell, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    match shell.screens.chat.talk.clone() {
        Some(Talk::Listening { .. }) => {
            call("speech_cancel", "");
            clear_device(cx);
            shell.screens.chat.talk = Some(Talk::Muted);
        }
        Some(Talk::Muted) => {
            listen(&mut shell.screens.chat);
        }
        Some(Talk::Speaking { .. }) => {
            call("speak_stop", "");
            if running(cx) {
                Session::stop(cx);
            }
            listen(&mut shell.screens.chat);
        }
        Some(Talk::Thinking { .. }) => {
            if running(cx) {
                Session::stop(cx);
            }
            listen(&mut shell.screens.chat);
        }
        None => return,
    }
    shell.refresh();
}

fn orb_tap(shell: &mut Shell, cx: &mut Cx<'_>) {
    match &shell.screens.chat.talk {
        Some(Talk::Listening { caption }) if !caption.trim().is_empty() => {
            haptic(Haptic::VirtualKey, cx);
            call("speech_stop", "");
        }
        _ => toggle_mute_or_barge(shell, cx),
    }
}

pub(super) fn overlay(shell: &Shell, cx: &App) -> Option<Element> {
    let talk = shell.screens.chat.talk.as_ref()?;
    let t = theme(cx);
    let session = Session::get(cx);
    let title = session
        .chats
        .open_chat()
        .map_or_else(|| UNTITLED.to_string(), title_of);
    let subtitle = models::choice(cx)
        .map(|(_, agent, model)| model_name(&agent, model.as_deref()))
        .filter(|name| !name.is_empty());

    let (phase, status_text, caption, orb_label, primary_icon, primary_label, primary_active) =
        match talk {
            Talk::Listening { caption } => (
                "listening",
                "Listening",
                caption.as_str(),
                if caption.trim().is_empty() {
                    "Listening. Tap to pause"
                } else {
                    "Listening. Tap to send now"
                },
                "pause",
                "Pause microphone",
                false,
            ),
            Talk::Muted => (
                "muted",
                "Paused",
                "Tap to speak",
                "Paused. Tap to resume listening",
                "microphone-bold",
                "Resume listening",
                true,
            ),
            Talk::Thinking { prompt, .. } => (
                "thinking",
                "Thinking",
                prompt.as_str(),
                "Thinking. Tap to interrupt",
                "stop",
                "Stop thinking",
                false,
            ),
            Talk::Speaking { caption, .. } => (
                "speaking",
                "Speaking",
                caption.as_str(),
                "Speaking. Tap to interrupt",
                "microphone-bold",
                "Interrupt and speak",
                false,
            ),
        };

    let mut top = col()
        .fill_w()
        .align("center")
        .pad_top(20.0)
        .pad_h(24.0)
        .gap(2.0)
        .with_child(
            text(title)
                .size(fs_sm())
                .bold()
                .fg(t.text)
                .lines(1)
                .prop("text_align", "center"),
        );
    if let Some(model) = subtitle {
        top = top.with_child(
            text(model)
                .size(fs_sm())
                .fg(t.text_muted)
                .lines(1)
                .prop("text_align", "center"),
        );
    }

    let orb = Element::new(ElementKind::Canvas)
        .with_key("voice-orb")
        .prop("src", "voice_orb")
        .prop("phase", phase)
        .prop("accent", color(t.accent))
        .prop("surface", color(t.bg_app))
        .prop("ink", color(t.text))
        .w(ORB_SIZE)
        .h(ORB_SIZE)
        .label(orb_label)
        .tap(orb_tap);

    let center = col()
        .grow(1.0)
        .fill_w()
        .align("center")
        .justify("center")
        .pad_h(28.0)
        .gap(16.0)
        .with_child(orb)
        .with_child(
            text(status_text)
                .size(fs_lg())
                .bold()
                .fg(t.text)
                .lines(1)
                .prop("text_align", "center")
                .prop("live", true),
        )
        .with_child(
            col()
                .fill_w()
                .min_h(60.0)
                .max_w(320.0)
                .align("center")
                .with_child(
                    text(caption.to_string())
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(3)
                        .prop("text_align", "center"),
                ),
        );

    let (primary_fill, primary_ink) = if primary_active {
        (t.accent, t.bg_app)
    } else {
        (t.bg_elevated.opacity(0.92), t.text)
    };

    let primary_btn = row()
        .with_key("voice-primary")
        .w(ACTION_DISC)
        .h(ACTION_DISC)
        .justify("center")
        .radius(ACTION_DISC / 2.0)
        .bg(primary_fill)
        .press(t.bg_hover)
        .label(primary_label)
        .with_child(icon(primary_icon, ACTION_GLYPH, primary_ink))
        .tap(toggle_mute_or_barge);

    let end_btn = row()
        .with_key("voice-end")
        .w(ACTION_DISC)
        .h(ACTION_DISC)
        .justify("center")
        .radius(ACTION_DISC / 2.0)
        .bg(t.text)
        .press(t.text_muted)
        .label("End live conversation")
        .with_child(icon("x-bold", ACTION_GLYPH, t.bg_app))
        .tap(|shell, cx| {
            haptic(Haptic::VirtualKey, cx);
            end(&mut shell.screens.chat, cx);
            shell.refresh();
        });

    let actions = row()
        .fill_w()
        .justify("center")
        .pad_bottom(32.0)
        .pad_top(8.0)
        .gap(28.0)
        .with_child(primary_btn)
        .with_child(end_btn);

    Some(
        col()
            .with_key("voice-live-overlay")
            .absolute()
            .prop("top", 0.0_f32)
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32)
            .bg(t.bg_app.opacity(0.68))
            .tap(|_, _| {})
            .with_child(top)
            .with_child(center)
            .with_child(actions),
    )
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

fn latest_caption(text: &str) -> String {
    let clean = text
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("")
        .trim();
    let chars: Vec<char> = clean.chars().collect();
    if chars.len() <= 140 {
        clean.to_string()
    } else {
        let tail: String = chars[chars.len() - 137..].iter().collect();
        format!("...{}", tail.trim_start())
    }
}

fn prose(reply: &Message) -> String {
    let mut out = String::new();
    for part in &reply.parts {
        let Part::Text { text } = part else {
            continue;
        };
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
        out.push('\n');
    }
    out
}
