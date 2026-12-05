//! Sessions found in another agent's files, and turning one into a chat.

// Rust guideline compliant 2026-10-09

/// `format!`s a line into the import log, `logging::IMPORT_LOG`.
macro_rules! ilog {
    ($($arg:tt)*) => {
        $crate::core::logging::IMPORT_LOG.write(
            $crate::core::settings::LogLevel::Info,
            "",
            &$crate::core::logging::Source::default(),
            $crate::core::logging::Data::Text(format!($($arg)*)),
        )
    };
}
pub(crate) use ilog;
use crate::core::chats::{ChatExt, MessageExt};
use std::sync::Arc;
use std::path::Path;

use super::{ImportSource, antigravity, claude, codex, opencode, t3};

use crate::core::provider::AgentKind;
use crate::core::chats::{Role, MessageStatus, AccessMode, Message, Chat, StepStatus};

/// The longest transcript sent to an agent as context. The newest messages are kept.
const MAX_CONTEXT_BYTES: usize = 200_000;
const MAX_LISTED_CALLS: usize = 30;
const MAX_CALL_SUMMARY_CHARS: usize = 200;

/// A conversation read from an agent CLI's session files.
#[derive(Debug, Clone)]
pub struct Session {
    /// The agent that runs the conversation: the one that resumes it, or for an imported
    /// transcript, the agent the next turn is sent to.
    pub agent: AgentKind,
    pub session_id: String,
    /// Read from another app's history. No agent can resume it, so the transcript is sent
    /// as context instead.
    pub imported: bool,
    /// Working directory the conversation ran in.
    pub cwd: String,
    pub title: Option<String>,
    /// Model the conversation last used, if the source records it.
    pub model: Option<String>,
    pub created_at: u64,
    pub messages: Vec<SessionMessage>,
    /// A helper run inside another conversation (Claude sub-agents, Codex guardian
    /// reviews). Counted, but never offered for import.
    pub subagent: bool,
}

#[derive(Debug, Clone)]
pub struct SessionMessage {
    pub role: Role,
    pub text: String,
    pub created_at: u64,
}

/// Every conversation `source` has saved on disk, in no particular order.
///
/// Unreadable files and conversations without a user message are skipped.
/// `default_agent` continues the imported transcripts, which no agent can resume.
pub fn sessions(source: ImportSource, default_agent: AgentKind) -> Vec<Session> {
    let all = match source {
        ImportSource::Claude => claude::sessions(),
        ImportSource::Codex => codex::sessions(),
        ImportSource::Antigravity => antigravity::sessions(),
        ImportSource::T3 => t3::sessions(),
        ImportSource::OpenCode => opencode::sessions(default_agent),
    };
    let read = all.len();
    let kept: Vec<_> = all
        .into_iter()
        .filter(|s| {
            let keep = s.messages.iter().any(|m| m.role == Role::User);
            if !keep {
                ilog!(
                    "{source:?}: skipped {} ({}): no user message",
                    s.session_id,
                    s.cwd
                );
            }
            keep
        })
        .collect();
    ilog!(
        "{source:?}: read {read} conversations, {} with a user message",
        kept.len()
    );
    kept
}

impl SessionMessage {
    fn new(role: Role, text: String, created_at: u64) -> Self {
        Self {
            role,
            text,
            created_at,
        }
    }
}

/// Appends assistant text to the previous assistant message, or starts a new one.
pub(super) fn push_merged(messages: &mut Vec<SessionMessage>, role: Role, text: &str, at: u64) {
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    match messages.last_mut() {
        Some(last) if role == Role::Assistant && last.role == Role::Assistant => {
            last.text.push_str("\n\n");
            last.text.push_str(&text);
        }
        _ => messages.push(SessionMessage::new(role, text, at)),
    }
}

/// A conversation becomes a chat rather than a project when its folder is gone
/// or is one of T3 Code's chat scratch folders (`~/.t3/scratch`).
#[must_use]
pub fn is_chat_folder(cwd: &Path) -> bool {
    !cwd.is_dir()
        || crate::core::system::files::paths::home_dir()
            .is_some_and(|home| cwd.starts_with(home.join(".t3/scratch")))
}

/// Converts an imported session into a stored chat.
#[must_use]
pub fn to_chat(session: Session, project_id: Option<String>) -> Chat {
    let title = session
        .title
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            session
                .messages
                .iter()
                .find(|m| m.role == Role::User)
                .map(|m| {
                    crate::core::chats::title_from(crate::core::chats::without_leading_attachments(
                        &m.text,
                        |_| false,
                    ))
                })
        })
        .unwrap_or_else(|| "Imported conversation".into());
    // An imported transcript has no agent session to resume; its first turn sends the transcript.
    let (session_id, imported_from) = if session.imported {
        (None, Some(session.session_id))
    } else {
        (Some(session.session_id), None)
    };
    Chat {
        project_id,
        model: session.model,
        session_id,
        imported_from,
        context_pending: session.imported,
        created_at: session.created_at,
        position: -(session.created_at as i64),
        messages: session
            .messages
            .into_iter()
            .map(|m| Message {
                created_at: m.created_at,
                ..Message::new(m.role, m.text, MessageStatus::Complete)
            })
            .map(Arc::new)
            .collect(),
        ..Chat::new(title, session.agent, AccessMode::default())
    }
}

