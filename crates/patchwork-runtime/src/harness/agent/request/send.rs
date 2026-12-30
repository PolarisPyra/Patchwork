//! Sending a request and reading the stream of its reply.

use super::watch::emit_usage;
use super::watch::Speed;
use super::types::STOP_POLL;
use super::types::STOPPED;
use super::types::Call;
use super::watch::retry_delay;
use super::watch::parse_retry_after;
use super::types::StreamError;
use super::types::MAX_ATTEMPTS;
use super::body::Messages;
use super::body::Body;
use super::types::Failure;
use super::types::ReasoningField;
use super::types::Reply;
use crate::harness::Error;
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use serde_json::{Value, json};
use crate::harness::agent::context::CONTEXT_PHRASES;
use crate::harness::agent::{Agent, Request, emit};

/// The highest index a streamed tool call may carry.
const MAX_CALL_INDEX: u64 = 255;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocalEngine {
    LmStudio,
    LlamaCpp,
    Strata,
    Ollama,
    OpenAiCompat,
}

fn url_port(base_url: &str) -> Option<u16> {
    let (_, rest) = base_url.split_once("://")?;
    let authority = rest.split('/').next()?;
    let (_, port) = authority.rsplit_once(':')?;
    if port.contains(']') {
        return None;
    }
    port.parse().ok()
}

fn detect_local_engine(preset: &str, provider: &str, base_url: &str) -> Option<LocalEngine> {
    match preset.to_ascii_lowercase().as_str() {
        "lmstudio" | "lm-studio" | "lm_studio" => return Some(LocalEngine::LmStudio),
        "strata" => return Some(LocalEngine::Strata),
        "ollama" => return Some(LocalEngine::Ollama),
        "llamacpp" | "llama-cpp" | "llama_cpp" | "llama.cpp" => return Some(LocalEngine::LlamaCpp),
        "vllm" => return Some(LocalEngine::OpenAiCompat),
        _ => {}
    }
    let name = provider.to_ascii_lowercase();
    if name.contains("lm studio") || name.contains("lmstudio") {
        return Some(LocalEngine::LmStudio);
    }
    if name.contains("strata") {
        return Some(LocalEngine::Strata);
    }
    if name.contains("ollama") {
        return Some(LocalEngine::Ollama);
    }
    if name.contains("llama.cpp") || name.contains("llamacpp") || name.contains("llama-cpp") {
        return Some(LocalEngine::LlamaCpp);
    }
    if name.contains("vllm") {
        return Some(LocalEngine::OpenAiCompat);
    }
    match url_port(base_url) {
        Some(11434) => Some(LocalEngine::Ollama),
        Some(1234) => Some(LocalEngine::LmStudio),
        Some(47831 | 8791) => Some(LocalEngine::Strata),
        Some(8080 | 8081) => Some(LocalEngine::LlamaCpp),
        Some(8000) => Some(LocalEngine::OpenAiCompat),
        _ => None,
    }
}

struct WindowProbe {
    base_url: String,
    api_key: Option<String>,
    headers: HashMap<String, String>,
    model: String,
    provider: String,
    preset: String,
    local: bool,
}

/// Starts probing the model's context window on a background thread so it overlaps with session
/// setup and Turn 1 generation instead of blocking time-to-first-token.
pub(in crate::harness::agent) fn spawn_endpoint_window(
    http: ureq::Agent,
    request: &Request,
) -> std::thread::JoinHandle<Option<u64>> {
    let probe = WindowProbe {
        base_url: request.base_url.clone(),
        api_key: request.api_key.clone(),
        headers: request.headers.clone(),
        model: request.model.clone(),
        provider: request.provider.clone(),
        preset: request.preset.clone(),
        local: request.local,
    };
    std::thread::spawn(move || probe_endpoint_window(&http, &probe))
}

