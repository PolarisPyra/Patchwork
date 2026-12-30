//! Gemini CLI chats: `~/.gemini/tmp/<project>/chats/session-*.jsonl` (older
//! versions wrote one `.json` document). `~/.gemini/projects.json` maps each
//! project directory to its folder name under `tmp/`. agy's own conversations
//! are read by `agy` and imported along with these.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use super::sessions::{ScanMode, user_marker};
use super::{LenientStringSeed, Session, SessionMessage, agy, ilog, lenient_string, push_merged};
use crate::core::chats::Role;
use crate::core::provider;
use crate::core::provider::AgentKind;
use crate::core::system::time::parse_rfc3339_ms;

/// agy's own conversations, then the chats the Gemini CLI saved before it.
pub(super) fn sessions(mode: &ScanMode<'_>) -> Vec<Session> {
    let mut out = agy::sessions(mode);
    out.extend(gemini_cli_sessions(mode));
    out
}

enum ParseOutcome {
    Session(Session),
    Filtered,
    Incomplete,
}

fn gemini_cli_sessions(mode: &ScanMode<'_>) -> Vec<Session> {
    let Some(home) = provider::antigravity::home() else {
        ilog!("Antigravity: no home folder");
        return vec![];
    };
    let roots = project_roots(&home);
    let tmp = home.join("tmp");
    ilog!(
        "Antigravity: reading {} (exists: {}), {} projects in projects.json",
        tmp.display(),
        tmp.is_dir(),
        roots.len()
    );
    let dirs = std::fs::read_dir(tmp).into_iter().flatten().flatten();
    let mut out = Vec::new();
    for dir in dirs {
        let name = dir.file_name().to_string_lossy().into_owned();
        let Some(cwd) = roots
            .get(&name)
            .cloned()
            .or_else(|| marker_root(&dir.path()))
        else {
            ilog!("Antigravity: skipped folder {name}: no project folder recorded for it");
            continue;
        };
        if mode.is_own_chat(false, &cwd) {
            continue;
        }
        let chats = std::fs::read_dir(dir.path().join("chats"))
            .into_iter()
            .flatten()
            .flatten();
        for chat in chats.map(|c| c.path()).filter(|p| p.is_file()) {
            let parsed = if chat.extension().is_some_and(|e| e == "json") {
                let text = match std::fs::read_to_string(&chat) {
                    Ok(text) => text,
                    Err(e) => {
                        ilog!("Antigravity: couldn't read {}: {e}", chat.display());
                        continue;
                    }
                };
                match serde_json::from_str(&text) {
                    Ok(v) => parse_document(&v, &cwd, mode),
                    Err(_) => ParseOutcome::Incomplete,
                }
            } else {
                let file = match File::open(&chat) {
                    Ok(file) => file,
                    Err(e) => {
                        ilog!("Antigravity: couldn't read {}: {e}", chat.display());
                        continue;
                    }
                };
                match parse_jsonl(BufReader::new(file), &cwd, mode) {
                    Ok(parsed) => parsed,
                    Err(e) => {
                        ilog!("Antigravity: couldn't read {}: {e}", chat.display());
                        continue;
                    }
                }
            };
            match parsed {
                ParseOutcome::Session(session) => out.push(session),
                ParseOutcome::Filtered => {}
                ParseOutcome::Incomplete => {
                    ilog!(
                        "Antigravity: skipped {}: unrecognized chat file",
                        chat.display()
                    );
                }
            }
        }
    }
    out
}

/// Folder name under `tmp/` → project directory, from `projects.json`.
fn project_roots(home: &Path) -> HashMap<String, String> {
    let v: Value = std::fs::read_to_string(home.join("projects.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    v["projects"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(path, slug)| Some((slug.as_str()?.to_string(), path.clone())))
        .collect()
}

/// Project directory recorded in a `.project_root` marker inside the folder, if any.
fn marker_root(dir: &Path) -> Option<String> {
    let root = std::fs::read_to_string(dir.join(".project_root")).ok()?;
    Some(root.trim().to_string()).filter(|r| !r.is_empty())
}

/// Text of a message's `content`: a string or a list of `{text}` parts.
fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn push_record(messages: &mut Vec<SessionMessage>, record: &Value, fallback_at: u64) {
    let role = match record["type"].as_str() {
        Some("user") => Role::User,
        Some("gemini") => Role::Assistant,
        _ => return,
    };
    let at = record["timestamp"]
        .as_str()
        .and_then(parse_rfc3339_ms)
        .unwrap_or(fallback_at);
    push_merged(messages, role, &content_text(&record["content"]), at);
}

fn session(meta: &Value, cwd: &str, messages: Vec<SessionMessage>) -> Option<Session> {
    Some(Session {
        agent: AgentKind::Antigravity,
        session_id: meta["sessionId"].as_str()?.to_string(),
        imported: false,
        cwd: cwd.to_string(),
        title: None,
        model: None,
        created_at: meta["startTime"]
            .as_str()
            .and_then(parse_rfc3339_ms)
            .unwrap_or(0),
        messages,
        subagent: false,
    })
}

struct TextPart(Option<String>);

impl<'de> Deserialize<'de> for TextPart {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PartVisitor;

        impl<'de> Visitor<'de> for PartVisitor {
            type Value = TextPart;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("any JSON value")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut text = None;
                while let Some(key) = map.next_key::<&str>()? {
                    if key == "text" {
                        text = map.next_value_seed(LenientStringSeed)?;
                    } else {
                        let _: IgnoredAny = map.next_value()?;
                    }
                }
                Ok(TextPart(text))
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(TextPart(None))
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(TextPart(None))
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(TextPart(None))
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(TextPart(None))
            }

            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(TextPart(None))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(TextPart(None))
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(TextPart(None))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(TextPart(None))
            }
        }

        deserializer.deserialize_any(PartVisitor)
    }
}

