//! A chat written out as plain lines for a small model to read: what the person and the agent
//! said, the tools the agent ran with the start of their output, and errors.

// Rust guideline compliant 2026-10-09

use super::{Chat, Role, StepStatus};

/// The most of a transcript a small model reads; an older start is cut.
const MAX_TRANSCRIPT_CHARS: usize = 40_000;
/// The most of one tool's output a transcript keeps.
const MAX_TOOL_OUTPUT_CHARS: usize = 600;
/// How long before `since` a message may start and still be read, so the one that set a goal
/// going is in.
const START_MARGIN_MS: u64 = 60_000;

/// The first `limit` characters of `text`, marked `[cut]` when there was more.
pub(crate) fn head(text: &str, limit: usize) -> String {
    let mut cut: String = text.chars().take(limit).collect();
    if cut.len() < text.len() {
        cut.push_str(" [cut]");
    }
    cut
}

/// The last `limit` characters of `text`.
fn tail(text: &str, limit: usize) -> &str {
    let count = text.chars().count();
    if count <= limit {
        return text;
    }
    let start = text
        .char_indices()
        .nth(count - limit)
        .map_or(0, |(index, _)| index);
    &text[start..]
}

/// The messages of `chat` from about `since` (milliseconds) on, one line each for what was
/// said, every tool call and its output, and every error; the newest
/// [`MAX_TRANSCRIPT_CHARS`] when it runs longer. Queued messages the agent has not seen are
/// left out.
pub(crate) fn transcript(chat: &Chat, since: u64) -> String {
    let mut lines = Vec::new();
    for message in chat
        .messages
        .iter()
        .filter(|message| message.created_at + START_MARGIN_MS >= since && !message.queued)
    {
        let speaker = match message.role {
            Role::User => "User",
            Role::Assistant => "Agent",
        };
        if !message.text.trim().is_empty() {
            lines.push(format!("{speaker}: {}", message.text.trim()));
        }
        for tool in &message.tools {
            let status = match tool.status {
                StepStatus::Pending => "pending",
                StepStatus::Running => "running",
                StepStatus::Done => "done",
                StepStatus::Error => "failed",
            };
            lines.push(format!("Tool {} ({status}): {}", tool.name, tool.summary));
            if let Some(output) = tool
                .output
                .as_deref()
                .filter(|output| !output.trim().is_empty())
            {
                lines.push(format!(
                    "Output: {}",
                    head(output.trim(), MAX_TOOL_OUTPUT_CHARS)
                ));
            }
        }
        if let Some(error) = message.error.as_deref() {
            lines.push(format!("Error: {error}"));
        }
    }
    tail(&lines.join("\n"), MAX_TRANSCRIPT_CHARS).to_string()
}
