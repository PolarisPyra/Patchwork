//! Running the model's tool calls: Patchwork's own tools, MCP tools, the tool hooks, and asking the user.

use crate::harness::Error;
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use serde_json::{Value, json};
use crate::harness::hooks::HookEvent;
use crate::harness::target::Target;
use patchwork_domain::permissions::PermissionKind;
use patchwork_domain::chats::AccessMode;
use super::request::Call;
use super::turn::{CALL_MCP_TOOL, SEARCH_MCP_TOOL};
use super::{Agent, ImageIn, emit};

const DENIED: &str = "The user denied this. Do not retry it; ask what they would like instead, or carry on another way.";
const CANCELLED: &str = "The turn was stopped.";
const NO_RESULT: &str = "The turn ended before the tool finished";

/// How many recent tool call signatures to keep for loop detection (covers up to 4-call cycles
/// repeated 5+ times).
const MAX_RECENT_CALLS: usize = 32;
/// Longest repeating cycle length checked (`A, A`, `A, B, A, B`, up to 4 calls per cycle).
const MAX_CYCLE_PERIOD: usize = 4;
const LOOP_NUDGE_AT: usize = 3;
const LOOP_SKIP_AT: usize = 4;
const LOOP_STOP_AT: usize = 5;

/// One completed non-polling tool call recorded for loop detection: its canonical `(name, args)`
/// key and a hash of its `(is_error, output)` outcome so calls whose output actually changes never
/// count as a stuck loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RecentCall {
    key: String,
    outcome: u64,
}

/// What loop detection decided for the incoming call.
enum LoopAction {
    Proceed {
        track_key: Option<String>,
    },
    Nudge {
        track_key: String,
        message: String,
    },
    Skip {
        track_key: String,
        outcome: u64,
        reason: String,
    },
    Stop {
        tool_error: String,
        notice: String,
    },
}

pub(super) enum ApprovalOutcome {
    Allowed,
    Denied,
    Cancelled,
}
const PLAN_SHOWN: &str = "The plan is shown to the user. Call update_plan again with the whole list each time a step starts or finishes.";

