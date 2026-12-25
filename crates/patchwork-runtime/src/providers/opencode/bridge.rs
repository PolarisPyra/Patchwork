//! Bridge that runs an OpenCode 2.x turn through a private `opencode serve`.
//!
//! The first stdin line is the turn, later lines are replies and steering messages, and stdout
//! carries the session's server events as JSON lines plus `bridge.*` lines.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use crate::platform::Error;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::providers::opencode::server::{Api, Server};

/// The argument that starts Patchwork's own binary as the bridge.
pub const BRIDGE_ARG: &str = "--opencode-bridge";

/// How long the server may take to print the address it listens on.
pub const START_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the server may take to load the folder's commands.
const COMMANDS_TIMEOUT: Duration = Duration::from_secs(3);

/// How long a freshly started server may take to finish initializing providers and models.
const MODELS_READY_TIMEOUT: Duration = Duration::from_secs(4);

/// Minimum extra context growth after a compaction before triggering another auto-compaction.
const COMPACT_HYSTERESIS_MIN: u64 = 4_096;

/// The turn, as the first stdin line.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// The `opencode` binary.
    pub bin: String,
    /// The project or chat folder the turn works in.
    pub root: String,
    pub session_id: Option<String>,
    /// `provider/model`.
    pub model: Option<String>,
    /// The model's variant, OpenCode's reasoning effort.
    pub effort: Option<String>,
    /// The OpenCode agent the turn runs as: `build`.
    pub agent: String,
    /// The session's permission rules; empty keeps OpenCode's own.
    pub permissions: Value,
    pub text: String,
    /// Images sent with the message.
    pub files: Vec<String>,
    /// A message that is only `/name` and its arguments.
    #[serde(default)]
    pub command: Option<SlashCommand>,
    /// Compacts the session once a step's context reaches this; 0 leaves it to OpenCode.
    #[serde(default)]
    pub compact_window: u64,
    /// The system prompt the user gave OpenCode in Settings.
    #[serde(default)]
    pub system_prompt: Option<String>,
}

const PROMPT_ENTRY: &str = "patchwork-platform-prompt";

#[derive(Debug, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    /// What follows the name, OpenCode's `$ARGUMENTS`.
    pub text: String,
}

/// Runs the bridge; the process exits with what this returns.
#[must_use]
pub fn run() -> i32 {
    let (tx, rx) = mpsc::channel();
    let mut first = String::new();
    let mut stdin = BufReader::new(std::io::stdin());
    if stdin.read_line(&mut first).unwrap_or(0) == 0 {
        emit(&json!({"type": "bridge.error", "message": "The OpenCode bridge got no turn"}));
        return 1;
    }
    let request: Request = match serde_json::from_str(&first) {
        Ok(request) => request,
        Err(e) => {
            emit(
                &json!({"type": "bridge.error", "message": format!("Bad turn for OpenCode: {e}")}),
            );
            return 1;
        }
    };
    let input = tx.clone();
    std::thread::spawn(move || {
        for line in stdin.lines() {
            let Ok(line) = line else { break };
            if input.send(Msg::Input(line)).is_err() {
                break;
            }
        }
    });
    match turn(&request, &tx, &rx) {
        Ok(()) => 0,
        Err(message) => {
            emit(&json!({"type": "bridge.error", "message": message.to_string()}));
            1
        }
    }
}

enum Msg {
    Input(String),
    Delivered(String),
    Ended,
    Reviewed(u64, Option<Value>),
    StepEnded(u64),
    CompactionStarted,
    CompactionEnded(bool),
    StreamClosed,
}

