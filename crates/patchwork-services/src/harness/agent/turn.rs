//! One turn: what Patchwork sends to start it, the loop that runs it, and the lines it writes.

// Rust guideline compliant 2026-10-09

use crate::harness::Error;
use super::prompt::system_prompt;
use super::request::Failure;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::harness::code::catalog::Catalog;
use crate::harness::hooks::AgentHook;
use patchwork_model::provider::AgentKind;
use patchwork_model::chats::AccessMode;

/// The argument that starts Patchwork's own binary as the API agent.
pub const BRIDGE_ARG: &str = "--api-bridge";

/// Steps of tool calls a turn takes when the opt-in step cap is enabled in Settings → Chat.
/// Each steering message starts the count again.
const MAX_STEPS: u32 = 200;

fn default_true() -> bool {
    true
}

/// The result of a call the turn ended before running.
const NOT_RUN: &str = "The turn was stopped before this call ran.";

const CONTINUE: &str = "(Your reply reached the output limit and was cut off. Continue exactly where it stopped, without repeating what you already wrote.)";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate option of the turn"
)]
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
    pub(super) root: String,
    pub(super) sessions_dir: String,
    pub(super) session_id: Option<String>,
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
    /// Carries on calling tools for as long as it takes, past `MAX_STEPS`. Defaults to `true`
    /// so the step cap is opt-in.
    #[serde(default = "default_true")]
    pub(super) unlimited_steps: bool,
    /// Tokens a turn may send and receive, across all its requests, before it stops and leaves the
    /// user to carry it on; 0 sets no limit.
    #[serde(default)]
    pub(super) token_limit: u64,
    /// Settings → Permissions has computer use on. The agent runs in its own process, which
    /// never loads the settings, so the turn carries it.
    #[serde(default)]
    pub(super) computer_use: bool,
    /// Settings → Permissions lets the agent see the screen, carried for the same reason.
    #[serde(default)]
    pub(super) see_screen: bool,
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
    match agent.turn() {
        Ok(()) => 0,
        // What the stop cut short is no error.
        Err(_) if agent.stopped() => 0,
        Err(message) => {
            emit(&json!({"type": "api.error", "message": message}));
            1
        }
    }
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
    pub(super) messages: Vec<Value>,
    /// Tokens of the last request and its reply, which the next request starts from; saved with
    /// the conversation, so a turn knows where the last one left off.
    pub(super) context: u64,
    /// Replies stream to Patchwork unless set, as while summarizing on the agent's own.
    pub(super) quiet: bool,
    /// The model's context window as the endpoint reports it; None until asked, once a turn.
    #[expect(
        clippy::option_option,
        reason = "None until asked, then the answer, which may be none"
    )]
    pub(super) model_window: Option<Option<u64>>,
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
    /// The last tool call, as its name and arguments, and how many times in a row it was made.
    pub(super) last_call: (String, u32),
    /// The step's reply stopped at the output limit, which is why a call's arguments can be cut off.
    pub(super) cut_off: bool,
    /// Each file the model read or wrote this turn, as its modified time and length then, so a
    /// write over a file that changed since is refused.
    pub(super) seen: HashMap<PathBuf, (SystemTime, u64)>,
    /// Results of the step's reads, run together ahead of the step's calls, by call id.
    pub(super) prefetched: HashMap<String, Result<String, Error>>,
    pub(super) http: ureq::Agent,
    pub(super) tools: Value,
    /// The tools a `code` script can call, by namespace and method.
    pub(super) catalog: Catalog,
    /// The `code` call whose script is making the call being run.
    pub(super) code_parent: Option<String>,
    /// The user denied the last call that asked.
    pub(super) denied: bool,
    /// Built once per turn, so every request starts the same and the provider's prompt cache
    /// keeps matching, even if the project's instructions file changes during the turn.
    pub(super) system: String,
}