impl Agent {
    /// Runs one tool call and returns its result for the model.
    pub(super) fn call(&mut self, call: &Call, event_id: &str) -> String {
        let args: Value = match serde_json::from_str(if call.arguments.trim().is_empty() {
            "{}"
        } else {
            &call.arguments
        }) {
            Ok(args) => args,
            Err(e) => {
                let message = if self.cut_off {
                    format!(
                        "Your reply reached the output limit, so these arguments were cut off ({e}). Make the call again with less in it, such as a shorter file written first and the rest added with edit_file."
                    )
                } else {
                    format!("The arguments were not valid JSON ({e}); call the tool again")
                };
                started(event_id, call, "", &Value::Null);
                emit(
                    &json!({"type": "api.tool_done", "id": event_id, "error": true, "output": message}),
                );
                return message;
            }
        };
        let summary = crate::harness::tools::summary(&call.name, &args, &self.root);
        started(event_id, call, &summary, &args);
        if !self.offers(&call.name) {
            let reason = format!("{} is not available in this turn", call.name);
            emit(
                &json!({"type": "api.tool_done", "id": event_id, "error": true, "output": reason}),
            );
            return reason;
        }
        let (loop_track_key, loop_nudge) = match self.check_loop(&call.name, &args) {
            LoopAction::Proceed { track_key } => (track_key, None),
            LoopAction::Nudge { track_key, message } => (Some(track_key), Some(message)),
            LoopAction::Skip {
                track_key,
                outcome,
                reason,
            } => {
                self.record_recent_call(track_key, outcome);
                emit(
                    &json!({"type": "api.tool_done", "id": event_id, "error": true, "output": reason}),
                );
                return reason;
            }
            LoopAction::Stop { tool_error, notice } => {
                self.loop_stopped = Some(notice);
                emit(
                    &json!({"type": "api.tool_done", "id": event_id, "error": true, "output": tool_error}),
                );
                return tool_error;
            }
        };
        if let Some(reason) = self.run_hooks(&call.name, &args) {
            if let Some(track_key) = loop_track_key {
                self.record_recent_call(track_key, outcome_hash(true, &reason));
            }
            emit(
                &json!({"type": "api.tool_done", "id": event_id, "error": true, "output": reason}),
            );
            return reason;
        }
        let mcp = self
            .request
            .mcp_tools
            .iter()
            .position(|t| t.name == call.name);
        let result = if call.name == SEARCH_MCP_TOOL && self.external_mcp_deferred {
            Ok(self.search_mcp_tools(&args))
        } else if call.name == CALL_MCP_TOOL && self.external_mcp_deferred {
            self.call_deferred_mcp(event_id, &args)
        } else if let Some(index) = mcp {
            let tool = &self.request.mcp_tools[index];
            if tool.server == crate::harness::mcp_proxy::OWN_SERVER {
                let name = tool.tool.clone();
                self.call_own(event_id, &name, &args, NO_RESULT)
            } else {
                self.call_mcp(index, event_id, &args)
            }
        } else {
            match call.name.as_str() {
                "update_plan" => {
                    emit(&json!({"type": "api.todos", "steps": args["steps"]}));
                    Ok(PLAN_SHOWN.to_string())
                }
                "ask_user" => self.ask(event_id, &args),
                crate::harness::own_tools::secret::TOOL => self.call_own(
                    event_id,
                    crate::harness::own_tools::secret::TOOL,
                    &args,
                    "The turn ended before the user answered",
                ),
                "job_output" | "job_kill" | "job_list" => {
                    self.call_own(event_id, &call.name, &args, NO_RESULT)
                }
                name => {
                    let stale = self.stale(name, &args);
                    let approval =
                        crate::harness::tools::approval(name, &args, self.request.mode, &self.root)
                            .filter(|_| stale.is_none() && !self.reads_saved_output(name, &args));
                    let outcome = match approval {
                        Some((title, detail, target, asks)) => {
                            self.approve_outcome(event_id, &title, &detail, target, asks)
                        }
                        None => ApprovalOutcome::Allowed,
                    };
                    if let Some(stale) = stale {
                        Err(stale.into())
                    } else if matches!(outcome, ApprovalOutcome::Cancelled) {
                        Err(CANCELLED.into())
                    } else if matches!(outcome, ApprovalOutcome::Allowed)
                        && name == "read_file"
                        && let Some(image) = self.read_image(&args)
                    {
                        image
                    } else if matches!(outcome, ApprovalOutcome::Allowed) && name == "bash" {
                        self.call_own(event_id, name, &args, NO_RESULT)
                    } else if matches!(outcome, ApprovalOutcome::Allowed) {
                        let result = self
                            .prefetched
                            .remove(event_id)
                            .unwrap_or_else(|| crate::harness::tools::run(name, &args, &self.root));
                        if result.is_ok() {
                            self.saw(name, &args);
                        }
                        result
                    } else {
                        self.denied = true;
                        Err(DENIED.into())
                    }
                }
            }
        };
        let error = result.is_err();
        let whole = match result {
            Ok(text) => text,
            Err(e) => e.to_string(),
        };
        let mut text = self.fit(event_id, whole);
        if let Some(track_key) = loop_track_key {
            self.record_recent_call(track_key, outcome_hash(error, &text));
        }
        if let Some(nudge) = loop_nudge {
            let _ = write!(text, "\n\n{nudge}");
        }
        let mut done =
            json!({"type": "api.tool_done", "id": event_id, "error": error, "output": text});
        if !error
            && crate::harness::tools::writes(&call.name)
            && let Some(path) = args["path"].as_str()
        {
            done["path"] = json!(crate::harness::tools::shown(
                &crate::platform::files::paths::resolve(&self.root, path),
                &self.root
            ));
        }
        emit(&done);
        text
    }

