//! Claude Code transcripts: `~/.claude/projects/<escaped cwd>/<session id>.jsonl`.

use std::fs::File;
use std::io::{BufRead, BufReader};

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use super::{
    LenientStringSeed, Session, SessionMessage, ilog, lenient_bool, lenient_string, push_merged,
};
use crate::core::chats::Role;
use crate::core::provider;
use crate::core::provider::AgentKind;
use crate::core::system::time::parse_rfc3339_ms;

pub fn sessions() -> Vec<Session> {
    let Some(projects) = provider::claude::home().map(|h| h.join("projects")) else {
        ilog!("Claude: no home folder");
        return vec![];
    };
    ilog!(
        "Claude: reading {} (exists: {})",
        projects.display(),
        projects.is_dir()
    );
    let dirs = std::fs::read_dir(projects).into_iter().flatten().flatten();
    // Conversations are `<project>/<session>.jsonl`; sub-agent runs are
    // `<project>/<session>/subagents/*.jsonl`.
    let files = dirs.flat_map(|d| {
        let entries = std::fs::read_dir(d.path()).into_iter().flatten().flatten();
        entries.flat_map(|e| {
            let p = e.path();
            let subagents = p.join("subagents");
            let mut paths = vec![p];
            if subagents.is_dir() {
                paths.extend(
                    std::fs::read_dir(subagents)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|f| f.path()),
                );
            }
            paths
        })
    });
    files
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|p| {
            // Every line of a sub-agent run is a sidechain.
            let subagent = p.parent().is_some_and(|d| d.ends_with("subagents"));
            let file = File::open(&p)
                .map_err(|e| ilog!("Claude: couldn't read {}: {e}", p.display()))
                .ok()?;
            let session = match parse(BufReader::new(file), subagent) {
                Ok(Some(mut session)) => {
                    session.subagent = subagent;
                    session
                }
                Ok(None) => {
                    ilog!("Claude: skipped {}: no session id or folder", p.display());
                    return None;
                }
                Err(e) => {
                    ilog!("Claude: couldn't read {}: {e}", p.display());
                    return None;
                }
            };
            Some(session)
        })
        .collect()
}

#[derive(Default)]
enum ClaudeContent {
    #[default]
    None,
    Text(String),
    Blocks(Vec<String>),
}

impl<'de> Deserialize<'de> for ClaudeContent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ContentVisitor;

        impl<'de> Visitor<'de> for ContentVisitor {
            type Value = ClaudeContent;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("string, content block array, or any other JSON value")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(ClaudeContent::Text(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(ClaudeContent::Text(v))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut texts = Vec::new();
                while let Some(block) = seq.next_element::<TextBlock>()? {
                    if let Some(text) = block.0 {
                        texts.push(text);
                    }
                }
                Ok(ClaudeContent::Blocks(texts))
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(ClaudeContent::None)
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(ClaudeContent::None)
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(ClaudeContent::None)
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(ClaudeContent::None)
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(ClaudeContent::None)
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(ClaudeContent::None)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(ClaudeContent::None)
            }
        }

        deserializer.deserialize_any(ContentVisitor)
    }
}

/// Extracts `text` from a `{"type": "text", "text": "..."}` block, skipping every other block
/// kind and malformed non-object element without allocating.
struct TextBlock(Option<String>);

impl<'de> Deserialize<'de> for TextBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BlockVisitor;

        impl<'de> Visitor<'de> for BlockVisitor {
            type Value = TextBlock;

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
                let out = (kind.as_deref() == Some("text")).then_some(text).flatten();
                Ok(TextBlock(out))
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(TextBlock(None))
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(TextBlock(None))
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(TextBlock(None))
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(TextBlock(None))
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(TextBlock(None))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(TextBlock(None))
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(TextBlock(None))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(TextBlock(None))
            }
        }

        deserializer.deserialize_any(BlockVisitor)
    }
}

#[derive(Default)]
struct ClaudeMessage {
    content: ClaudeContent,
}

