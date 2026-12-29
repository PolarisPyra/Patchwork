//! The work of agy's sub agents and swarm workers, read from the transcripts agy keeps.
//!
//! The call that starts them returns at once, and they work on alone. Their steps are not sent
//! over ACP, so they are read from the transcript agy writes for each conversation.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use crate::core::events::ChatEvent;
use crate::core::provider::{Parsed, ToolStart, say_at_start, text_delta, tool_finished, tool_started};

use super::cli::home;
use super::session_updates::steps_plan;
use super::tool_fields::tool_summary;

/// The most sub agents one call is followed for.
const MAX_CHILDREN: usize = 16;

/// The most of a transcript read at once, so a burst of steps cannot stall the reader.
const MAX_READ_BYTES: u64 = 1024 * 1024;

/// The agy profiles a conversation's folder may be in.
const PROFILES: [&str; 3] = ["antigravity-cli", "antigravity-acp", "antigravity"];

/// Where a conversation's transcript is, under its folder.
const TRANSCRIPT: &str = ".system_generated/logs/transcript.jsonl";

fn file_uri_path(uri: &str) -> Option<PathBuf> {
    url::Url::parse(uri).ok()?.to_file_path().ok()
}

fn candidate_paths(id: &str, uri: Option<&str>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(path) = uri.and_then(file_uri_path) {
        paths.push(path);
    }
    if let Some(home) = home() {
        for profile in PROFILES {
            let path = home.join(profile).join("brain").join(id).join(TRANSCRIPT);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

fn collect_value_transcripts(value: &Value, out: &mut Vec<(String, Option<String>)>) {
    match value {
        Value::Object(map) => {
            if let Some(id) = map.get("conversationId").and_then(Value::as_str)
                && is_conversation_id(id)
            {
                let uri = map
                    .get("logAbsoluteUri")
                    .and_then(Value::as_str)
                    .map(String::from);
                out.push((id.to_owned(), uri));
            }
            for child in map.values() {
                if child.is_object() || child.is_array() {
                    collect_value_transcripts(child, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_value_transcripts(item, out);
            }
        }
        _ => {}
    }
}

fn extract_str_field<'a>(slice: &'a str, key: &str) -> Option<&'a str> {
    let at = slice.find(key)?;
    let rest = slice[at + key.len()..].trim_start().strip_prefix('"')?;
    Some(&rest[..rest.find('"')?])
}

#[must_use]
pub fn child_transcripts(output: &str) -> Vec<Transcript> {
    let mut entries = Vec::new();
    if let Ok(parsed) = serde_json::from_str::<Value>(output) {
        collect_value_transcripts(&parsed, &mut entries);
    }
    if entries.is_empty() {
        const KEY: &str = "\"conversationId\":";
        const URI_KEY: &str = "\"logAbsoluteUri\":";
        for (at, _) in output.match_indices(KEY) {
            let Some(rest) = output[at + KEY.len()..].trim_start().strip_prefix('"') else {
                continue;
            };
            let Some(end) = rest.find('"') else {
                continue;
            };
            let id = &rest[..end];
            if !is_conversation_id(id) {
                continue;
            }
            let tail = &rest[end + 1..];
            let window = tail.find(KEY).map_or(tail, |next| &tail[..next]);
            let uri = extract_str_field(window, URI_KEY).map(String::from);
            entries.push((id.to_owned(), uri));
        }
    }
    let mut seen = Vec::new();
    entries
        .into_iter()
        .filter(|(id, _)| {
            if seen.contains(id) {
                false
            } else {
                seen.push(id.clone());
                true
            }
        })
        .filter_map(|(id, uri)| {
            let candidates = candidate_paths(&id, uri.as_deref());
            (!candidates.is_empty()).then(|| Transcript::new(&id, candidates, Ends::Answered))
        })
        .take(MAX_CHILDREN)
        .collect()
}

/// Whether `id` can be a conversation id, so it is safe to put in a path.
pub(super) fn is_conversation_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The folder of conversation `id` in the profile `agy acp` runs with.
pub(super) fn conversation_dir(id: &str) -> Option<PathBuf> {
    if !is_conversation_id(id) {
        return None;
    }
    Some(home()?.join("antigravity-cli").join("brain").join(id))
}

/// The transcript of conversation `id`, in the profile `agy acp` runs with.
pub(super) fn transcript_path(id: &str) -> Option<PathBuf> {
    Some(conversation_dir(id)?.join(TRANSCRIPT))
}

/// When a transcript has nothing more to follow.
#[derive(Debug)]
enum Ends {
    /// A sub agent stops once it answers with nothing left running.
    Answered,
    /// A swarm worker answers, parks, and is woken again, until the swarm kills it.
    Killed(Arc<AtomicBool>),
}

#[derive(Debug)]
pub struct Transcript {
    id: String,
    path: Option<PathBuf>,
    candidates: Vec<PathBuf>,
    ends: Ends,
    killed: Arc<AtomicBool>,
    offset: u64,
    partial: Vec<u8>,
    open: VecDeque<String>,
    answered: bool,
    ended: bool,
    failed: bool,
    final_output: Option<String>,
    waiting: Option<(usize, usize)>,
}

impl Transcript {
    fn new(id: &str, candidates: Vec<PathBuf>, ends: Ends) -> Self {
        let path = candidates.iter().find(|p| p.is_file()).cloned();
        let killed = match &ends {
            Ends::Killed(flag) => Arc::clone(flag),
            Ends::Answered => Arc::new(AtomicBool::new(false)),
        };
        Self {
            id: id.into(),
            path,
            candidates,
            ends,
            killed,
            offset: 0,
            partial: Vec::new(),
            open: VecDeque::new(),
            answered: false,
            ended: false,
            failed: false,
            final_output: None,
            waiting: None,
        }
    }

    pub(super) fn worker(id: &str, killed: Arc<AtomicBool>) -> Option<Self> {
        Some(Self::new(
            id,
            vec![transcript_path(id)?],
            Ends::Killed(killed),
        ))
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn kill_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.killed)
    }

    #[must_use]
    pub fn is_killed(&self) -> bool {
        self.killed.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn has_failed(&self) -> bool {
        self.failed
    }

    #[must_use]
    pub fn final_output(&self) -> Option<&str> {
        self.final_output.as_deref()
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        if self.killed.load(Ordering::SeqCst) {
            return true;
        }
        match &self.ends {
            Ends::Answered => (self.answered || self.failed) && self.open.is_empty(),
            Ends::Killed(killed) => killed.load(Ordering::SeqCst),
        }
    }

    #[must_use]
    pub fn ends_when_quiet(&self) -> bool {
        matches!(self.ends, Ends::Answered)
    }

    #[must_use]
    pub fn has_ended(&self) -> bool {
        self.ended
    }

    pub fn read_new(&mut self, message_id: &str, root: &str) -> Vec<ChatEvent> {
        if self.path.is_none() {
            self.path = self.candidates.iter().find(|p| p.is_file()).cloned();
        }
        let Some(path) = self.path.as_ref() else {
            return Vec::new();
        };
        let Ok(mut file) = File::open(path) else {
            return Vec::new();
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        let Ok(read) = file.take(MAX_READ_BYTES).read_to_end(&mut bytes) else {
            return Vec::new();
        };
        self.offset += read as u64;
        self.partial.extend_from_slice(&bytes);
        let Some(end) = self.partial.iter().rposition(|b| *b == b'\n') else {
            return Vec::new();
        };
        let complete: Vec<u8> = self.partial.drain(..=end).collect();
        let mut events = Vec::new();
        for line in complete.split(|b| *b == b'\n') {
            if let Ok(step) = serde_json::from_slice::<Value>(line) {
                self.step(&step, message_id, root, &mut events);
            }
        }
        events
    }

    fn step(&mut self, step: &Value, message_id: &str, root: &str, events: &mut Vec<ChatEvent>) {
        let mut parsed = Vec::new();
        match step["type"].as_str() {
            Some("PLANNER_RESPONSE") => {
                if let Some(text) = step["content"].as_str().filter(|t| !t.trim().is_empty()) {
                    self.final_output = Some(text.to_owned());
                    parsed.push(text_delta(message_id, text));
                }
                let calls = step["tool_calls"].as_array().map_or(&[][..], Vec::as_slice);
                let index = step["step_index"].as_u64().unwrap_or_default();
                for (n, call) in calls.iter().enumerate() {
                    let id = format!("{}:{index}:{n}", self.id);
                    let name = call["name"].as_str().unwrap_or("tool");
                    let args = arguments(&call["args"]);
                    let summary = tool_summary(&Value::Null, &args, root);
                    let mut started = tool_started(message_id, ToolStart::new(&id, name, summary));
                    say_at_start(&mut started, &args);
                    parsed.push(started);
                    parsed.extend(steps_plan(name, &args, message_id));
                    self.open.push_back(id);
                }
                self.answered = calls.is_empty();
                self.ended = self.answered;
                self.waiting = calls
                    .iter()
                    .position(|call| call["name"] == "swarm_wait")
                    .map(|at| (at, 0));
            }
            Some("GENERIC") => {
                if let Some(id) = self.open.pop_front() {
                    let failed = step["status"] == "ERROR";
                    let output = step["error"]
                        .as_str()
                        .or_else(|| step["content"].as_str())
                        .unwrap_or_default();
                    parsed.push(tool_finished(message_id, &id, failed, output));
                    if let Some((wait, results)) = &mut self.waiting {
                        if *results == *wait && step["status"] == "DONE" {
                            self.ended = true;
                        }
                        *results += 1;
                    }
                }
            }
            Some("ERROR_MESSAGE") => {
                let text = step["error"]
                    .as_str()
                    .or_else(|| step["message"].as_str())
                    .or_else(|| step["content"].as_str())
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .unwrap_or("The subagent encountered an error.");
                self.failed = true;
                self.answered = true;
                self.ended = true;
                self.open.clear();
                self.final_output = Some(text.to_owned());
            }
            _ => {}
        }
        events.extend(parsed.into_iter().filter_map(|p| match p {
            Parsed::Event(event) => Some(event),
            _ => None,
        }));
    }
}

/// The call's arguments, which agy writes with each value as JSON text.
fn arguments(args: &Value) -> Value {
    let Some(map) = args.as_object() else {
        return args.clone();
    };
    map.iter()
        .map(|(key, value)| {
            let decoded = value
                .as_str()
                .and_then(|text| serde_json::from_str(text).ok())
                .unwrap_or_else(|| value.clone());
            (key.clone(), decoded)
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}