    pub(super) fn run_hooks(&self, tool: &str, args: &Value) -> Option<String> {
        let (hook_name, hook_input) = hook_tool(tool, args);
        let hooks = self.request.hooks.iter().filter(|hook| {
            hook.event == HookEvent::PreToolUse
                && (hook.matches(hook_name) || (hook_name != tool && hook.matches(tool)))
        });
        let mut input = json!({
            "session_id": self.session_id,
            "cwd": self.request.root,
            "tool_name": hook_name,
            "tool_input": hook_input,
        });
        hooks.into_iter().find_map(|hook| {
            input["hook_event_name"] = Value::from(hook.event.cli_name());
            crate::harness::hooks::run_tool_hook(hook, &input, &self.request.root)
        })
    }

    pub(super) fn prefetch(&mut self, calls: &[(&Call, &str)]) {
        let reads: Vec<(&Call, &str, Value)> = calls
            .iter()
            .map_while(|&(call, event_id)| {
                let args: Value = serde_json::from_str(&call.arguments).ok()?;
                self.reads_alone(&call.name, &args)
                    .then_some((call, event_id, args))
            })
            .collect();
        if reads.len() < 2 {
            return;
        }
        let root = &self.root;
        let results: Vec<(String, Result<String, Error>)> = std::thread::scope(|s| {
            let running: Vec<_> = reads
                .iter()
                .map(|(call, _, args)| {
                    s.spawn(move || crate::harness::tools::run(&call.name, args, root))
                })
                .collect();
            running
                .into_iter()
                .zip(&reads)
                .filter_map(|(run, (_, event_id, _))| {
                    Some(((*event_id).to_string(), run.join().ok()?))
                })
                .collect()
        });
        self.prefetched.extend(results);
    }

    fn reads_alone(&self, name: &str, args: &Value) -> bool {
        let hook_name = hook_tool_name(name);
        self.offers(name)
            && matches!(
                name,
                "read_file" | "list_dir" | "glob" | "grep" | "fetch_url"
            )
            && !self.request.mcp_tools.iter().any(|t| t.name == name)
            && !self.request.hooks.iter().any(|h| {
                h.event == HookEvent::PreToolUse
                    && (h.matches(hook_name) || (hook_name != name && h.matches(name)))
            })
            && crate::harness::tools::approval(name, args, self.request.mode, &self.root).is_none()
            && !(name == "read_file"
                && args["path"]
                    .as_str()
                    .is_some_and(|p| patchwork_domain::chats::image_media_type(p).is_some()))
    }

    /// Why a write would undo a change made to the file since the model last read or wrote it,
    /// as by the user meanwhile.
    fn stale(&self, name: &str, args: &Value) -> Option<String> {
        if name != "write_file" {
            return None;
        }
        let path = crate::platform::files::paths::resolve(&self.root, args["path"].as_str()?);
        let seen = self.seen.get(&path)?;
        (version(&path)? != *seen).then(|| {
            format!(
                "{} changed since you last read it, and writing it would undo that change. Read it again, then make your change.",
                crate::harness::tools::shown(&path, &self.root)
            )
        })
    }

    /// Notes the file a read or write left, for `stale`.
    fn saw(&mut self, name: &str, args: &Value) {
        if matches!(name, "read_file" | "write_file" | "edit_file")
            && let Some(path) = args["path"].as_str()
        {
            let path = crate::platform::files::paths::resolve(&self.root, path);
            if let Some(version) = version(&path) {
                self.seen.insert(path, version);
            }
        }
    }