/// The model's context window as the endpoint reports it: the size LM Studio, Strata, llama.cpp,
/// or Ollama loaded the model with (which can be far below its training maximum), or what `/models`
/// lists for it (vLLM's `max_model_len`, OpenRouter's `context_length`, Groq's `context_window`).
/// None when the endpoint does not say.
fn probe_endpoint_window(http: &ureq::Agent, probe: &WindowProbe) -> Option<u64> {
    let base = probe.base_url.trim_end_matches('/');
    let get = |url: &str| -> Option<Value> {
        let mut request = http
            .get(url)
            .config()
            // A model listing is small; past this, the window is left unknown rather than holding up the turn.
            .timeout_global(Some(Duration::from_secs(5)))
            .build();
        if let Some(key) = &probe.api_key {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        for (name, value) in &probe.headers {
            request = request.header(name, value);
        }
        let mut response = request.call().ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.body_mut().read_json().ok()
    };
    let post = |url: &str, payload: &Value| -> Option<Value> {
        let mut request = http
            .post(url)
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build();
        if let Some(key) = &probe.api_key {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        for (name, value) in &probe.headers {
            request = request.header(name, value);
        }
        let mut response = request.send(payload.to_string().as_str()).ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.body_mut().read_json().ok()
    };
    let model = probe.model.as_str();
    let origin = base.strip_suffix("/v1").unwrap_or(base);

    let probe_lm_studio = || {
        // LM Studio reports the loaded context window per model.
        get(&format!("{origin}/api/v0/models/{model}"))
            .and_then(|v| v["loaded_context_length"].as_u64())
            .filter(|&n| n > 0)
    };
    let probe_llama_cpp = || {
        // llama.cpp and Strata's terminal server report the active context window in `/props`.
        get(&format!("{origin}/props"))
            .and_then(|v| v["default_generation_settings"]["n_ctx"].as_u64())
            .filter(|&n| n > 0)
    };
    let probe_strata = || {
        // Strata's terminal server also reports the active context window in `/health`.
        get(&format!("{origin}/health"))
            .filter(|v| v["service"] == "strata")
            .and_then(|v| v["max_context"].as_u64())
            .filter(|&n| n > 0)
    };
    let probe_ollama = || {
        // Ollama reports the running model's effective context length in `/api/ps`.
        if let Some(running) = get(&format!("{origin}/api/ps"))
            .and_then(|v| v["models"].as_array().cloned())
            .and_then(|models| {
                models.into_iter().find_map(|m| {
                    let matches = m["name"] == model
                        || m["model"] == model
                        || m["name"].as_str().and_then(|n| n.strip_suffix(":latest"))
                            == Some(model);
                    matches
                        .then(|| m["context_length"].as_u64())
                        .flatten()
                        .filter(|&n| n > 0)
                })
            })
        {
            return Some(running);
        }
        // Ollama `/api/show` exposes Modelfile `num_ctx` and model metadata context length.
        let shown = post(&format!("{origin}/api/show"), &json!({"model": model}))?;
        if let Some(num_ctx) = shown["parameters"].as_str().and_then(|params| {
            params.lines().find_map(|line| {
                let mut parts = line.split_whitespace();
                (parts.next() == Some("num_ctx"))
                    .then(|| parts.next()?.parse::<u64>().ok())
                    .flatten()
                    .filter(|&n| n > 0)
            })
        }) {
            return Some(num_ctx);
        }
        shown["model_info"].as_object().and_then(|info| {
            info.iter().find_map(|(k, v)| {
                k.ends_with(".context_length")
                    .then(|| v.as_u64())
                    .flatten()
                    .filter(|&n| n > 0)
            })
        })
    };
    let probe_models_list = || {
        let listed = get(&format!("{base}/models"))?;
        let entry = listed["data"]
            .as_array()?
            .iter()
            .find(|m| m["id"] == model)?;
        [
            entry.get("max_model_len"),
            entry.get("context_length"),
            entry.get("context_window"),
            entry.get("n_ctx"),
            entry.get("max_context_length"),
            entry.pointer("/limit/context"),
            entry.pointer("/meta/n_ctx"),
            entry.pointer("/meta/context"),
            entry.pointer("/top_provider/context_length"),
        ]
        .into_iter()
        .flatten()
        .find_map(Value::as_u64)
        .filter(|&n| n > 0)
    };

    if probe.local {
        let order = match detect_local_engine(&probe.preset, &probe.provider, base) {
            Some(LocalEngine::Strata) => [
                LocalEngine::Strata,
                LocalEngine::OpenAiCompat,
                LocalEngine::LlamaCpp,
                LocalEngine::LmStudio,
                LocalEngine::Ollama,
            ],
            Some(LocalEngine::Ollama) => [
                LocalEngine::Ollama,
                LocalEngine::LmStudio,
                LocalEngine::LlamaCpp,
                LocalEngine::Strata,
                LocalEngine::OpenAiCompat,
            ],
            Some(LocalEngine::LlamaCpp) => [
                LocalEngine::LlamaCpp,
                LocalEngine::Strata,
                LocalEngine::LmStudio,
                LocalEngine::Ollama,
                LocalEngine::OpenAiCompat,
            ],
            Some(LocalEngine::OpenAiCompat) => [
                LocalEngine::OpenAiCompat,
                LocalEngine::LmStudio,
                LocalEngine::LlamaCpp,
                LocalEngine::Strata,
                LocalEngine::Ollama,
            ],
            Some(LocalEngine::LmStudio) | None => [
                LocalEngine::LmStudio,
                LocalEngine::LlamaCpp,
                LocalEngine::Strata,
                LocalEngine::Ollama,
                LocalEngine::OpenAiCompat,
            ],
        };
        return order.into_iter().find_map(|engine| match engine {
            LocalEngine::LmStudio => probe_lm_studio(),
            LocalEngine::LlamaCpp => probe_llama_cpp(),
            LocalEngine::Strata => probe_strata(),
            LocalEngine::Ollama => probe_ollama(),
            LocalEngine::OpenAiCompat => probe_models_list(),
        });
    }
    probe_models_list()
}

impl Agent {
    /// Whether the endpoint is on `host`, such as `openrouter.ai`.
    fn on_host(&self, host: &str) -> bool {
        self.request.base_url.to_lowercase().contains(host)
    }

    /// The mark a model that caches only up to marked points needs, as Claude and Gemini models
    /// through OpenRouter do; None for the rest, which cache the longest prefix a request shares
    /// with earlier ones on their own. Requests here only append to the conversation, so that
    /// prefix is everything up to the latest message.
    fn cache_mark(&self) -> Option<Value> {
        (self.on_host("openrouter.ai")
            && (self.request.model.starts_with("anthropic/")
                || self.request.model.starts_with("google/gemini-")))
        .then(|| json!({"type": "ephemeral"}))
    }

    /// Sends the conversation and streams the reply, retrying a request that failed before
    /// any of it arrived.
    pub(in crate::harness::agent) fn complete(&self, with_tools: bool) -> Result<Reply, Failure> {
        self.send(with_tools.then_some(&self.tools), None)
    }

    /// Sends the conversation with `tools`. Reasoning goes back from `last_user` on, the last
    /// user message by default.
    pub(in crate::harness::agent) fn send(
        &self,
        tools: Option<&Value>,
        last_user: Option<usize>,
    ) -> Result<Reply, Failure> {
        let holds_images = self.messages.iter().any(|m| {
            m["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|p| p["type"] == "image_url"))
        });
        let history: Cow<[Value]> = if self.request.images_ok || !holds_images {
            Cow::Borrowed(&*self.messages)
        } else {
            Cow::Owned(self.without_images())
        };
        let has_images = history.iter().any(|m| {
            m["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|p| p["type"] == "image_url"))
        });
        let sent_images = self.request.images_ok && has_images;
        let last_user = last_user.unwrap_or_else(|| {
            self.messages
                .iter()
                .rposition(|m| m["role"] == "user")
                .unwrap_or(0)
        });
        let mark = self.cache_mark();
        let tools = tools.map(|tools| match &mark {
            Some(mark) => {
                let mut tools = tools.clone();
                if let Some(last) = tools
                    .as_array_mut()
                    .and_then(|list| list.last_mut())
                    .and_then(Value::as_object_mut)
                {
                    last.insert("cache_control".into(), mark.clone());
                }
                Cow::Owned(tools)
            }
            None => Cow::Borrowed(tools),
        });
        let build_body = || -> Result<String, Failure> {
            let body = Body {
                model: &self.request.model,
                messages: Messages {
                    system: &self.system,
                    history: &history,
                    last_user,
                    // DeepSeek's API specifies omitting `reasoning_content` from earlier turns;
                    // other endpoints (including Qwen4 and local servers with preserve_thinking)
                    // keep it so KV prefix caches match and the model retains its own reasoning.
                    strip_prior_reasoning: self.on_host("api.deepseek.com"),
                    mark: mark.as_ref(),
                },
                stream: true,
                stream_options: (!self.omit_stream_options.get())
                    .then(|| json!({"include_usage": true})),
                tools: tools.as_deref().map(Cow::Borrowed),
                reasoning_effort: (!self.omit_reasoning_effort.get())
                    .then_some(self.request.effort.as_deref())
                    .flatten(),
                prompt_cache_key: self
                    .on_host("api.openai.com")
                    .then_some(self.session_id.as_str()),
            };
            serde_json::to_string(&body).map_err(|e| Failure::Other(e.to_string()))
        };
        let mut body = build_body()?;
        let url = format!(
            "{}/chat/completions",
            self.request.base_url.trim_end_matches('/')
        );
        let mut attempt = 1;
        loop {
            if self.stopped() {
                return Err(Failure::Interrupted(String::new()));
            }
            let mut request = self
                .http
                .post(&url)
                .header("Content-Type", "application/json");
            if let Some(key) = &self.request.api_key {
                request = request.header("Authorization", &format!("Bearer {key}"));
            }
            // OpenRouter routes a session's requests to the provider that holds its cache.
            if self.on_host("openrouter.ai") {
                request = request.header("x-session-id", &self.session_id);
            }
            for (name, value) in &self.request.headers {
                request = request.header(name, value);
            }
            let mut retry_after = None;
            let sent = Instant::now();
            let failure = match request.send(body.as_str()) {
                Ok(response) if response.status().is_success() => {
                    match self.stream(response.into_body().into_reader(), sent) {
                        Ok(reply) if reply.is_empty() && attempt < MAX_ATTEMPTS => (
                            format!("{} sent an empty reply", self.request.provider),
                            true,
                        ),
                        Ok(reply) => return Ok(reply),
                        Err(StreamError {
                            interrupted: Some(text),
                            ..
                        }) => return Err(Failure::Interrupted(text)),
                        Err(StreamError {
                            message,
                            shown,
                            interrupted: None,
                        }) => {
                            // Some endpoints, such as LM Studio, accept the request and then
                            // refuse a prompt too long for the loaded context as an error event
                            // in the stream.
                            let lower = message.to_lowercase();
                            if CONTEXT_PHRASES.iter().any(|p| lower.contains(p)) {
                                return Err(Failure::Context(message));
                            }
                            // A reply that broke off once the user saw part of it is not sent
                            // again, which would show that part twice.
                            (message, !shown)
                        }
                    }
                }
                Ok(mut response) => {
                    retry_after = response
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(parse_retry_after);
                    let status = response.status().as_u16();
                    let text = response.body_mut().read_to_string().unwrap_or_default();
                    let parsed = serde_json::from_str(&text).unwrap_or(Value::Null);
                    let message = error_text(status, &parsed, &text);
                    // The whole body, so codes and errors wrapped by a router count too.
                    let lower = text.to_lowercase();
                    let refused = matches!(status, 400 | 413 | 415 | 422);
                    if status == 413
                        || (refused && CONTEXT_PHRASES.iter().any(|p| lower.contains(p)))
                    {
                        return Err(Failure::Context(message));
                    }
                    let about_images = lower.contains("image") || lower.contains("multimodal");
                    if refused && sent_images && about_images {
                        return Err(Failure::Images(message));
                    }
                    // Strict OpenAI-compatible gateways and older local servers sometimes reject
                    // `stream_options` or `reasoning_effort` with 400/422. Strip the rejected
                    // parameter, remember for the rest of the turn, and retry immediately.
                    if matches!(status, 400 | 422) {
                        let mut downgraded = false;
                        if !self.omit_stream_options.get()
                            && (lower.contains("stream_options") || lower.contains("include_usage"))
                        {
                            self.omit_stream_options.set(true);
                            downgraded = true;
                        }
                        if !self.omit_reasoning_effort.get()
                            && self.request.effort.is_some()
                            && (lower.contains("reasoning_effort")
                                || lower.contains("reasoning")
                                || lower.contains("effort"))
                        {
                            self.omit_reasoning_effort.set(true);
                            downgraded = true;
                        }
                        if downgraded {
                            body = build_body()?;
                            continue;
                        }
                    }
                    let retry =
                        matches!(status, 408 | 409 | 425 | 429 | 500 | 502 | 503 | 504 | 529);
                    (message, retry)
                }
                Err(e) => {
                    let message = crate::platform::unreachable(&self.request.provider, &e);
                    let retry = !crate::platform::blocked(&message);
                    (message, retry)
                }
            };
            let (message, retry) = failure;
            if !retry || attempt >= MAX_ATTEMPTS {
                return Err(Failure::Other(message));
            }
            emit(
                &json!({"type": "api.retry", "reason": message, "attempt": attempt, "max": MAX_ATTEMPTS - 1}),
            );
            let until = Instant::now() + retry_delay(attempt, retry_after);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                if self.stopped() {
                    return Err(Failure::Interrupted(String::new()));
                }
                std::thread::sleep(left.min(STOP_POLL));
            }
            attempt += 1;
        }
    }

    /// Reads a server-sent event stream of completion chunks, for a request sent at `sent`.
    pub(in crate::harness::agent) fn stream(
        &self,
        body: impl Read + Send + 'static,
        sent: Instant,
    ) -> Result<Reply, StreamError> {
        let mut reply = Reply::default();
        match self.read_stream(body, sent, &mut reply) {
            Ok(()) => Ok(reply),
            Err(message) => Err(StreamError {
                message: message.to_string(),
                // A quiet reply, like a summary, shows nothing until it is done.
                shown: !self.quiet && (!reply.content.is_empty() || !reply.reasoning.is_empty()),
                interrupted: self.stopped().then(|| reply.content.clone()),
            }),
        }
    }

    /// Reads the chunks into `reply`, which keeps what arrived when it fails.
    fn read_stream(
        &self,
        body: impl Read + Send + 'static,
        sent: Instant,
        reply: &mut Reply,
    ) -> Result<(), Error> {
        let mut calls: Vec<Call> = Vec::new();
        let mut index_map: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();
        let mut usage = Value::Null;
        let mut first_token: Option<Instant> = None;
        // Lines come through a thread so a stalled remote reply can be given up on.
        let (tx, lines) = mpsc::sync_channel(256);
        std::thread::spawn(move || {
            for line in BufReader::new(body).lines() {
                let end = line.is_err();
                if tx.send(line).is_err() || end {
                    break;
                }
            }
        });
        // Keep-alive lines reset the timer too. Local endpoints may pause indefinitely.
        let limit = Duration::from_secs(u64::from(self.request.reply_idle_minutes) * 60);
        let timed = !self.request.local && !limit.is_zero();
        loop {
            let waiting_since = Instant::now();
            let line = loop {
                if self.stopped() {
                    return Err(STOPPED.into());
                }
                match lines.recv_timeout(STOP_POLL) {
                    Ok(line) => break Some(line),
                    Err(RecvTimeoutError::Disconnected) => break None,
                    Err(RecvTimeoutError::Timeout) if !timed || waiting_since.elapsed() < limit => {
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        return Err(format!(
                            "{} stopped sending its reply for {} s, so the turn was stopped",
                            self.request.provider,
                            limit.as_secs()
                        )
                        .into());
                    }
                }
            };
            let Some(line) = line else { break };
            let line = line
                .map_err(|e| format!("The reply from {} broke off: {e}", self.request.provider))?;
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data == "[DONE]" {
                break;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if !chunk["error"].is_null() {
                return Err(error_text(0, &chunk, data).into());
            }
            if chunk["usage"].is_object() {
                usage = chunk["usage"].clone();
            }
            let Some(choice) = chunk["choices"].get(0) else {
                continue;
            };
            if choice["finish_reason"] == "length" {
                reply.cut_off = true;
            }
            let delta = &choice["delta"];
            if let Some(text) = delta["reasoning_content"]
                .as_str()
                .filter(|t| !t.is_empty())
            {
                reply.reasoning_field = ReasoningField::ReasoningContent;
                reply.reasoning.push_str(text);
                if !self.quiet {
                    emit(&json!({"type": "api.reasoning", "delta": text}));
                }
            } else if let Some(text) = delta["reasoning"].as_str().filter(|t| !t.is_empty()) {
                if reply.reasoning_field == ReasoningField::None {
                    reply.reasoning_field = ReasoningField::Reasoning;
                }
                reply.reasoning.push_str(text);
                if !self.quiet {
                    emit(&json!({"type": "api.reasoning", "delta": text}));
                }
            }
            if let Some(text) = delta["content"].as_str().filter(|t| !t.is_empty()) {
                reply.content.push_str(text);
                if !self.quiet {
                    emit(&json!({"type": "api.text", "delta": text}));
                }
            }
            let has_calls = delta["tool_calls"]
                .as_array()
                .is_some_and(|parts| !parts.is_empty());
            if first_token.is_none()
                && (has_calls || !reply.content.is_empty() || !reply.reasoning.is_empty())
            {
                first_token = Some(Instant::now());
            }
            for part in delta["tool_calls"].as_array().into_iter().flatten() {
                let part_id = part["id"].as_str().filter(|id| !id.is_empty());
                let slot = match part["index"].as_u64() {
                    Some(n) if n > MAX_CALL_INDEX => continue,
                    Some(n) => {
                        let raw = n as usize;
                        if let Some(id) = part_id {
                            if let Some(pos) = calls.iter().position(|c| c.id == id) {
                                index_map.insert(raw, pos);
                                pos
                            } else if let Some(&existing) = index_map.get(&raw)
                                && calls[existing].id.is_empty()
                            {
                                existing
                            } else {
                                let pos = calls.len();
                                calls.push(Call::default());
                                index_map.insert(raw, pos);
                                pos
                            }
                        } else if let Some(&existing) = index_map.get(&raw) {
                            existing
                        } else {
                            let pos = calls.len();
                            calls.push(Call::default());
                            index_map.insert(raw, pos);
                            pos
                        }
                    }
                    None => {
                        if let Some(id) = part_id {
                            if let Some(pos) = calls.iter().position(|c| c.id == id) {
                                pos
                            } else {
                                let pos = calls.len();
                                calls.push(Call::default());
                                pos
                            }
                        } else {
                            if calls.is_empty() {
                                calls.push(Call::default());
                            }
                            calls.len() - 1
                        }
                    }
                };
                let call = &mut calls[slot];
                if let Some(id) = part_id {
                    call.id = id.into();
                }
                if let Some(name) = part["function"]["name"].as_str() {
                    call.name.push_str(name);
                }
                if let Some(arguments) = part["function"]["arguments"].as_str() {
                    call.arguments.push_str(arguments);
                }
            }
        }
        if !usage.is_null() {
            let speed = first_token.map(|first| {
                let decoding = first.elapsed().as_secs_f64();
                let output = usage["completion_tokens"].as_u64().unwrap_or(0);
                Speed {
                    first_token_ms: first.duration_since(sent).as_millis() as u64,
                    // Too short a stretch makes a rate that means nothing.
                    output_per_second: (decoding >= 0.25 && output > 0)
                        .then(|| (output as f64 / decoding).round() as u64),
                }
            });
            reply.context = emit_usage(&usage, speed.as_ref());
        }
        reply.calls = calls
            .into_iter()
            .filter(|c| !c.name.is_empty())
            .map(|mut c| {
                if c.id.is_empty() {
                    c.id = format!("call_{}", uuid::Uuid::new_v4().simple());
                }
                c
            })
            .collect();
        Ok(())
    }
}

/// An error a provider answered with, as one readable line.
pub fn error_text(status: u16, body: &Value, raw: &str) -> String {
    let error = &body["error"];
    let message = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .or_else(|| body["message"].as_str())
        .or_else(|| body["detail"].as_str())
        .map_or_else(|| raw.trim().chars().take(300).collect(), String::from);
    let hint = match status {
        401 | 403 => " Check the API key in Settings → API Providers.",
        402 => " The account may be out of credit.",
        404 => " Check the base URL and the model id.",
        _ => "",
    };
    match status {
        0 => message,
        _ if message.is_empty() => format!("The provider answered {status}.{hint}"),
        _ => format!("{message} ({status}).{hint}"),
    }
}