/// The conversation as text for the first turn of an agent with no session of it.
///
/// The newest messages that fit in `MAX_CONTEXT_BYTES`, each labelled with who wrote it, and
/// each reply with the tools it called, the files it edited and how it ended.
#[must_use]
pub fn transcript(messages: &[Arc<Message>]) -> String {
    let blocks: Vec<String> = messages.iter().filter_map(|m| block(m)).collect();
    let mut kept = Vec::new();
    let mut size = 0;
    for block in blocks.iter().rev() {
        if size + block.len() > MAX_CONTEXT_BYTES {
            if kept.is_empty() {
                kept.push(format!(
                    "[earlier part cut]\n{}",
                    end_of(block, MAX_CONTEXT_BYTES)
                ));
            }
            break;
        }
        size += block.len();
        kept.push(block.clone());
    }
    let left_out = blocks.len() - kept.len();
    kept.reverse();
    let omitted = match left_out {
        0 => String::new(),
        1 => " The message before these is left out.".into(),
        count => format!(" The {count} messages before these are left out."),
    };
    format!(
        "Here is the conversation so far, from an earlier session. Continue it from where it stopped. \
         Tool calls are listed without their results, so check the project's current state before \
         relying on them.{omitted}\n\n{}\n\n---\n\n",
        kept.join("\n\n")
    )
}

fn end_of(text: &str, limit: usize) -> &str {
    let mut start = text.len().saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn block(message: &Message) -> Option<String> {
    if message.queued {
        return None;
    }
    let text = message.text.trim();
    if message.role == Role::User {
        return (!text.is_empty() && !crate::core::orchestration::is_goal_continuation(text))
            .then(|| format!("User:\n{text}"));
    }
    let mut lines = Vec::new();
    if !text.is_empty() {
        lines.push(text.to_string());
    }
    let calls: Vec<_> = message
        .tools
        .iter()
        .filter(|t| t.parent.is_none())
        .collect();
    if !calls.is_empty() {
        lines.push("Tools called:".into());
        for call in calls.iter().take(MAX_LISTED_CALLS) {
            let summary: String = call.summary.chars().take(MAX_CALL_SUMMARY_CHARS).collect();
            let failed = if call.status == StepStatus::Error {
                " (failed)"
            } else {
                ""
            };
            lines.push(format!("- {}: {summary}{failed}", call.name));
        }
        if calls.len() > MAX_LISTED_CALLS {
            lines.push(format!("- and {} more", calls.len() - MAX_LISTED_CALLS));
        }
    }
    if !message.files.is_empty() {
        lines.push(format!("Files edited: {}", message.files.join(", ")));
    }
    match message.status {
        MessageStatus::Interrupted => {
            lines.push("[This reply was cut off before it finished.]".into());
        }
        MessageStatus::Cancelled => lines.push("[The user stopped this reply.]".into()),
        MessageStatus::Error => lines.push(format!(
            "[This reply ended with an error: {}]",
            message.error.as_deref().unwrap_or("unknown")
        )),
        MessageStatus::Streaming | MessageStatus::Complete => {}
    }
    (!lines.is_empty()).then(|| format!("Assistant:\n{}", lines.join("\n")))
}

#[cfg(test)]
mod transcript_tests {
    use std::sync::Arc;

    use super::{MAX_CONTEXT_BYTES, transcript};
    use crate::core::chats::{Message, MessageStatus, Role, ToolCall};

    fn message(role: Role, text: &str) -> Message {
        let role = if role == Role::User {
            "user"
        } else {
            "assistant"
        };
        serde_json::from_value(serde_json::json!({
            "id": "m", "role": role, "text": text, "createdAt": 0, "status": "complete",
        }))
        .expect("a message")
    }

    fn call(name: &str, summary: &str, status: &str, parent: Option<&str>) -> ToolCall {
        serde_json::from_value(serde_json::json!({
            "id": name, "name": name, "summary": summary, "status": status, "parent": parent,
        }))
        .expect("a tool call")
    }

    fn told(messages: Vec<Message>) -> String {
        let messages: Vec<_> = messages.into_iter().map(Arc::new).collect();
        transcript(&messages)
    }

    #[test]
    fn reply_lists_its_tools_files_and_how_it_ended() {
        let mut reply = message(Role::Assistant, "Fixed the parser.");
        reply.tools = vec![
            call("Bash", "cargo test", "error", None),
            call("Read", "inner", "done", Some("agent")),
        ];
        reply.files = vec!["src/parse.rs".into()];
        reply.status = MessageStatus::Error;
        reply.error = Some("rate limited".into());
        let text = told(vec![message(Role::User, "fix it"), reply]);
        assert!(text.contains("User:\nfix it"));
        assert!(text.contains("- Bash: cargo test (failed)"));
        assert!(!text.contains("inner"));
        assert!(text.contains("Files edited: src/parse.rs"));
        assert!(text.contains("[This reply ended with an error: rate limited]"));
    }

    #[test]
    fn empty_queued_and_goal_upkeep_messages_are_left_out() {
        let mut queued = message(Role::User, "later");
        queued.queued = true;
        let carry_on = format!("{}ship it", crate::core::orchestration::goal::CONTINUE);
        let text = told(vec![
            message(Role::User, "start"),
            message(Role::Assistant, "  "),
            message(Role::User, &carry_on),
            queued,
        ]);
        assert!(text.contains("User:\nstart"));
        assert!(!text.contains("Assistant:"));
        assert!(!text.contains("ship it"));
        assert!(!text.contains("later"));
        assert!(!text.contains("left out"));
    }

    #[test]
    fn oversized_newest_message_keeps_its_end() {
        let long = format!("{}the end", "é".repeat(MAX_CONTEXT_BYTES));
        let text = told(vec![
            message(Role::User, "first"),
            message(Role::Assistant, &long),
        ]);
        assert!(text.contains("[earlier part cut]"));
        assert!(text.contains("the end"));
        assert!(!text.contains("User:\nfirst"));
        assert!(text.contains("The message before these is left out."));
        assert!(text.len() < MAX_CONTEXT_BYTES + 1_000);
    }
}
