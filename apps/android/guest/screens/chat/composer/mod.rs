//! The composer at the foot of the chat: what the agent is doing and its plan, the messages
//! waiting their turn, the files picked, the field, and its buttons.

mod activity;
mod attach;
pub(in crate::screens::chat) mod send;
mod dock;
mod buttons;

use gpui::{App};
use loom_core::{Element};
use patchwork_client::{Session};
use patchwork_ui::{fs_lg, fs_xs, radius_lg, text::format_tokens, theme};
use crate::shared::TOUCH;
use super::chips::{with_chips};
use super::{commands, mention, talk};
use crate::shell::{Shell};
use crate::ui::{Ui as _, col, color, input, row, text};

use attach::{files};
use dock::{frame_head};
use buttons::{add_button, dictate_button, effort_chip, model_chip, send_button};
pub(super) use attach::attach;
pub(super) use buttons::agent_mark;

/// What the field shows while it is empty.
const PLACEHOLDER: &str = "Ask anything";
/// The most bytes the files of one message may hold.
const MOST_UPLOAD: usize = 50 * 1024 * 1024;
/// The width and height of the send button.
const DISC: f32 = 36.0;
/// How tall the row of buttons is: a touch target and a little room around it.
const ROW: f32 = TOUCH + 2.0 * INSET;
/// The room between the box's edge and a button's touch target.
const INSET: f32 = 5.0;
/// The room between the box's side and the first and last buttons.
const SIDE: f32 = INSET + (TOUCH - DISC) / 2.0;
/// How round the composer's box is: half a row.
const COMPOSER_RADIUS: f32 = ROW / 2.0;
const FRAME_INSET: f32 = 3.0;
const FRAME_RADIUS: f32 = COMPOSER_RADIUS + FRAME_INSET;
const STRIP_PAD: f32 = FIELD_PAD;
/// The room at the sides of a draft on its own line.
const FIELD_PAD: f32 = 16.0;
/// The room between the add button and the draft in the idle pill.
const TEXT_GAP: f32 = 16.0;
/// How tall one line of the draft is.
const LINE: f32 = 24.0;
/// The least height of the field while it is open: a line and the room around it.
const OPEN_FIELD: f32 = LINE + 30.0;
/// How big the add button's and the model chip's glyphs are.
const QUIET_GLYPH: f32 = 18.0;
/// How big the send arrow is.
const SEND_GLYPH: f32 = 20.0;
/// The tallest the field grows before it scrolls, in dp.
const FIELD_MOST: f32 = 200.0;
/// The size of a picked picture's preview.
const PREVIEW: f32 = 36.0;
/// The size of a small button in the dock.
const SMALL: f32 = TOUCH;
/// The tallest the plan grows before it scrolls, in dp.
const PLAN_MOST: f32 = 240.0;

