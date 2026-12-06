//! Running the `code` tool: a script in the sandbox, its calls made through the agent's own
//! tool calls, and the record that lets an execution resume and roll back.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use serde_json::{Value, json};

use crate::harness::Error;
use crate::harness::code::records::{
    Execution, RecordedCall, Revert, Snippet, Snippets, Status, Store, check_size,
};
use crate::harness::code::sandbox::{self, Interruption, Message, Outcome, SCRIPT_TIME};

use super::Agent;
use super::request::Call;

/// How often a running script checks whether the user stopped the turn.
const STOP_POLL: Duration = Duration::from_millis(100);

/// The longest a script's logs may be, all told, in its record.
const MAX_LOGS: usize = 100_000;

/// Tools whose calls change nothing, which rolling back has nothing to undo for.
const READS: &[&str] = &[
    "read_file",
    "list_dir",
    "glob",
    "grep",
    "fetch_url",
    "job_output",
    "job_list",
    "update_plan",
    "ask_user",
    "computer_screenshot",
];

/// What one pass of a script has done so far.
struct Pass<'a> {
    call_id: &'a str,
    /// The calls a resumed execution made before, which replay in order.
    recorded: Vec<RecordedCall>,
    seq: usize,
    replayed: usize,
    /// Why the pass must end now, as a status and the error it ends with.
    end: Option<(Status, String)>,
}

impl Agent {
    /// Runs the `code` tool's action for the call `call_id`.
    pub(super) fn run_code(&mut self, call_id: &str, args: &Value) -> Result<String, Error> {
        let store = Store::new(self.saved_output_dir().join("executions"));
        let id = || {
            args["id"]
                .as_str()
                .filter(|id| !id.trim().is_empty())
                .map(str::trim)
                .ok_or_else(|| Error::from("id is required"))
        };
        match args["action"].as_str().unwrap_or("run") {
            "run" => {
                let code = args["code"]
                    .as_str()
                    .filter(|code| !code.trim().is_empty())
                    .ok_or("code is required")?;
                check_size("The code", &json!(code))?;
                store.prune();
                self.execute(
                    call_id,
                    &store,
                    Execution::new(code.to_string()),
                    Vec::new(),
                )
            }
            "resume" => {
                let id = id()?;
                let mut execution = store
                    .load(id)
                    .ok_or_else(|| format!("There is no execution {id}"))?;
                if !execution.status.resumable() {
                    return Err(format!(
                        "Execution {id} is {}; only a paused or failed execution can be resumed",
                        execution.status.label()
                    )
                    .into());
                }
                let recorded = std::mem::take(&mut execution.calls);
                execution.status = Status::Running;
                execution.error = None;
                execution.result = None;
                execution.logs.clear();
                self.execute(call_id, &store, execution, recorded)
            }
            "rollback" => self.rollback(call_id, &store, id()?),
            "list" => Ok(crate::harness::code::listing(&store.list())),
            "delete" => {
                let id = id()?;
                store.delete(id)?;
                Ok(format!("Deleted execution {id}"))
            }
            other => Err(format!("There is no action {other}").into()),
        }
    }

