//! Chats, their goals, and how much they may do unasked.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::provider::{AgentKind, ProviderSlashCommand};
use crate::backgrounds::ChatBackground;
use crate::chats::{Message, MessageStatus, Part, Role};

/// How much an agent may do without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AccessMode {
    /// Ask before commands and file changes.
    Supervised,
    /// Edits are approved; other actions ask.
    AutoAcceptEdits,
    /// The provider approves routine actions; others still ask.
    Auto,
    #[default]
    FullAccess,
}

impl AccessMode {
    /// Privilege ordering from most restricted (`Supervised`) to widest (`FullAccess`).
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Supervised => 0,
            Self::AutoAcceptEdits => 1,
            Self::Auto => 2,
            Self::FullAccess => 3,
        }
    }

    /// The name clients call the mode by, such as `autoAcceptEdits`.
    #[must_use]
    pub fn client_name(self) -> &'static str {
        match self {
            Self::Supervised => "supervised",
            Self::AutoAcceptEdits => "autoAcceptEdits",
            Self::Auto => "auto",
            Self::FullAccess => "fullAccess",
        }
    }

    /// The mode a client calls `name`, if any.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        [
            Self::Supervised,
            Self::AutoAcceptEdits,
            Self::Auto,
            Self::FullAccess,
        ]
        .into_iter()
        .find(|mode| mode.client_name() == name)
    }
}

/// Reads and writes an [`AccessMode`] by the names clients use, for a field of the protocol.
///
/// Used as `#[serde(with = "patchwork_domain::chats::client_access_mode")]`. Chats are saved by
/// the mode's own kebab-case name.
pub mod client_access_mode {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    use super::AccessMode;

    /// Writes `mode` by its client name.
    ///
    /// # Errors
    ///
    /// When the serializer fails to write a string.
    pub fn serialize<S: Serializer>(mode: &AccessMode, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(mode.client_name())
    }

    /// Reads a mode by its client name.
    ///
    /// # Errors
    ///
    /// When the value is not a string, or names no mode.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AccessMode, D::Error> {
        let name = String::deserialize(deserializer)?;
        AccessMode::named(&name)
            .ok_or_else(|| D::Error::custom(format!("unknown access mode `{name}`")))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about the chat, stored as its own column"
)]
pub struct Chat {
    pub id: String,
    /// None for a chat without a project; it runs in a private scratch folder.
    pub project_id: Option<String>,
    pub title: String,
    pub agent: AgentKind,
    pub model: Option<String>,
    #[serde(default)]
    pub access_mode: AccessMode,
    /// Reasoning effort passed to the agent, e.g. "high"; None leaves the CLI's default.
    #[serde(default)]
    pub effort: Option<String>,
    /// The context size at which this chat's agent compacts mid-task. None follows Settings →
    /// Tokens; 0 leaves it until the context is full.
    #[serde(default)]
    pub compact_window: Option<u64>,
    /// The chat's own background. None shows the one in Settings, as does any background while
    /// the plan lacks per-chat backgrounds.
    #[serde(default)]
    pub background: Option<ChatBackground>,
    /// Claude `session_id` / Codex `chat_id` used to resume the conversation.
    pub session_id: Option<String>,
    pub created_at: u64,
    /// Shared, so copying a chat copies no message: a history can be megabytes.
    pub messages: Vec<Arc<Message>>,
    /// The `/goal` the agent is working toward, as the agent last reported it.
    #[serde(default)]
    pub goal: Option<Goal>,
    /// Sidebar order, lower first. Kept by the store; the UI gets chats already sorted.
    #[serde(skip)]
    pub position: i64,
    /// The folder this task is in; None for the project's top level.
    #[serde(default)]
    pub folder_id: Option<String>,
    /// When the chat was archived; None while it is in the task list.
    #[serde(default)]
    pub archived_at: Option<u64>,
    /// Set on a subagent's chat: the chat and call that started it. Such a chat is
    /// read-only and not listed in the sidebar.
    #[serde(default)]
    pub parent: Option<ChatParent>,
    /// Provider-native commands discovered from the CLI's initialization frame.
    #[serde(default)]
    pub slash_commands: Vec<ProviderSlashCommand>,
    /// The OpenCode session this chat was imported from, so a re-import does not add it again.
    #[serde(default)]
    pub imported_from: Option<String>,
    /// An imported chat whose transcript the next turn sends as context, since no agent session
    /// holds it yet. Cleared once a turn has started.
    #[serde(default)]
    pub context_pending: bool,
    /// The primary custom agent the chat is in the role of (see `agents`).
    #[serde(default)]
    pub role: Option<String>,
    /// The role changed since the agent was last told of it, by hand rather than by summoning.
    #[serde(skip)]
    pub role_pending: bool,
    /// Listed under Favorites at the top of the sidebar, in place of its usual spot.
    #[serde(default)]
    pub favorite: bool,
    /// A task listed first in its project, above its folders. Chats without a project are never
    /// pinned.
    #[serde(default)]
    pub pinned: bool,
    /// A reply finished while another chat was open, and the chat has not been opened since.
    #[serde(default)]
    pub unread: bool,
    /// Where its model or thinking level changed once the conversation had started, oldest
    /// first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_changes: Vec<ModelChange>,
}

