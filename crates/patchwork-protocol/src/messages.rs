//! Messages as clients see them, with their parts in the web client's kinds.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::Value;

/// Who wrote a message, and what an agent asks the person: the same on the wire as they are
/// saved.
pub use patchwork_domain::chats::{Question, QuestionOption, Role};

/// Forward-compatible wire serde for [`Role`]: reads unknown future roles as [`Role::Assistant`]
/// instead of failing `messages.list`.
mod wire_role {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::Role;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde(with) serialize functions receive &T"
    )]
    pub fn serialize<S: Serializer>(role: &Role, serializer: S) -> Result<S::Ok, S::Error> {
        role.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Role, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            "user" => Role::User,
            _ => Role::Assistant,
        })
    }
}

fn default_role() -> Role {
    Role::Assistant
}

/// Where a message is in its life.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageStatus {
    /// Waiting to be sent after the running turn.
    Queued,
    Streaming,
    Complete,
    Failed,
    /// Stopped by the person, or cut short by the app closing.
    Stopped,
    /// A status added by a newer build that this one does not know yet.
    #[default]
    #[serde(other)]
    Unknown,
}

/// A message, as the web client's `Message` type has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub chat_id: String,
    #[serde(default = "default_role", with = "wire_role")]
    pub role: Role,
    #[serde(default)]
    pub parts: Vec<Part>,
    #[serde(default)]
    pub status: MessageStatus,
    #[serde(default)]
    pub files: Vec<String>,
    /// The names of the files the person attached.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub ended_at: Option<u64>,
    #[serde(default)]
    pub usage: Option<Usage>,
    /// Cut short by the app closing; only written when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
    /// Tasks the reply started that still run past it, such as background commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub background: Vec<BackgroundTask>,
}

/// Parameters for `messages.page`: fetches a bounded chronological page of messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePageParams {
    pub chat_id: String,
    /// Return messages strictly older than this message id; when omitted, returns the newest page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_id: Option<String>,
    /// Maximum number of messages to return in this page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// Approximate byte budget for the page payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
}

/// Response for `messages.page`: one chronological slice plus older-history continuation cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    /// Messages in this page, oldest first.
    #[serde(default)]
    pub messages: Vec<Message>,
    /// True when older messages remain before the first message in `messages`.
    #[serde(default)]
    pub has_more: bool,
    /// Cursor to pass as `beforeId` to fetch the next older page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_before_id: Option<String>,
    /// True when this response is a partial slice rather than the full chat history.
    #[serde(default)]
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentParams {
    pub chat_id: String,
    pub message_id: String,
    #[serde(default)]
    pub index: usize,
    /// When set, resolves the image from the stored `ToolCard` of this tool call on `message_id`
    /// instead of `message.attachments[index]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    /// When set, requests a bounded thumbnail whose longest side does not exceed this pixel limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_dimension: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentData {
    pub name: String,
    pub media_type: String,
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// True when the returned bytes were downscaled into a bounded preview thumbnail.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub thumbnail: bool,
}

/// A task an agent left running past its reply.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackgroundTask {
    /// What the task does, as the agent described it.
    pub description: String,
    /// The latest one-line progress the agent reported.
    pub summary: Option<String>,
    /// When it started, in Unix epoch milliseconds.
    pub started_at: u64,
    /// Whether it waits on the person rather than runs.
    pub waiting: bool,
}

/// Tokens a reply used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// The size of the context the agent is working in.
    pub context: u64,
    /// How large that context may grow, when the agent reports it.
    pub window: Option<u64>,
}

/// A previewable image produced by a tool call (such as `send_user_file`, `image_gen`, or a
/// screenshot tool), fetched by the client via `(chatId, messageId, toolId)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolImage {
    /// File name including extension (for example `chart.png`), never a desktop path.
    pub name: String,
    /// Heading from the tool card, when present.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Optional caption or description from the tool card.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
}

/// One piece of a message, in the order the client shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text {
        text: String,
    },
    Reasoning {
        text: String,
    },
    Tool {
        id: String,
        name: String,
        summary: String,
        status: ToolStatus,
        output: String,
        image: Option<ToolImage>,
    },
    Approval {
        id: String,
        title: String,
        detail: String,
        questions: Vec<Question>,
        state: ApprovalState,
        /// The answers by question id.
        answers: BTreeMap<String, Vec<String>>,
        secret: bool,
    },
    /// The agent's checklist.
    Plan {
        steps: Vec<PlanStep>,
    },
    Error {
        text: String,
    },
    /// A part kind added by a newer Patchwork that this build does not know yet.
    Unknown {
        /// The unrecognized `kind` tag from the wire.
        kind: String,
    },
}

