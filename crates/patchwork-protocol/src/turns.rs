//! Driving a chat's turn: sending to it and answering what it asks.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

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

#[cfg(test)]
mod tests {
    use super::SendParams;

    #[test]
    fn a_send_without_queue_steers_and_says_nothing_of_it() {
        let params: SendParams = serde_json::from_str(r#"{"chatId":"c","text":"hi"}"#).unwrap();
        assert!(!params.queue);
        assert!(!serde_json::to_string(&params).unwrap().contains("queue"));
        let queued = SendParams {
            queue: true,
            ..params
        };
        assert!(
            serde_json::to_string(&queued)
                .unwrap()
                .contains(r#""queue":true"#)
        );
    }
}
