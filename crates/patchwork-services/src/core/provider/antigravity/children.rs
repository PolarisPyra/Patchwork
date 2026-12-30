//! The work of agy's sub agents and swarm workers, read from the transcripts agy keeps.
//!
//! The call that starts them returns at once, and they work on alone. Their steps are not sent
//! over ACP, so they are read from the transcript agy writes for each conversation.

use std::collections::{HashMap, HashSet, VecDeque};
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

    #[must_use]
    pub fn has_open_calls(&self) -> bool {
        !self.open.is_empty()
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

#[derive(Debug, Clone)]
struct SpawnMeta {
    role: Option<String>,
    prompt: Option<String>,
}

#[derive(Debug)]
struct DiscoveredSpawn {
    role: Option<String>,
    prompt: Option<String>,
    transcripts: Vec<Transcript>,
    failed: bool,
    error: Option<String>,
}

#[derive(Debug)]
pub struct ClaimedSpawn {
    pub transcripts: Vec<Transcript>,
    pub failed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct ParentTranscriptTracker {
    candidates: Vec<PathBuf>,
    path: Option<PathBuf>,
    offset: u64,
    has_read: bool,
    partial: Vec<u8>,
    pending_calls: VecDeque<Option<SpawnMeta>>,
    spawns: VecDeque<DiscoveredSpawn>,
    reports: HashMap<String, String>,
    killed_ids: HashSet<String>,
    kill_all_gen: u64,
    stop_all_gen: u64,
}

impl ParentTranscriptTracker {
    #[must_use]
    pub fn has_session(&self) -> bool {
        !self.candidates.is_empty()
    }

    pub fn set_session(&mut self, session_id: &str, seek_to_end: bool) {
        if !is_conversation_id(session_id) {
            return;
        }
        self.candidates = candidate_paths(session_id, None);
        self.path = self.candidates.iter().find(|p| p.is_file()).cloned();
        self.offset = if seek_to_end {
            self.path
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map_or(0, |m| m.len())
        } else {
            0
        };
        self.has_read = false;
        self.partial.clear();
        self.pending_calls.clear();
    }

    pub fn sync_to_end_if_unread(&mut self) {
        if self.has_read {
            return;
        }
        if self.path.is_none() {
            self.path = self.candidates.iter().find(|p| p.is_file()).cloned();
        }
        if let Some(len) = self
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
        {
            self.offset = len;
        }
    }

    #[must_use]
    pub fn generations(&self) -> (u64, u64) {
        (self.kill_all_gen, self.stop_all_gen)
    }

    pub fn note_killed(&mut self, which: Option<&[String]>) {
        match which {
            Some(ids) => {
                for id in ids {
                    self.killed_ids.insert(id.clone());
                }
            }
            None => {
                self.kill_all_gen = self.kill_all_gen.saturating_add(1);
            }
        }
    }

    #[must_use]
    pub fn is_stopped(
        &self,
        child_ids: &[String],
        spawn_kill_gen: u64,
        spawn_stop_gen: u64,
    ) -> bool {
        self.kill_all_gen > spawn_kill_gen
            || self.stop_all_gen > spawn_stop_gen
            || child_ids.iter().any(|id| self.killed_ids.contains(id))
    }

    #[must_use]
    pub fn child_report(&self, child_id: &str) -> Option<&str> {
        self.reports.get(child_id).map(String::as_str)
    }

    pub fn poll(&mut self) {
        if self.path.is_none() {
            self.path = self.candidates.iter().find(|p| p.is_file()).cloned();
        }
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let Ok(mut file) = File::open(path) else {
            return;
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        let Ok(read) = file.take(MAX_READ_BYTES).read_to_end(&mut bytes) else {
            return;
        };
        if read == 0 {
            return;
        }
        self.offset += read as u64;
        self.has_read = true;
        self.partial.extend_from_slice(&bytes);
        let Some(end) = self.partial.iter().rposition(|b| *b == b'\n') else {
            return;
        };
        let complete: Vec<u8> = self.partial.drain(..=end).collect();
        for line in complete.split(|b| *b == b'\n') {
            if let Ok(step) = serde_json::from_slice::<Value>(line) {
                self.ingest_step(&step);
            }
        }
    }

    fn ingest_step(&mut self, step: &Value) {
        match step["type"].as_str() {
            Some("PLANNER_RESPONSE") => {
                let calls = step["tool_calls"].as_array().map_or(&[][..], Vec::as_slice);
                for call in calls {
                    let name = call["name"].as_str().unwrap_or_default();
                    if matches!(name, "invoke_subagent" | "start_subagent") {
                        let args = arguments(&call["args"]);
                        let role = args["Role"]
                            .as_str()
                            .or_else(|| {
                                args["Subagents"]
                                    .as_array()
                                    .and_then(|arr| arr.first())
                                    .and_then(|item| item["Role"].as_str())
                            })
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(crate::core::provider::one_line);
                        let prompt = args["Prompt"]
                            .as_str()
                            .or_else(|| {
                                args["Subagents"]
                                    .as_array()
                                    .and_then(|arr| arr.first())
                                    .and_then(|item| item["Prompt"].as_str())
                            })
                            .map(String::from);
                        self.pending_calls
                            .push_back(Some(SpawnMeta { role, prompt }));
                    } else {
                        self.pending_calls.push_back(None);
                    }
                }
            }
            Some("GENERIC") => {
                let planned = self.pending_calls.pop_front().flatten();
                let failed = step["status"] == "ERROR";
                let content = step["content"].as_str().unwrap_or_default();
                let error = if failed {
                    step["error"]
                        .as_str()
                        .or(Some(content))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                } else {
                    None
                };
                let transcripts = if failed {
                    Vec::new()
                } else {
                    child_transcripts(content)
                };
                if planned.is_some() || !transcripts.is_empty() {
                    let (role, prompt) = match planned {
                        Some(meta) => (meta.role, meta.prompt),
                        None => (None, None),
                    };
                    self.spawns.push_back(DiscoveredSpawn {
                        role,
                        prompt,
                        transcripts,
                        failed,
                        error,
                    });
                }
            }
            Some("SYSTEM_MESSAGE") => {
                let sender = step["sender"].as_str().unwrap_or_default().trim();
                let content = step["content"].as_str().unwrap_or_default().trim();
                if content.contains("All your subagents and background tasks have been stopped") {
                    self.stop_all_gen = self.stop_all_gen.saturating_add(1);
                } else if is_conversation_id(sender)
                    && !sender.eq_ignore_ascii_case("system")
                    && !content.is_empty()
                {
                    self.reports.insert(sender.to_owned(), content.to_owned());
                }
            }
            _ => {}
        }
    }

    pub fn claim_spawn(&mut self, role: &str, prompt: Option<&str>) -> Option<ClaimedSpawn> {
        let role = role.trim();
        let at = if let Some(prompt) = prompt
            && !role.is_empty()
        {
            self.spawns.iter().position(|s| {
                s.role.as_deref() == Some(role) && s.prompt.as_deref() == Some(prompt)
            })
        } else {
            None
        }
        .or_else(|| {
            (!role.is_empty())
                .then(|| {
                    self.spawns
                        .iter()
                        .position(|s| s.role.as_deref() == Some(role))
                })
                .flatten()
        })
        .or_else(|| {
            prompt.and_then(|p| {
                self.spawns
                    .iter()
                    .position(|s| s.prompt.as_deref() == Some(p))
            })
        })
        .or_else(|| self.spawns.iter().position(|s| s.role.is_none()))
        .or_else(|| (role.is_empty() && !self.spawns.is_empty()).then_some(0))?;

        let claimed = self.spawns.remove(at)?;
        Some(ClaimedSpawn {
            transcripts: claimed.transcripts,
            failed: claimed.failed,
            error: claimed.error,
        })
    }
}