/// What a chat runs on: its agent, model and thinking level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub agent: AgentKind,
    /// None for the agent's default.
    #[serde(default)]
    pub model: Option<String>,
    /// None for the model's default.
    #[serde(default)]
    pub effort: Option<String>,
}

/// A move from one model or thinking level to another, partway through a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChange {
    /// Unix epoch milliseconds.
    pub at: u64,
    pub from: ModelChoice,
    pub to: ModelChoice,
}

/// Where a subagent's chat came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatParent {
    pub chat_id: String,
    pub tool_id: String,
}

/// Where a Claude chat's next turn picks its session up, in place of the session's newest
/// message: a reply kept by an undo, or the reply a fork branches from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumePoint {
    /// The cursor of the reply the session goes on from.
    pub at: String,
    /// Branches the session into a new one and leaves the original as it is, as a fork does.
    pub fork: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalStatus {
    Active,
    /// Paused by the user, or by a reply that failed or was stopped.
    Paused,
    /// Paused after replies in a row that did no work toward it.
    Stalled,
    Blocked,
    Complete,
}

/// A condition the agent keeps working toward until it is met (`/goal`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub objective: String,
    pub status: GoalStatus,
    /// Unix epoch milliseconds.
    pub started_at: u64,
    /// Replies that ended with the goal still unmet.
    pub checks: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_reason: Option<String>,
    /// Seconds spent pursuing the goal before it was last made active.
    pub time_used_seconds: Option<u64>,
    /// Unix epoch milliseconds when the goal was last made active; the start when unset.
    pub active_since: Option<u64>,
}

impl Goal {
    /// The goal with `status` at `now` (Unix epoch milliseconds). Its time stops when it stops
    /// being pursued, and runs again when it is taken up.
    #[must_use]
    pub fn with_status(self, status: GoalStatus, now: u64) -> Self {
        let was_active = self.status == GoalStatus::Active;
        let active = status == GoalStatus::Active;
        let (time_used_seconds, active_since) = match (was_active, active) {
            (true, false) => (Some(self.seconds_used(now)), None),
            (false, true) => (self.time_used_seconds, Some(now)),
            _ => (self.time_used_seconds, self.active_since),
        };
        Self {
            status,
            time_used_seconds,
            active_since,
            ..self
        }
    }

    /// Seconds spent pursuing the goal by `now` (Unix epoch milliseconds).
    #[must_use]
    pub fn seconds_used(&self, now: u64) -> u64 {
        let before = self.time_used_seconds.unwrap_or(0);
        if self.status == GoalStatus::Active {
            let since = self.active_since.unwrap_or(self.started_at);
            before + now.saturating_sub(since) / 1000
        } else {
            before
        }
    }
}

