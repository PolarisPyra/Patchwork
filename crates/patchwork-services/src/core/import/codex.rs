//! Codex rollout files: `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl`.
//! Archived sessions live elsewhere and are not imported.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use super::sessions::{ScanMode, user_marker};
use super::{LenientStringSeed, Session, SessionMessage, ilog, lenient_string, push_merged};
use crate::core::chats::Role;
use crate::core::provider;
use crate::core::provider::AgentKind;
use crate::core::system::time::parse_rfc3339_ms;

pub(super) fn sessions(mode: &ScanMode<'_>) -> Vec<Session> {
    let Some(home) = provider::codex::home() else {
        ilog!("Codex: no home folder");
        return vec![];
    };
    let titles = if mode.is_count_only() {
        HashMap::new()
    } else {
        chat_names(&home.join("session_index.jsonl"))
    };
    let dir = home.join("sessions");
    let files = provider::codex::rollout_files(&dir);
    ilog!(
        "Codex: reading {} (exists: {}), {} rollout files",
        dir.display(),
        dir.is_dir(),
        files.len()
    );
    files
        .into_iter()
        .filter_map(|(_, path)| {
            let file = File::open(&path)
                .map_err(|e| ilog!("Codex: couldn't read {}: {e}", path.display()))
                .ok()?;
            match parse_with_mode(BufReader::new(file), mode) {
                ParseOutcome::Session(mut session) => {
                    if !mode.is_count_only() {
                        session.title = titles.get(&session.session_id).cloned();
                    }
                    Some(session)
                }
                ParseOutcome::Filtered => None,
                ParseOutcome::Incomplete => {
                    ilog!(
                        "Codex: skipped {}: no session_meta with an id and folder",
                        path.display()
                    );
                    None
                }
            }
        })
        .collect()
}

enum ParseOutcome {
    Session(Session),
    Filtered,
    Incomplete,
}

#[derive(Deserialize)]
struct SessionIndexEntry {
    #[serde(default, deserialize_with = "lenient_string")]
    id: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    thread_name: Option<String>,
}

/// Chat names Codex generated, from `session_index.jsonl` (later lines win).
fn chat_names(path: &Path) -> HashMap<String, String> {
    let Ok(file) = File::open(path) else {
        return HashMap::new();
    };
    let mut reader = BufReader::new(file);
    let mut names = HashMap::new();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if let Ok(entry) = serde_json::from_str::<SessionIndexEntry>(&line)
            && let (Some(id), Some(name)) = (entry.id, entry.thread_name)
        {
            names.insert(id, name);
        }
    }
    names
}

enum CodexBlock {
    User(String),
    Agent(String),
    Other,
}

impl<'de> Deserialize<'de> for CodexBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BlockVisitor;

        impl<'de> Visitor<'de> for BlockVisitor {
            type Value = CodexBlock;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("any JSON value")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut kind: Option<String> = None;
                let mut text: Option<String> = None;
                while let Some(key) = map.next_key::<&str>()? {
                    match key {
                        "type" => kind = map.next_value_seed(LenientStringSeed)?,
                        "text" => text = map.next_value_seed(LenientStringSeed)?,
                        _ => {
                            let _: IgnoredAny = map.next_value()?;
                        }
                    }
                }
                Ok(match (kind.as_deref(), text) {
                    (Some("text"), Some(t)) => CodexBlock::User(t),
                    (Some("Text"), Some(t)) => CodexBlock::Agent(t),
                    _ => CodexBlock::Other,
                })
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(CodexBlock::Other)
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(CodexBlock::Other)
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(CodexBlock::Other)
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(CodexBlock::Other)
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(CodexBlock::Other)
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexBlock::Other)
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexBlock::Other)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(CodexBlock::Other)
            }
        }

        deserializer.deserialize_any(BlockVisitor)
    }
}

#[derive(Default)]
struct CodexContent {
    user_parts: Vec<String>,
    agent_parts: Vec<String>,
}