#[derive(Default)]
struct GeminiContent(String);

impl<'de> Deserialize<'de> for GeminiContent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ContentVisitor;

        impl<'de> Visitor<'de> for ContentVisitor {
            type Value = GeminiContent;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("string, part array, or any JSON value")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(GeminiContent(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(GeminiContent(v))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut text = String::new();
                while let Some(part) = seq.next_element::<TextPart>()? {
                    if let Some(chunk) = part.0 {
                        text.push_str(&chunk);
                    }
                }
                Ok(GeminiContent(text))
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(GeminiContent::default())
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(GeminiContent::default())
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(GeminiContent::default())
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(GeminiContent::default())
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(GeminiContent::default())
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(GeminiContent::default())
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(GeminiContent::default())
            }
        }

        deserializer.deserialize_any(ContentVisitor)
    }
}

#[derive(Deserialize)]
struct GeminiRecord {
    #[serde(default, rename = "type", deserialize_with = "lenient_string")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    timestamp: Option<String>,
    #[serde(default)]
    content: GeminiContent,
}

/// Current format: a metadata line, then one record per line. Update and
/// rewind operations (`$set`, `$patch`, `$rewindTo`) are not replayed.
fn parse_jsonl(
    mut reader: impl BufRead,
    cwd: &str,
    mode: &ScanMode<'_>,
) -> std::io::Result<ParseOutcome> {
    let mut line = String::new();
    let meta = loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(ParseOutcome::Incomplete);
        }
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            break v;
        }
    };
    let Some(session_id) = meta["sessionId"].as_str().map(String::from) else {
        return Ok(ParseOutcome::Incomplete);
    };
    if mode.skip_session(false, AgentKind::Antigravity, &session_id, cwd, false) {
        return Ok(ParseOutcome::Filtered);
    }
    let start = meta["startTime"]
        .as_str()
        .and_then(parse_rfc3339_ms)
        .unwrap_or(0);
    let count_only = mode.is_count_only();
    let mut messages = Vec::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let wanted = if count_only {
            line.contains("\"user\"")
        } else {
            line.contains("\"user\"") || line.contains("\"gemini\"")
        };
        if !wanted {
            continue;
        }
        let Ok(record) = serde_json::from_str::<GeminiRecord>(&line) else {
            continue;
        };
        let role = match record.kind.as_deref() {
            Some("user") => Role::User,
            Some("gemini") if !count_only => Role::Assistant,
            _ => continue,
        };
        if count_only {
            if !record.content.0.trim().is_empty() {
                messages = user_marker();
                break;
            }
            continue;
        }
        let at = record
            .timestamp
            .as_deref()
            .and_then(parse_rfc3339_ms)
            .unwrap_or(start);
        push_merged(&mut messages, role, &record.content.0, at);
    }
    Ok(ParseOutcome::Session(Session {
        agent: AgentKind::Antigravity,
        session_id,
        imported: false,
        cwd: cwd.to_string(),
        title: None,
        model: None,
        created_at: start,
        messages,
        subagent: false,
    }))
}

/// Older format: one JSON document with a `messages` array.
fn parse_document(v: &Value, cwd: &str, mode: &ScanMode<'_>) -> ParseOutcome {
    let Some(session_id) = v["sessionId"].as_str() else {
        return ParseOutcome::Incomplete;
    };
    if mode.skip_session(false, AgentKind::Antigravity, session_id, cwd, false) {
        return ParseOutcome::Filtered;
    }
    let start = v["startTime"]
        .as_str()
        .and_then(parse_rfc3339_ms)
        .unwrap_or(0);
    let mut messages = Vec::new();
    v["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .for_each(|record| push_record(&mut messages, record, start));
    match session(v, cwd, messages) {
        Some(session) => ParseOutcome::Session(session),
        None => ParseOutcome::Incomplete,
    }
}