    /// Detects a model stuck repeating the exact same tool call (`A, A, A`) or a short cycle
    /// (`A, B, A, B, A, B`, up to period 4) while getting the exact same outcome each time: nudges
    /// at 3 repeats, skips execution at 4, and stops the turn cleanly at 5 instead of looping
    /// until compaction. Polling tools and calls whose output changes between repeats are never
    /// flagged.
    fn check_loop(&self, name: &str, args: &Value) -> LoopAction {
        let inner = matches!(name, "call_patchwork_tool" | "call_mcp_tool")
            .then(|| {
                args["name"]
                    .as_str()
                    .or_else(|| args["ToolName"].as_str())
                    .or_else(|| args["tool_name"].as_str())
            })
            .flatten();
        if is_polling_tool(name) || inner.is_some_and(is_polling_tool) {
            return LoopAction::Proceed { track_key: None };
        }
        let key = format!("{name} {args}");
        let mut best: Option<(usize, usize, u64)> = None;
        for period in 1..=MAX_CYCLE_PERIOD {
            if let Some((reps, expected_outcome)) =
                trailing_cycle_repeats(&self.recent_calls, &key, period)
                && reps >= LOOP_NUDGE_AT
                && best.is_none_or(|(best_reps, _, _)| reps > best_reps)
            {
                best = Some((reps, period, expected_outcome));
            }
        }
        let Some((reps, period, expected_outcome)) = best else {
            return LoopAction::Proceed {
                track_key: Some(key),
            };
        };
        let what = if period == 1 {
            "this exact tool call".to_string()
        } else {
            format!("this exact {period}-call tool sequence")
        };
        if reps >= LOOP_STOP_AT {
            let tool_error =
                format!("Stopped: you repeated {what} {reps} times in a row with no progress.");
            let notice = format!(
                "Stopped: the model repeated {what} {reps} times in a row. Send a message to steer or continue."
            );
            LoopAction::Stop { tool_error, notice }
        } else if reps >= LOOP_SKIP_AT {
            LoopAction::Skip {
                track_key: key,
                outcome: expected_outcome,
                reason: format!(
                    "Skipped execution: you have repeated {what} {reps} times in a row. Do not call it again; try a genuinely different approach, or stop and tell the user what is blocking you."
                ),
            }
        } else {
            LoopAction::Nudge {
                track_key: key,
                message: format!(
                    "(You have now repeated {what} {reps} times in a row, and repeating it will not make progress. Try a different approach, or tell the user what is in the way.)"
                ),
            }
        }
    }

    fn record_recent_call(&mut self, key: String, outcome: u64) {
        self.recent_calls.push(RecentCall { key, outcome });
        if self.recent_calls.len() > MAX_RECENT_CALLS {
            let drop = self.recent_calls.len() - MAX_RECENT_CALLS;
            self.recent_calls.drain(..drop);
        }
    }