impl<'de> Deserialize<'de> for CodexContent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ContentVisitor;

        impl<'de> Visitor<'de> for ContentVisitor {
            type Value = CodexContent;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("content block array or any JSON value")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = CodexContent::default();
                while let Some(block) = seq.next_element::<CodexBlock>()? {
                    match block {
                        CodexBlock::User(t) => out.user_parts.push(t),
                        CodexBlock::Agent(t) => out.agent_parts.push(t),
                        CodexBlock::Other => {}
                    }
                }
                Ok(out)
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(CodexContent::default())
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(CodexContent::default())
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(CodexContent::default())
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(CodexContent::default())
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(CodexContent::default())
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexContent::default())
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexContent::default())
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(CodexContent::default())
            }
        }

        deserializer.deserialize_any(ContentVisitor)
    }
}

#[derive(Default)]
struct CodexItem {
    kind: Option<String>,
    content: CodexContent,
}

impl<'de> Deserialize<'de> for CodexItem {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ItemVisitor;

        impl<'de> Visitor<'de> for ItemVisitor {
            type Value = CodexItem;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("item object or any JSON value")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut item = CodexItem::default();
                while let Some(key) = map.next_key::<&str>()? {
                    match key {
                        "type" => item.kind = map.next_value_seed(LenientStringSeed)?,
                        "content" => item.content = map.next_value()?,
                        _ => {
                            let _: IgnoredAny = map.next_value()?;
                        }
                    }
                }
                Ok(item)
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(CodexItem::default())
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(CodexItem::default())
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(CodexItem::default())
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(CodexItem::default())
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(CodexItem::default())
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexItem::default())
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexItem::default())
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(CodexItem::default())
            }
        }

        deserializer.deserialize_any(ItemVisitor)
    }
}

#[derive(Default)]
struct CodexPayload {
    kind: Option<String>,
    message: Option<String>,
    item: CodexItem,
}

impl<'de> Deserialize<'de> for CodexPayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PayloadVisitor;

        impl<'de> Visitor<'de> for PayloadVisitor {
            type Value = CodexPayload;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("payload object or any JSON value")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut payload = CodexPayload::default();
                while let Some(key) = map.next_key::<&str>()? {
                    match key {
                        "type" => payload.kind = map.next_value_seed(LenientStringSeed)?,
                        "message" => payload.message = map.next_value_seed(LenientStringSeed)?,
                        "item" => payload.item = map.next_value()?,
                        _ => {
                            let _: IgnoredAny = map.next_value()?;
                        }
                    }
                }
                Ok(payload)
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(CodexPayload::default())
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(CodexPayload::default())
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(CodexPayload::default())
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(CodexPayload::default())
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(CodexPayload::default())
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexPayload::default())
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(CodexPayload::default())
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(CodexPayload::default())
            }
        }

        deserializer.deserialize_any(PayloadVisitor)
    }
}

#[derive(Deserialize)]
struct CodexEvent {
    #[serde(default, rename = "type", deserialize_with = "lenient_string")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    timestamp: Option<String>,
    #[serde(default)]
    payload: CodexPayload,
}

/// Parses one rollout file, line by line. Subagent sessions (e.g. guardian reviews) are flagged.
pub(super) fn parse(reader: impl BufRead) -> Option<Session> {
    match parse_with_mode(reader, &ScanMode::Full) {
        ParseOutcome::Session(session) => Some(session),
        ParseOutcome::Filtered | ParseOutcome::Incomplete => None,
    }
}