/// The composer: the mention and command offers and the dock over one rounded box holding the
/// files picked, the field and its buttons.
///
/// An idle, empty composer is one pill with the field between the add and send buttons. A draft
/// or a file gives the draft its own line above a row of buttons. The keyboard does not change
/// that shape: the same field rides up with it and grows only when the text needs another line.
pub(super) fn bottom(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chat;
    // Empty and holding nothing is the short pill. Anything to send uses the taller field.
    // The keyboard is not part of this. Rebuilding the composer as the keyboard rises is what
    // stuttered the open.
    let pill = state.files.is_empty() && state.draft.is_empty();
    let mut out = col()
        .pad_h(12.0)
        .pad_top(8.0)
        .pad_bottom(12.0)
        .gap(8.0)
        // A draft that arrives while the keyboard is already moving still blends with it.
        .prop(loom_core::names::MORPH, true)
        .with_key("composer");
    if crate::shared::host::supports(crate::shared::host::feature::MOTION_DECLARE, cx) {
        out = out.motion_declare("composer", "size");
    }
    if let Some(menu) = mention::menu(shell, cx) {
        out = out.with_child(menu);
    }
    if let Some(menu) = commands::menu(shell, cx) {
        out = out.with_child(menu);
    }
    if let Some(briefs) = mention::previews(shell, cx) {
        out = out.with_child(briefs);
    }
    let busy = super::running(cx);
    let talking = state.talk.is_some();
    let typed = !state.draft.trim().is_empty() || state.files.iter().any(|f| f.data.is_ok());
    let (placeholder, italic_hint) = talk::line(state, cx).unwrap_or_else(|| {
        let words =
            talk::dictate_placeholder(state).unwrap_or_else(|| placeholder_for(state, busy));
        (words.to_owned(), false)
    });
    let field = input(&state.draft, state.seq)
        .prop("caret_color", color(t.accent))
        .with_key("draft")
        .prop("multiline", true)
        .prop("max_lines", 6_i32)
        .prop("placeholder", placeholder)
        .prop("placeholder_italic", italic_hint)
        .prop(
            "placeholder_color",
            color(if talking { t.text_muted } else { t.text_subtle }),
        )
        .size(fs_lg())
        .prop("line_height", LINE)
        .fg(t.text)
        .max_h(FIELD_MOST)
        .on_text(|shell, words, cx| {
            let state = &mut shell.screens.chat;
            if state.draft != words {
                let before = std::mem::replace(&mut state.draft, words);
                if let Some(dictation) = &mut state.dictation
                    && dictation.origin_chat == state.chat
                {
                    dictation.edited = true;
                }
                for pending in state.pending_dictations.values_mut() {
                    if pending.origin_chat == state.chat {
                        pending.edited = true;
                    }
                }
                // A chat name pasted in is taken in as if it had been picked.
                super::mention::adopt_inserted(state, &before, cx);
                // Editing gives back a message waiting for its handoffs.
                state.handoff_held = false;
                super::share_draft(state, cx);
                if before.is_empty() && !state.draft.is_empty() {
                    super::models::ensure_loaded(cx, true);
                }
                shell.refresh();
            }
        })
        .on_focus(|shell, on, cx| {
            let state = &mut shell.screens.chat;
            if on {
                super::models::ensure_loaded(cx, true);
            }
            if state.focused != on {
                state.focused = on;
                shell.refresh();
            }
        });
    let field = if crate::shared::prefs::MobilePrefs::get(cx).send_enter {
        field.prop("action", "send").on_submit(|shell, cx| {
            if !shell.screens.chat.handoff_held {
                send::send(shell, cx);
            }
        })
    } else {
        field
    };
    let chats: Vec<String> = state
        .picked_chats
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    let field = with_chips(field, &state.draft, &chats, cx);
    let field = if pill {
        let right = if talking {
            talk::controls_width(DISC, 6.0) + if busy || typed { DISC + 6.0 } else { 0.0 }
        } else {
            DISC * 2.0 + 6.0
        };
        let beside = SIDE + right + TEXT_GAP;
        let above = ((ROW - LINE) / 2.0).max(0.0);
        field
            .min_h(ROW)
            .pad_left(SIDE + DISC + TEXT_GAP)
            .pad_right(beside)
            .pad_top(above)
            .pad_bottom(above)
    } else {
        field
            .min_h(OPEN_FIELD)
            .pad_h(FIELD_PAD)
            .pad_top(10.0)
            .pad_bottom(4.0)
    };
    let session = Session::get(cx);
    let goal = session
        .chats
        .open
        .as_deref()
        .and_then(|id| session.chats.find(id))
        .is_some_and(|chat| chat.goal_running);
    let mut left = row()
        .with_key("controls-left")
        .align("center")
        .gap(6.0)
        .shrink(1.0)
        .with_child(add_button(cx));
    if !pill && let Some(chip) = model_chip(cx) {
        left = left.with_child(chip);
    }
    if !pill && let Some(chip) = effort_chip(cx) {
        left = left.with_child(chip);
    }
    let mut right = row().with_key("controls-right").align("center").gap(6.0);
    if let Some(mic) = talk::mic_button(state, DISC, QUIET_GLYPH, cx) {
        // A call keeps the send or stop button while there is something to send or the agent
        // works, then the microphone and End call.
        if busy || goal || typed {
            right = right.with_child(send_button(state, goal, cx));
        }
        right = right
            .with_child(mic)
            .with_child(talk::end_button(DISC, radius_lg(), cx));
    } else {
        right = right
            .with_child(dictate_button(state, cx))
            .with_child(send_button(state, goal, cx));
    }
    let mut controls = row()
        .with_key("controls")
        .min_h(ROW)
        .align("center")
        .justify("space-between")
        .pad_h(SIDE)
        .gap(6.0)
        .with_child(left)
        .with_child(right);
    if pill {
        controls = controls
            .absolute()
            .prop("top", 0.0_f32)
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32);
    }
    let mut card = col()
        .with_key("box")
        .bg(t.bg_tint())
        .border(
            1.0,
            if state.focused {
                t.border_strong
            } else {
                t.border_tint()
            },
        )
        .radius(COMPOSER_RADIUS)
        .clip();
    if let Some(files) = files(state, cx) {
        card = card.with_child(files);
    }
    let card = card.with_child(field).with_child(controls);
    let head = frame_head(shell, goal, cx);
    let mut frame = col().with_key("composer-frame");
    if !head.is_empty() {
        frame = frame.bg(t.bg_tint()).border(1.0, t.border_tint());
    }
    let frame = frame
        .radius(FRAME_RADIUS)
        .pad_h(FRAME_INSET)
        .pad_top(if head.is_empty() { FRAME_INSET } else { 4.0 })
        .pad_bottom(FRAME_INSET)
        .clip()
        .with_children(head)
        .with_child(card);
    if let Some(bar) = usage_bar(cx) {
        out = out.with_child(bar);
    }
    out.with_child(frame)
}

/// The chat's token use on one line just above the composer, as the desktop's bar shows it.
///
/// The phone keeps only the loaded pages of the open chat, so the totals are over those.
fn usage_bar(cx: &App) -> Option<Element> {
    if !crate::shared::prefs::MobilePrefs::get(cx).show_tokens {
        return None;
    }
    let t = theme(cx);
    let messages = &Session::get(cx).messages.list;
    if messages.is_empty() {
        return None;
    }
    let (mut read, mut write, mut input, mut output) = (0, 0, 0, 0);
    for usage in messages.iter().filter_map(|m| m.usage.as_ref()) {
        input += usage.input;
        read += usage.cache_read;
        write += usage.cache_write;
        output += usage.output;
    }
    let last = messages.iter().rev().find_map(|m| m.usage.as_ref())?;
    let mut line = vec![format!("Context {}", format_tokens(last.context))];
    line.push(format!("Cache read {}", format_tokens(read)));
    line.push(format!("Cache write {}", format_tokens(write)));
    line.push(format!("Input {}", format_tokens(input)));
    line.push(format!("Output {}", format_tokens(output)));
    Some(
        text(line.join(" · "))
            .size(fs_xs())
            .fg(t.text_muted)
            .lines(1),
    )
}

/// What the field says while it is empty and no call or dictation is running.
fn placeholder_for(state: &super::State, busy: bool) -> &'static str {
    if busy {
        "Add a follow-up"
    } else if state.files.iter().any(|file| file.preview.is_some()) {
        "Ask about image"
    } else if !state.files.is_empty() {
        "Ask about files"
    } else if state.chat.is_some() {
        "Ask a follow-up"
    } else {
        PLACEHOLDER
    }
}
