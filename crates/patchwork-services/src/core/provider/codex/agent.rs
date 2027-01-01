//! Codex behind the provider interface.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::chats::{BackgroundTask, ToolCall};
use crate::core::events::ChatEvent;
use crate::core::extensions::skills::Skill;
use crate::core::mcp::overrides::overrides;
use crate::core::provider::agent::{
    AgentProvider, Capabilities, Identity, Logo, ShellChoice, SkillCall,
};
use crate::core::provider::cli_info::{
    CliFeature, CliModel, CliPage, CliReading, CliRows, InfoCommand, SHARED_COMMANDS,
};
use crate::core::provider::line_reader::{LineReader, Route};
use crate::core::provider::turn::prompt_text;
use crate::core::provider::{AgentKind, Parsed, Prompt, TurnSpec, text_delta};
use crate::core::settings::Settings;

use super::input::HISTORY_REQUEST;
use super::{
    BARE_CHAT_REQUEST, CHAT_REQUEST, GOAL_CLEAR_REQUEST, GOAL_PRE_CLEAR_REQUEST,
    GOAL_PRE_GET_REQUEST, GOAL_PRE_PAUSE_REQUEST, GOAL_START_REQUEST, TURN_REQUEST,
};

/// Coalescing window for streamed Codex `item/agentMessage/delta` chunks.
const DELTA_FLUSH: Duration = Duration::from_millis(50);

/// Maximum wait for Codex to acknowledge setup, resume, or turn-start requests.
const ACK_DEADLINE: Duration = Duration::from_secs(120);

type ItemKey = (String, String, String);

/// Request stage currently waiting for a Codex JSON-RPC acknowledgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AckKind {
    /// Initial handshake, goal pre-check, thread start/resume, or history injection.
    Setup,
    /// `turn/start`, `thread/compact/start`, or `thread/goal/set` activation.
    TurnStart,
}

#[derive(Debug, Clone, Copy)]
struct PendingAck {
    kind: AckKind,
    started: Instant,
    /// Set while `SendInOrder` waits on a setup request before sending `turn/start`.
    then_turn_start: bool,
}

impl PendingAck {
    fn new(kind: AckKind) -> Self {
        Self {
            kind,
            started: Instant::now(),
            then_turn_start: false,
        }
    }
}

fn ack_kind_for_request_id(id: u64) -> Option<AckKind> {
    match id {
        1
        | CHAT_REQUEST
        | BARE_CHAT_REQUEST
        | HISTORY_REQUEST
        | GOAL_CLEAR_REQUEST
        | GOAL_PRE_CLEAR_REQUEST
        | GOAL_PRE_GET_REQUEST
        | GOAL_PRE_PAUSE_REQUEST => Some(AckKind::Setup),
        TURN_REQUEST | GOAL_START_REQUEST => Some(AckKind::TurnStart),
        _ => None,
    }
}

fn outgoing_ack_kind(line: &str) -> Option<AckKind> {
    let value: Value = serde_json::from_str(line).ok()?;
    ack_kind_for_request_id(value["id"].as_u64()?)
}

fn parsed_ack_kind(item: &Parsed) -> Option<AckKind> {
    match item {
        Parsed::Send(line) | Parsed::SendAfterCommands(line) => outgoing_ack_kind(line),
        _ => None,
    }
}

/// Codex, run as `codex app-server` over JSON-RPC.
#[derive(Debug)]
pub(crate) struct Codex;

impl AgentProvider for Codex {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn identity(&self) -> Identity {
        Identity {
            id: "codex",
            name: "Codex",
            title: "Codex",
            logo: Logo::File {
                file: "openai.svg",
                mono: true,
            },
            cli: Some("codex"),
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            streams_text: true,
            exits_on_stdin_close: true,
            lists_open_calls: true,
            restates_calls: true,
            subagent_chats: true,
            custom_agents: true,
            shell: ShellChoice::LoginPosix,
            skills_folder: Some("codex"),
            checklist_tool: Some("update_plan tool"),
            skill_call: SkillCall::Mention,
            runs_permission_hook: true,
            native_goals: true,
            ..Capabilities::BASE
        }
    }

