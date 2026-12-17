//! The review and coordination tools: reporting findings, watching a command, reading the
//! state of the chat's MCP servers, running a workflow of chats and suggesting skills.

// Rust guideline compliant 2026-10-09

use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::process::Command;
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use patchwork_domain::chats::{CardAction, CardKind, CardRow, ToolCard};
use serde_json::{Value, json};

use super::session::{chat_row, start_chat};
use super::{Cx, number, required, row, spec, text};
use crate::core::Error;

const FINDINGS: &str = "report_findings";
const MONITOR: &str = "monitor";
const MCP_EVENTS: &str = "mcp_events";
const WORKFLOW: &str = "run_workflow";
const SKILLS: &str = "suggest_skills";

/// The most lines a monitor keeps.
const MONITOR_LINES: usize = 400;

/// The most chats a workflow starts.
const WORKFLOW_STEPS: usize = 8;

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            FINDINGS,
            "Report review findings to the person as a list they can open at each file and line, most severe first.",
            json!({
                "title": {"type": "string"},
                "findings": {"type": "array", "items": {"type": "object", "properties": {
                    "file": {"type": "string"}, "line": {"type": "integer"},
                    "summary": {"type": "string"}, "detail": {"type": "string"},
                    "severity": {"type": "string", "enum": ["important", "warning", "nit", "info"]},
                }, "required": ["summary"]}},
            }),
            &["findings"],
        ),
        spec(
            MONITOR,
            "Run a command and watch what it prints until a line matches, it ends, or time runs out. Use it to wait for a build, a server or a log line.",
            json!({
                "command": {"type": "string"},
                "until": {"type": "string", "description": "A regular expression; the watch ends at the first matching line"},
                "timeout_seconds": {"type": "integer", "description": "At most 600; 120 when left out"},
                "cwd": {"type": "string"},
            }),
            &["command"],
        ),
        spec(
            MCP_EVENTS,
            "Read the state of the MCP servers: which are connected, which failed and why, and their tools.",
            json!({"server": {"type": "string"}}),
            &[],
        ),
        spec(
            WORKFLOW,
            "Run a workflow: start one chat for each step, each with its own prompt, side by side, and show them to the person.",
            json!({
                "title": {"type": "string"},
                "steps": {"type": "array", "items": {"type": "object", "properties": {"label": {"type": "string"}, "prompt": {"type": "string"}}, "required": ["prompt"]}},
            }),
            &["steps"],
        ),
        spec(
            SKILLS,
            "Suggest skills from this computer that fit the task, so the person can turn them on.",
            json!({"task": {"type": "string"}}),
            &["task"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        FINDINGS => Ok(findings(cx, args)),
        MONITOR => monitor(cx, args),
        MCP_EVENTS => Ok(mcp_events(args)),
        WORKFLOW => workflow(cx, args),
        SKILLS => Ok(skills(cx, args)),
        _ => return None,
    })
}

/// How a finding's severity sorts, the most severe first.
fn rank(severity: &str) -> u8 {
    match severity {
        "important" | "error" | "critical" => 0,
        "warning" => 1,
        "nit" => 3,
        _ => 2,
    }
}