    /// Runs one pass of `execution`'s script, replaying `recorded` first, and reports how it
    /// ended.
    fn execute(
        &mut self,
        call_id: &str,
        store: &Store,
        mut execution: Execution,
        recorded: Vec<RecordedCall>,
    ) -> Result<String, Error> {
        store.save(&mut execution)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let script = sandbox::start(
            crate::harness::code::prelude(&self.catalog),
            crate::harness::code::normalize(&execution.code),
            SCRIPT_TIME,
            Arc::clone(&cancel),
        )?;
        let mut pass = Pass {
            call_id,
            recorded,
            seq: 0,
            replayed: 0,
            end: None,
        };
        let outcome = loop {
            match script.messages.recv_timeout(STOP_POLL) {
                Ok(Message::Host { op, payload, reply }) => {
                    let answer = self.host(&mut execution, &mut pass, store, &op, &payload);
                    if pass.end.is_some() || self.stopped() || self.closed {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    let _ = reply.send(answer);
                }
                Ok(Message::Done(outcome)) => break outcome,
                Err(RecvTimeoutError::Timeout) => {
                    if self.stopped() || self.closed {
                        cancel.store(true, Ordering::SeqCst);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    break Outcome {
                        result: Err("The sandbox stopped unexpectedly".into()),
                        logs: Vec::new(),
                        interrupted: None,
                    };
                }
            }
        };
        script.join();
        self.settle(&mut execution, pass.end, outcome);
        store.save(&mut execution)?;
        Ok(crate::harness::code::report(&execution, pass.replayed))
    }

    /// Sets how `execution` ended from why its pass ended and what the script came to.
    fn settle(&self, execution: &mut Execution, end: Option<(Status, String)>, outcome: Outcome) {
        let mut logs = outcome.logs;
        let mut total = 0;
        logs.retain(|line| {
            total += line.len();
            total <= MAX_LOGS
        });
        execution.logs = logs;
        let (status, error) = if let Some((status, error)) = end {
            (status, Some(error))
        } else if self.stopped()
            || self.closed
            || outcome.interrupted == Some(Interruption::Cancelled)
        {
            (
                Status::Paused,
                Some("The turn was stopped before the script finished".into()),
            )
        } else if outcome.interrupted == Some(Interruption::OutOfTime) {
            (
                Status::Failed,
                Some(format!(
                    "The script ran its own code for more than {} seconds",
                    SCRIPT_TIME.as_secs()
                )),
            )
        } else {
            match outcome.result {
                Ok(json) => {
                    let value = json.and_then(|json| serde_json::from_str::<Value>(&json).ok());
                    if let Some(Err(error)) = value.as_ref().map(|v| check_size("The result", v)) {
                        (Status::Failed, Some(error))
                    } else {
                        execution.result = value;
                        (Status::Completed, None)
                    }
                }
                Err(error) => (Status::Failed, Some(error)),
            }
        };
        execution.status = status;
        execution.error = error;
    }

    /// Answers one call of the sandbox's host function.
    fn host(
        &mut self,
        execution: &mut Execution,
        pass: &mut Pass<'_>,
        store: &Store,
        op: &str,
        payload: &str,
    ) -> Result<String, String> {
        if pass.end.is_some() {
            return Err("The execution has ended".into());
        }
        let payload: Value = serde_json::from_str(payload).map_err(|e| e.to_string())?;
        let json = |value: Value| Ok(value.to_string());
        match op {
            "call" => self.script_call(execution, pass, store, &payload),
            "search" => json(json!(
                self.catalog.search(payload.as_str().unwrap_or_default())
            )),
            "describe" => {
                let target = payload.as_str().unwrap_or_default();
                self.catalog
                    .describe(target)
                    .map(|text| json!(text).to_string())
                    .ok_or_else(|| {
                        format!("Nothing is named {target}; codemode.search finds tools")
                    })
            }
            "step_get" => {
                let name = payload.as_str().unwrap_or_default();
                json(match execution.steps.get(name) {
                    Some(value) => json!({"found": true, "value": value}),
                    None => json!({"found": false}),
                })
            }
            "step_put" => {
                let name = payload["name"].as_str().unwrap_or_default().to_string();
                let value = payload["value"].clone();
                check_size(&format!("Step {name}"), &value)?;
                execution.steps.insert(name, value);
                store.save(execution).map_err(|e| e.to_string())?;
                json(Value::Null)
            }
            "snippet" => {
                let name = payload.as_str().unwrap_or_default();
                self.snippets()
                    .all()
                    .remove(name)
                    .map(|snippet| json!(snippet.source).to_string())
                    .ok_or_else(|| format!("There is no snippet named {name}"))
            }
            "save_snippet" => {
                let snippet = Snippet {
                    source: payload["source"].as_str().unwrap_or_default().to_string(),
                    description: payload["description"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                };
                self.snippets()
                    .save(payload["name"].as_str().unwrap_or_default(), snippet)
                    .map_err(|e| e.to_string())?;
                json(Value::Null)
            }
            "snippets" => json(json!(
                self.snippets()
                    .all()
                    .into_iter()
                    .map(|(name, s)| json!({"name": name, "description": s.description}))
                    .collect::<Vec<_>>()
            )),
            other => Err(format!("The sandbox asked for {other}, which it cannot do")),
        }
    }

    /// The project's snippets.
    fn snippets(&self) -> Snippets {
        Snippets::new(
            &Path::new(&self.request.sessions_dir).join("snippets"),
            &self.root,
        )
    }

    /// A tool call the script made: replayed from the record when the execution made it before,
    /// otherwise run as a call of its own, shown inside the `code` call, and recorded.
    fn script_call(
        &mut self,
        execution: &mut Execution,
        pass: &mut Pass<'_>,
        store: &Store,
        payload: &Value,
    ) -> Result<String, String> {
        let tool = payload["tool"].as_str().unwrap_or_default().to_string();
        let args = payload["args"].clone();
        if self.catalog.by_tool(&tool).is_none() {
            return Err(format!("{tool} is not available to scripts"));
        }
        if !args.is_object() {
            return Err(format!("{tool} takes one object of its arguments"));
        }
        let seq = pass.seq;
        pass.seq += 1;
        if let Some(before) = pass.recorded.get(seq).cloned() {
            if before.tool != tool || before.args != args {
                let error = format!(
                    "The script diverged from its record at call {}: it made {tool} {args} where the record has {} {}",
                    seq + 1,
                    before.tool,
                    before.args
                );
                pass.end = Some((Status::Failed, error.clone()));
                return Err(error);
            }
            pass.replayed += 1;
            let answer = if before.error {
                Err(before.output.clone())
            } else {
                Ok(json!(before.output).to_string())
            };
            execution.calls.push(before);
            store.save(execution).map_err(|e| e.to_string())?;
            return answer;
        }
        if let Err(error) = check_size(&format!("The arguments of {tool}"), &args) {
            pass.end = Some((Status::Failed, error.clone()));
            return Err(error);
        }
        let revert = crate::harness::tools::writes(&tool)
            .then(|| args["path"].as_str())
            .flatten()
            .and_then(|path| {
                Revert::capture(&crate::platform::files::paths::resolve(&self.root, path))
            });
        let call = Call {
            id: format!("{}-{}", pass.call_id, seq + 1),
            name: tool.clone(),
            arguments: args.to_string(),
        };
        self.code_parent = Some(pass.call_id.to_string());
        self.denied = false;
        let (output, error) = self.call_outcome(&call);
        self.code_parent = None;
        if self.denied {
            self.denied = false;
            let reason = format!("The user denied {tool}, which ends the execution");
            pass.end = Some((Status::Rejected, reason));
            return Err(output);
        }
        if self.stopped() || self.closed {
            return Err(output);
        }
        if let Err(size) = check_size(&format!("The result of {tool}"), &json!(output)) {
            pass.end = Some((Status::Failed, size.clone()));
            return Err(size);
        }
        execution.calls.push(RecordedCall {
            tool,
            args,
            output: output.clone(),
            error,
            revert: revert.filter(|_| !error),
            reverted: false,
        });
        store.save(execution).map_err(|e| e.to_string())?;
        if error {
            Err(output)
        } else {
            Ok(json!(output).to_string())
        }
    }

    /// Undoes the file changes of execution `id`, newest first, each once the user approves
    /// where writing the file would ask.
    fn rollback(&mut self, call_id: &str, store: &Store, id: &str) -> Result<String, Error> {
        let mut execution = store
            .load(id)
            .ok_or_else(|| format!("There is no execution {id}"))?;
        if execution.status == Status::RolledBack {
            return Err(format!("Execution {id} is already rolled back").into());
        }
        let (mut undone, mut kept, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for i in (0..execution.calls.len()).rev() {
            let call = &execution.calls[i];
            if call.reverted {
                continue;
            }
            let Some(revert) = call.revert.clone() else {
                if !call.error && self.leaves_changes(&call.tool) {
                    kept.push(format!("{} {}", call.tool, call.args));
                }
                continue;
            };
            let shown = crate::harness::tools::shown(&revert.path, &self.root);
            let args = json!({"path": revert.path});
            let outcome = match crate::harness::tools::approval(
                "write_file",
                &args,
                self.request.mode,
                &self.root,
            ) {
                Some((_, detail, target, asks)) => self.approve_outcome(
                    &format!("{call_id}-undo-{}", i + 1),
                    "Undo a file change",
                    &detail,
                    target,
                    asks,
                ),
                None => super::calls::ApprovalOutcome::Allowed,
            };
            match outcome {
                super::calls::ApprovalOutcome::Allowed => {}
                super::calls::ApprovalOutcome::Denied => {
                    failed.push(format!("{shown}: the user denied it"));
                    continue;
                }
                super::calls::ApprovalOutcome::Cancelled => {
                    store.save(&mut execution)?;
                    return Err("The turn was stopped.".into());
                }
            }
            match revert.apply() {
                Ok(()) => {
                    execution.calls[i].reverted = true;
                    undone.push(shown);
                }
                Err(e) => failed.push(format!("{shown}: {e}")),
            }
        }
        if failed.is_empty() {
            execution.status = Status::RolledBack;
        }
        store.save(&mut execution)?;
        let mut out = format!(
            "Rolled back execution {id}: undid {} file changes.",
            undone.len()
        );
        for (title, list) in [
            ("Undone", &undone),
            ("Not undone", &failed),
            ("Changes made another way, which stay", &kept),
        ] {
            if !list.is_empty() {
                let _ = write!(out, "\n\n{title}:\n{}", list.join("\n"));
            }
        }
        Ok(out)
    }

    /// Whether a call of `tool` may have changed something that rolling back cannot undo.
    fn leaves_changes(&self, tool: &str) -> bool {
        if READS.contains(&tool) {
            return false;
        }
        !self
            .request
            .mcp_tools
            .iter()
            .any(|t| t.name == tool && t.read_only)
    }
}