    fn sign_in(&self, status: &mut crate::core::provider::AgentStatus) {
        super::auth(status);
    }

    fn models(&self) -> (Option<String>, Vec<crate::core::provider::ModelOption>) {
        (super::configured_model(), super::models())
    }

    fn cli_page(&self) -> Option<CliPage> {
        Some(CliPage {
            name: "codex",
            commands: SHARED_COMMANDS,
            rows: Some(CliRows::Flags),
            filter: Some("Stable only"),
            empty: "Nothing matches.",
            env: Some(crate::providers::codex::env::VARIABLES),
        })
    }

    // Its flags and catalog come from the binary.
    fn read_cli(&self) -> Result<CliReading, crate::core::Error> {
        super::cli::info().map(|i| CliReading {
            path: i.path,
            version: i.version,
            features: i
                .features
                .into_iter()
                .map(|f| CliFeature {
                    kept: f.stage == "stable",
                    name: f.name,
                    detail: f.stage,
                    enabled: Some(f.enabled),
                    source: None,
                })
                .collect(),
            models: i
                .models
                .into_iter()
                .map(|m| CliModel {
                    id: m.slug,
                    name: m.display_name,
                    context_window: m.context_window,
                    efforts: m.efforts,
                    tag: m.multi_agent,
                })
                .collect(),
        })
    }

    fn run_cli_command(&self, command: InfoCommand) -> Result<String, crate::core::Error> {
        super::cli::command(command)
    }

    // Codex takes them as the chat's developer instructions.
    fn instructions(&self, settings: &Settings, _skills: &[Skill]) -> Option<String> {
        let instructions =
            crate::core::orchestration::agent_instructions(settings, AgentKind::Codex);
        Some(format!(
            "{instructions}\n\nFor implementation requests, keep progress reports in commentary. \
             After inspection or planning, proceed directly to the next authorized action. \
             Before sending a final answer, check the request and any unfinished plan steps. \
             Continue through implementation and verification while useful work remains. \
             If blocked, explain what prevents further work. Respect requests to pause or stop.\n\nWhen asking the user to choose between options, use the request_user_input tool when available so they can answer in the questionnaire."
        ))
    }

    fn goal_line(
        &self,
        chat_id: &str,
        request: crate::core::provider::GoalRequest<'_>,
    ) -> Option<String> {
        Some(super::goal_line(chat_id, request))
    }

    fn turn_args(&self, spec: &TurnSpec) -> Vec<String> {
        [
            super::turn_args(),
            overrides(AgentKind::Codex, spec.root, spec.chat_id),
            crate::core::provider::hooks::codex_args(spec),
            super::compact_args(spec),
        ]
        .concat()
    }

    fn turn_input(&self, spec: &TurnSpec) -> Vec<String> {
        super::turn_input(spec)
    }

    fn parse(&self, value: &Value, spec: &TurnSpec, message_id: &str) -> Vec<Parsed> {
        super::parse(value, spec, message_id)
    }

    fn reader(&self) -> Box<dyn LineReader> {
        Box::new(CodexReader::new())
    }

    fn steer_input(
        &self,
        prompt: Prompt<'_>,
        session_id: Option<&str>,
        turn_id: Option<&str>,
    ) -> Option<String> {
        Some(super::steer_input(
            session_id?,
            turn_id?,
            &prompt_text(prompt.text, prompt.attachments),
            prompt.attachments,
        ))
    }

    fn interrupt(&self, session_id: Option<&str>, turn_id: Option<&str>) -> Option<String> {
        Some(super::interrupt(session_id?, turn_id?))
    }

    fn approval_reply(
        &self,
        reply: &Value,
        allow: bool,
        answers: &HashMap<String, Vec<String>>,
    ) -> String {
        super::approval_reply(reply, allow, answers)
    }