fn findings(cx: &Cx<'_>, args: &Value) -> String {
    let mut all: Vec<&Value> = args["findings"]
        .as_array()
        .map(|f| f.iter().collect())
        .unwrap_or_default();
    all.sort_by_key(|f| rank(text(f, "severity")));
    let title = match text(args, "title") {
        "" if all.is_empty() => "No findings".to_string(),
        "" => super::count(all.len(), "finding", "findings"),
        t => t.to_string(),
    };
    let mut card = ToolCard::new(CardKind::Findings, title);
    for f in &all {
        let file = text(f, "file");
        let line = f["line"].as_u64().and_then(|l| u32::try_from(l).ok());
        // The card shows the file and line itself, so the detail is only what was found.
        let detail = text(f, "detail").to_string();
        card = card.row(CardRow {
            label: text(f, "summary").to_string(),
            detail,
            path: (!file.is_empty()).then(|| cx.resolve(file).to_string_lossy().into_owned()),
            line,
            url: None,
            level: match text(f, "severity") {
                "" => "info",
                s => s,
            }
            .to_string(),
        });
    }
    if !all.is_empty() {
        let list: Vec<String> = all
            .iter()
            .map(|f| {
                format!(
                    "- {} ({}:{})",
                    text(f, "summary"),
                    text(f, "file"),
                    f["line"]
                )
            })
            .collect();
        card = card.action(CardAction::StartChat {
            label: "Fix these".into(),
            prompt: format!("Fix these review findings:\n{}", list.join("\n")),
        });
    }
    card.data(json!({"count": all.len()})).to_json()
}

fn monitor(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let command = required(args, "command")?;
    let until = match text(args, "until") {
        "" => None,
        p => Some(
            regex::Regex::new(p).map_err(|e| format!("until is not a regular expression: {e}"))?,
        ),
    };
    let dir = match text(args, "cwd") {
        "" => cx.workdir(),
        d => cx.resolve(d),
    };
    if cx.chat.access_mode == crate::core::chats::AccessMode::Supervised {
        cx.confirm(
            "Run and watch a command?",
            &format!("{command}\nin {}", dir.display()),
        )?;
    }
    let limit = Duration::from_secs(number(args, "timeout_seconds", 120).clamp(1, 600));
    // The model wrote the command, so it runs in the shell the bash tool uses, which the agent is
    // told about; Windows has no `sh`.
    let mut shell = crate::platform::shell_command(command)
        .ok_or_else(|| format!("No shell was found to run {command} in"))?;
    shell
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        shell.process_group(0)
    };
    let mut child = crate::platform::processes::tied::spawn(&mut shell)
        .map_err(|e| format!("Could not run {command}: {e}"))?;
    let (send, lines) = mpsc::channel::<String>();
    for out in [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        child
            .stderr
            .take()
            .map(|e| Box::new(e) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let send = send.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
    }
    drop(send);
    let began = Instant::now();
    let mut kept: Vec<String> = Vec::new();
    let mut matched = None;
    let outcome = loop {
        if (cx.stopped)() {
            break "stopped";
        }
        if began.elapsed() > limit {
            break "timed out";
        }
        match lines.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                if until.as_ref().is_some_and(|re| re.is_match(&line)) {
                    matched = Some(line.clone());
                }
                kept.push(line);
                if kept.len() > MONITOR_LINES {
                    kept.remove(0);
                }
                if matched.is_some() {
                    break "matched";
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break "ended",
        }
    };
    let status = if outcome == "ended" {
        child.wait().ok().map(|s| s.to_string())
    } else {
        None
    };
    if outcome != "ended" {
        #[cfg(unix)]
        if let Ok(pid) = i32::try_from(child.id()) {
            let _ = crate::platform::command("kill")
                .args(["-TERM", &format!("-{pid}")])
                .status();
        }
        // The shell's job holds what the command started, which would otherwise keep running.
        #[cfg(windows)]
        crate::platform::processes::running::signal_process_group(
            child.id(),
            crate::platform::processes::running::SIGKILL,
        );
        let _ = child.kill();
        let _ = child.wait();
    }
    let head = match (outcome, &matched, &status) {
        ("matched", Some(line), _) => {
            format!("Matched after {}s: {line}", began.elapsed().as_secs())
        }
        ("ended", _, Some(status)) => format!(
            "The command ended ({status}) after {}s",
            began.elapsed().as_secs()
        ),
        (other, ..) => format!("The watch {other} after {}s", began.elapsed().as_secs()),
    };
    let tail = &kept[kept.len().saturating_sub(120)..];
    Ok(ToolCard::new(CardKind::Monitor, command)
        .body(head.clone())
        .data(json!({"outcome": outcome, "matched": matched, "status": status, "output": tail.join("\n")}))
        .to_json())
}