impl Chat {
    /// The chat with `messages` in place of its own, which are not copied on the way: a
    /// chat's history can be megabytes, and the list of every chat is made on each change.
    #[must_use]
    pub fn with_messages(&self, messages: Vec<Arc<Message>>) -> Chat {
        Chat {
            id: self.id.clone(),
            project_id: self.project_id.clone(),
            title: self.title.clone(),
            agent: self.agent,
            model: self.model.clone(),
            access_mode: self.access_mode,
            effort: self.effort.clone(),
            compact_window: self.compact_window,
            background: self.background.clone(),
            session_id: self.session_id.clone(),
            created_at: self.created_at,
            messages,
            goal: self.goal.clone(),
            position: self.position,
            folder_id: self.folder_id.clone(),
            archived_at: self.archived_at,
            parent: self.parent.clone(),
            slash_commands: self.slash_commands.clone(),
            imported_from: self.imported_from.clone(),
            context_pending: self.context_pending,
            role: self.role.clone(),
            role_pending: self.role_pending,
            favorite: self.favorite,
            pinned: self.pinned,
            unread: self.unread,
            model_changes: self.model_changes.clone(),
        }
    }

    /// Whether a list draws the chat as it draws `other`: they differ at most in what a reply
    /// still being written has said and done so far.
    ///
    /// Lists every field, so one added to a chat is not left out of what redraws it.
    #[must_use]
    pub fn lists_as(&self, other: &Self) -> bool {
        let Self {
            id,
            project_id,
            title,
            agent,
            model,
            access_mode,
            effort,
            compact_window,
            background,
            session_id,
            created_at,
            messages,
            goal,
            position,
            folder_id,
            archived_at,
            parent,
            slash_commands,
            imported_from,
            context_pending,
            role,
            role_pending,
            favorite,
            pinned,
            unread,
            model_changes,
        } = self;
        *id == other.id
            && *project_id == other.project_id
            && *title == other.title
            && *agent == other.agent
            && *model == other.model
            && *access_mode == other.access_mode
            && *effort == other.effort
            && *compact_window == other.compact_window
            && *background == other.background
            && *session_id == other.session_id
            && *created_at == other.created_at
            && *goal == other.goal
            && *position == other.position
            && *folder_id == other.folder_id
            && *archived_at == other.archived_at
            && *parent == other.parent
            && *slash_commands == other.slash_commands
            && *imported_from == other.imported_from
            && *context_pending == other.context_pending
            && *role == other.role
            && *role_pending == other.role_pending
            && *favorite == other.favorite
            && *pinned == other.pinned
            && *unread == other.unread
            && *model_changes == other.model_changes
            && messages.len() == other.messages.len()
            && messages
                .iter()
                .zip(&other.messages)
                .all(|(a, b)| Arc::ptr_eq(a, b) || a.lists_as(b))
    }