    fn own_key_vars(&self) -> &'static [&'static str] {
        &["OPENAI_API_KEY", "CODEX_API_KEY"]
    }

    fn background_task(&self, tool: &ToolCall) -> Option<BackgroundTask> {
        super::background_task(tool)
    }
}

/// Buffered streaming state for one Codex `agentMessage` item.
#[derive(Debug, Default)]
struct StreamedItem {
    /// Text already emitted as `ChatEvent::TextDelta` for this item.
    emitted: String,
    /// Deltas buffered since the last 50ms flush.
    pending: String,
    /// Timestamp of the first un-flushed delta currently in `pending`.
    pending_since: Option<Instant>,
}

/// Codex sends a subagent's notifications on the same stream, under the subagent's thread,
/// and streams ordinary assistant text via `item/agentMessage/delta` before `item/completed`.
#[derive(Debug, Default)]
struct CodexReader {
    last_message_id: String,
    items: HashMap<ItemKey, StreamedItem>,
    order: Vec<ItemKey>,
    async_items: HashSet<ItemKey>,
    completed_items: HashSet<ItemKey>,
    emitted_any: bool,
    need_paragraph_break: bool,
    last_was_non_text: bool,
    last_emitted_item: Option<ItemKey>,
    pending_ack: Option<PendingAck>,
}

impl CodexReader {
    fn new() -> Self {
        Self {
            pending_ack: Some(PendingAck::new(AckKind::Setup)),
            ..Self::default()
        }
    }

    fn update_ack(&mut self, value: &Value, parsed: &[Parsed]) {
        if parsed
            .iter()
            .any(|p| matches!(p, Parsed::Finished | Parsed::Error(_) | Parsed::SessionLost))
        {
            self.pending_ack = None;
            return;
        }
        if parsed.iter().any(|p| matches!(p, Parsed::Retrying { .. })) {
            if let Some(ack) = &mut self.pending_ack {
                ack.started = Instant::now();
            }
            return;
        }

        let mut queued_turn_start = self.pending_ack.is_some_and(|ack| ack.then_turn_start);
        let has_id = value.get("id").is_some_and(|id| !id.is_null());
        let method = value["method"].as_str();
        match (has_id, method) {
            (true, None) => {
                if let Some(id) = value["id"].as_u64() {
                    if id == 1 {
                        if let Some(ack) = &mut self.pending_ack
                            && ack.kind == AckKind::Setup
                        {
                            ack.started = Instant::now();
                        }
                    } else if matches!(id, TURN_REQUEST | GOAL_START_REQUEST) {
                        self.pending_ack = None;
                        queued_turn_start = false;
                    } else if ack_kind_for_request_id(id) == Some(AckKind::Setup) {
                        self.pending_ack = None;
                    }
                }
            }
            (true, Some(_)) => {
                // Server-initiated request (approval/question): the turn is live.
                self.pending_ack = None;
                queued_turn_start = false;
            }
            (false, Some(method)) => {
                if matches!(
                    method,
                    "turn/started"
                        | "item/started"
                        | "item/completed"
                        | "item/agentMessage/delta"
                        | "item/reasoning/summaryTextDelta"
                        | "item/reasoning/textDelta"
                        | "turn/plan/updated"
                        | "turn/completed"
                ) {
                    self.pending_ack = None;
                    queued_turn_start = false;
                }
            }
            (false, None) => {}
        }

        if parsed.iter().any(|p| matches!(p, Parsed::SendNext)) && queued_turn_start {
            self.pending_ack = Some(PendingAck::new(AckKind::TurnStart));
        }

        for item in parsed {
            match item {
                Parsed::Send(line) | Parsed::SendAfterCommands(line) => {
                    if let Some(kind) = outgoing_ack_kind(line) {
                        self.pending_ack = Some(PendingAck::new(kind));
                    }
                }
                Parsed::SendInOrder(lines) => {
                    if let Some(first) = lines.first().and_then(parsed_ack_kind) {
                        let mut ack = PendingAck::new(first);
                        ack.then_turn_start = lines
                            .iter()
                            .skip(1)
                            .any(|item| parsed_ack_kind(item) == Some(AckKind::TurnStart));
                        self.pending_ack = Some(ack);
                    }
                }
                _ => {}
            }
        }
    }
    fn item_key(params: &Value, item_id: &str) -> Option<ItemKey> {
        if item_id.is_empty() {
            return None;
        }
        let thread = params["threadId"].as_str().unwrap_or_default().to_owned();
        let turn = params["turnId"].as_str().unwrap_or_default().to_owned();
        Some((thread, turn, item_id.to_owned()))
    }

