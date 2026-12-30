//! Chats as clients see them, and the params that pick or make one.

use serde::{Deserialize, Serialize};

/// What an agent may do without asking. The protocol writes it by the names clients use
/// (`autoAcceptEdits`), and falls back to [`AccessMode::default`] for names added by a newer
/// build.
pub use patchwork_domain::chats::{AccessMode, ChatStatus};
/// A chat a draft brings in by the `#name` written for it.
pub use patchwork_domain::handoff::ChatMention;

/// Forward-compatible wire serde for [`AccessMode`]: writes client names, and reads unknown
/// future mode names as [`AccessMode::default`] instead of failing the payload.
pub(crate) mod wire_access_mode {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::AccessMode;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde(with) serialize functions receive &T"
    )]
    pub fn serialize<S: Serializer>(mode: &AccessMode, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(mode.client_name())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AccessMode, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(AccessMode::named(&name).unwrap_or_default())
    }
}

/// Forward-compatible wire serde for [`ChatStatus`]: reads unknown future statuses as
/// [`ChatStatus::Idle`] instead of failing `chats.list`.
mod wire_chat_status {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::ChatStatus;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde(with) serialize functions receive &T"
    )]
    pub fn serialize<S: Serializer>(status: &ChatStatus, serializer: S) -> Result<S::Ok, S::Error> {
        status.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ChatStatus, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            "running" => ChatStatus::Running,
            "error" => ChatStatus::Error,
            _ => ChatStatus::Idle,
        })
    }
}

fn default_chat_status() -> ChatStatus {
    ChatStatus::Idle
}

/// A chat, as the web client's `Chat` type has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    pub title: String,
    /// The agent's id, such as `claude`.
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, with = "wire_access_mode")]
    pub access_mode: AccessMode,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default = "default_chat_status", with = "wire_chat_status")]
    pub status: ChatStatus,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub archived_at: Option<u64>,
    #[serde(default)]
    pub pinned: bool,
    /// Whether a `/goal` is being pursued, which the composer's moving border shows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub goal_running: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// What is written in the chat's composer and not yet sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// The chats [`Self::draft`] brings in, by the name written for each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draft_mentions: Vec<ChatMention>,
}

/// Params naming one chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatParams {
    pub chat_id: String,
}

/// The params of `chats.subscribe`: which chat's message body pushes this WebSocket wants, or
/// `None` to unsubscribe from message bodies while keeping list summaries and approvals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeChatParams {
    #[serde(default)]
    pub chat_id: Option<String>,
}

/// The params of `chats.archive`: which chat, and whether it goes to the archive or comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveParams {
    pub chat_id: String,
    pub archived: bool,
}

/// The params of `chats.update`: which chat, and what changes. A field left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChatParams {
    pub chat_id: String,
    /// The chat's new title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Whether the chat is pinned to the top of the lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// The agent's id the chat moves to, with [`Self::model`]; the agent only changes before
    /// the first turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The model, read with [`Self::agent`]; left out for the agent's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// The chat's thinking level; empty for the agent's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What is written in the chat's composer and not yet sent; empty to clear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// The chats [`Self::draft`] brings in; read only with it, and none when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_mentions: Option<Vec<ChatMention>>,
}

/// The params of `chats.create`; what is left out comes from the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NewChatParams {
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    /// The agent's id; the default agent when left out.
    pub agent: Option<String>,
    pub model: Option<String>,
    /// An [`AccessMode`] name, read with [`AccessMode::named`] so a wrong one is named back.
    pub access_mode: Option<String>,
    pub effort: Option<String>,
}

/// A chat's handoff brief, as `chats.handoff` answers it: what a model wrote of the chat for
/// another chat to carry on from, sent in place of its transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Handoff {
    /// The Markdown header that names the chat and how to read it in full.
    pub header: String,
    /// What the model wrote, in Markdown.
    pub body: String,
    /// The model that wrote it, such as `Claude Haiku`.
    pub writer: String,
}

impl Handoff {
    /// The brief as it is sent: the header, then `body`.
    #[must_use]
    pub fn text(&self, body: &str) -> String {
        patchwork_domain::handoff::join(&self.header, body)
    }
}