impl<'de> Deserialize<'de> for ClaudeMessage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MessageVisitor;

        impl<'de> Visitor<'de> for MessageVisitor {
            type Value = ClaudeMessage;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("message object or any JSON value")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut content = ClaudeContent::None;
                while let Some(key) = map.next_key::<&str>()? {
                    if key == "content" {
                        content = map.next_value()?;
                    } else {
                        let _: IgnoredAny = map.next_value()?;
                    }
                }
                Ok(ClaudeMessage { content })
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(ClaudeMessage::default())
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(ClaudeMessage::default())
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(ClaudeMessage::default())
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(ClaudeMessage::default())
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(ClaudeMessage::default())
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(ClaudeMessage::default())
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(ClaudeMessage::default())
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(ClaudeMessage::default())
            }
        }

        deserializer.deserialize_any(MessageVisitor)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeEntry {
    #[serde(default, rename = "type", deserialize_with = "lenient_string")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    custom_title: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    ai_title: Option<String>,
    #[serde(default, deserialize_with = "lenient_bool")]
    is_sidechain: bool,
    #[serde(default, deserialize_with = "lenient_bool")]
    is_meta: bool,
    #[serde(default, deserialize_with = "lenient_string")]
    timestamp: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    session_id: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    cwd: Option<String>,
    #[serde(default)]
    message: ClaudeMessage,
}

/// The prompt a user typed, or None for tool results and CLI bookkeeping
/// (slash commands, local command output).
fn user_text(content: &ClaudeContent) -> Option<String> {
    let text = match content {
        ClaudeContent::Text(s) => s.clone(),
        ClaudeContent::Blocks(blocks) => blocks.join("\n"),
        ClaudeContent::None => return None,
    };
    let bookkeeping = ["<command-", "<local-command-", "Caveat: The messages below"];
    (!text.trim().is_empty() && !bookkeeping.iter().any(|p| text.starts_with(p))).then_some(text)
}

fn assistant_text(content: &ClaudeContent) -> String {
    match content {
        ClaudeContent::Blocks(blocks) => blocks.join("\n\n"),
        ClaudeContent::None | ClaudeContent::Text(_) => String::new(),
    }
}

/// Parses one transcript, streaming line by line. Subagent (sidechain) and meta entries are
/// skipped.
pub(super) fn parse(mut reader: impl BufRead, sidechain: bool) -> std::io::Result<Option<Session>> {
    let (mut session_id, mut cwd, mut created_at) = (None, None, None);
    let (mut custom_title, mut ai_title) = (None, None);
    let mut messages: Vec<SessionMessage> = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if !line.contains("\"user\"")
            && !line.contains("\"assistant\"")
            && !line.contains("\"custom-title\"")
            && !line.contains("\"ai-title\"")
        {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<ClaudeEntry>(&line) else {
            continue;
        };
        match entry.kind.as_deref() {
            Some("custom-title") => custom_title = entry.custom_title,
            Some("ai-title") => ai_title = entry.ai_title,
            Some(kind @ ("user" | "assistant")) => {
                if (entry.is_sidechain && !sidechain) || entry.is_meta {
                    continue;
                }
                let at = entry
                    .timestamp
                    .as_deref()
                    .and_then(parse_rfc3339_ms)
                    .unwrap_or(0);
                session_id = session_id.or(entry.session_id);
                cwd = cwd.or(entry.cwd);
                created_at = created_at.or(Some(at));
                if kind == "user" {
                    if let Some(text) = user_text(&entry.message.content) {
                        push_merged(&mut messages, Role::User, &text, at);
                    }
                } else {
                    push_merged(
                        &mut messages,
                        Role::Assistant,
                        &assistant_text(&entry.message.content),
                        at,
                    );
                }
            }
            _ => {}
        }
    }
    let (Some(session_id), Some(cwd)) = (session_id, cwd) else {
        return Ok(None);
    };
    Ok(Some(Session {
        agent: AgentKind::Claude,
        session_id,
        imported: false,
        cwd,
        title: custom_title.or(ai_title),
        model: None,
        created_at: created_at.unwrap_or(0),
        messages,
        subagent: false,
    }))
}