    fn sync_message_id(&mut self, message_id: &str) {
        if self.last_message_id == message_id {
            return;
        }
        message_id.clone_into(&mut self.last_message_id);
        self.items.clear();
        self.order.clear();
        self.async_items.clear();
        self.completed_items.clear();
        self.emitted_any = false;
        self.need_paragraph_break = false;
        self.last_was_non_text = false;
        self.last_emitted_item = None;
    }

    fn emit_chunk(
        &mut self,
        key: Option<&ItemKey>,
        message_id: &str,
        mut chunk: String,
        include_non_text_break: bool,
        out: &mut Vec<Parsed>,
    ) {
        if chunk.is_empty() {
            return;
        }
        let different_item = self.last_emitted_item.as_ref() != key;
        let needs_break =
            self.need_paragraph_break || (include_non_text_break && self.last_was_non_text);
        if self.emitted_any && needs_break && different_item {
            chunk.insert_str(0, "\n\n");
        }
        self.need_paragraph_break = false;
        self.last_was_non_text = false;
        self.emitted_any = true;
        self.last_emitted_item = key.cloned();
        out.push(text_delta(message_id, &chunk));
    }

    fn flush_pending(
        &mut self,
        message_id: &str,
        only_due: bool,
        include_non_text_break: bool,
        out: &mut Vec<Parsed>,
    ) {
        let mut remaining = Vec::with_capacity(self.order.len());
        let order = std::mem::take(&mut self.order);
        for key in order {
            let due = self.items.get(&key).is_some_and(|item| {
                !item.pending.is_empty()
                    && (!only_due
                        || item
                            .pending_since
                            .is_some_and(|t| t.elapsed() >= DELTA_FLUSH))
            });
            if !due {
                if self.items.get(&key).is_some_and(|i| !i.pending.is_empty()) {
                    remaining.push(key);
                }
                continue;
            }
            let chunk = if let Some(item) = self.items.get_mut(&key) {
                item.pending_since = None;
                let chunk = std::mem::take(&mut item.pending);
                item.emitted.push_str(&chunk);
                chunk
            } else {
                String::new()
            };
            self.emit_chunk(Some(&key), message_id, chunk, include_non_text_break, out);
        }
        self.order = remaining;
    }

    fn flush_other_items(
        &mut self,
        keep: Option<&ItemKey>,
        message_id: &str,
        out: &mut Vec<Parsed>,
    ) {
        let mut remaining = Vec::with_capacity(self.order.len());
        let order = std::mem::take(&mut self.order);
        for key in order {
            if keep == Some(&key) {
                remaining.push(key);
                continue;
            }
            let chunk = if let Some(item) = self.items.get_mut(&key) {
                item.pending_since = None;
                let chunk = std::mem::take(&mut item.pending);
                item.emitted.push_str(&chunk);
                chunk
            } else {
                String::new()
            };
            if !chunk.is_empty() {
                self.emit_chunk(Some(&key), message_id, chunk, false, out);
                self.need_paragraph_break = true;
            }
        }
        self.order = remaining;
    }

