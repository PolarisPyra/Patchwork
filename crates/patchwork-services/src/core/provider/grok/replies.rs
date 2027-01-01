//! Answers to Patchwork's own JSON-RPC requests to Grok: the handshake, sessions, model and
//! effort changes, and finished prompts.

use serde_json::Value;

use crate::core::chats::TokenUsage;
use crate::core::provider::{Parsed, TurnSpec};
use crate::providers::grok::probe::auth_required;

use super::input::{
    EFFORT_REQUEST, INIT_REQUEST, LOAD_REQUEST, MODEL_REQUEST, PROMPT_REQUEST, SESSION_REQUEST,
    begin, load_request, new_session_request,
};
use super::updates::CONTEXT_REQUEST;

pub(super) fn handle_response(
    id: &Value,
    v: &Value,
    spec: &TurnSpec,
    message_id: &str,
    out: &mut Vec<Parsed>,
) {
    let error = v.get("error").filter(|e| !e.is_null());
    let error_msg = error.and_then(|e| e["message"].as_str());
    let error_code = error.and_then(|e| e["code"].as_i64());

    if id == INIT_REQUEST {
        if let Some(msg) = error_msg {
            out.extend([Parsed::Error(msg.into()), Parsed::Finished]);
        } else {
            out.extend(open_session(spec, &v["result"]));
        }
        return;
    }

    let loaded = id.as_str() == Some(LOAD_REQUEST);
    if id == SESSION_REQUEST || loaded {
        if loaded {
            out.push(Parsed::Replaying(false));
        }
        if let Some(msg) = error_msg {
            if auth_required(error_code, msg) {
                out.extend([Parsed::Error(sign_in_message()), Parsed::Finished]);
            } else if loaded && session_missing(msg) {
                // A saved session Grok no longer has starts afresh with Patchwork's history.
                out.extend([Parsed::SessionLost, Parsed::Finished]);
            } else {
                out.extend([Parsed::Error(msg.into()), Parsed::Finished]);
            }
            return;
        }
        let session_id = v["result"]["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .or(spec.session_id.filter(|_| loaded))
            .filter(|id| !id.is_empty());
        if let Some(session_id) = session_id {
            out.push(Parsed::SessionId(session_id.into()));
            out.extend(begin(spec, session_id, &v["result"]));
        } else {
            out.extend([
                Parsed::Error("Grok did not return a session id".into()),
                Parsed::Finished,
            ]);
        }
        return;
    }

    if id == MODEL_REQUEST || id == EFFORT_REQUEST {
        // A model Grok refuses ends the turn; an effort it refuses keeps its own.
        if id == MODEL_REQUEST
            && let Some(msg) = error_msg
        {
            out.extend([Parsed::Error(msg.into()), Parsed::Finished]);
            return;
        }
        let config = &v["result"]["configOptions"];
        if config.is_array() {
            out.push(Parsed::AgentConfig(config.clone()));
        }
        out.push(Parsed::SendNext);
        return;
    }

    if let Some(prompt_id) = id.as_u64().filter(|&n| n >= PROMPT_REQUEST) {
        if let Some(msg) = error_msg {
            let msg = if auth_required(error_code, msg) {
                sign_in_message()
            } else {
                msg.into()
            };
            out.extend([Parsed::Error(msg), Parsed::Finished]);
            return;
        }
        let result = &v["result"];
        emit_usage(result, prompt_id, message_id, out);
        out.extend(stop_reason(result["stopReason"].as_str()));
        out.push(Parsed::Finished);
    }
}

/// What Grok is sent once it answers `initialize`: `session/load` for a chat with a saved
/// session when Grok can load one, else a new session.
fn open_session(spec: &TurnSpec, init: &Value) -> Vec<Parsed> {
    let Some(session_id) = spec.session_id else {
        return vec![Parsed::Send(new_session_request(spec).to_string())];
    };
    if init["agentCapabilities"]["loadSession"] == true {
        vec![
            Parsed::Replaying(true),
            Parsed::Send(load_request(spec, session_id).to_string()),
        ]
    } else {
        vec![Parsed::SessionLost, Parsed::Finished]
    }
}

/// Records the tokens and context a finished prompt reports.
fn emit_usage(result: &Value, prompt_id: u64, message_id: &str, out: &mut Vec<Parsed>) {
    let meta = &result["_meta"];
    let model = meta["modelId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(String::from);

    let usage = &meta["usage"];
    if usage.is_object() {
        let count = |key: &str| usage[key].as_u64().unwrap_or(0);
        let cached_read = count("cachedReadTokens");
        let cached_write = count("cacheCreationTokens");
        let input_tokens = count("inputTokens");
        let output_tokens = count("outputTokens");
        let total_tokens = count("totalTokens");
        if input_tokens > 0 || output_tokens > 0 || total_tokens > 0 {
            // Grok's input count includes the cached part; Patchwork keeps it apart.
            let input = input_tokens.saturating_sub(cached_read);
            // `costUsdTicks` is 10^10 ticks per US dollar, so a millionth of a dollar is 10^4.
            let cost_micros = usage["costUsdTicks"].as_u64().map(|ticks| ticks / 10_000);
            out.push(Parsed::RequestUsage {
                request_id: format!("acp-prompt-{prompt_id}"),
                usage: TokenUsage {
                    input,
                    cache_read: cached_read,
                    cache_write: cached_write,
                    output: output_tokens,
                    cost_micros,
                    ..Default::default()
                },
                top_level: true,
                model: model.clone(),
            });
        }
    }

    if let Some(context) = meta["totalTokens"].as_u64().filter(|&total| total > 0) {
        let window = model.as_deref().and_then(|id| {
            crate::providers::grok::probe::models_in(None)
                .into_iter()
                .find(|option| option.id.as_deref() == Some(id))
                .and_then(|option| option.context_window)
        });
        out.push(Parsed::RequestUsage {
            request_id: format!("{CONTEXT_REQUEST}{message_id}"),
            usage: TokenUsage {
                context,
                context_window: window,
                ..Default::default()
            },
            top_level: true,
            model,
        });
    }
}

/// What to do when Grok says it is not signed in.
fn sign_in_message() -> String {
    "Grok is not signed in. Run `grok login` in a terminal or sign in under Settings → Accounts, \
     then try again."
        .into()
}

/// Whether a `session/load` error says Grok has no such session.
fn session_missing(message: &str) -> bool {
    let lower = message.to_lowercase();
    [
        "not found",
        "no such session",
        "does not exist",
        "unknown session",
        "failed to read session",
        "couldn't find session",
    ]
    .iter()
    .any(|term| lower.contains(term))
}

/// What a prompt's ACP `stopReason` adds before it ends: nothing for a normal end or a stop.
fn stop_reason(reason: Option<&str>) -> Option<Parsed> {
    let error = match reason? {
        "refusal" => "Grok's model refused to answer.",
        "max_tokens" => "Grok's reply reached the model's output limit and was cut off.",
        "max_turn_requests" => {
            "Grok reached its limit of model requests for one reply. Send a message to continue."
        }
        _ => return None,
    };
    Some(Parsed::Error(error.into()))
}