fn turn(request: &Request, tx: &Sender<Msg>, rx: &Receiver<Msg>) -> Result<(), Error> {
    let server = Server::start(request)?;
    let api = Api::new(&server.url, &server.password);
    let supported_variants = wait_for_model_variants(&api, request.model.as_deref());
    let chosen_model = model_ref(request, supported_variants.as_deref());
    let session_id = match &request.session_id {
        Some(id) if api.get(&format!("/api/session/{id}")).is_ok() => {
            if let Some(model) = chosen_model {
                api.post(
                    &format!("/api/session/{id}/model"),
                    &json!({ "model": model }),
                )?;
            }
            api.post(
                &format!("/api/session/{id}/agent"),
                &json!({ "agent": request.agent }),
            )?;
            id.clone()
        }
        Some(_) => {
            emit(&json!({"type": "bridge.session_lost"}));
            return Ok(());
        }
        None => {
            let mut body = json!({
                "agent": request.agent,
                "location": { "directory": request.root },
            });
            if let Some(model) = chosen_model {
                body["model"] = model;
            }
            let created = api.post("/api/session", &body)?;
            let id = created["data"]["id"]
                .as_str()
                .ok_or("OpenCode did not return a session")?
                .to_string();
            emit(&json!({"type": "bridge.session", "sessionID": id}));
            id
        }
    };
    api.patch(
        &format!("/api/session/{session_id}"),
        &json!({ "permissions": request.permissions }),
    )?;
    let entry =
        format!("/api/experimental/session/{session_id}/instructions/entries/{PROMPT_ENTRY}");
    match &request.system_prompt {
        Some(text) => {
            if let Err(e) = api.put(&entry, &json!({ "value": text })) {
                let _ = writeln!(
                    std::io::stderr(),
                    "OpenCode did not take the system prompt: {e}"
                );
            }
        }
        None => {
            let _ = api.delete(&entry);
        }
    }
    events(&api, &session_id, tx.clone())?;
    send(&api, &session_id, request)?;

    let mut steers = HashSet::new();
    let (mut compacting, mut ended, mut waiting) = (false, false, false);
    let mut compact_window = request.compact_window;
    let mut expect_post_compact_floor = false;
    let mut compacted_floor: Option<u64> = None;
    let mut generation = 0_u64;
    loop {
        let msg = if ended && compacting {
            rx.recv_timeout(COMPACTION_WAIT).ok()
        } else {
            rx.recv().ok()
        };
        let Some(msg) = msg else { return Ok(()) };
        match msg {
            Msg::Input(line) => {
                let value = serde_json::from_str::<Value>(&line).unwrap_or_default();
                if review_reply(&value, generation, waiting) {
                    let Some(objective) = value["objective"].as_str().map(String::from) else {
                        return Ok(());
                    };
                    let id = generation;
                    let api = api.clone();
                    let session_id = session_id.clone();
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        let result = review_goal(&api, &session_id, &objective);
                        let _ = tx.send(Msg::Reviewed(id, result));
                    });
                } else if value["type"] == "compact_window" {
                    compact_window = value["window"].as_u64().unwrap_or(0);
                    compacted_floor = None;
                } else if value["type"] != "goal_review" {
                    if value["type"] == "steer" {
                        generation = generation.saturating_add(1);
                        waiting = false;
                        compacted_floor = None;
                    }
                    command(&api, &session_id, &line, &mut steers);
                    if ended && !waiting && steers.is_empty() && !compacting {
                        waiting = true;
                        request_review(&mut generation);
                    }
                }
            }
            Msg::Delivered(id) => {
                if steers.remove(&id) {
                    ended = false;
                    waiting = false;
                    emit(&json!({"type": "bridge.steered"}));
                }
            }
            Msg::StepEnded(context) => {
                if expect_post_compact_floor {
                    expect_post_compact_floor = false;
                    compacted_floor = Some(context);
                } else if compact_window > 0 && !compacting && context >= compact_window {
                    let hysteresis = (compact_window / 4).max(COMPACT_HYSTERESIS_MIN);
                    let can_compact = compacted_floor
                        .is_none_or(|floor| context >= floor.saturating_add(hysteresis));
                    if can_compact {
                        compacting = true;
                        let api = api.clone();
                        let session_id = session_id.clone();
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            if let Err(message) =
                                api.post(&format!("/api/session/{session_id}/compact"), &json!({}))
                            {
                                log_error(&message.to_string());
                                let _ = tx.send(Msg::CompactionEnded(false));
                            }
                        });
                    }
                }
            }
            Msg::CompactionStarted => {
                compacting = true;
            }
            Msg::CompactionEnded(ok) => {
                compacting = false;
                if ok {
                    expect_post_compact_floor = true;
                }
                if ended && steers.is_empty() && !waiting {
                    waiting = true;
                    request_review(&mut generation);
                }
            }
            Msg::Ended if steers.is_empty() && !compacting && !waiting => {
                ended = true;
                waiting = true;
                request_review(&mut generation);
            }
            Msg::Ended => ended = true,
            Msg::Reviewed(id, result) if waiting && id == generation => {
                emit(&json!({"type": "bridge.goal_review", "result": result}));
                return Ok(());
            }
            Msg::Reviewed(_, _) => {}
            Msg::StreamClosed => return Err("OpenCode's event stream closed".into()),
        }
    }
}

