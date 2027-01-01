//! One turn: what Patchwork sends to start it, the loop that runs it, and the lines it writes.

use crate::harness::Error;
use super::prompt::system_prompt;
use super::request::{Failure, ReasoningField};

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::harness::hooks::AgentHook;
use crate::platform::files::paths::{append_private, write_private};
use patchwork_domain::provider::AgentKind;
use patchwork_domain::chats::AccessMode;

/// The argument that starts Patchwork's own binary as the API agent.
pub const BRIDGE_ARG: &str = "--api-bridge";

/// Maximum external MCP tools (and total schema bytes) sent inline in `tools` before switching
/// to static on-demand discovery (`search_mcp_tools` + `call_mcp_tool`) to protect context and
/// KV prefix caches.
const DIRECT_EXTERNAL_MCP_MAX_TOOLS: usize = 12;
const DIRECT_EXTERNAL_MCP_MAX_BYTES: usize = 8 * 1024;

pub(super) const SEARCH_MCP_TOOL: &str = "search_mcp_tools";
pub(super) const CALL_MCP_TOOL: &str = "call_mcp_tool";

/// The result of a call the turn ended before running.
const NOT_RUN: &str = "The turn was stopped before this call ran.";

const CONTINUE: &str = "(Your reply reached the output limit and was cut off. Continue exactly where it stopped, without repeating what you already wrote.)";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Request {
    pub(super) base_url: String,
    pub(super) api_key: Option<String>,
    #[serde(default)]
    pub(super) headers: HashMap<String, String>,
    pub(super) model: String,
    /// The provider's name, for messages.
    pub(super) provider: String,
    /// The provider runs on this computer or the user's network. Local endpoints are not timed
    /// out mid-stream while generating or thinking.
    #[serde(default)]
    pub(super) local: bool,
    /// The preset the provider was made from (`lmstudio`, `ollama`, `llamacpp`, `custom`, ...).
    #[serde(default)]
    pub(super) preset: String,
    /// Saved context window in tokens for a non-local model, so turns skip probing `/models`.
    #[serde(default)]
    pub(super) model_context_window: Option<u64>,
    pub(super) root: String,
    pub(super) sessions_dir: String,
    pub(super) session_id: Option<String>,
    #[serde(default)]
    history: Vec<Value>,
    pub(super) text: String,
    #[serde(default)]
    pub(super) images: Vec<ImageIn>,
    /// Whether `model` reads images. When it does not, the images in the conversation are left
    /// out of the request, and the conversation keeps them for a turn that can read them.
    pub(super) images_ok: bool,
    /// The model that reads images for `model`: it describes each image the user sends, and
    /// `model` gets the description in its place.
    #[serde(default)]
    pub(super) vision: Option<Vision>,
    pub(super) mode: AccessMode,
    pub(super) effort: Option<String>,
    /// Summarizes the conversation before a request once the last one's context reached this; 0
    /// leaves it until the provider refuses the conversation as too long.
    #[serde(default)]
    pub(super) compact_window: u64,
    /// Steps of tool calls a turn may take before stopping and leaving the user to carry it on;
    /// 0 sets no limit. Each steering message starts the count again.
    #[serde(default)]
    pub(super) step_limit: u32,
    /// Tokens a turn may send and receive, across all its requests, before it stops and leaves the
    /// user to carry it on; 0 sets no limit.
    #[serde(default)]
    pub(super) token_limit: u64,
    #[serde(default)]
    pub(super) reply_idle_minutes: u32,
    /// Patchwork's instructions about the user's shell.
    #[serde(default)]
    pub(super) instructions: Option<String>,
    /// The system prompt the user gave the provider in Settings.
    #[serde(default)]
    pub(super) system_prompt: String,
    /// The turn is a chat app's dispatcher: `instructions` is its whole system prompt, and its
    /// only tools are `mcp_tools`.
    #[serde(default)]
    pub(super) dispatcher: bool,
    /// `compact` summarizes the conversation instead of sending a message.
    #[serde(default)]
    pub(super) command: Option<String>,
    /// Tools of the MCP servers Patchwork runs, which it calls for the agent.
    #[serde(default)]
    pub(super) mcp_tools: Vec<McpTool>,
    /// The tool hooks, which the agent runs around each call.
    #[serde(default)]
    pub(super) hooks: Vec<AgentHook>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct McpTool {
    pub(super) name: String,
    pub(super) server: String,
    pub(super) tool: String,
    pub(super) description: String,
    pub(super) parameters: Value,
    pub(super) read_only: bool,
}

/// The vision model: a CLI the user is signed in to, which the agent runs for each message with
/// images, or an API provider's endpoint.
#[derive(Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub(super) enum Vision {
    Cli {
        agent: AgentKind,
        model: String,
        /// Where the user located the CLI, when they did.
        path: Option<String>,
    },
    Endpoint {
        base_url: String,
        api_key: Option<String>,
        #[serde(default)]
        headers: HashMap<String, String>,
        model: String,
        provider: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ImageIn {
    pub(super) media_type: String,
    pub(super) data: String,
}

/// Runs the agent; the process exits with what this returns.
#[must_use]
pub fn run() -> i32 {
    let mut first = String::new();
    let mut stdin = BufReader::new(std::io::stdin());
    if stdin.read_line(&mut first).unwrap_or(0) == 0 {
        emit(&json!({"type": "api.error", "message": "The API agent got no turn"}));
        return 1;
    }
    // Patchwork sends only an error when the turn cannot run, e.g. its provider is gone.
    if let Ok(v) = serde_json::from_str::<Value>(&first)
        && let Some(message) = v["error"].as_str()
    {
        emit(&json!({"type": "api.error", "message": message}));
        return 1;
    }
    let request: Request = match serde_json::from_str(&first) {
        Ok(request) => request,
        Err(e) => {
            emit(
                &json!({"type": "api.error", "message": format!("Bad turn for the API agent: {e}")}),
            );
            return 1;
        }
    };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    std::thread::spawn(move || {
        for line in stdin.lines() {
            let Ok(line) = line else { break };
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            // Set here rather than when the loop takes the line, so a reply streaming or a
            // retry waiting sees it at once.
            if v["type"] == "interrupt" {
                stopping.store(true, Ordering::SeqCst);
            }
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    let mut agent = Agent::new(request, rx, stop);
    let outcome = agent.turn();
    agent.publish_resolved_window();
    match outcome {
        Ok(()) => 0,
        // What the stop cut short is no error.
        Err(_) if agent.stopped() => 0,
        Err(message) => {
            emit(&json!({"type": "api.error", "message": message}));
            1
        }
    }
}

/// State of the model's context window lookup for this turn.
pub(super) enum ModelWindow {
    /// Already resolved, either from saved provider metadata or a completed probe.
    Known(Option<u64>),
    /// Endpoint probe running on a background thread, joined lazily on first use.
    Pending(std::thread::JoinHandle<Option<u64>>),
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate state of the turn"
)]
pub(super) struct Agent {
    pub(super) request: Request,
    pub(super) root: PathBuf,
    pub(super) session_id: String,
    pub(super) session_file: PathBuf,
    session_lost: bool,
    pub(super) messages: Vec<Value>,
    /// How many of `messages` the session's file already holds, so a save adds only the rest.
    /// None makes the next save write the file whole, as after changing a message in it.
    pub(super) on_disk: Option<usize>,
    /// Tokens of the last request and its reply, which the next request starts from; saved with
    /// the conversation, so a turn knows where the last one left off.
    pub(super) context: u64,
    /// Replies stream to Patchwork unless set, as while summarizing on the agent's own.
    pub(super) quiet: bool,
    /// The model's context window, from saved metadata or a background endpoint probe.
    pub(super) model_window: ModelWindow,
    /// Precomputed token estimate of `system` and `tools`, which never change during a turn.
    pub(super) fixed_size: u64,
    pub(super) input: Receiver<Value>,
    review_sequence: u64,
    /// Steering messages, and `/compact` requests, that came in while the agent was busy.
    pub(super) steers: Vec<Value>,
    /// Images `read_file` opened this step. A tool result is text only, so they follow the
    /// step's results as a message of their own.
    pub(super) read_images: Vec<ImageIn>,
    /// Stdin closed: Patchwork is ending the turn.
    pub(super) closed: bool,
    /// The user stopped the turn: the agent ends what it is doing, saves, and exits.
    stop: Arc<AtomicBool>,
    /// Recent completed non-polling tool calls and their outcome hashes, used to detect both
    /// single-call (`A, A, A`) and short cyclic (`A, B, A, B, A, B`) loops with unchanged results.
    pub(super) recent_calls: Vec<super::calls::RecentCall>,
    /// Set when the model repeats the same call or short cycle past the limit, stopping the turn
    /// cleanly instead of looping until compaction.
    pub(super) loop_stopped: Option<String>,
    /// Whether external MCP tools are deferred behind `search_mcp_tools` / `call_mcp_tool`.
    pub(super) external_mcp_deferred: bool,
    /// The step's reply stopped at the output limit, which is why a call's arguments can be cut off.
    pub(super) cut_off: bool,
    /// Each file the model read or wrote this turn, as its modified time and length then, so a
    /// write over a file that changed since is refused.
    pub(super) seen: HashMap<PathBuf, (SystemTime, u64)>,
    /// Results of the step's reads, run together ahead of the step's calls, by call id.
    pub(super) prefetched: HashMap<String, Result<String, Error>>,
    used_event_ids: HashSet<String>,
    next_event_seq: u64,
    pub(super) http: ureq::Agent,
    pub(super) tools: Value,
    /// The user denied the last call that asked.
    pub(super) denied: bool,
    /// Built once per turn, so every request starts the same and the provider's prompt cache
    /// keeps matching, even if the project's instructions file changes during the turn.
    pub(super) system: String,
    /// Set when the endpoint rejects `stream_options` with 400/422, so later requests omit it.
    pub(super) omit_stream_options: Cell<bool>,
    /// Set when the endpoint rejects `reasoning_effort` with 400/422, so later requests omit it.
    pub(super) omit_reasoning_effort: Cell<bool>,
}

impl Agent {
    fn new(mut request: Request, input: Receiver<Value>, stop: Arc<AtomicBool>) -> Self {
        let root = PathBuf::from(&request.root);
        let (session_id, existing) = match &request.session_id {
            Some(id) => (id.clone(), true),
            None => (uuid::Uuid::new_v4().to_string(), false),
        };
        let session_file = Path::new(&request.sessions_dir).join(format!("{session_id}.json"));
        let saved = existing.then(|| load(&session_file)).flatten();
        let session_lost = existing && saved.is_none();
        let http: ureq::Agent = ureq::Agent::config_builder()
            // Generous for a remote endpoint; a slower connect means it is unreachable.
            .timeout_connect(Some(Duration::from_secs(30)))
            // A reasoning model can think for minutes before its first token. The body has no
            // overall limit; `stream` stops a reply whose lines stop coming.
            .timeout_recv_response(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .build()
            .into();
        // Reuse saved context windows for non-local providers, or a recently cached probe
        // supplied by Patchwork for local endpoints; otherwise probe in the background.
        let saved_window = request.model_context_window.filter(|&n| n > 0);
        let model_window = if let Some(window) = saved_window {
            ModelWindow::Known(Some(window))
        } else if session_lost {
            ModelWindow::Known(None)
        } else {
            ModelWindow::Pending(super::request::spawn_endpoint_window(
                http.clone(),
                &request,
            ))
        };
        let Saved {
            messages,
            context,
            on_disk,
        } = saved.unwrap_or_else(|| Saved {
            messages: std::mem::take(&mut request.history),
            ..Saved::default()
        });
        let mut tools = if request.dispatcher {
            json!([])
        } else {
            crate::harness::tools::definitions()
        };
        let (external_mcp_deferred, deferred_servers) = populate_mcp_tools(&request, &mut tools);
        let system = system_prompt(&request, &root, &deferred_servers);
        let fixed_size = super::context::fixed_size(&system, &tools);
        Agent {
            request,
            root,
            session_id,
            session_file,
            session_lost,
            messages,
            on_disk,
            context,
            quiet: false,
            model_window,
            fixed_size,
            input,
            review_sequence: 0,
            steers: Vec::new(),
            read_images: Vec::new(),
            closed: false,
            stop,
            recent_calls: Vec::new(),
            loop_stopped: None,
            external_mcp_deferred,
            cut_off: false,
            seen: HashMap::new(),
            prefetched: HashMap::new(),
            used_event_ids: HashSet::new(),
            next_event_seq: 0,
            http,
            tools,
            denied: false,
            system,
            omit_stream_options: Cell::new(false),
            omit_reasoning_effort: Cell::new(false),
        }
    }

    fn turn(&mut self) -> Result<(), Error> {
        if self.session_lost {
            emit(&json!({"type": "api.session_lost"}));
            return Ok(());
        }
        if self.request.session_id.is_none() {
            emit(&json!({"type": "api.session", "id": self.session_id}));
        }
        emit(&json!({"type": "api.commands", "commands": [
            {"name": "compact", "description": "Summarize the conversation to free up context"}
        ]}));
        if self.request.command.as_deref() == Some("compact") {
            return self.compact();
        }
        let content = self.user_content(&self.request.text, &self.request.images);
        self.push_user_message(content);
        self.save()?;

        let (mut steps, mut spent) = (0, 0);
        loop {
            self.compact_if_full()?;
            let reply = match self.complete(true) {
                Ok(reply) => reply,
                // What the reply had shown stays in the conversation, as the user saw it.
                Err(Failure::Interrupted(text)) => {
                    if !text.trim().is_empty() {
                        self.messages
                            .push(json!({"role": "assistant", "content": text}));
                    }
                    return self.save();
                }
                Err(failure) => self.recover(failure)?,
            };
            if reply.context > 0 {
                self.context = reply.context;
            }
            spent += reply.context;
            let mut message = json!({"role": "assistant", "content": reply.content});
            if !reply.reasoning.is_empty() {
                match reply.reasoning_field {
                    ReasoningField::ReasoningContent => {
                        message["reasoning_content"] = json!(reply.reasoning);
                    }
                    ReasoningField::Reasoning => {
                        message["reasoning"] = json!(reply.reasoning);
                    }
                    ReasoningField::None => {}
                }
            }
            if !reply.calls.is_empty() {
                let calls: Vec<Value> = reply
                    .calls
                    .iter()
                    .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": history_arguments(&c.arguments)}}))
                    .collect();
                message["tool_calls"] = json!(calls);
            }
            self.messages.push(message);
            self.save()?;

            self.cut_off = reply.cut_off;
            self.prefetched.clear();
            let event_ids: Vec<String> = reply
                .calls
                .iter()
                .map(|c| self.next_event_id(&c.id))
                .collect();
            let step_calls: Vec<(&super::request::Call, &str)> = reply
                .calls
                .iter()
                .zip(&event_ids)
                .map(|(c, id)| (c, id.as_str()))
                .collect();
            for (i, &(call, event_id)) in step_calls.iter().enumerate() {
                let result = if self.stopped() || self.loop_stopped.is_some() {
                    NOT_RUN.to_string()
                } else {
                    if !self.prefetched.contains_key(event_id) {
                        self.prefetch(&step_calls[i..]);
                    }
                    self.call(call, event_id)
                };
                self.messages
                    .push(json!({"role": "tool", "tool_call_id": call.id, "content": result}));
                self.save()?;
            }
            self.prefetched.clear();
            if let Some(reason) = self.loop_stopped.take() {
                emit(&json!({"type": "api.text", "delta": format!("\n\n({reason})") }));
                return Ok(());
            }
            if !self.read_images.is_empty() {
                let images = std::mem::take(&mut self.read_images);
                let content = self.user_content("The images read_file opened:", &images);
                self.push_user_message(content);
                self.save()?;
            }
            self.take_input();
            if self.closed || self.stopped() {
                return Ok(());
            }
            if !reply.calls.is_empty() {
                steps += 1;
            }
            if self.apply_steers()? {
                steps = 0;
                spent = 0;
                self.recent_calls.clear();
                self.loop_stopped = None;
                continue;
            }
            if reply.cut_off && reply.calls.is_empty() {
                self.push_user_message(json!(CONTINUE));
                self.save()?;
                continue;
            }
            if reply.calls.is_empty() {
                if self.review_at_idle() && self.apply_steers()? {
                    steps = 0;
                    spent = 0;
                    continue;
                }
                return Ok(());
            }
            let step_limit = self.request.step_limit;
            if step_limit > 0 && steps >= step_limit {
                let unit = if step_limit == 1 { "step" } else { "steps" };
                emit(&json!({"type": "api.text", "delta": format!(
                    "\n\n(Stopped after {step_limit} {unit} of tool calls. Send a message to continue.)"
                )}));
                return Ok(());
            }
            let limit = self.request.token_limit;
            if limit > 0 && spent >= limit {
                emit(&json!({"type": "api.text", "delta": format!(
                    "\n\n(Stopped after using {} tokens, past this turn's limit of {}. Send a message to continue.)",
                    tokens(spent),
                    tokens(limit),
                )}));
                return Ok(());
            }
        }
    }

    fn apply_steers(&mut self) -> Result<bool, Error> {
        let steered = !self.steers.is_empty();
        for steer in std::mem::take(&mut self.steers) {
            if steer["type"] == "compact" {
                emit(&json!({"type": "api.steered"}));
                emit(&json!({"type": "api.compacting"}));
                self.summarize(true)?;
                continue;
            }
            let images: Vec<ImageIn> = steer["images"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|image| {
                    Some(ImageIn {
                        media_type: image["mediaType"].as_str()?.into(),
                        data: image["data"].as_str()?.into(),
                    })
                })
                .collect();
            let text = steer["text"].as_str().unwrap_or_default();
            let content = self.user_content(text, &images);
            self.push_user_message(content);
            emit(&json!({"type": "api.steered"}));
        }
        if steered {
            self.save()?;
        }
        Ok(steered)
    }

    fn review_at_idle(&mut self) -> bool {
        self.review_sequence = self.review_sequence.saturating_add(1);
        let review_id = self.review_sequence;
        emit(&json!({"type": "api.goal_review_requested", "id": review_id}));
        let objective = loop {
            match self.input.recv() {
                Ok(value) if value["type"] == "goal_review" && value["id"] == review_id => {
                    break value["objective"].as_str().map(String::from);
                }
                Ok(value) if value["type"] == "steer" || value["type"] == "compact" => {
                    self.steers.push(value);
                    return true;
                }
                Ok(value) if value["type"] == "compactWindow" => {
                    self.request.compact_window = value["window"].as_u64().unwrap_or(0);
                }
                Ok(value) if value["type"] == "interrupt" => return false,
                Ok(_) => {}
                Err(_) => return false,
            }
        };
        let Some(objective) = objective else {
            return false;
        };
        let prompt = crate::providers::core::goal_review_prompt(&objective);
        self.messages
            .push(json!({"role": "user", "content": prompt}));
        self.quiet = true;
        let mut result = None;
        for _ in 0..2 {
            match self.complete(false) {
                Ok(reply) if !reply.cut_off && reply.calls.is_empty() => {
                    result = crate::providers::core::parse_goal_review(&reply.content);
                    if result.is_some() {
                        break;
                    }
                }
                Err(Failure::Interrupted(_)) => break,
                _ => {}
            }
        }
        self.quiet = false;
        self.messages.pop();
        self.take_input();
        if self.stopped() || self.closed {
            return false;
        }
        if !self.steers.is_empty() {
            return true;
        }
        emit(&json!({"type": "api.goal_review", "result": result}));
        false
    }

    fn next_event_id(&mut self, call_id: &str) -> String {
        if self.used_event_ids.insert(call_id.to_string()) {
            return call_id.to_string();
        }
        loop {
            self.next_event_seq = self.next_event_seq.saturating_add(1);
            let candidate = format!("{call_id}#{}", self.next_event_seq);
            if self.used_event_ids.insert(candidate.clone()) {
                return candidate;
            }
        }
    }

    fn push_user_message(&mut self, content: Value) {
        if let Some(last) = self.messages.last_mut().filter(|m| m["role"] == "user") {
            merge_user_content(&mut last["content"], content);
            self.on_disk = None;
        } else {
            self.messages
                .push(json!({"role": "user", "content": content}));
        }
    }

    /// Whether the user stopped the turn.
    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// A user message's content: plain text, or text and images. With a vision model, the
    /// images are its description of them. A model that cannot read the images refuses them,
    /// and `recover` sends the message again without them.
    fn user_content(&self, text: &str, images: &[ImageIn]) -> Value {
        if images.is_empty() {
            return json!(text);
        }
        if let Some(vision) = &self.request.vision {
            return json!(self.described(vision, text, images));
        }
        let mut parts = vec![json!({"type": "text", "text": text})];
        parts.extend(images.iter().map(|i| {
            json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", i.media_type, i.data)}})
        }));
        Value::Array(parts)
    }

    /// Takes the steering messages that have arrived, without waiting.
    fn take_input(&mut self) {
        loop {
            match self.input.try_recv() {
                Ok(v) if v["type"] == "steer" || v["type"] == "compact" => self.steers.push(v),
                Ok(v) if v["type"] == "compactWindow" => {
                    self.request.compact_window = v["window"].as_u64().unwrap_or(0);
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.closed = true;
                    break;
                }
            }
        }
    }

    /// Where tool output too long to send whole is saved: a folder beside the session's file,
    /// deleted with it.
    pub(super) fn saved_output_dir(&self) -> PathBuf {
        Path::new(&self.request.sessions_dir).join(&self.session_id)
    }

    /// Saves the conversation, adding to its file only what is new since the last save.
    ///
    /// A long conversation is tens of megabytes and is saved after every call, so writing it whole
    /// each time would wear the disk out. That happens only when messages already saved changed.
    pub(super) fn save(&mut self) -> Result<(), Error> {
        if let Some(new) = self.on_disk.and_then(|saved| self.messages.get(saved..)) {
            let record = SessionRecord {
                model: None,
                messages: new,
                context: self.context,
            };
            if append_private(&self.session_file, &record.encode()?).is_ok() {
                self.on_disk = Some(self.messages.len());
                return Ok(());
            }
        }
        // Also after a failed append, which may have left part of a record at the end.
        self.on_disk = None;
        let text = SessionRecord {
            model: Some(&self.request.model),
            messages: &self.messages,
            context: self.context,
        }
        .encode()?;
        write_private(&self.session_file, &text)?;
        self.on_disk = Some(self.messages.len());
        Ok(())
    }
}

/// Serialize directly from the live history without cloning its JSON tree.
#[derive(serde::Serialize)]
struct SessionRecord<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a str>,
    messages: &'a [Value],
    context: u64,
}

impl SessionRecord<'_> {
    fn encode(&self) -> Result<String, Error> {
        let mut bytes = Vec::new();
        if self.model.is_none() {
            bytes.push(b'\n');
        }
        serde_json::to_writer(&mut bytes, self).map_err(|e| e.to_string())?;
        Ok(String::from_utf8(bytes).map_err(|e| e.to_string())?)
    }
}

/// A conversation read back from its file.
#[derive(Default)]
struct Saved {
    messages: Vec<Value>,
    /// 0 for one saved before the context was.
    context: u64,
    /// How many of `messages` the file holds just as they are here; None when the file has to be
    /// written whole.
    on_disk: Option<usize>,
}

/// Reads a saved conversation: the whole of it as it last was written, then a record of the
/// messages each later save added.
fn load(path: &Path) -> Option<Saved> {
    let reader = BufReader::new(std::fs::File::open(path).ok()?);
    read_session(reader)
}

fn read_session(reader: impl std::io::Read) -> Option<Saved> {
    let mut records = serde_json::Deserializer::from_reader(reader).into_iter::<Value>();
    let mut first = records.next()?.ok()?;
    let Value::Array(mut messages) = first["messages"].take() else {
        return None;
    };
    let mut context = first["context"].as_u64().unwrap_or(0);
    let mut intact = true;
    for record in records {
        // A crash can cut the last record short: what came before it still counts.
        if record.as_ref().is_err_and(serde_json::Error::is_io) {
            return None;
        }
        let Ok(mut record) = record else {
            intact = false;
            break;
        };
        if let Value::Array(added) = record["messages"].take() {
            messages.extend(added);
        }
        context = record["context"].as_u64().unwrap_or(context);
    }
    // Repairs a conversation saved with a cut-off call, which every request would be refused for.
    for call in messages
        .iter_mut()
        .filter_map(|m| m.get_mut("tool_calls")?.as_array_mut())
        .flatten()
    {
        if let Some(arguments) = call["function"]["arguments"].as_str() {
            let kept = history_arguments(arguments);
            if kept != arguments {
                call["function"]["arguments"] = json!(kept);
                intact = false;
            }
        }
    }
    let saved = messages.len();
    let messages = close_calls(messages);
    intact &= messages.len() == saved;
    Some(Saved {
        on_disk: intact.then_some(saved),
        messages,
        context,
    })
}

/// A token count as the user reads it: "800,000" below a million, "5.2 million" from there.
fn tokens(count: u64) -> String {
    if count >= 1_000_000 {
        // Tenths of a million, rounded, so the count reads as "5.2 million".
        let tenths = (count + 50_000) / 100_000;
        let whole = tenths / 10;
        return match tenths % 10 {
            0 => format!("{whole} million"),
            tenth => format!("{whole}.{tenth} million"),
        };
    }
    let digits = count.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Gives every call a result, as endpoints refuse a conversation with a call left unanswered:
/// one saved partway through a step, as when the agent was stopped or crashed there, lacks the
/// results of the calls it never ran.
fn close_calls(messages: Vec<Value>) -> Vec<Value> {
    let mut closed = Vec::with_capacity(messages.len());
    let mut open: Vec<String> = Vec::new();
    for message in messages {
        if message["role"] == "tool" {
            open.retain(|id| message["tool_call_id"] != id.as_str());
        } else {
            closed.extend(
                open.drain(..)
                    .map(|id| json!({"role": "tool", "tool_call_id": id, "content": NOT_RUN})),
            );
        }
        if let Some(calls) = message["tool_calls"].as_array() {
            open = calls
                .iter()
                .filter_map(|c| c["id"].as_str().map(String::from))
                .collect();
        }
        closed.push(message);
    }
    closed.extend(
        open.into_iter()
            .map(|id| json!({"role": "tool", "tool_call_id": id, "content": NOT_RUN})),
    );
    closed
}

/// A call's arguments as the conversation keeps them: `{}` in place of arguments that are not a
/// JSON object, such as ones cut off at the output limit. Endpoints parse the history's calls and
/// refuse the whole request over one that does not parse; the call's result already tells the
/// model what went wrong.
fn history_arguments(arguments: &str) -> String {
    match serde_json::from_str::<Value>(arguments) {
        Ok(Value::Object(_)) => arguments.to_string(),
        _ => "{}".to_string(),
    }
}

pub(super) fn emit(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

/// Adds MCP tools to `tools`. Patchwork's own tools (and small external sets) go inline; large
/// external MCP catalogs are deferred behind two static tools (`search_mcp_tools` and
/// `call_mcp_tool`) so Turn-1 context stays small and KV prefix caches never shift mid-session.
fn populate_mcp_tools(request: &Request, tools: &mut Value) -> (bool, BTreeMap<String, usize>) {
    let Some(list) = tools.as_array_mut() else {
        return (false, BTreeMap::new());
    };
    let tool_entry = |t: &McpTool| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}});
    if request.dispatcher {
        list.extend(request.mcp_tools.iter().map(tool_entry));
        return (false, BTreeMap::new());
    }
    let own_server = crate::harness::mcp_proxy::OWN_SERVER;
    let mut external_count = 0usize;
    let mut external_bytes = 0usize;
    let mut external_servers: BTreeMap<String, usize> = BTreeMap::new();
    for t in &request.mcp_tools {
        if t.server == own_server {
            list.push(tool_entry(t));
        } else {
            external_count += 1;
            external_bytes += t.name.len() + t.description.len() + t.parameters.to_string().len();
            *external_servers.entry(t.server.clone()).or_default() += 1;
        }
    }
    if external_count == 0 {
        return (false, BTreeMap::new());
    }
    let defer = external_count > DIRECT_EXTERNAL_MCP_MAX_TOOLS
        || external_bytes > DIRECT_EXTERNAL_MCP_MAX_BYTES;
    if !defer {
        list.extend(
            request
                .mcp_tools
                .iter()
                .filter(|t| t.server != own_server)
                .map(tool_entry),
        );
        return (false, BTreeMap::new());
    }
    list.push(json!({
        "type": "function",
        "function": {
            "name": SEARCH_MCP_TOOL,
            "description": "Search available external MCP server tools by server name or keyword and return their exact names, descriptions, and JSON parameter schemas before calling them with call_mcp_tool.",
            "parameters": {
                "type": "object",
                "properties": {
                    "server": {"type": "string", "description": "Filter to one MCP server name"},
                    "query": {"type": "string", "description": "Space-separated keywords to match tool names and descriptions"},
                    "limit": {"type": "integer", "description": "Maximum tools to return (default 20, max 50)"}
                }
            }
        }
    }));
    list.push(json!({
        "type": "function",
        "function": {
            "name": CALL_MCP_TOOL,
            "description": "Invoke an external MCP tool discovered via search_mcp_tools.",
            "parameters": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Exact MCP tool name from search_mcp_tools (or server/tool)"},
                    "arguments": {"type": "object", "description": "Arguments matching the tool's parameter schema"}
                },
                "required": ["name"]
            }
        }
    }));
    (true, external_servers)
}

fn merge_user_content(existing: &mut Value, added: Value) {
    match (existing, added) {
        (Value::String(a), Value::String(b)) => {
            if !a.is_empty() && !b.is_empty() {
                a.push_str("\n\n");
            }
            a.push_str(&b);
        }
        (Value::Array(a), Value::Array(b)) => {
            a.extend(b);
        }
        (Value::Array(a), Value::String(b)) => {
            if !b.is_empty() {
                a.push(json!({"type": "text", "text": b}));
            }
        }
        (slot @ Value::String(_), Value::Array(mut b)) => {
            if let Value::String(a) = slot.take()
                && !a.is_empty()
            {
                b.insert(0, json!({"type": "text", "text": a}));
            }
            *slot = Value::Array(b);
        }
        (slot, added) => {
            *slot = added;
        }
    }
}
