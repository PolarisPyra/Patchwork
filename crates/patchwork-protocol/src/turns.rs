//! Driving a chat's turn: sending to it and answering what it asks.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::messages::Question;

/// The params of `turn.send`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendParams {
    pub chat_id: String,
    pub text: String,
    /// Files sent with the text, such as photos picked on a phone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uploads: Vec<Upload>,
    /// While a turn runs, waits for it to end instead of steering it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue: bool,
    /// The sender's own id for this message, at most 64 characters. A send with an id already
    /// answered gets that answer again and posts nothing, so one tried again after a dropped
    /// connection is not posted twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
}

/// The params of `turn.steer` and `turn.unqueue`: a message waiting behind a chat's turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedParams {
    pub chat_id: String,
    pub message_id: String,
}

/// A file sent with a message from a device that the Patchwork can't read the disk of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    /// The file's name, such as `photo.jpg`; any folders in it are dropped.
    pub name: String,
    /// What the file holds, as base64.
    pub data: String,
}

/// The answer to `turn.send`: the message made, and how it went in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub message_id: String,
    /// It went into the running turn.
    #[serde(default)]
    pub steered: bool,
    /// It waits for the running turn to end.
    #[serde(default)]
    pub queued: bool,
}

/// The params of `approval.answer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    pub chat_id: String,
    pub approval_id: String,
    /// Allows it; left out or null denies.
    #[serde(default)]
    pub allow: Option<bool>,
    /// Answers to its questions, by question id.
    #[serde(default)]
    pub answers: Option<BTreeMap<String, Vec<String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApprovalItem {
    pub chat_id: String,
    pub message_id: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_chat_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApprovals {
    pub version: u64,
    #[serde(default)]
    pub items: Vec<PendingApprovalItem>,
}