/// Wire helper for known [`Part`] variants when deserializing.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum KnownPart {
    Text {
        text: String,
    },
    Reasoning {
        text: String,
    },
    Tool {
        id: String,
        name: String,
        #[serde(default)]
        summary: String,
        #[serde(default)]
        status: ToolStatus,
        #[serde(default)]
        output: String,
        #[serde(default)]
        image: Option<ToolImage>,
    },
    Approval {
        id: String,
        title: String,
        #[serde(default)]
        detail: String,
        #[serde(default)]
        questions: Vec<Question>,
        #[serde(default)]
        state: ApprovalState,
        #[serde(default)]
        answers: BTreeMap<String, Vec<String>>,
        #[serde(default)]
        secret: bool,
    },
    Plan {
        #[serde(default)]
        steps: Vec<PlanStep>,
    },
    Error {
        text: String,
    },
}

/// Wire helper for serializing known [`Part`] variants with the `kind` tag.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum KnownPartRef<'a> {
    Text {
        text: &'a str,
    },
    Reasoning {
        text: &'a str,
    },
    Tool {
        id: &'a str,
        name: &'a str,
        summary: &'a str,
        status: ToolStatus,
        output: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        image: Option<&'a ToolImage>,
    },
    Approval {
        id: &'a str,
        title: &'a str,
        detail: &'a str,
        questions: &'a [Question],
        state: ApprovalState,
        answers: &'a BTreeMap<String, Vec<String>>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        secret: bool,
    },
    Plan {
        steps: &'a [PlanStep],
    },
    Error {
        text: &'a str,
    },
}

/// Wire helper for serializing [`Part::Unknown`].
#[derive(Serialize)]
struct UnknownPartRef<'a> {
    kind: &'a str,
}

impl Serialize for Part {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text { text } => KnownPartRef::Text { text }.serialize(serializer),
            Self::Reasoning { text } => KnownPartRef::Reasoning { text }.serialize(serializer),
            Self::Tool {
                id,
                name,
                summary,
                status,
                output,
                image,
            } => KnownPartRef::Tool {
                id,
                name,
                summary,
                status: *status,
                output,
                image: image.as_ref(),
            }
            .serialize(serializer),
            Self::Approval {
                id,
                title,
                detail,
                questions,
                state,
                answers,
                secret,
            } => KnownPartRef::Approval {
                id,
                title,
                detail,
                questions,
                state: *state,
                answers,
                secret: *secret,
            }
            .serialize(serializer),
            Self::Plan { steps } => KnownPartRef::Plan { steps }.serialize(serializer),
            Self::Error { text } => KnownPartRef::Error { text }.serialize(serializer),
            Self::Unknown { kind } => UnknownPartRef { kind }.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Part {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let kind = value
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| D::Error::missing_field("kind"))?;
        if !matches!(
            kind,
            "text" | "reasoning" | "tool" | "approval" | "plan" | "error"
        ) {
            return Ok(Self::Unknown {
                kind: kind.to_string(),
            });
        }
        let known: KnownPart = serde_json::from_value(value).map_err(D::Error::custom)?;
        Ok(match known {
            KnownPart::Text { text } => Self::Text { text },
            KnownPart::Reasoning { text } => Self::Reasoning { text },
            KnownPart::Tool {
                id,
                name,
                summary,
                status,
                output,
                image,
            } => Self::Tool {
                id,
                name,
                summary,
                status,
                output,
                image,
            },
            KnownPart::Approval {
                id,
                title,
                detail,
                questions,
                state,
                answers,
                secret,
            } => Self::Approval {
                id,
                title,
                detail,
                questions,
                state,
                answers,
                secret,
            },
            KnownPart::Plan { steps } => Self::Plan { steps },
            KnownPart::Error { text } => Self::Error { text },
        })
    }
}

/// Where a tool call is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolStatus {
    Running,
    Done,
    Failed,
    /// A status added by a newer build that this one does not know yet.
    #[default]
    #[serde(other)]
    Unknown,
}

/// What became of an approval.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalState {
    Pending,
    Allowed,
    Denied,
    Expired,
    /// A state added by a newer build that this one does not know yet.
    #[default]
    #[serde(other)]
    Unknown,
}

/// One step of an agent's checklist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub text: String,
    #[serde(default)]
    pub status: PlanStepStatus,
}

/// Where a checklist step is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanStepStatus {
    Pending,
    InProgress,
    Completed,
    /// A status added by a newer build that this one does not know yet.
    #[default]
    #[serde(other)]
    Unknown,
}
