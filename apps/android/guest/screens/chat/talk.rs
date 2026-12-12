use gpui::{App, BorrowAppContext as _};
use loom_android::call;
use patchwork_client::{Features, Session};
use patchwork_protocol::messages::{Message, MessageStatus, Part, Role};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::shared::{Haptic, haptic};
use crate::shell::Shell;
use crate::ui::Cx;

use super::{Device, State, composer, gate, running};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Talk {
    Listening,
    Thinking { after: Option<String> },
    Speaking,
}

pub(super) fn placeholder(state: &State) -> Option<&'static str> {
    state.talk.as_ref().map(|talk| match talk {
        Talk::Listening => "Speak now",
        Talk::Thinking { .. } => "Thinking",
        Talk::Speaking => "Speaking",
    })
}

pub(super) fn toggle(shell: &mut Shell, cx: &mut Cx<'_>) {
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
    call("keyboard_hide", "");
    listen(&mut shell.screens.chat);
    shell.refresh();
}

pub(super) fn end(state: &mut State, cx: &mut App) {
    match state.talk.take() {
        Some(Talk::Listening) => {
            call("speech_cancel", "");
            if let Some(base) = state.voice_base.take() {
                state.draft = base;
                state.seq += 1;
            }
            if cx.has_global::<Device>() {
                cx.update_global::<Device, _>(|device, _| {
                    device.listening = false;
                    device.hearing = None;
                });
            }
        }
        Some(Talk::Speaking) => call("speak_stop", ""),
        Some(Talk::Thinking { .. }) | None => {}
    }
}

fn listen(state: &mut State) {
    state.talk = Some(Talk::Listening);
    call("speech_start", "");
}

pub(super) fn heard(shell: &mut Shell, cx: &mut Cx<'_>) {
    if shell.screens.chat.talk != Some(Talk::Listening) {
        return;
    }
    if shell.screens.chat.draft.trim().is_empty() {
        listen(&mut shell.screens.chat);
        return;
    }
    let after = last_reply(&Session::get(cx).messages.list).map(|reply| reply.id.clone());
    composer::send(shell, cx);
    let state = &mut shell.screens.chat;
    state.talk = state
        .draft
        .trim()
        .is_empty()
        .then_some(Talk::Thinking { after });
}

pub(super) fn stopped(state: &mut State) {
    if state.talk == Some(Talk::Listening) {
        state.talk = None;
    }
}

pub(super) fn spoken(shell: &mut Shell, voiced: bool, cx: &mut Cx<'_>) {
    if shell.screens.chat.talk != Some(Talk::Speaking) {
        return;
    }
    if voiced {
        listen(&mut shell.screens.chat);
    } else {
        shell.screens.chat.talk = None;
        shell.toast(
            "Couldn't read the reply aloud. Add an offline voice in your phone's text-to-speech settings",
            None,
            cx,
        );
    }
}

pub(super) fn follow_reply(shell: &mut Shell, cx: &mut Cx<'_>) {
    let Some(Talk::Thinking { after }) = &shell.screens.chat.talk else {
        return;
    };
    if running(cx) {
        return;
    }
    let Some(reply) = last_reply(&Session::get(cx).messages.list) else {
        return;
    };
    if after.as_deref() == Some(reply.id.as_str()) {
        return;
    }
    let words = match reply.status {
        MessageStatus::Complete => prose(reply),
        MessageStatus::Failed | MessageStatus::Stopped => {
            shell.screens.chat.talk = None;
            shell.refresh();
            return;
        }
        _ => return,
    };
    let state = &mut shell.screens.chat;
    if words.trim().is_empty() {
        listen(state);
    } else {
        state.talk = Some(Talk::Speaking);
        call("speak", &words);
    }
    shell.refresh();
}

fn last_reply(messages: &[Message]) -> Option<&Message> {
    messages.iter().rev().find(|m| m.role == Role::Assistant)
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
