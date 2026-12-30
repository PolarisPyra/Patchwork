//! Keeping the conversation inside the model's context: cutting old tool results and images when a request is too long, and summarizing it.

use crate::harness::Error;
use std::fmt::Write as _;
use serde_json::{Value, json};
use super::request::{Failure, Reply};
use super::{Agent, ModelWindow, emit};

const LEFT_OUT: &str = "(Earlier messages were left out to fit the context window.)";

/// Phrases of the errors endpoints answer a too-long request with: OpenAI, DeepSeek, vLLM, and
/// xAI ("maximum context/prompt length"), Groq (`context_length_exceeded`, "reduce the length"),
/// Mistral and llama.cpp ("context size", "maximum context"), Fireworks ("prompt is too long"),
/// LM Studio ("context the overflows"), TGI-based hosts ("`max_new_tokens` must be"), and
/// OpenRouter, which can wrap them in `metadata.raw`.
pub(super) const CONTEXT_PHRASES: [&str; 9] = [
    "max_new_tokens",
    "context length",
    "context_length",
    "context size",
    "context window",
    "maximum context",
    "prompt length",
    "reduce the length",
    "too long",
];

const REMOVED_RESULT: &str = "(This output was removed to fit the context window. Run the tool again if it is still needed.)";

/// Replaces the images in a message with a note that they were left out; returns how many.
fn strip_images(message: &mut Value, provider: &str) -> usize {
    let Some(parts) = message["content"].as_array() else {
        return 0;
    };
    let images = parts.iter().filter(|p| p["type"] == "image_url").count();
    if images > 0 {
        let text = parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        message["content"] = json!(format!("{text}\n\n{}", images_note(provider, images)));
    }
    images
}

/// Stands in for images a provider cannot read, so the model can tell the user.
fn images_note(provider: &str, count: usize) -> String {
    let what = if count == 1 {
        "an image, which"
    } else {
        "images, which"
    };
    let it = if count == 1 { "it was" } else { "they were" };
    format!("(The user attached {what} {provider} cannot read, so {it} left out. Tell the user.)")
}

/// Counts serialized JSON bytes without allocating an intermediate `String`.
struct ByteCounter(usize);

impl std::io::Write for ByteCounter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The size the system prompt and tools take in every request, estimated from their text.
pub(super) fn fixed_size(system: &str, tools: &Value) -> u64 {
    let mut counter = ByteCounter(0);
    let _ = serde_json::to_writer(&mut counter, tools);
    (system.len() + counter.0) as u64 / CHARS_PER_TOKEN
}

/// Characters per token, for sizing text the endpoint has not counted.
const CHARS_PER_TOKEN: u64 = 4;

/// Conservative character equivalent per attached image (~1,200 tokens), so conversations with
/// screenshots compact proactively instead of overflowing the model's context window.
const IMAGE_ESTIMATE_CHARS: usize = 1_200 * CHARS_PER_TOKEN as usize;

/// The share of the model's context window a conversation fills before it is compacted, leaving
/// room for the reply and the next tool output.
const MODEL_SHARE: (u64, u64) = (4, 5);

/// Compacting keeps the latest messages word for word, up to this share of the size it compacts
/// at, so the model still has the work it was in the middle of.
const TAIL_SHARE: u64 = 5;

