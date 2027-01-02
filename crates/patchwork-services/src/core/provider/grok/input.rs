//! What Patchwork sends Grok's ACP server (`grok agent stdio`): the handshake, session requests,
//! prompts, model and effort changes, steering and approval answers.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::core::chats::{AccessMode, Attachment, AttachmentKind};
use crate::core::provider::{Image, Parsed, TurnSpec, acp, prompt};

use crate::providers::grok::probe::client_info;

/// Request id of `initialize`.
pub(super) const INIT_REQUEST: u64 = 1;

/// Request id of `session/new`.
pub(super) const SESSION_REQUEST: u64 = 2;

/// Request id of `session/load`, for a chat with a saved session.
pub(super) const LOAD_REQUEST: &str = "session-load";

/// Request id of `session/set_config_option` for the model.
pub(super) const MODEL_REQUEST: u64 = 4;

/// Request id of `session/set_config_option` for the reasoning effort.
pub(super) const EFFORT_REQUEST: u64 = 5;

/// First JSON-RPC request id for `session/prompt`; each prompt increments from here.
pub(super) const PROMPT_REQUEST: u64 = 6;

/// Monotonic id generator so every `session/prompt` in a warm ACP process is distinct.
static NEXT_PROMPT_ID: AtomicU64 = AtomicU64::new(PROMPT_REQUEST);

/// Largest attached text file sent along with the prompt; a bigger one is left for Grok to read.
const MAX_TEXT_ATTACHMENT_BYTES: u64 = 1024 * 1024;

pub(super) fn next_prompt_id() -> u64 {
    NEXT_PROMPT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Command-line arguments for a Grok turn: its local ACP server on stdio.
///
/// `--no-leader` keeps each chat's agent in its own process, so no other Grok window or shared
/// daemon on the machine can take over the session, and permission requests always reach
/// Patchwork.
#[must_use]
pub fn turn_args(_spec: &TurnSpec) -> Vec<String> {
    ["agent", "--no-leader", "stdio"].map(String::from).to_vec()
}

/// Environment for a Grok turn. An added account's `GROK_HOME` is applied by the accounts
/// module at launch, after everything else.
#[must_use]
pub fn turn_env(_spec: &TurnSpec) -> Vec<(&'static str, String)> {
    Vec::new()
}

/// The handshake sent on stdin when the Grok process starts. The session is opened once Grok
/// answers the handshake and reports whether the CLI is signed in.
#[must_use]
pub fn turn_input(_spec: &TurnSpec) -> Vec<String> {
    let init = json!({
        "jsonrpc": "2.0",
        "id": INIT_REQUEST,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientInfo": client_info(),
            // Keep fs/terminal false so Grok runs its own workspace diff and shell tools.
            "clientCapabilities": {
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
            },
        },
    });
    vec![init.to_string()]
}

/// The MCP servers a session starts with: Patchwork's own tools on this machine, and none for a
/// remote project whose Grok runs on the SSH host and cannot start them.
fn mcp_servers(spec: &TurnSpec) -> Value {
    if spec.host.is_some() {
        json!([])
    } else {
        crate::core::mcp::overrides::acp_servers(spec.agent, spec.root, spec.chat_id)
    }
}

/// The session `_meta` for a new or loaded session: Grok's own auto-review mode when the chat
/// runs in Patchwork's Auto mode. Every other access mode is decided at Patchwork's approval
/// layer, so Grok never runs in always-approve (`yoloMode`) behind Patchwork's rules.
fn session_meta(spec: &TurnSpec) -> Option<Value> {
    (spec.mode == AccessMode::Auto).then(|| json!({"autoMode": true}))
}

/// Builds `session/new` with the workspace root and Patchwork's MCP tools.
pub(super) fn new_session_request(spec: &TurnSpec) -> Value {
    let mut params = json!({"cwd": spec.root, "mcpServers": mcp_servers(spec)});
    if let Some(meta) = session_meta(spec) {
        params["_meta"] = meta;
    }
    json!({
        "jsonrpc": "2.0",
        "id": SESSION_REQUEST,
        "method": "session/new",
        "params": params,
    })
}