fn parse_with_mode(mut reader: impl BufRead, mode: &ScanMode<'_>) -> ParseOutcome {
    let mut line = String::new();
    let meta = loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return ParseOutcome::Incomplete,
            Ok(_) => {}
        }
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            if v["type"] == "session_meta" {
                break v;
            }
            return ParseOutcome::Incomplete;
        }
    };
    let payload = &meta["payload"];
    let user_chat = payload["thread_source"]
        .as_str()
        .is_none_or(|s| s == "user");
    let subagent = !user_chat || payload["source"].is_object();
    let (Some(session_id), Some(cwd)) = (
        payload["id"].as_str().map(String::from),
        payload["cwd"].as_str().map(String::from),
    ) else {
        return ParseOutcome::Incomplete;
    };
    if mode.skip_session(subagent, AgentKind::Codex, &session_id, &cwd, false) {
        return ParseOutcome::Filtered;
    }
    let created_at = payload["timestamp"]
        .as_str()
        .and_then(parse_rfc3339_ms)
        .unwrap_or(0);

    // Newer CLIs record whole items; older ones record user_message / agent_message events.
    let count_only = mode.is_count_only();
    let (mut items, mut legacy) = (Vec::new(), Vec::new());
    let (mut has_item_user, mut has_item_any, mut has_legacy_user) = (false, false, false);
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // Most lines are large tool output or non-chat events; only chat event lines are parsed.
        if !line.contains("\"event_msg\"") {
            continue;
        }
        let is_item = line.contains("\"item_completed\"")
            && (line.contains("\"UserMessage\"") || line.contains("\"AgentMessage\""));
        let is_legacy = if count_only {
            !has_item_any && !has_legacy_user && line.contains("\"user_message\"")
        } else {
            line.contains("\"user_message\"") || line.contains("\"agent_message\"")
        };
        if !is_item && !is_legacy {
            continue;
        }
        let Ok(event) = serde_json::from_str::<CodexEvent>(&line) else {
            continue;
        };
        if event.kind.as_deref() != Some("event_msg") {
            continue;
        }
        if count_only {
            match event.payload.kind.as_deref() {
                Some("item_completed") => match event.payload.item.kind.as_deref() {
                    Some("UserMessage") => {
                        if event
                            .payload
                            .item
                            .content
                            .user_parts
                            .iter()
                            .any(|t| !t.trim().is_empty())
                        {
                            has_item_user = true;
                            break;
                        }
                    }
                    Some("AgentMessage")
                        if !has_item_any
                            && event
                                .payload
                                .item
                                .content
                                .agent_parts
                                .iter()
                                .any(|t| !t.trim().is_empty()) =>
                    {
                        has_item_any = true;
                    }
                    _ => {}
                },
                Some("user_message")
                    if !has_item_any
                        && event
                            .payload
                            .message
                            .as_deref()
                            .is_some_and(|t| !t.trim().is_empty()) =>
                {
                    has_legacy_user = true;
                }
                _ => {}
            }
            continue;
        }
        let at = event
            .timestamp
            .as_deref()
            .and_then(parse_rfc3339_ms)
            .unwrap_or(created_at);
        match event.payload.kind.as_deref() {
            Some("item_completed") => match event.payload.item.kind.as_deref() {
                Some("UserMessage") => push_merged(
                    &mut items,
                    Role::User,
                    &event.payload.item.content.user_parts.join("\n"),
                    at,
                ),
                Some("AgentMessage") => push_merged(
                    &mut items,
                    Role::Assistant,
                    &event.payload.item.content.agent_parts.join("\n"),
                    at,
                ),
                _ => {}
            },
            Some("user_message") => {
                let text = event.payload.message.as_deref().unwrap_or_default();
                push_merged(&mut legacy, Role::User, text, at);
            }
            Some("agent_message") => {
                let text = event.payload.message.as_deref().unwrap_or_default();
                push_merged(&mut legacy, Role::Assistant, text, at);
            }
            _ => {}
        }
    }
    let messages: Vec<SessionMessage> = if count_only {
        let has_user = if has_item_any || has_item_user {
            has_item_user
        } else {
            has_legacy_user
        };
        if has_user { user_marker() } else { Vec::new() }
    } else if items.is_empty() {
        legacy
    } else {
        items
    };
    ParseOutcome::Session(Session {
        agent: AgentKind::Codex,
        session_id,
        imported: false,
        cwd,
        title: None,
        model: None,
        created_at,
        messages,
        subagent,
    })
}