fn mcp_events(args: &Value) -> String {
    let only = text(args, "server");
    let servers: Vec<_> = crate::core::mcp::client::list()
        .into_iter()
        .filter(|s| only.is_empty() || s.name == only)
        .collect();
    if servers.is_empty() {
        return if only.is_empty() {
            "No MCP servers are set up.".into()
        } else {
            format!("No MCP server is called {only}.")
        };
    }
    let mut card = ToolCard::new(CardKind::List, "MCP servers");
    for s in &servers {
        let state = if s.server.disabled {
            "turned off".to_string()
        } else {
            s.status.to_string()
        };
        let detail = match &s.error {
            Some(e) => format!("{state}: {e}"),
            None => format!("{state}, {}", super::count(s.tools.len(), "tool", "tools")),
        };
        card = card.row(CardRow {
            level: if s.error.is_some() {
                "warning".into()
            } else {
                String::new()
            },
            ..row(s.name.clone(), detail)
        });
    }
    let tools: Vec<Value> = servers.iter().map(|s| json!({"server": s.name, "status": s.status, "error": s.error, "tools": s.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>()})).collect();
    card.data(Value::from(tools)).to_json()
}

fn workflow(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let steps = args["steps"].as_array().cloned().unwrap_or_default();
    if steps.is_empty() {
        return Err("Give steps".into());
    }
    if steps.len() > WORKFLOW_STEPS {
        return Err(format!("A workflow runs at most {WORKFLOW_STEPS} chats at once").into());
    }
    let list: Vec<String> = steps
        .iter()
        .map(|s| {
            format!(
                "- {}",
                match text(s, "label") {
                    "" => text(s, "prompt"),
                    l => l,
                }
            )
        })
        .collect();
    cx.confirm(
        &format!("Start {}?", super::count(steps.len(), "chat", "chats")),
        &list.join("\n"),
    )?;
    let mut card = ToolCard::new(
        CardKind::Task,
        match text(args, "title") {
            "" => "Workflow",
            t => t,
        },
    );
    let mut ids = Vec::new();
    for (n, step) in steps.iter().enumerate() {
        let prompt = required(step, "prompt")?.to_string();
        let label = match text(step, "label") {
            "" => format!("Step {}", n + 1),
            l => l.to_string(),
        };
        let id = start_chat(cx, prompt)?;
        card = card.row(chat_row(&label)).action(CardAction::OpenChat {
            label,
            chat_id: id.clone(),
        });
        ids.push(id);
    }
    Ok(card.data(json!({"chat_ids": ids})).to_json())
}

fn skills(cx: &Cx<'_>, args: &Value) -> String {
    let task = text(args, "task").to_lowercase();
    let words: Vec<&str> = task
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .collect();
    let mut scored: Vec<(usize, crate::core::extensions::skills::Skill)> =
        crate::core::extensions::skills::all(&cx.core.store.settings())
            .into_iter()
            .map(|s| {
                let about = format!("{} {}", s.name, s.description.clone().unwrap_or_default())
                    .to_lowercase();
                (words.iter().filter(|w| about.contains(**w)).count(), s)
            })
            .filter(|(score, _)| *score > 0)
            .collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    if scored.is_empty() {
        return "No skills on this computer fit the task.".into();
    }
    let mut card = ToolCard::new(CardKind::Plugin, "Skills for this");
    for (_, s) in scored.iter().take(6) {
        let state = if s.enabled { "on" } else { "off" };
        card = card.row(CardRow {
            path: Some(s.path.clone()),
            ..row(
                s.name.clone(),
                format!("{state}  {}", s.description.clone().unwrap_or_default()),
            )
        });
    }
    card.data(json!({"skills": scored.iter().take(6).map(|(_, s)| json!({"name": s.name, "enabled": s.enabled})).collect::<Vec<_>>()})).to_json()
}