/// Builds `session/load` for `session_id`, which Grok answers once it has replayed the session.
pub(super) fn load_request(spec: &TurnSpec, session_id: &str) -> Value {
    let mut params = json!({
        "sessionId": session_id,
        "cwd": spec.root,
        "mcpServers": mcp_servers(spec),
    });
    if let Some(meta) = session_meta(spec) {
        params["_meta"] = meta;
    }
    json!({
        "jsonrpc": "2.0",
        "id": LOAD_REQUEST,
        "method": "session/load",
        "params": params,
    })
}

/// What the chat wants Grok's session to run with.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
}

/// The `session/set_config_option` requests that bring a session's model and reasoning effort
/// from `config` (the session's `configOptions`) to `wanted`, in the order to send them.
#[must_use]
pub fn configure(session_id: &str, wanted: Wanted<'_>, config: &Value) -> Vec<String> {
    let option = |category: &str| {
        config.as_array().into_iter().flatten().find(|opt| {
            opt["id"] == category
                || opt["category"] == category
                || (category == "thought_level"
                    && matches!(opt["id"].as_str(), Some("reasoning_effort" | "effort")))
        })
    };
    let current = |category: &str| option(category).and_then(|opt| opt["currentValue"].as_str());
    let offered = |category: &str, wanted: &str| {
        option(category)
            .map(|opt| acp::flatten_config_options(&opt["options"]))
            .into_iter()
            .flatten()
            .any(|entry| entry["value"].as_str() == Some(wanted))
    };
    let set = |id: u64, category: &str, value: &str| {
        let config_id = option(category)
            .and_then(|opt| opt["id"].as_str())
            .unwrap_or(category);
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/set_config_option",
            "params": {"sessionId": session_id, "configId": config_id, "value": value},
        })
        .to_string()
    };
    let mut out = Vec::new();
    if let Some(model) = wanted.model
        && current("model") != Some(model)
        && offered("model", model)
    {
        out.push(set(MODEL_REQUEST, "model", model));
    }
    if let Some(effort) = wanted.effort
        && current("thought_level") != Some(effort)
        && offered("thought_level", effort)
    {
        out.push(set(EFFORT_REQUEST, "thought_level", effort));
    }
    out
}

/// Applies the session's model and effort, then sends `session/prompt`.
pub(super) fn begin(spec: &TurnSpec, session_id: &str, session_result: &Value) -> Vec<Parsed> {
    let config = session_result["configOptions"].clone();
    let wanted = Wanted {
        model: spec.model,
        effort: spec.effort,
    };
    let mut lines: Vec<Parsed> = configure(session_id, wanted, &config)
        .into_iter()
        .map(Parsed::Send)
        .collect();
    let mut text = acp::own_command(spec.agent, prompt(spec));
    // Grok takes no system prompt at launch, so a new session's first message carries
    // Patchwork's instructions.
    if spec.session_id.is_none()
        && let Some(instructions) = spec.instructions.filter(|i| !i.trim().is_empty())
    {
        text = format!("{instructions}\n\n{text}");
    }
    let line = prompt_request(
        next_prompt_id(),
        session_id,
        &prompt_blocks(&text, spec.attachments, spec.images),
    );
    let line = if let Some(host) = spec.host {
        match crate::core::system::ssh::mirrored(host, &line) {
            Ok(mirrored) => mirrored,
            Err(error) => {
                log::warn!(error:% = error; "failed to mirror SSH attachments for Grok prompt: {{error}}");
                line
            }
        }
    } else {
        line
    };
    lines.push(Parsed::Send(line));
    vec![Parsed::AgentConfig(config), Parsed::SendInOrder(lines)]
}