    fn reconcile_completed(
        &mut self,
        key: Option<&ItemKey>,
        final_text: &str,
        message_id: &str,
        parsed: &mut Vec<Parsed>,
    ) {
        let has_approval = parsed.iter().any(|p| matches!(p, Parsed::Approval { .. }));
        if has_approval {
            if let Some(k) = key {
                self.items.remove(k);
                self.order.retain(|o| o != k);
                self.async_items.remove(k);
                self.completed_items.insert(k.clone());
            }
            let mut prefix = Vec::new();
            self.flush_pending(message_id, false, false, &mut prefix);
            if !prefix.is_empty() {
                self.need_paragraph_break = true;
                prefix.append(parsed);
                *parsed = prefix;
            }
            return;
        }

        if let Some(k) = key
            && !self.completed_items.insert(k.clone())
        {
            // Repeated `item/completed` for an item already reconciled: drop duplicate prose.
            parsed.retain(|p| !matches!(p, Parsed::Event(ChatEvent::TextDelta { .. })));
            return;
        }

        let mut out = Vec::new();
        self.flush_other_items(key, message_id, &mut out);

        let state = key.and_then(|k| {
            self.order.retain(|o| o != k);
            self.async_items.remove(k);
            self.items.remove(k)
        });

        let chunk = match state {
            None => final_text.to_owned(),
            Some(state) if state.emitted.is_empty() && state.pending.is_empty() => {
                final_text.to_owned()
            }
            Some(state) => {
                if final_text == state.emitted {
                    String::new()
                } else if let Some(rest) = final_text.strip_prefix(&state.emitted) {
                    rest.to_owned()
                } else if final_text.is_empty() {
                    state.pending
                } else if !state.emitted.is_empty() && state.emitted.starts_with(final_text) {
                    String::new()
                } else {
                    state.pending
                }
            }
        };

        let streamed_earlier = key.is_some_and(|k| self.last_emitted_item.as_ref() == Some(k));
        self.emit_chunk(key, message_id, chunk, false, &mut out);
        if !self.last_was_non_text
            && (streamed_earlier
                || out
                    .iter()
                    .any(|p| matches!(p, Parsed::Event(ChatEvent::TextDelta { .. }))))
        {
            self.need_paragraph_break = true;
        }

        parsed.retain(|p| !matches!(p, Parsed::Event(ChatEvent::TextDelta { .. })));
        out.append(parsed);
        *parsed = out;
    }
}

fn should_flush_before(item: &Parsed) -> bool {
    !matches!(
        item,
        Parsed::Event(ChatEvent::Thinking { .. } | ChatEvent::TextDelta { .. })
            | Parsed::RequestUsage { .. }
            | Parsed::Usage(_)
    )
}

fn breaks_text_run(item: &Parsed) -> bool {
    matches!(
        item,
        Parsed::Event(event)
            if !matches!(event, ChatEvent::TextDelta { .. } | ChatEvent::Thinking { .. })
    )
}

impl LineReader for CodexReader {
    fn starts_reply(&self, value: &Value) -> bool {
        value["method"] == "turn/started" && value["params"]["turn"]["id"].is_string()
    }

    // They go to its chat alone: its finished turn is not this one's. Its requests, such as
    // approvals, are answered here like any other.
    fn route(&self, value: &Value, session_id: Option<&str>) -> Route {
        match value["params"]["threadId"].as_str() {
            Some(thread)
                if value.get("id").is_none() && session_id.is_some_and(|own| own != thread) =>
            {
                Route::Only(thread.to_owned())
            }
            _ => Route::Own,
        }
    }

    fn child_events(
        &self,
        value: &Value,
        spec: &TurnSpec,
        _root: &str,
        message_id: &str,
    ) -> Vec<ChatEvent> {
        super::subagent_events(value, spec, message_id)
    }

    fn on_woken(&mut self) {
        self.pending_ack = Some(PendingAck::new(AckKind::TurnStart));
    }

    fn poll_every(&self) -> Option<Duration> {
        let delta_wait = self
            .order
            .iter()
            .filter_map(|k| self.items.get(k)?.pending_since)
            .min()
            .map(|oldest| DELTA_FLUSH.saturating_sub(oldest.elapsed()));
        let ack_wait = self
            .pending_ack
            .map(|ack| ACK_DEADLINE.saturating_sub(ack.started.elapsed()));
        match (delta_wait, ack_wait) {
            (Some(delta), Some(ack)) => Some(delta.min(ack)),
            (delta, ack) => delta.or(ack),
        }
    }

