//! Handoff briefs: what a model wrote about one chat, so another chat can carry on its work
//! without reading the whole transcript.

// Rust guideline compliant 2026-10-09

use serde::{Deserialize, Serialize};

/// A chat a composer's text brings in, by the `#name` written for it.
///
/// Chats can share a title, so the text alone cannot say which chat a name means; a draft
/// keeps its mentions beside its text, so the chat it names is the one that was picked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMention {
    /// The name as it is written in the text, sigil included, such as `# Fix the build`.
    pub name: String,
    /// The chat's id.
    pub chat_id: String,
}

/// A brief one chat is handed to another as.
///
/// A model writes it from the chat's transcript. It is kept until the chat moves on, so
/// bringing the same chat in again costs no second call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brief {
    /// The Markdown header that names the chat, its agent, its writer and how to read it in full.
    pub header: String,
    /// What the model wrote, in Markdown.
    pub body: String,
    /// Where the chat stood when the brief was written: its last message and how far that
    /// message had got. A chat that has moved past it gets a new brief.
    pub covers: String,
    /// The model that wrote it, such as `Claude Haiku`.
    pub writer: String,
}

impl Brief {
    /// The brief as it is sent: the header, then the body.
    #[must_use]
    pub fn text(&self) -> String {
        join(&self.header, &self.body)
    }
}

/// A brief's `header` and `body` as the one Markdown file it is sent as.
#[must_use]
pub fn join(header: &str, body: &str) -> String {
    format!("{header}\n\n{}\n", body.trim())
}

/// The words after the writer's name that end a brief's header, which a sent brief is split at.
pub const WROTE_THIS_BRIEF: &str = " wrote this brief from the chat's whole transcript";

/// A brief as it was sent with a message, read back from its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentBrief {
    /// The model that wrote it, or empty when the file has no header.
    pub writer: String,
    /// What the model wrote, in Markdown, without the header.
    pub body: String,
}

/// Splits a sent brief's file into its writer and body.
///
/// The header ends with the paragraph that names the writer; a file without one, such as a
/// brief the user rewrote, is all body.
#[must_use]
pub fn read_sent(text: &str) -> SentBrief {
    let Some(at) = text.find(WROTE_THIS_BRIEF) else {
        return SentBrief {
            writer: String::new(),
            body: text.trim().to_string(),
        };
    };
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let body = text[at..].find("\n\n").map_or("", |end| &text[at + end..]);
    SentBrief {
        writer: text[line_start..at].trim().to_string(),
        body: body.trim().to_string(),
    }
}