/// The characters of a message the model reads as text (plus a conservative token budget per
/// attached image) and the arguments of the calls it makes.
fn text_len(message: &Value) -> usize {
    let content = match &message["content"] {
        Value::String(text) => text.len(),
        Value::Array(parts) => parts
            .iter()
            .map(|p| {
                if p["type"] == "image_url" {
                    IMAGE_ESTIMATE_CHARS
                } else {
                    p["text"].as_str().map_or(0, str::len)
                }
            })
            .sum(),
        _ => 0,
    };
    let calls: usize = message["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["function"]["arguments"].as_str())
        .map(str::len)
        .sum();
    let reasoning = message["reasoning_content"]
        .as_str()
        .or_else(|| message["reasoning"].as_str())
        .map_or(0, str::len);
    content + calls + reasoning
}

const COMPACT_PROMPT: &str = "\
Summarize the conversation below, between a user and a coding agent, so that the agent can continue \
the work from the summary alone. Include the user's goals and instructions, decisions made, files \
read or changed with what was learned or done, commands run and their results, the full task list \
(update_plan steps), each with its status, and what is left to do. Do not continue the work \
yourself. Reply with the summary only.";

/// The request to summarize, sent after the conversation itself, with the system prompt and tools
/// of every request, so the provider's prompt cache covers all but this message.
const COMPACT_IN_PLACE: &str = "\
Stop working for a moment: do not call any tools. Summarize the conversation above so that you can \
continue the work from the summary alone. Include the user's goals and instructions, decisions \
made, files read or changed with what was learned or done, commands run and their results, the \
full task list (update_plan steps), each with its status, and what is left to do. Reply with the \
summary only.";

/// The conversation as one transcript, quoted in a request to summarize it. The request is a message
/// of its own, sent without tools, so the model summarizes the transcript instead of carrying on.
fn summary_request(messages: &[Value]) -> Value {
    let transcript = messages
        .iter()
        .map(|m| {
            let mut text = match &m["content"] {
                Value::String(text) => text.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(|p| match p["type"].as_str() {
                        Some("image_url") => Some("[image]"),
                        _ => p["text"].as_str(),
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            for call in m["tool_calls"].as_array().into_iter().flatten() {
                let function = &call["function"];
                let _ = write!(
                    text,
                    "\n[called {} with {}]",
                    function["name"].as_str().unwrap_or_default(),
                    function["arguments"].as_str().unwrap_or_default()
                );
            }
            let who = match m["role"].as_str() {
                Some("assistant") => "Agent",
                Some("tool") => "Tool result",
                _ => "User",
            };
            format!("{who}: {}", text.trim())
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    json!({"role": "user", "content": format!("{COMPACT_PROMPT}\n\n<conversation>\n{transcript}\n</conversation>")})
}

/// The summary as the conversation's first message, then the kept messages. When the first of them
/// is the user's, the summary joins it, since some endpoints refuse two user messages in a row.
fn with_summary(summary: Value, mut tail: Vec<Value>) -> Vec<Value> {
    let Some(first) = tail.first_mut().filter(|m| m["role"] == "user") else {
        let mut messages = vec![json!({"role": "user", "content": summary})];
        messages.extend(tail);
        return messages;
    };
    let existing = first["content"].take();
    first["content"] = combine_user_content(summary, existing);
    tail
}

fn combine_user_content(first: Value, second: Value) -> Value {
    match (first, second) {
        (Value::String(mut a), Value::String(b)) => {
            if !a.is_empty() && !b.is_empty() {
                a.push_str("\n\n");
            }
            a.push_str(&b);
            Value::String(a)
        }
        (Value::Array(mut a), Value::Array(b)) => {
            a.extend(b);
            Value::Array(a)
        }
        (Value::Array(mut a), Value::String(b)) => {
            if !b.is_empty() {
                a.push(json!({"type": "text", "text": b}));
            }
            Value::Array(a)
        }
        (Value::String(a), Value::Array(mut b)) => {
            if !a.is_empty() {
                b.insert(0, json!({"type": "text", "text": a}));
            }
            Value::Array(b)
        }
        (Value::Null, other) | (other, _) => other,
    }
}

impl Agent {
    /// Summarizes the conversation and keeps the summary and its latest messages.
    pub(super) fn compact(&mut self) -> Result<(), Error> {
        if self.messages.is_empty() {
            emit(&json!({"type": "api.text", "delta": "There is nothing to compact yet."}));
            return Ok(());
        }
        self.summarize(false)?;
        self.save()
    }

    /// Summarizes the conversation before the next request once it reached the size to compact
    /// at, so the request starts small again.
    pub(super) fn compact_if_full(&mut self) -> Result<(), Error> {
        // A single user message has no prior conversation to summarize, and `summarize(true)`
        // appends the latest user message verbatim — so compacting here cannot shrink it and
        // would only block Turn 1 on `model_window()` before the first request flies.
        if self.messages.len() <= 1 {
            return Ok(());
        }
        let at = self.compact_at();
        // When the system prompt and tools alone fill that much, summarizing frees nothing.
        if at == 0 || at <= self.fixed_size || self.context.max(self.estimate()) < at {
            return Ok(());
        }
        emit(&json!({"type": "api.compacting"}));
        self.summarize(true)?;
        self.save()
    }

    /// The size to compact at: the chat's compact window, or less when the model's own context
    /// window is smaller, so a local model loaded with a small context compacts before it is full.
    fn compact_at(&mut self) -> u64 {
        let model = self
            .model_window()
            .map_or(0, |w| w * MODEL_SHARE.0 / MODEL_SHARE.1);
        match (self.request.compact_window, model) {
            (0, model) => model,
            (window, 0) => window,
            (window, model) => window.min(model),
        }
    }

    /// The model's context window, from saved provider metadata or the background endpoint probe.
    fn model_window(&mut self) -> Option<u64> {
        let window = match std::mem::replace(&mut self.model_window, ModelWindow::Known(None)) {
            ModelWindow::Known(window) => window,
            ModelWindow::Pending(handle) => {
                let probed = handle.join().ok().flatten().filter(|&n| n > 0);
                if let Some(tokens) = probed {
                    self.emit_context_window(tokens);
                }
                probed
            }
        };
        self.model_window = ModelWindow::Known(window);
        window
    }

    /// Publishes the background probe's context window if it has already finished, without
    /// blocking turn exit when a slow endpoint is still probing.
    pub(super) fn publish_resolved_window(&mut self) {
        let finished = matches!(&self.model_window, ModelWindow::Pending(h) if h.is_finished());
        if finished {
            let _ = self.model_window();
        }
    }

    fn emit_context_window(&self, tokens: u64) {
        emit(&json!({
            "type": "api.context_window",
            "baseUrl": self.request.base_url,
            "model": self.request.model,
            "tokens": tokens,
        }));
    }

    /// The size of the next request, estimated from its text. The endpoint's own count comes only
    /// with a reply, so it leaves out the tool output since then, and LM Studio counts a prompt
    /// only after cutting it to fit.
    fn estimate(&self) -> u64 {
        let text: usize = self.messages.iter().map(text_len).sum();
        self.fixed_size + text as u64 / CHARS_PER_TOKEN
    }

    /// Replaces the conversation with the model's summary of it, followed by its latest messages
    /// as they were. With `resume`, the user's latest message follows too, as the request to
    /// answer; without it, the summary is the reply.
    pub(super) fn summarize(&mut self, resume: bool) -> Result<(), Error> {
        let latest = resume
            .then(|| self.messages.iter().rev().find(|m| m["role"] == "user"))
            .flatten()
            .map(|m| m["content"].clone());
        let start = self.tail_start();
        let tail = self.messages.split_off(start);
        self.quiet = true;
        let reply = match self.summarize_in_place() {
            Ok(reply) => Ok(reply),
            Err(_) => self.summarize_transcript(),
        };
        self.quiet = false;
        let reply = match reply {
            Ok(reply) if !reply.content.trim().is_empty() => reply,
            failed => {
                self.messages.extend(tail);
                failed?;
                return Err(
                    "The model returned an empty summary, so the conversation was kept".into(),
                );
            }
        };
        if resume {
            emit(&json!({"type": "api.compacted", "summary": reply.content.trim()}));
        } else {
            emit(&json!({"type": "api.text", "delta": reply.content}));
        }
        let mut summary = format!(
            "This conversation was compacted. A summary of it so far:\n\n{}",
            reply.content.trim()
        );
        let latest = latest.filter(|_| tail.iter().all(|m| m["role"] != "user"));
        let summary_content = match latest {
            Some(Value::Array(parts)) => {
                let mut combined = vec![json!({
                    "type": "text",
                    "text": format!("{summary}\n\nThe user's latest message, which the work above was answering:")
                })];
                combined.extend(parts);
                if !tail.is_empty() {
                    combined.push(json!({
                        "type": "text",
                        "text": "The latest messages follow as they were."
                    }));
                }
                Value::Array(combined)
            }
            Some(Value::String(text)) => {
                let _ = write!(
                    summary,
                    "\n\nThe user's latest message, which the work above was answering:\n\n{text}"
                );
                if !tail.is_empty() {
                    summary.push_str("\n\nThe latest messages follow as they were.");
                }
                Value::String(summary)
            }
            _ => {
                if !tail.is_empty() {
                    summary.push_str("\n\nThe latest messages follow as they were.");
                }
                Value::String(summary)
            }
        };
        self.messages = with_summary(summary_content, tail);
        self.on_disk = None;
        self.context = 0;
        Ok(())
    }

    /// Where the latest messages kept word for word start: as many as fit in a share of the size
    /// the conversation compacts at, and in a third of the conversation, so a short one still
    /// shrinks. The tail starts at a message that is not a tool result, so no result is kept
    /// without its call, and the first message is always summarized. The conversation's length
    /// when none are kept, as when the size to compact at is not known.
    fn tail_start(&mut self) -> usize {
        let total: usize = self.messages.iter().map(text_len).sum();
        let budget = (self.compact_at() / TAIL_SHARE * CHARS_PER_TOKEN).min(total as u64 / 3);
        let len = self.messages.len();
        if budget == 0 {
            return len;
        }
        let mut size = 0;
        let mut start = len;
        for i in (1..len).rev() {
            size += text_len(&self.messages[i]) as u64;
            if size > budget {
                break;
            }
            if self.messages[i]["role"] != "tool" {
                start = i;
            }
        }
        start
    }

    /// The model's summary, asked for after the conversation itself with the request's usual
    /// system prompt and tools, so the provider's prompt cache covers it. Reasoning goes back as
    /// it did in the requests before. Fails when the model calls a tool anyway, or the endpoint
    /// refuses, and the summary is then asked for the old way.
    fn summarize_in_place(&mut self) -> Result<Reply, Failure> {
        if let Some(window) = self.model_window()
            && self.estimate() > window * 9 / 10
        {
            return Err(Failure::Context(
                "The conversation is too long to summarize as is".into(),
            ));
        }
        let last_user = self.messages.iter().rposition(|m| m["role"] == "user");
        // Merge into a trailing user message instead of sending two consecutive `user` turns,
        // which strict chat templates reject.
        let saved_last = if self.messages.last().is_some_and(|m| m["role"] == "user") {
            let original = self.messages.last().cloned();
            if let Some(last) = self.messages.last_mut() {
                match last.get_mut("content") {
                    Some(Value::String(text)) => {
                        if !text.is_empty() {
                            text.push_str("\n\n");
                        }
                        text.push_str(COMPACT_IN_PLACE);
                    }
                    Some(Value::Array(parts)) => {
                        parts.push(json!({"type": "text", "text": COMPACT_IN_PLACE}));
                    }
                    _ => {
                        last["content"] = json!(COMPACT_IN_PLACE);
                    }
                }
            }
            original
        } else {
            self.messages
                .push(json!({"role": "user", "content": COMPACT_IN_PLACE}));
            None
        };
        let reply = self.send(Some(&self.tools), last_user);
        if let Some(original) = saved_last {
            if let Some(last) = self.messages.last_mut() {
                *last = original;
            }
        } else {
            self.messages.pop();
        }
        match reply {
            Ok(reply) if !reply.calls.is_empty() => Err(Failure::Other(
                "The model called a tool instead of summarizing".into(),
            )),
            reply => reply,
        }
    }

    /// The model's summary of the conversation, quoted as one transcript. When it does not fit the
    /// model's window, the oldest messages are left out of it until it does.
    fn summarize_transcript(&mut self) -> Result<Reply, Failure> {
        // An endpoint that cuts a prompt to fit, as LM Studio does, would summarize only part of
        // the conversation, so when the model's window is known the oldest messages go first.
        if let Some(window) = self.model_window() {
            while self.estimate() > window * 9 / 10 && self.drop_oldest() {}
        }
        loop {
            let request = summary_request(&self.messages);
            let history = std::mem::replace(&mut self.messages, vec![request]);
            let reply = self.complete(false);
            self.messages = history;
            match reply {
                Err(Failure::Context(_)) if self.drop_oldest() => {}
                reply => return reply,
            }
        }
    }

    /// Retries a request the provider refused for the conversation's size or its images, after
    /// making it fit: images out, then summarizing directly (avoiding multi-step uncached tool
    /// trims), with at most one aggressive tool-output trim if the remaining messages still do not
    /// fit.
    pub(super) fn recover(&mut self, mut failure: Failure) -> Result<Reply, Error> {
        let (mut imageless, mut summarized, mut trimmed) = (false, false, false);
        loop {
            match failure {
                Failure::Images(_) if !imageless && self.drop_images() => imageless = true,
                Failure::Context(_) if !summarized && self.messages.len() > 2 => {
                    emit(&json!({"type": "api.compacting"}));
                    self.summarize(true)?;
                    summarized = true;
                }
                Failure::Context(_) if !trimmed => {
                    trimmed = true;
                    if !self.trim_results(0) {
                        return Err(failure.into());
                    }
                }
                failure => return Err(failure.into()),
            }
            self.save()?;
            match self.complete(true) {
                Ok(reply) => return Ok(reply),
                Err(next) => failure = next,
            }
        }
    }

    /// Cuts every tool result but the last `keep` to a note; returns whether any was cut.
    pub(super) fn trim_results(&mut self, keep: usize) -> bool {
        let results: Vec<usize> = (0..self.messages.len())
            .filter(|&i| self.messages[i]["role"] == "tool")
            .collect();
        let mut cut = false;
        for &i in results.iter().rev().skip(keep) {
            let content = &mut self.messages[i]["content"];
            if content
                .as_str()
                .is_some_and(|c| c.len() > REMOVED_RESULT.len())
            {
                *content = json!(REMOVED_RESULT);
                cut = true;
            }
        }
        if cut {
            self.on_disk = None;
        }
        cut
    }

    /// Leaves out the older half of the conversation, starting it again at a user message where
    /// one follows, and never at a tool result whose call was left out; returns whether any was.
    pub(super) fn drop_oldest(&mut self) -> bool {
        let len = self.messages.len();
        if len < 2 {
            return false;
        }
        let half = len / 2;
        let at = |role: &str| (half..len).find(|&i| self.messages[i]["role"] == role);
        let start = at("user")
            .or_else(|| (half..len).find(|&i| self.messages[i]["role"] != "tool"))
            .unwrap_or(len - 1);
        self.messages.drain(..start);
        self.on_disk = None;
        if self.messages.first().is_some_and(|m| m["role"] != "user") {
            self.messages
                .insert(0, json!({"role": "user", "content": LEFT_OUT}));
        }
        true
    }

    /// Takes the images out of the conversation, noting where they were; returns whether any
    /// were there.
    pub(super) fn drop_images(&mut self) -> bool {
        let mut dropped = false;
        let provider = &self.request.provider;
        for m in &mut self.messages {
            dropped |= strip_images(m, provider) > 0;
        }
        if dropped {
            self.on_disk = None;
        }
        dropped
    }

    /// The conversation as a model that cannot read images gets it: the images left out.
    pub(super) fn without_images(&self) -> Vec<Value> {
        let mut messages = self.messages.clone();
        for m in &mut messages {
            strip_images(m, &self.request.provider);
        }
        messages
    }
}