impl Agent {
    fn new(request: Request, input: Receiver<Value>, stop: Arc<AtomicBool>) -> Self {
        let root = PathBuf::from(&request.root);
        let (session_id, existing) = match &request.session_id {
            Some(id) => (id.clone(), true),
            None => (uuid::Uuid::new_v4().to_string(), false),
        };
        let session_file = Path::new(&request.sessions_dir).join(format!("{session_id}.json"));
        let (messages, context) = if existing {
            load(&session_file).unwrap_or_default()
        } else {
            (Vec::new(), 0)
        };
        let http = ureq::Agent::config_builder()
            // Generous for a remote endpoint; a slower connect means it is unreachable.
            .timeout_connect(Some(Duration::from_secs(30)))
            // A reasoning model can think for minutes before its first token. The body has no
            // overall limit; `stream` stops a reply whose lines stop coming.
            .timeout_recv_response(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .build()
            .into();
        crate::harness::computer::set_enabled(
            request.computer_use && crate::harness::computer::available(),
        );
        crate::harness::computer::set_seeing(
            request.see_screen && crate::harness::computer::available(),
        );
        let mut tools = if request.dispatcher {
            json!([])
        } else {
            crate::harness::tools::definitions()
        };
        if let Some(list) = tools.as_array_mut() {
            list.extend(request.mcp_tools.iter().map(|t| {
                json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}})
            }));
        }
        let catalog = script_catalog(&tools, &request.mcp_tools);
        if !request.dispatcher
            && let Some(list) = tools.as_array_mut()
        {
            list.push(crate::harness::code::definition(&catalog));
        }
        let system = system_prompt(&request, &root);
        Agent {
            request,
            root,
            session_id,
            session_file,
            messages,
            context,
            quiet: false,
            model_window: None,
            input,
            review_sequence: 0,
            steers: Vec::new(),
            read_images: Vec::new(),
            closed: false,
            stop,
            last_call: (String::new(), 0),
            cut_off: false,
            seen: HashMap::new(),
            prefetched: HashMap::new(),
            http,
            tools,
            catalog,
            code_parent: None,
            denied: false,
            system,
        }
    }

    fn turn(&mut self) -> Result<(), Error> {
        if self.request.session_id.is_some() && !self.session_file.is_file() {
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
        self.messages
            .push(json!({"role": "user", "content": content}));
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
            if reply.reasoning_content && !reply.reasoning.is_empty() {
                message["reasoning_content"] = json!(reply.reasoning);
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

            // Saved after each result, so a turn that ends midway, even by a crash, keeps
            // what its calls did; `load` gives the calls it never ran a result.
            self.cut_off = reply.cut_off;
            for (i, call) in reply.calls.iter().enumerate() {
                let result = if self.stopped() {
                    NOT_RUN.to_string()
                } else {
                    if !self.prefetched.contains_key(&call.id) {
                        self.prefetch(&reply.calls[i..]);
                    }
                    self.call(call)
                };
                self.messages
                    .push(json!({"role": "tool", "tool_call_id": call.id, "content": result}));
                self.save()?;
            }
            if !self.read_images.is_empty() {
                let images = std::mem::take(&mut self.read_images);
                let content = self.user_content("The images read_file opened:", &images);
                self.messages
                    .push(json!({"role": "user", "content": content}));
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
                continue;
            }
            // A reply the output limit stopped mid-text continues from where it stopped.
            if reply.cut_off && reply.calls.is_empty() {
                self.messages
                    .push(json!({"role": "user", "content": CONTINUE}));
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
            if !self.request.unlimited_steps && steps >= MAX_STEPS {
                emit(&json!({"type": "api.text", "delta": format!(
                    "\n\n(Stopped after {MAX_STEPS} steps of tool calls. Send a message to continue.)"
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
            self.messages
                .push(json!({"role": "user", "content": content}));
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

    pub(super) fn save(&self) -> Result<(), Error> {
        let text = serde_json::to_string(&json!({
            "model": self.request.model,
            "messages": self.messages,
            "context": self.context,
        }))
        .map_err(|e| e.to_string())?;
        crate::platform::files::paths::write_private(&self.session_file, &text)
    }
}

/// A saved conversation and its context; 0 for one saved before the context was.
fn load(path: &Path) -> Option<(Vec<Value>, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let mut messages = v["messages"].as_array().cloned()?;
    // Repairs a conversation saved with a cut-off call, which every request would be refused for.
    for call in messages
        .iter_mut()
        .filter_map(|m| m["tool_calls"].as_array_mut())
        .flatten()
    {
        if let Some(arguments) = call["function"]["arguments"].as_str() {
            call["function"]["arguments"] = json!(history_arguments(arguments));
        }
    }
    Some((close_calls(messages), v["context"].as_u64().unwrap_or(0)))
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

/// The tools of `tools` as a `code` script calls them: Patchwork's own in `tools`, and each MCP
/// server's in a namespace of its own, by the tool's name on the server.
fn script_catalog(tools: &Value, mcp: &[McpTool]) -> Catalog {
    Catalog::new(tools.as_array().into_iter().flatten().map(|t| {
        let function = &t["function"];
        let name = function["name"].as_str().unwrap_or_default();
        let own = mcp.iter().find(|m| m.name == name);
        let server = own
            .map(|m| m.server.as_str())
            .filter(|server| *server != crate::harness::mcp_proxy::OWN_SERVER);
        (
            name,
            server,
            own.map_or(name, |m| m.tool.as_str()),
            function["description"].as_str().unwrap_or_default(),
            &function["parameters"],
        )
    }))
}

#[cfg(test)]
mod goal_review_tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, atomic::AtomicBool, mpsc};

    use serde_json::{Value, json};

    use super::{Agent, Request};

    #[test]
    fn review_uses_full_history_and_yields_to_a_steer() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("local listener");
        let addr = listener.local_addr().expect("listener address");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("model request");
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            reader.read_line(&mut request).expect("request line");
            assert!(request.starts_with("POST /v1/chat/completions "));
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("header");
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().expect("content length");
                }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).expect("request body");
            let body: Value = serde_json::from_slice(&bytes).expect("JSON request");
            assert_eq!(body["model"], "test-model");
            assert!(body.get("tools").is_none());
            let messages = body["messages"].as_array().expect("history");
            assert!(
                messages.iter().any(
                    |message| message["role"] == "tool" && message["content"] == "tests passed"
                )
            );
            assert!(
                messages
                    .last()
                    .and_then(|message| message["content"].as_str())
                    .expect("review prompt")
                    .contains("finish the work")
            );
            let chunk = json!({"choices": [{"delta": {"content": r#"{"verdict":"done","reason":"Tests pass"}"#}, "finish_reason": "stop"}]}).to_string();
            let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).expect("response");
        });
        let request: Request = serde_json::from_value(json!({
            "baseUrl": format!("http://{addr}/v1"), "model": "test-model", "provider": "test",
            "root": "/tmp", "sessionsDir": "/tmp", "text": "work", "imagesOk": true,
            "mode": "full-access"
        }))
        .expect("request");
        let (sender, input) = mpsc::channel();
        let mut agent = Agent::new(request, input, Arc::new(AtomicBool::new(false)));
        agent.messages = vec![
            json!({"role":"user", "content":"finish the work"}),
            json!({"role":"assistant", "content":"", "tool_calls":[{"id":"call", "type":"function", "function":{"name":"test", "arguments":"{}"}}]}),
            json!({"role":"tool", "tool_call_id":"call", "content":"tests passed"}),
        ];
        let history = agent.messages.clone();
        agent.review_sequence = 1;
        sender
            .send(json!({"type":"goal_review", "id": 1, "objective":null}))
            .expect("stale review request");
        sender
            .send(json!({"type":"goal_review", "id": 2, "objective":"finish the work"}))
            .expect("review request");
        sender
            .send(json!({"type":"steer", "text":"also check formatting"}))
            .expect("steer");
        assert!(agent.review_at_idle());
        assert_eq!(agent.messages, history);
        assert_eq!(agent.steers.len(), 1);
        assert!(!agent.quiet);
        server.join().expect("server finished");
    }

    #[test]
    fn no_goal_does_not_start_a_review() {
        let request: Request = serde_json::from_value(json!({
            "baseUrl": "http://127.0.0.1:1/v1", "model": "test", "provider": "test",
            "root": "/tmp", "sessionsDir": "/tmp", "text": "work", "imagesOk": true,
            "mode": "full-access"
        }))
        .expect("request");
        let (sender, input) = mpsc::channel();
        let mut agent = Agent::new(request, input, Arc::new(AtomicBool::new(false)));
        sender
            .send(json!({"type":"goal_review", "id": 1, "objective":null}))
            .expect("no goal");
        assert!(!agent.review_at_idle());
        assert!(agent.messages.is_empty());
    }
}