    /// Whether the chat holds what `other` does, its messages the very same ones.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        self.messages.len() == other.messages.len()
            && self
                .messages
                .iter()
                .zip(&other.messages)
                .all(|(a, b)| Arc::ptr_eq(a, b))
            && self.lists_as(other)
    }

    /// What the chat runs on now.
    #[must_use]
    pub fn choice(&self) -> ModelChoice {
        ModelChoice {
            agent: self.agent,
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }

    /// Notes that the chat moves to `to` at `at`, once it has a message sent.
    ///
    /// A change with no message sent since the one before joins it, and is forgotten when it
    /// comes back to where that one started.
    pub fn note_model_change(&mut self, to: ModelChoice, at: u64) {
        let last_sent_at = self
            .messages
            .iter()
            .filter(|m| !m.queued)
            .map(|m| m.created_at)
            .max();
        self.note_model_change_since(to, at, last_sent_at);
    }

    /// Notes a move to `to` at `at` from `last_sent_at` (the newest non-queued message's
    /// `created_at`), for metadata-only updates whose chat snapshot carries no messages.
    pub fn note_model_change_since(&mut self, to: ModelChoice, at: u64, last_sent_at: Option<u64>) {
        let from = self.choice();
        let sent = |after: u64| last_sent_at.is_some_and(|created_at| created_at > after);
        if from == to || !sent(0) {
            return;
        }
        let joins = self.model_changes.last().is_some_and(|last| !sent(last.at));
        match self.model_changes.last_mut() {
            Some(last) if joins => {
                last.to = to;
                if last.from == last.to {
                    self.model_changes.pop();
                }
            }
            _ => self.model_changes.push(ModelChange { at, from, to }),
        }
    }

    /// The reply the app's closing cut off, while it is the last thing sent in the chat: once
    /// anything follows it the conversation has moved on, and there is nothing to resume. A
    /// message still queued waits behind the reply, and a reply that said nothing moved nothing
    /// on, so neither counts.
    #[must_use]
    pub fn interrupted_reply(&self) -> Option<&Message> {
        self.last_said()
            .filter(|m| m.role == Role::Assistant && m.status == MessageStatus::Interrupted)
    }

    /// The last message sent in the chat that has anything in it: queued messages have not been
    /// sent, and a reply that said nothing, such as one the agent started by itself and ended at
    /// once, is passed over.
    fn last_said(&self) -> Option<&Message> {
        self.messages
            .iter()
            .map(Arc::as_ref)
            .rfind(|m| !m.queued && !m.said_nothing())
    }

    /// The reply whose turn can be carried on in the agent's session: the last thing sent in the
    /// chat, when it was cut off by the app's closing or ended with an error. A subagent's
    /// chat has none, since its turn belongs to the chat that started it.
    #[must_use]
    pub fn resumable_reply(&self) -> Option<&Message> {
        self.last_said()
            .filter(|_| self.parent.is_none())
            .filter(|m| m.role == Role::Assistant)
            .filter(|m| matches!(m.status, MessageStatus::Interrupted | MessageStatus::Error))
    }

    /// How large the context may grow, as the agent last reported it.
    #[must_use]
    pub fn context_window(&self) -> Option<u64> {
        self.messages
            .iter()
            .rev()
            .find_map(|m| m.usage.as_ref()?.context_window)
    }

    /// Current context size in tokens, reset after a completed `/compact`.
    #[must_use]
    pub fn current_context(&self) -> Option<u64> {
        context_after(&self.messages)
    }
}

/// The context size `messages` leave, read from their end, where the last of them to say is.
fn context_after(messages: &[Arc<Message>]) -> Option<u64> {
    let compacts =
        |m: &Message| m.role == Role::User && crate::provider::is_compact_command(&m.text);
    for (i, m) in messages.iter().enumerate().rev() {
        if m.queued || compacts(m) {
            continue;
        }
        let earlier = &messages[..i];
        let usage = m.usage.as_ref().filter(|u| u.context > 0);
        if m.role == Role::Assistant
            && m.status == MessageStatus::Complete
            && earlier
                .iter()
                .rfind(|m| !m.queued)
                .is_some_and(|m| compacts(m))
        {
            // A completed /compact clears the pre-compaction context. Keep the reply's
            // context only when it reflects post-compaction usage (such as an ACP
            // `usage_update`), not the pre-compaction input tokens read to summarize it.
            // Antigravity reports the size from before as `/compact` ends, and the
            // smaller one only on its next reply.
            return usage
                .filter(|u| u.input == 0 || u.context < u.input)
                .filter(|u| context_after(earlier).is_none_or(|before| u.context < before))
                .map(|u| u.context);
        }
        // A reply that never said how full the context is leaves it as it was, unless it finished
        // a mid-turn compaction, which resets it until the continuation reports the new size.
        if let Some(usage) = usage {
            return Some(usage.context);
        }
        if m.role == Role::Assistant
            && m.parts
                .iter()
                .any(|p| matches!(p, Part::Compaction { done: true, .. }))
        {
            return None;
        }
    }
    None
}

/// What filled the window when the app last closed, to open again at the next launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum LastPlace {
    /// The orchestrator page.
    Orchestrator,
    /// A chat, by its id.
    Chat(String),
}