    fn tick(&mut self, _session_id: &str, message_id: &str) -> Vec<Parsed> {
        self.sync_message_id(message_id);
        let mut out = Vec::new();
        self.flush_pending(message_id, true, false, &mut out);
        if let Some(ack) = self.pending_ack
            && ack.started.elapsed() >= ACK_DEADLINE
        {
            self.pending_ack = None;
            let message = match ack.kind {
                AckKind::Setup => {
                    "Codex did not answer its session setup request within 2 minutes, so the hung session was closed. Send your message again to start a fresh session."
                }
                AckKind::TurnStart => {
                    "Codex did not acknowledge starting this turn within 2 minutes. It is unknown whether Codex received the prompt, so the session was closed instead of resending automatically. Check your last message and resend if needed."
                }
            };
            out.push(Parsed::Error(message.into()));
            out.push(Parsed::Retire);
        }
        out
    }

    fn after_parse(
        &mut self,
        value: &Value,
        _session_id: &str,
        message_id: &str,
        parsed: &mut Vec<Parsed>,
    ) {
        if value.is_null() {
            return;
        }
        self.sync_message_id(message_id);
        self.update_ack(value, parsed);
        let params = &value["params"];
        if value.get("id").is_none_or(Value::is_null) {
            match value["method"].as_str() {
                Some("item/started") if params["item"]["type"] == "agentMessage" => {
                    if params["item"]["delivery"].as_str() == Some("async")
                        && let Some(key) = Self::item_key(
                            params,
                            params["item"]["id"].as_str().unwrap_or_default(),
                        )
                    {
                        self.async_items.insert(key);
                    }
                    return;
                }
                Some("item/agentMessage/delta") => {
                    let delta = params["delta"].as_str().unwrap_or_default();
                    if delta.is_empty() {
                        return;
                    }
                    let Some(key) =
                        Self::item_key(params, params["itemId"].as_str().unwrap_or_default())
                    else {
                        return;
                    };
                    if self.async_items.contains(&key) || self.completed_items.contains(&key) {
                        return;
                    }
                    self.flush_other_items(Some(&key), message_id, parsed);
                    let entry = self.items.entry(key.clone()).or_default();
                    if entry.pending.is_empty() {
                        entry.pending_since = Some(Instant::now());
                        if !self.order.contains(&key) {
                            self.order.push(key);
                        }
                    }
                    entry.pending.push_str(delta);
                    self.flush_pending(message_id, true, false, parsed);
                    return;
                }
                Some("item/completed") if params["item"]["type"] == "agentMessage" => {
                    let key =
                        Self::item_key(params, params["item"]["id"].as_str().unwrap_or_default());
                    let final_text = params["item"]["text"].as_str().unwrap_or_default();
                    self.reconcile_completed(key.as_ref(), final_text, message_id, parsed);
                    return;
                }
                _ => {}
            }
        }

        if parsed.iter().any(should_flush_before) {
            let mut prefix = Vec::new();
            self.flush_pending(message_id, false, false, &mut prefix);
            if !prefix.is_empty() {
                prefix.append(parsed);
                *parsed = prefix;
            }
        }
        if parsed.iter().any(breaks_text_run) {
            // `Reading::event` will clear `last_was_text`, so the next text block will get its
            // paragraph separator from `Reading::event` rather than here.
            self.need_paragraph_break = false;
            self.last_was_non_text = true;
        }
        if parsed
            .iter()
            .any(|p| matches!(p, Parsed::Finished | Parsed::Steered))
        {
            self.items.clear();
            self.order.clear();
            self.async_items.clear();
            self.completed_items.clear();
            self.need_paragraph_break = self.emitted_any && !self.last_was_non_text;
        }
    }

    fn finish_open(&mut self, message_id: &str, _failed: bool) -> Vec<Parsed> {
        let mut out = Vec::new();
        self.flush_pending(message_id, false, true, &mut out);
        self.items.clear();
        self.order.clear();
        self.pending_ack = None;
        out
    }
}
