use std::borrow::{Cow};
use patchwork_ui::text::{format_tokens};
use patchwork_domain::goal::{Upkeep, upkeep};
use patchwork_domain::chats::StepStatus;
use patchwork_protocol::messages::{Message, MessageStatus, Part, Role, ToolStatus};
use patchwork_ui::chat::turn_contents::label_named;

use super::{TOOL_OUTPUT_MAX};

/// Where a request to compact the context stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Compaction {
    Compacting,
    Compacted,
    Stopped,
}

/// The text parts of `m`, a line between each.
pub(super) fn message_text(m: &Message) -> Cow<'_, str> {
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
    let mut joined = format!("{first}\n{second}");
    for text in texts {
        joined.push('\n');
        joined.push_str(text);
    }
    Cow::Owned(joined)
}

/// Whether `m` is the person asking to compact the context.
pub(super) fn is_compact_message(m: &Message) -> bool {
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

pub(super) fn next_non_queued(messages: &[Message], ix: usize) -> Option<&Message> {
    messages
        .get(ix + 1..)?
        .iter()
        .find(|m| m.status != MessageStatus::Queued)
}

pub(super) fn prev_non_queued(messages: &[Message], ix: usize) -> Option<&Message> {
    messages
        .get(..ix)?
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)
}

/// Where a compaction stands, from the reply after it, `next`, and whether the turn runs.
pub(super) fn compaction_state(next: Option<&Message>, running: bool) -> Compaction {
    match next.filter(|m| m.role == Role::Assistant) {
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

/// Whether message `ix` is the empty reply to a compaction, which the marker stands for.
pub(super) fn is_hidden_compaction_reply(messages: &[Message], ix: usize) -> bool {
    let Some(m) = messages.get(ix) else {
        return false;
    };
    if m.role != Role::Assistant || has_substantive_content(m) {
        return false;
    }
    prev_non_queued(messages, ix).is_some_and(is_compact_message)
}

/// The context the chat held before compaction `ix`, in tokens, when known.
pub(super) fn context_before(messages: &[Message], ix: usize) -> Option<u64> {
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

/// What the marker of a compaction says.
pub(super) fn compaction_text(state: Compaction, before: Option<u64>) -> String {
    match state {
        Compaction::Compacting => "Compacting context".to_string(),
        Compaction::Stopped => {
            "Compaction stopped \u{b7} context unchanged, send /compact to try again".to_string()
        }
        Compaction::Compacted => match before {
            Some(was) => format!("Context compacted \u{b7} was {} tokens", format_tokens(was)),
            None => "Context compacted".to_string(),
        },
    }
}

/// `text` on one line, its runs of whitespace each a space.
pub(in crate::screens::chat) fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a tool call shows, worded as the desktop words it: what it does while it runs, and what
/// it did once done.
pub(in crate::screens::chat) fn tool_label(
    name: &str,
    summary: &str,
    status: ToolStatus,
) -> String {
    let status = match status {
        ToolStatus::Running => StepStatus::Running,
        ToolStatus::Failed => StepStatus::Error,
        ToolStatus::Done | ToolStatus::Unknown => StepStatus::Done,
    };
    label_named(&single_line(name), &single_line(summary), status, false)
}

/// A tool's output, trimmed and cut at `TOOL_OUTPUT_MAX` bytes.
pub(super) fn clip_tool_output(output: &str) -> Cow<'_, str> {
    let trimmed = output.trim();
    if trimmed.len() <= TOOL_OUTPUT_MAX {
        return Cow::Borrowed(trimmed);
    }
    let end = (0..=TOOL_OUTPUT_MAX)
        .rev()
        .find(|&i| trimmed.is_char_boundary(i))
        .unwrap_or(0);
    Cow::Owned(format!("{}\u{2026}", &trimmed[..end]))
}

/// Whether the latest non-queued turn is an in-progress `/compact`.
pub(in crate::screens::chat) fn is_compacting_now(messages: &[Message], running: bool) -> bool {
    let mut non_queued = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m.status != MessageStatus::Queued);
    let Some((last_ix, last)) = non_queued.next_back() else {
        return false;
    };
    if is_compact_message(last) {
        return compaction_state(next_non_queued(messages, last_ix), running)
            == Compaction::Compacting;
    }
    non_queued
        .next_back()
        .filter(|(_, m)| is_compact_message(m))
        .is_some_and(|(ix, _)| {
            compaction_state(next_non_queued(messages, ix), running) == Compaction::Compacting
        })
}

/// Whether file `name` is a picture, by its extension.
pub(in crate::screens::chat) fn is_image_name(name: &str) -> bool {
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