    /// Searches deferred external MCP tools by server and/or keywords, returning exact names,
    /// descriptions, and JSON parameter schemas.
    fn search_mcp_tools(&self, args: &Value) -> String {
        let own_server = crate::harness::mcp_proxy::OWN_SERVER;
        let server_filter = args["server"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let query = args["query"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        let limit = args["limit"]
            .as_u64()
            .map_or(20, |n| n.clamp(1, 50) as usize);

        let mut matches = Vec::new();
        let mut total = 0usize;
        for t in self
            .request
            .mcp_tools
            .iter()
            .filter(|t| t.server != own_server)
        {
            if let Some(server) = server_filter
                && !t.server.eq_ignore_ascii_case(server)
            {
                continue;
            }
            if !terms.is_empty() {
                let hay =
                    format!("{} {} {} {}", t.server, t.tool, t.name, t.description).to_lowercase();
                if !terms.iter().all(|term| hay.contains(term)) {
                    continue;
                }
            }
            total += 1;
            if matches.len() < limit {
                matches.push(json!({
                    "name": t.name,
                    "server": t.server,
                    "tool": t.tool,
                    "description": t.description,
                    "parameters": t.parameters,
                }));
            }
        }
        json!({
            "totalMatches": total,
            "returned": matches.len(),
            "tools": matches,
        })
        .to_string()
    }

    /// Resolves and runs a deferred external MCP tool through the same hooks and approval flow
    /// as a direct MCP call.
    fn call_deferred_mcp(&mut self, id: &str, args: &Value) -> Result<String, Error> {
        let requested = args["name"].as_str().unwrap_or_default().trim();
        if requested.is_empty() {
            return Err("Give the tool name to call (from search_mcp_tools).".into());
        }
        let own_server = crate::harness::mcp_proxy::OWN_SERVER;
        let index = self
            .request
            .mcp_tools
            .iter()
            .position(|t| t.server != own_server && t.name == requested)
            .or_else(|| {
                let (server, tool) = requested.split_once('/')?;
                self.request
                    .mcp_tools
                    .iter()
                    .position(|t| t.server != own_server && t.server == server && t.tool == tool)
            })
            .or_else(|| {
                let mut bare = self
                    .request
                    .mcp_tools
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.server != own_server && t.tool == requested);
                let (idx, _) = bare.next()?;
                bare.next().is_none().then_some(idx)
            })
            .ok_or_else(|| {
                format!("No external MCP tool named '{requested}'. Use search_mcp_tools to find its exact name.")
            })?;
        let inner_args = match args.get("arguments") {
            Some(Value::Object(_)) => args["arguments"].clone(),
            Some(Value::Null) | None => json!({}),
            Some(_) => return Err("arguments must be a JSON object.".into()),
        };
        let tool_name = self.request.mcp_tools[index].name.clone();
        if let Some(reason) = self.run_hooks(&tool_name, &inner_args) {
            return Err(reason.into());
        }
        self.call_mcp(index, id, &inner_args)
    }

    /// A result the model can take whole, or its start and end, with the whole of it saved to a
    /// file in the session's folder for the model to read on.
    pub(super) fn fit(&self, id: &str, text: String) -> String {
        if text.len() <= crate::harness::tools::MAX_RESULT {
            return text;
        }
        let name: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        let name = if name.is_empty() {
            uuid::Uuid::new_v4().simple().to_string()
        } else {
            name
        };
        let path = self.saved_output_dir().join(format!("{name}.txt"));
        let saved = crate::platform::files::paths::write_private(&path, &text).is_ok();
        crate::harness::tools::cap(text, saved.then_some(path.as_path()))
    }

    /// Whether a call only reads output `fit` saved, which needs no approval though it is outside
    /// the project.
    fn reads_saved_output(&self, name: &str, args: &Value) -> bool {
        matches!(name, "read_file" | "grep")
            && args["path"].as_str().is_some_and(|p| {
                let path = crate::platform::files::paths::resolve(&self.root, p);
                // A path that climbs out with `..` does not count.
                !p.contains("..") && path.starts_with(self.saved_output_dir())
            })
    }

    /// Opens the image `read_file` was pointed at for the model to see, or None when the path is
    /// not an image.
    pub(super) fn read_image(&mut self, args: &Value) -> Option<Result<String, Error>> {
        let path = crate::platform::files::paths::resolve(&self.root, args["path"].as_str()?);
        let path = path.to_str()?;
        patchwork_domain::chats::image_media_type(path)?;
        let image = crate::harness::images::attachment(path)
            .and_then(|a| crate::harness::images::load_images(&[a]))
            .and_then(|images| {
                images
                    .into_iter()
                    .next()
                    .ok_or_else(|| format!("{path} is not an image file").into())
            });
        Some(image.map(|image| {
            self.read_images.push(ImageIn {
                media_type: image.media_type.into(),
                data: image.data,
            });
            format!("{path} is an image; it follows the tool results.")
        }))
    }

    /// Whether `name` is one of the tools this turn was given (or a deferred MCP tool).
    fn offers(&self, name: &str) -> bool {
        self.tools
            .as_array()
            .is_some_and(|tools| tools.iter().any(|t| t["function"]["name"] == name))
            || self.request.mcp_tools.iter().any(|t| t.name == name)
    }

    /// Has Patchwork call an MCP tool, once the user approves where the access mode asks and the
    /// permission rules allow it.
    pub(super) fn call_mcp(
        &mut self,
        index: usize,
        id: &str,
        args: &Value,
    ) -> Result<String, Error> {
        let tool = &self.request.mcp_tools[index];
        let asks = match self.request.mode {
            AccessMode::FullAccess => false,
            AccessMode::Supervised => true,
            _ => !tool.read_only,
        };
        let (server, name) = (tool.server.clone(), tool.tool.clone());
        match self.approve_outcome(
            id,
            &format!("Use {name} from {server}"),
            &args.to_string(),
            Target::new(PermissionKind::Mcp, [format!("{server}/{name}")]),
            asks,
        ) {
            ApprovalOutcome::Allowed => {}
            ApprovalOutcome::Cancelled => return Err(CANCELLED.into()),
            ApprovalOutcome::Denied => {
                self.denied = true;
                return Err(DENIED.into());
            }
        }
        self.call_tool(
            id,
            &server,
            &name,
            args,
            "The turn ended before the tool finished",
        )
    }

    /// Has Patchwork run one of its own tools, and waits for the result; `ended` is the error
    /// when the turn ends first.
    fn call_own(
        &mut self,
        id: &str,
        tool: &str,
        args: &Value,
        ended: &str,
    ) -> Result<String, Error> {
        self.call_tool(id, crate::harness::mcp_proxy::OWN_SERVER, tool, args, ended)
    }

    /// Announces the tool call `id` on `server` and waits for its result; `ended` is the error
    /// when the turn ends first.
    fn call_tool(
        &mut self,
        id: &str,
        server: &str,
        tool: &str,
        args: &Value,
        ended: &str,
    ) -> Result<String, Error> {
        emit(&json!({
            "type": "api.mcp_call", "id": id, "server": server,
            "tool": tool, "arguments": args,
        }));
        let reply = self.wait(id).ok_or(ended)?;
        let output = reply["output"].as_str().unwrap_or_default().to_string();
        if reply["error"] == true {
            Err(output.into())
        } else {
            Ok(output)
        }
    }

    pub(super) fn approve_outcome(
        &mut self,
        id: &str,
        title: &str,
        detail: &str,
        target: Target,
        asks: bool,
    ) -> ApprovalOutcome {
        let Target { kind, resources } = target;
        emit(&json!({
            "type": if asks { "api.approval" } else { "api.check" }, "id": id, "title": title, "detail": detail,
            "kind": kind, "resources": resources,
        }));
        match self.wait(id) {
            Some(reply) if reply["allow"] == true => ApprovalOutcome::Allowed,
            Some(reply) if reply["cancel"] == true => ApprovalOutcome::Cancelled,
            None => ApprovalOutcome::Cancelled,
            Some(_) => ApprovalOutcome::Denied,
        }
    }

    pub(super) fn ask(&mut self, id: &str, args: &Value) -> Result<String, Error> {
        let questions: Vec<Value> = args["questions"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(i, q)| {
                json!({
                    "id": format!("q{i}"),
                    "header": q["header"].as_str().unwrap_or_default(),
                    "question": q["question"].as_str().unwrap_or_default(),
                    "options": q["options"],
                    "multiSelect": q["multi_select"] == true,
                })
            })
            .collect();
        if questions.is_empty() {
            return Err("Give at least one question".into());
        }
        emit(&json!({"type": "api.question", "id": id, "questions": questions}));
        let reply = self
            .wait(id)
            .ok_or("The turn ended before the user answered")?;
        if reply["cancel"] == true {
            return Err(CANCELLED.into());
        }
        if reply["allow"] != true {
            return Err(
                "The user dismissed the questions. Carry on with your best judgment.".into(),
            );
        }
        let lines: Vec<String> = questions
            .iter()
            .map(|q| {
                let qid = q["id"].as_str().unwrap_or_default();
                let answer: Vec<&str> = reply["answers"][qid]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                let answer = if answer.is_empty() {
                    "(no answer)".into()
                } else {
                    answer.join(", ")
                };
                format!("{}: {answer}", q["question"].as_str().unwrap_or_default())
            })
            .collect();
        Ok(format!("The user answered:\n{}", lines.join("\n")))
    }

    /// Waits for the reply to the request `id`, keeping steering messages that come meanwhile.
    /// None when the turn ends or the user stops it first.
    pub(super) fn wait(&mut self, id: &str) -> Option<Value> {
        if self.stopped() {
            return None;
        }
        while let Ok(v) = self.input.recv() {
            match v["type"].as_str() {
                Some("reply") if v["id"] == id => return Some(v),
                Some("interrupt") => return None,
                Some("steer" | "compact") => self.steers.push(v),
                Some("compactWindow") => {
                    self.request.compact_window = v["window"].as_u64().unwrap_or(0);
                }
                _ => {}
            }
        }
        self.closed = true;
        None
    }
}

/// Tools whose output naturally changes over time even with identical arguments.
fn is_polling_tool(name: &str) -> bool {
    let bare = name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__").map(|(_, tool)| tool))
        .or_else(|| name.rsplit_once('/').map(|(_, tool)| tool))
        .unwrap_or(name);
    let bare = bare
        .strip_prefix("patchwork_")
        .or_else(|| bare.strip_prefix("patchwork."))
        .unwrap_or(bare);
    [
        "job_output",
        "job_list",
        "read_terminal",
        "preview_logs",
        "preview_console_logs",
        "preview_network",
        "monitor",
        "taskoutput",
        "task_output",
        "command_status",
        "schedule",
        "wait_for_chat",
        "sleep",
        "bashoutput",
        "bash_output",
    ]
    .iter()
    .any(|tool| bare.eq_ignore_ascii_case(tool))
}

fn outcome_hash(is_error: bool, output: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    is_error.hash(&mut hasher);
    output.hash(&mut hasher);
    hasher.finish()
}

/// Counts how many consecutive copies (including the incoming `next_key` call) of a
/// `period`-length cycle with identical `(key, outcome)` entries appear at the end of `calls`.
/// Returns `(repeats, expected_outcome_for_next_key)` when at least 2 copies match.
fn trailing_cycle_repeats(
    calls: &[RecentCall],
    next_key: &str,
    period: usize,
) -> Option<(usize, u64)> {
    let prefix_len = period.checked_sub(1)?;
    let min_completed = period + prefix_len;
    if calls.len() < min_completed {
        return None;
    }
    let prefix_start = calls.len() - prefix_len;
    let prev_start = prefix_start - period;
    let prev_cycle = &calls[prev_start..prefix_start];
    if calls[prefix_start..] != prev_cycle[..prefix_len] || prev_cycle[prefix_len].key != next_key {
        return None;
    }
    let mut completed = 1;
    let mut end = prev_start;
    while end >= period && &calls[end - period..end] == prev_cycle {
        completed += 1;
        end -= period;
    }
    Some((completed + 1, prev_cycle[prefix_len].outcome))
}

/// A file's modified time and length, which change whenever it is written.
fn version(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Tells Patchwork a call started. A message to the person carries its words, so they show as
/// the reply's text from the start; other calls send no input, which can be long.
fn hook_tool_name(tool: &str) -> &str {
    match tool {
        "bash" => "Bash",
        "edit_file" => "Edit",
        "write_file" => "Write",
        "read_file" => "Read",
        "fetch_url" => "WebFetch",
        "glob" => "Glob",
        "grep" => "Grep",
        "list_dir" => "LS",
        _ => tool,
    }
}

fn hook_tool<'a>(tool: &'a str, args: &Value) -> (&'a str, Value) {
    let name = hook_tool_name(tool);
    let input = match tool {
        "edit_file" | "write_file" | "read_file" => {
            let mut input = args.clone();
            if let Some(map) = input.as_object_mut()
                && !map.contains_key("file_path")
                && let Some(path) = map.get("path").cloned()
            {
                map.insert("file_path".into(), path);
            }
            input
        }
        _ => args.clone(),
    };
    (name, input)
}

fn started(event_id: &str, call: &Call, summary: &str, args: &Value) {
    let mut event =
        json!({"type": "api.tool", "id": event_id, "name": call.name, "summary": summary});
    if call.name.ends_with(patchwork_domain::chats::MESSAGE_TOOL) {
        event["input"] = json!({"message": args["message"]});
    }
    emit(&event);
}