/// Waits briefly for a freshly started server to finish initializing its provider catalog, and
/// returns the selected model's official variants when the catalog includes that model.
fn wait_for_model_variants(api: &Api, model: Option<&str>) -> Option<Vec<String>> {
    let started = std::time::Instant::now();
    let models = loop {
        let list = api
            .get("/api/model")
            .ok()
            .map(|body| crate::providers::opencode::config::parse_api_models(&body))
            .unwrap_or_default();
        if !list.is_empty() || started.elapsed() >= MODELS_READY_TIMEOUT {
            break list;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let wanted = model?;
    models
        .into_iter()
        .find(|m| m.id.as_deref() == Some(wanted))
        .and_then(|m| m.efforts)
}

fn review_reply(value: &Value, generation: u64, waiting: bool) -> bool {
    waiting && value["type"] == "goal_review" && value["id"] == generation
}

fn request_review(generation: &mut u64) {
    *generation = generation.saturating_add(1);
    emit(&json!({"type": "bridge.goal_review_requested", "id": *generation}));
}

const COMPACTION_WAIT: Duration = Duration::from_secs(300);

fn review_goal(api: &Api, session_id: &str, objective: &str) -> Option<Value> {
    let prompt = crate::providers::core::goal_review_prompt(objective);
    for _ in 0..2 {
        let response = api.post(
            &format!("/api/session/{session_id}/generate"),
            &json!({"prompt": prompt}),
        );
        if response
            .as_ref()
            .err()
            .is_some_and(|error| error.to_string().contains(" (404"))
        {
            return Some(json!({"verdict": "unsupported"}));
        }
        let Some(text) = response.ok().and_then(|value| {
            value["data"]["text"]
                .as_str()
                .or_else(|| value["text"].as_str())
                .map(String::from)
        }) else {
            continue;
        };
        if let Some(value) = crate::providers::core::parse_goal_review(&text) {
            return Some(value);
        }
    }
    None
}

fn send(api: &Api, session_id: &str, request: &Request) -> Result<(), Error> {
    let known = match &request.command {
        Some(command) if command.name != "compact" => commands(api),
        _ => {
            let api = api.clone();
            std::thread::spawn(move || commands(&api));
            Vec::new()
        }
    };
    let (route, body) = match &request.command {
        Some(command) if command.name == "compact" => ("compact", json!({})),
        Some(command) if known.contains(&command.name) => (
            "command",
            json!({ "name": command.name, "text": command.text }),
        ),
        _ => ("prompt", prompt_body(&request.text, &request.files)),
    };
    api.post(&format!("/api/session/{session_id}/{route}"), &body)
        .map(drop)
}

fn commands(api: &Api) -> Vec<String> {
    let started = std::time::Instant::now();
    let list = loop {
        let Ok(listed) = api.get("/api/command") else {
            return Vec::new();
        };
        let list = listed["data"].as_array().cloned().unwrap_or_default();
        if !list.is_empty() || started.elapsed() > COMMANDS_TIMEOUT {
            break list;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    emit(&json!({"type": "bridge.commands", "commands": list}));
    list.iter()
        .filter_map(|c| c["name"].as_str().map(String::from))
        .collect()
}

fn command(api: &Api, session_id: &str, line: &str, steers: &mut HashSet<String>) {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return;
    };
    let request = v["requestID"].as_str().unwrap_or_default();
    let result = match v["type"].as_str() {
        Some("permission") => api
            .post(
                &format!("/api/session/{session_id}/permission/{request}/reply"),
                &json!({ "decision": v["decision"], "message": v["message"] }),
            )
            .map(drop),
        Some("question") => api
            .post(
                &format!("/api/session/{session_id}/question/{request}/reply"),
                &json!({ "answers": v["answers"] }),
            )
            .map(drop),
        Some("question_reject") => api
            .post(
                &format!("/api/session/{session_id}/question/{request}/reject"),
                &json!({}),
            )
            .map(drop),
        Some("form") => api
            .post(
                &format!("/api/session/{session_id}/form/{request}/reply"),
                &json!({ "answer": v["answer"] }),
            )
            .map(drop),
        Some("form_cancel") => api
            .delete(&format!("/api/session/{session_id}/form/{request}"))
            .map(drop),
        Some("steer") => {
            let files: Vec<String> = v["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f.as_str().map(String::from))
                .collect();
            let text = v["text"].as_str().unwrap_or_default();
            match api.post(
                &format!("/api/session/{session_id}/prompt"),
                &prompt_body(text, &files),
            ) {
                Ok(sent) => {
                    if let Some(id) = sent["data"]["id"].as_str() {
                        steers.insert(id.to_string());
                    }
                    Ok(())
                }
                Err(message) => {
                    emit(&json!({"type": "bridge.steer_rejected", "message": message.to_string()}));
                    Ok(())
                }
            }
        }
        Some("interrupt") => api
            .post(&format!("/api/session/{session_id}/interrupt"), &json!({}))
            .map(drop),
        _ => Ok(()),
    };
    if let Err(message) = result {
        log_error(&message.to_string());
    }
}

fn prompt_body(text: &str, files: &[String]) -> Value {
    let files: Vec<Value> = files
        .iter()
        .map(|path| {
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
            let normalized = path.replace('\\', "/");
            let uri = if normalized.starts_with('/') {
                format!("file://{normalized}")
            } else {
                format!("file:///{normalized}")
            };
            json!({ "uri": uri, "name": name })
        })
        .collect();
    json!({ "text": text, "files": files, "delivery": "steer" })
}

fn model_ref(request: &Request, supported_variants: Option<&[String]>) -> Option<Value> {
    let (provider, model) = request.model.as_deref()?.split_once('/')?;
    let mut model = json!({ "providerID": provider, "id": model });
    if let Some(effort) = &request.effort
        && supported_variants.is_none_or(|list| list.iter().any(|v| v == effort))
    {
        model["variant"] = json!(effort);
    }
    Some(model)
}

fn events(api: &Api, session_id: &str, tx: Sender<Msg>) -> Result<(), Error> {
    let response = api.stream("/api/event")?;
    let session_id = session_id.to_string();
    std::thread::spawn(move || {
        let mut tools: HashMap<String, (String, Value)> = HashMap::new();
        for line in BufReader::new(response).lines() {
            let Ok(line) = line else { break };
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let Ok(mut event) = serde_json::from_str::<Value>(data.trim()) else {
                continue;
            };
            let owner = event["data"]["sessionID"]
                .as_str()
                .or_else(|| event["data"]["form"]["sessionID"].as_str());
            if owner != Some(&session_id) {
                continue;
            }
            let kind = event["type"].as_str().unwrap_or_default().to_string();
            let call = event["data"]["id"].as_str().unwrap_or_default().to_string();
            match kind.as_str() {
                "session.tool.input.started" => {
                    let name = event["data"]["name"].as_str().unwrap_or_default();
                    tools.insert(call, (name.into(), Value::Null));
                    continue;
                }
                "session.tool.called" => {
                    let entry = tools.entry(call).or_default();
                    entry.1 = event["data"]["input"].clone();
                    event["data"]["name"] = json!(entry.0);
                }
                "session.tool.success" | "session.tool.failed" => {
                    if let Some((name, input)) = tools.remove(&call) {
                        event["data"]["name"] = json!(name);
                        event["data"]["input"] = input;
                    }
                }
                "session.step.ended" => {
                    let tokens = &event["data"]["tokens"];
                    let count = |v: &Value| v.as_u64().unwrap_or(0);
                    let context = count(&tokens["input"])
                        + count(&tokens["cache"]["read"])
                        + count(&tokens["cache"]["write"]);
                    let _ = tx.send(Msg::StepEnded(context));
                }
                "session.compaction.started" => {
                    let _ = tx.send(Msg::CompactionStarted);
                }
                "session.compaction.ended" => {
                    let _ = tx.send(Msg::CompactionEnded(true));
                }
                "session.compaction.failed" => {
                    let _ = tx.send(Msg::CompactionEnded(false));
                }
                "session.inbox.delivered" => {
                    if let Some(id) = event["data"]["inboxID"].as_str() {
                        let _ = tx.send(Msg::Delivered(id.to_string()));
                    }
                }
                _ => {}
            }
            emit(&event);
            if kind.starts_with("session.execution.") && kind != "session.execution.started" {
                let _ = tx.send(Msg::Ended);
            }
        }
        let _ = tx.send(Msg::StreamClosed);
    });
    Ok(())
}

fn emit(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

pub fn log_error(message: &str) {
    let _ = writeln!(std::io::stderr(), "opencode bridge: {message}");
}