/// Builds ACP content blocks for a prompt: its text, the images, each attached text file's
/// contents, and a link to each attached PDF. Grok's `embeddedContext` and image capability
/// accept all of them.
fn prompt_blocks(text: &str, attachments: &[Attachment], images: &[Image]) -> Vec<Value> {
    let mut blocks = Vec::new();
    if !text.is_empty() {
        blocks.push(json!({"type": "text", "text": text}));
    }
    for img in images {
        blocks.push(json!({
            "type": "image",
            "mimeType": img.media_type,
            "data": img.data,
        }));
    }
    blocks.extend(
        attachments
            .iter()
            .filter(|a| a.kind == AttachmentKind::File)
            .filter_map(file_block),
    );
    blocks
}

/// The content block for an attached file: a link for a PDF, which Grok reads itself, or the
/// text of a UTF-8 text file. None for any other file.
fn file_block(attachment: &Attachment) -> Option<Value> {
    let uri = url::Url::from_file_path(&attachment.path).ok()?.to_string();
    let size = std::fs::metadata(&attachment.path).ok()?.len();
    let pdf = std::path::Path::new(&attachment.path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    if pdf {
        return Some(json!({
            "type": "resource_link",
            "uri": uri,
            "name": attachment.name,
            "mimeType": "application/pdf",
            "size": size,
        }));
    }
    if size > MAX_TEXT_ATTACHMENT_BYTES {
        return None;
    }
    let text = String::from_utf8(std::fs::read(&attachment.path).ok()?).ok()?;
    if text.contains('\0') {
        return None;
    }
    Some(json!({
        "type": "resource",
        "resource": {"uri": uri, "mimeType": "text/plain", "text": text},
    }))
}

/// Sends a new prompt into an idle, already-initialized Grok session with a fresh request id.
#[must_use]
pub fn prompt_input(
    session_id: &str,
    text: &str,
    attachments: &[Attachment],
    images: &[Image],
) -> String {
    prompt_request(
        next_prompt_id(),
        session_id,
        &prompt_blocks(text, attachments, images),
    )
}

fn prompt_request(id: u64, session_id: &str, blocks: &[Value]) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/prompt",
        "params": {"sessionId": session_id, "prompt": blocks},
    })
    .to_string()
}

/// Cancels the active prompt with the standard ACP `session/cancel` notification.
#[must_use]
pub fn interrupt(session_id: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "session/cancel",
        "params": {"sessionId": session_id},
    })
    .to_string()
}

/// Answers one of Grok's requests: a `session/request_permission` decision, a question, or a
/// plan approval.
#[must_use]
pub fn approval_reply(
    reply: &Value,
    allow: bool,
    answers: &HashMap<String, Vec<String>>,
) -> String {
    let id = &reply["id"];
    let result = match reply["kind"].as_str() {
        Some("question") => {
            if allow {
                let mut answered = serde_json::Map::new();
                if let Some(questions) = reply["questions"].as_object() {
                    for (question_id, text) in questions {
                        let Some(text) = text.as_str() else {
                            continue;
                        };
                        let Some(picked) =
                            answers.get(question_id).filter(|picked| !picked.is_empty())
                        else {
                            continue;
                        };
                        answered.insert(text.to_string(), json!(picked));
                    }
                }
                if answered.is_empty() {
                    json!({"outcome": "cancelled"})
                } else {
                    json!({"outcome": "accepted", "answers": answered})
                }
            } else {
                json!({"outcome": "cancelled"})
            }
        }
        Some("plan") => {
            if allow {
                json!({"outcome": "approved"})
            } else {
                json!({"outcome": "cancelled"})
            }
        }
        _ => {
            let option = if allow {
                reply["allow_option"].as_str()
            } else {
                reply["deny_option"].as_str()
            };
            match option {
                Some(option) => json!({
                    "outcome": {"outcome": "selected", "optionId": option},
                }),
                None => json!({"outcome": {"outcome": "cancelled"}}),
            }
        }
    };
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}
