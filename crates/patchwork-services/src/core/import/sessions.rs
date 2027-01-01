//! Sessions found in another agent's files, and turning one into a chat.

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
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use super::{ImportSource, antigravity, claude, codex, grok, opencode, t3};

use crate::core::chats::{AccessMode, Chat, Message, MessageStatus, Role};
use crate::core::provider::AgentKind;

/// Sessions already stored in Patchwork, indexed for O(1) lookups without per-check allocations.
pub(super) struct KnownSessions {
    by_agent: HashMap<AgentKind, HashSet<String>>,
    imported: HashSet<String>,
}

impl KnownSessions {
    pub(super) fn from_store(known: Vec<(AgentKind, String)>, imported: Vec<String>) -> Self {
        let mut by_agent: HashMap<AgentKind, HashSet<String>> = HashMap::new();
        for (agent, id) in known {
            by_agent.entry(agent).or_default().insert(id);
        }
        Self {
            by_agent,
            imported: imported.into_iter().collect(),
        }
    }

    pub(super) fn contains(&self, agent: AgentKind, session_id: &str, imported: bool) -> bool {
        if imported {
            self.imported.contains(session_id)
        } else {
            self.by_agent
                .get(&agent)
                .is_some_and(|ids| ids.contains(session_id))
        }
    }

    pub(super) fn insert(&mut self, agent: AgentKind, session_id: String, imported: bool) -> bool {
        if imported {
            self.imported.insert(session_id)
        } else {
            self.by_agent.entry(agent).or_default().insert(session_id)
        }
    }
}

/// How much of each external session to read during a scan.
pub(super) enum ScanMode<'a> {
    /// Read every session in full.
    Full,
    /// Only confirm each session has an id, folder, and at least one non-empty user message so
    /// `scan_imports` can compute `found`, `new`, and `subagents`. Non-subagent sessions under
    /// `chats_dir` can be skipped immediately.
    CountOnly { chats_dir: &'a Path },
    /// Read full histories only for non-subagent sessions outside `chats_dir` that are not yet
    /// in `known`.
    NewOnly {
        chats_dir: &'a Path,
        known: &'a KnownSessions,
    },
}

impl ScanMode<'_> {
    pub(super) fn is_count_only(&self) -> bool {
        matches!(self, Self::CountOnly { .. })
    }

    pub(super) fn skips_subagents(&self) -> bool {
        matches!(self, Self::NewOnly { .. })
    }

    /// Whether a non-subagent session running in `cwd` is Patchwork's own chat folder.
    /// Subagents are never skipped here in `CountOnly`, because `scan_imports` counts valid
    /// subagents before filtering `chats_dir`.
    pub(super) fn is_own_chat(&self, subagent: bool, cwd: &str) -> bool {
        if subagent {
            return false;
        }
        match self {
            Self::Full => false,
            Self::CountOnly { chats_dir } | Self::NewOnly { chats_dir, .. } => {
                Path::new(cwd).starts_with(chats_dir)
            }
        }
    }

    pub(super) fn is_already_known(
        &self,
        agent: AgentKind,
        session_id: &str,
        imported: bool,
    ) -> bool {
        match self {
            Self::NewOnly { known, .. } => known.contains(agent, session_id, imported),
            Self::Full | Self::CountOnly { .. } => false,
        }
    }

    /// Whether a session whose `(subagent, agent, session_id, cwd, imported)` are known can be
    /// skipped before reading or parsing its message history.
    pub(super) fn skip_session(
        &self,
        subagent: bool,
        agent: AgentKind,
        session_id: &str,
        cwd: &str,
        imported: bool,
    ) -> bool {
        (subagent && self.skips_subagents())
            || self.is_own_chat(subagent, cwd)
            || self.is_already_known(agent, session_id, imported)
    }
}

/// Placeholder user message returned by `CountOnly` scans once a valid user prompt is confirmed.
pub(super) fn user_marker() -> Vec<SessionMessage> {
    vec![SessionMessage {
        role: Role::User,
        text: String::new(),
        created_at: 0,
    }]
}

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
#[must_use]
pub fn sessions(source: ImportSource, default_agent: AgentKind) -> Vec<Session> {
    sessions_with_mode(source, default_agent, &ScanMode::Full)
}

/// Like [`sessions`], but honors `mode` to short-circuit `CountOnly` scans and skip subagents,
/// Patchwork chats, and already-known sessions before reading full histories in `NewOnly` mode.
pub(super) fn sessions_with_mode(
    source: ImportSource,
    default_agent: AgentKind,
    mode: &ScanMode<'_>,
) -> Vec<Session> {
    let all = match source {
        ImportSource::Claude => claude::sessions(mode),
        ImportSource::Codex => codex::sessions(mode),
        ImportSource::Antigravity => antigravity::sessions(mode),
        ImportSource::Grok => grok::sessions(mode),
        ImportSource::T3 => t3::sessions(mode),
        ImportSource::OpenCode => opencode::sessions(default_agent, mode),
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
