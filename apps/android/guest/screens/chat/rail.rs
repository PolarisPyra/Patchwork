//! The chat's turns in a sheet: each message the person sent, numbered, with a line of it, and
//! a tap that shows the chat from there.

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::chat::turns::{is_goal_upkeep, preview_text};
use patchwork_ui::{fs_lg, fs_md, fs_sm, theme};
use patchwork_protocol::messages::{Message, Part, Role};

use crate::ui::{Ui as _, col, scroll, text};

/// Fewer turns than this need no list.
const MIN_TURNS: usize = 2;
/// The tallest the list of turns grows before it scrolls, in dp.
const LIST_MOST: f32 = 420.0;

/// A message the person sent, at its row in the chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Turn<'a> {
    pub(super) row: usize,
    pub(super) ask: &'a str,
}

/// The first text in message `m` with something in it.
fn text_of(m: &Message) -> Option<&str> {
    m.parts.iter().find_map(|part| match part {
        Part::Text { text } if !text.trim().is_empty() => Some(text.as_str()),
        _ => None,
    })
}

/// The turns among `messages`, in order. A `/compact` or a goal's upkeep is no turn.
pub(super) fn turns_of(messages: &[Message]) -> Vec<Turn<'_>> {
    messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m.role == Role::User)
        .filter_map(|(row, m)| {
            let ask = text_of(m).unwrap_or_default();
            (!is_goal_upkeep(ask) && ask.trim() != "/compact").then_some(Turn { row, ask })
        })
        .collect()
}

/// Whether `messages` hold enough turns to list.
pub(super) fn has_turns(messages: &[Message]) -> bool {
    let mut count = 0;
    for m in messages {
        if m.role != Role::User {
            continue;
        }
        let ask = text_of(m).unwrap_or_default();
        if !is_goal_upkeep(ask) && ask.trim() != "/compact" {
            count += 1;
            if count >= MIN_TURNS {
                return true;
            }
        }
    }
    false
}

/// The sheet's rows: its title, then a row for each turn.
pub(super) fn rows(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let messages = &Session::get(cx).messages.list;
    let mut list = col();
    for (ix, turn) in turns_of(messages).into_iter().enumerate() {
        let row = turn.row;
        let preview = preview_text(turn.ask).unwrap_or_else(|| "Files".to_string());
        let label = format!("Turn {}: {preview}. Show chat from here", ix + 1);
        list = list.with_child(
            col()
                .with_key(format!("turn-{row}"))
                .min_h(52.0)
                .justify("center")
                .pad_h(20.0)
                .pad_v(8.0)
                .press(t.bg_hover)
                .label(&label)
                .with_child(
                    text(format!("Turn {}", ix + 1))
                        .size(fs_sm())
                        .fg(t.text_muted),
                )
                .with_child(text(preview).size(fs_md()).fg(t.text).lines(2))
                .tap(move |shell, cx| {
                    let state = &mut shell.screens.chat;
                    state.from = Some(row);
                    state.away = false;
                    super::load_visible_images(shell, cx);
                    super::close_sheet(shell);
                }),
        );
    }
    vec![
        text("Turns")
            .with_key("turns-title")
            .size(fs_lg())
            .bold()
            .fg(t.text)
            .pad_h(20.0)
            .pad_v(8.0),
        scroll()
            .with_key("turns")
            .prop("grow", 0.0_f32)
            .max_h(LIST_MOST)
            .with_child(list),
    ]
}
