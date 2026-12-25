//! The agent's own terminals: shells it opens in the chat's folder, types commands into and
//! reads back, and the person's terminals it may only read.
//!
//! A terminal the agent opens is one of Patchwork's integrated terminals, so it ends with the
//! app and is closed like any other. The agent keeps what each one printed to read it back.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use patchwork_domain::chats::{CardAction, CardKind, ToolCard};
use serde_json::{Value, json};

use super::{Cx, count, number, required, row, spec, text};
use crate::core::{Core, Error};
use crate::sidecars::terminal::{self, FrameSink, TerminalFrame, TerminalInfo};

pub(super) const OPEN: &str = "open_terminal_tab";
pub(super) const RUN: &str = "run_in_terminal";
pub(super) const READ: &str = "read_terminal";
pub(super) const LIST: &str = "list_terminal_tabs";
pub(super) const STOP: &str = "stop_terminal_tab";

/// The size the agent's terminals start at.
const COLS: u16 = 120;
const ROWS: u16 = 32;

/// How much of a terminal's output the agent keeps to read back.
const KEPT: usize = 256 * 1024;

/// How long output must pause before an unknown shell's output is read back.
const QUIET: Duration = Duration::from_millis(1500);

/// Unique prefix for command completion sentinels (`__PW_DONE_<id>__:<exit_code>`).
const SENTINEL_PREFIX: &str = "__PW_DONE_";

/// The most lines a card shows.
const SHOWN_LINES: usize = 40;

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            OPEN,
            "Open a terminal of your own in the chat's folder, running the person's shell. Use it for commands that keep running, such as a dev server or a watcher, and read their output later with read_terminal.",
            json!({
                "cwd": {"type": "string", "description": "The folder to start in; the chat's folder by default"},
            }),
            &[],
        ),
        spec(
            RUN,
            "Type a command into one of your terminals and return what it printed once its output pauses. A command that keeps running goes on in the terminal. Opens a terminal first when you have none.",
            json!({
                "command": {"type": "string", "description": "The command line to run"},
                "terminal": {"type": "integer", "description": "The terminal's number from open_terminal_tab or list_terminal_tabs; your newest one by default"},
                "wait_seconds": {"type": "integer", "minimum": 1, "maximum": 120, "description": "The longest to wait for output to pause; 10 by default"},
            }),
            &["command"],
        ),
        spec(
            READ,
            "Read the last lines a terminal printed: one of yours, or one the person has open in Patchwork.",
            json!({
                "terminal": {"type": "integer", "description": "The terminal's number; your newest one by default"},
                "lines": {"type": "integer", "minimum": 1, "maximum": 400, "description": "How many lines from the end; 40 by default"},
            }),
            &[],
        ),
        spec(
            LIST,
            "List the terminals open in Patchwork: yours and the person's, with their folders and whether their shell still runs.",
            json!({}),
            &[],
        ),
        spec(
            STOP,
            "Close one of your terminals, ending its shell and every process it started.",
            json!({
                "terminal": {"type": "integer", "description": "The terminal's number"},
            }),
            &["terminal"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        OPEN => open(cx, args).map(|(id, info)| opened_card(id, &info)),
        RUN => run(cx, args),
        READ => read(cx, args),
        LIST => Ok(list(cx)),
        STOP => stop(cx, args),
        _ => return None,
    })
}

/// What a terminal printed, kept for the agent to read back.
#[derive(Default)]
struct Log {
    text: String,
    /// How many bytes were cut from the front of `text`.
    dropped: usize,
    /// Whether the shell exited.
    exited: bool,
    /// The shell's exit code, when it exited and the code could be told.
    code: Option<u32>,
    /// When output last arrived.
    last: Option<Instant>,
}

impl Log {
    fn push(&mut self, data: &str) {
        self.text.push_str(data);
        self.last = Some(Instant::now());
        if self.text.len() > KEPT {
            let mut cut = self.text.len() - KEPT / 2;
            while !self.text.is_char_boundary(cut) {
                cut += 1;
            }
            self.text.drain(..cut);
            self.dropped += cut;
        }
    }

    /// Where the output ends, counting what was cut.
    fn end(&self) -> usize {
        self.dropped + self.text.len()
    }

    /// The output since `mark`, as far as it is still kept.
    fn since(&self, mark: usize) -> &str {
        let mut from = mark.saturating_sub(self.dropped).min(self.text.len());
        while !self.text.is_char_boundary(from) {
            from += 1;
        }
        &self.text[from..]
    }
}

/// A terminal the agent opened: the chat it belongs to, the attachment it types with and what
/// it printed.
struct Tab {
    chat: String,
    attachment: u32,
    log: Arc<Mutex<Log>>,
}

fn tabs() -> std::sync::MutexGuard<'static, HashMap<u32, Tab>> {
    static TABS: OnceLock<Mutex<HashMap<u32, Tab>>> = OnceLock::new();
    TABS.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn locked(log: &Mutex<Log>) -> std::sync::MutexGuard<'_, Log> {
    log.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A sink that keeps a terminal's output in `log`.
fn sink(log: &Arc<Mutex<Log>>) -> FrameSink {
    let log = Arc::clone(log);
    Box::new(move |frame: &TerminalFrame| {
        let mut log = locked(&log);
        match frame {
            TerminalFrame::Output { data } => log.push(data),
            TerminalFrame::Exit { code } => {
                log.exited = true;
                log.code = *code;
            }
        }
        true
    })
}

/// Opens a terminal for this chat.
fn open(cx: &Cx<'_>, args: &Value) -> Result<(u32, TerminalInfo), Error> {
    let cwd = match text(args, "cwd") {
        "" => cx.workdir(),
        dir => cx.resolve(dir),
    };
    if !cwd.is_dir() {
        return Err(format!("{} is not a folder", cwd.display()).into());
    }
    let launch = terminal::launch(&cx.core.store.settings().terminal, Some(&cwd), None, None)?;
    let log = Arc::new(Mutex::new(Log::default()));
    let attached = cx.core.terminals.spawn(launch, COLS, ROWS, sink(&log))?;
    let id = attached.info.id;
    tabs().insert(
        id,
        Tab {
            chat: cx.chat.id.clone(),
            attachment: attached.attachment,
            log,
        },
    );
    Ok((id, attached.info))
}

fn opened_card(id: u32, info: &TerminalInfo) -> String {
    ToolCard::new(CardKind::Monitor, format!("Terminal {id}, {}", info.name))
        .body(info.cwd.clone())
        .action(close_action(id))
        .data(json!({"terminal": id, "cwd": info.cwd}))
        .to_json()
}

fn close_action(id: u32) -> CardAction {
    CardAction::RunTool {
        label: "Close".into(),
        tool: STOP.into(),
        args: json!({"terminal": id}).to_string(),
    }
}

fn read_action(id: u32) -> CardAction {
    CardAction::RunTool {
        label: "Read again".into(),
        tool: READ.into(),
        args: json!({"terminal": id}).to_string(),
    }
}

/// This chat's newest terminal that still runs.
fn newest(cx: &Cx<'_>) -> Option<u32> {
    let running: Vec<u32> = cx
        .core
        .terminals
        .list()
        .into_iter()
        .filter(|t| t.running)
        .map(|t| t.id)
        .collect();
    tabs()
        .iter()
        .filter(|(id, tab)| tab.chat == cx.chat.id && running.contains(id))
        .map(|(id, _)| *id)
        .max()
}

/// The terminal the call names, or this chat's newest.
fn which(cx: &Cx<'_>, args: &Value) -> Result<u32, Error> {
    if let Some(id) = args["terminal"].as_u64() {
        return u32::try_from(id).map_err(|e| format!("No terminal has that number: {e}").into());
    }
    newest(cx).ok_or_else(|| "You have no terminal open; open one with open_terminal_tab".into())
}

/// The info of terminal `id`, when it is open.
fn info(cx: &Cx<'_>, id: u32) -> Result<TerminalInfo, Error> {
    cx.core
        .terminals
        .list()
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("Terminal {id} is not open").into())
}

/// The log of this chat's terminal `id`, or an error for a terminal it does not own.
fn own_log(cx: &Cx<'_>, id: u32) -> Result<Arc<Mutex<Log>>, Error> {
    match tabs().get(&id) {
        Some(tab) if tab.chat == cx.chat.id => Ok(Arc::clone(&tab.log)),
        _ => Err(format!(
            "Terminal {id} is not one of yours; open your own with open_terminal_tab"
        )
        .into()),
    }
}

/// Types `data` into this chat's terminal `id`, taking it back when a window took over.
fn type_into(cx: &Cx<'_>, id: u32, data: &str) -> Result<(), Error> {
    let (attachment, log) = {
        let tabs = tabs();
        let tab = tabs.get(&id).ok_or("The terminal is gone")?;
        (tab.attachment, Arc::clone(&tab.log))
    };
    if cx.core.terminals.write(id, attachment, data).is_ok() {
        return Ok(());
    }
    // A window attached after the agent and types into it now: attach again to type.
    cx.core.terminals.detach(id, attachment);
    let attached = cx.core.terminals.attach(id, sink(&log))?;
    if let Some(tab) = tabs().get_mut(&id) {
        tab.attachment = attached.attachment;
    }
    cx.core.terminals.write(id, attached.attachment, data)
}

fn wrap_with_sentinel(shell_name: &str, command: &str, token: &str) -> Option<String> {
    let base = std::path::Path::new(shell_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(shell_name)
        .to_ascii_lowercase();
    match base.as_str() {
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash" => {
            Some(format!("{{ {command}\n}}; printf '\\n{token}:%d\\n' $?\r"))
        }
        "fish" => Some(format!(
            "begin; {command}\nend; printf '\\n{token}:%d\\n' $status\r"
        )),
        _ => None,
    }
}

/// Parses `<token>:<exit_code>` from a line in `output`, returning the exit code and the cleaned
/// output without the sentinel line or any prompt printed after it.
fn extract_sentinel(output: &str, token: &str) -> Option<(i32, String)> {
    let needle = format!("{token}:");
    let lines: Vec<&str> = output.lines().collect();
    for (idx, line) in lines.iter().enumerate().rev() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&needle)
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
            && let Ok(code) = rest.parse::<i32>()
        {
            let before = lines[..idx].join("\n");
            return Some((code, before.trim_end().to_string()));
        }
    }
    None
}

/// Drops the echoed command or sentinel wrapper lines from the front of `output`.
fn strip_command_echo(output: &str, command: &str, token: Option<&str>) -> String {
    let first_cmd_line = command.lines().next().unwrap_or(command).trim();
    let mut lines = output.lines().peekable();
    while let Some(line) = lines.peek() {
        let trimmed = line.trim();
        let is_wrapper = token.is_some_and(|t| trimmed.contains(t))
            || trimmed.starts_with("{ ") && trimmed.ends_with(first_cmd_line)
            || trimmed.starts_with("begin; ") && trimmed.ends_with(first_cmd_line)
            || trimmed.starts_with("}; printf ")
            || trimmed.starts_with("end; printf ")
            || trimmed == command.trim()
            || (!first_cmd_line.is_empty() && trimmed.ends_with(first_cmd_line));
        if is_wrapper {
            lines.next();
        } else {
            break;
        }
    }
    lines.collect::<Vec<_>>().join("\n")
}

fn run(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let command = required(args, "command")?;
    let id = match args["terminal"].as_u64() {
        Some(_) => which(cx, args)?,
        None => match newest(cx) {
            Some(id) => id,
            None => open(cx, &json!({}))?.0,
        },
    };
    let log = own_log(cx, id)?;
    let shell_name = info(cx, id).map(|i| i.name).unwrap_or_default();
    cx.authorize_command(
        command,
        &format!("Run in terminal {id}"),
        &format!("The agent wants to type this into its terminal:\n{command}"),
    )?;
    let mark = locked(&log).end();
    let token = format!(
        "{SENTINEL_PREFIX}{}__",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    );
    let wrapped = wrap_with_sentinel(&shell_name, command, &token);
    let active_token = wrapped.as_ref().map(|_| token.as_str());
    let payload = wrapped.unwrap_or_else(|| format!("{command}\r"));
    type_into(cx, id, &payload)?;
    let typed = Instant::now();
    let wait = Duration::from_secs(number(args, "wait_seconds", 10).clamp(1, 120));
    let mut command_exit: Option<i32> = None;
    let ended = loop {
        std::thread::sleep(Duration::from_millis(50));
        let log = locked(&log);
        if log.exited {
            break true;
        }
        if let Some(tok) = active_token {
            let rendered = screen_text(log.since(mark));
            if let Some((code, _)) = extract_sentinel(&rendered, tok) {
                command_exit = Some(code);
                break false;
            }
            if typed.elapsed() >= wait || (cx.stopped)() {
                break false;
            }
        } else {
            let quiet = log
                .last
                .is_some_and(|last| last > typed && last.elapsed() >= QUIET);
            if quiet || typed.elapsed() >= wait || (cx.stopped)() {
                break false;
            }
        }
    };
    let log = locked(&log);
    let raw_rendered = screen_text(log.since(mark));
    let (body_text, exit_code) = if let Some(tok) = active_token {
        match extract_sentinel(&raw_rendered, tok) {
            Some((code, cleaned)) => {
                let stripped = strip_command_echo(&cleaned, command, Some(tok));
                (stripped, Some(code))
            }
            None => (
                strip_command_echo(&raw_rendered, command, Some(tok)),
                command_exit,
            ),
        }
    } else {
        (without_echo(&raw_rendered, command).to_string(), None)
    };
    let status = match (ended, log.code, exit_code) {
        (true, Some(code), _) => format!("The shell exited with code {code}"),
        (true, None, _) => "The shell exited".to_string(),
        (_, _, Some(code)) => format!("Finished with exit code {code}"),
        _ if typed.elapsed() >= wait => {
            format!(
                "Still running after {} s; it runs on in the terminal",
                wait.as_secs()
            )
        }
        _ => "The output paused; a command that keeps running goes on in the terminal".to_string(),
    };
    Ok(output_card(command, id, &body_text, &status, exit_code))
}

fn output_card(title: &str, id: u32, output: &str, status: &str, exit_code: Option<i32>) -> String {
    let lines: Vec<&str> = output.lines().collect();
    let shown = lines[lines.len().saturating_sub(SHOWN_LINES)..].join("\n");
    let mut data = json!({"terminal": id, "status": status, "output": output});
    if let Some(code) = exit_code {
        data["exit_code"] = json!(code);
    }
    ToolCard::new(CardKind::Monitor, title)
        .body(if shown.is_empty() {
            "No output".to_string()
        } else {
            shown
        })
        .action(read_action(id))
        .action(close_action(id))
        .data(data)
        .to_json()
}

/// Drops the command's own echo from the start of its output.
fn without_echo<'a>(output: &'a str, command: &str) -> &'a str {
    let first = output.lines().next().unwrap_or_default();
    if first.trim_end().ends_with(command.trim()) {
        output[first.len()..].trim_start_matches(['\r', '\n'])
    } else {
        output
    }
}

/// What `raw` output shows on a screen, its escape codes applied and blank lines at the end dropped.
pub(super) fn screen_text(raw: &str) -> String {
    let rows = u16::try_from(raw.matches('\n').count() + 2)
        .unwrap_or(u16::MAX)
        .clamp(ROWS, 2000);
    let mut parser = vt100::Parser::new(rows, 200, 0);
    parser.process(raw.as_bytes());
    let contents = parser.screen().contents();
    let lines: Vec<&str> = contents.lines().map(str::trim_end).collect();
    let end = lines
        .iter()
        .rposition(|l| !l.is_empty())
        .map_or(0, |i| i + 1);
    let start = lines.iter().position(|l| !l.is_empty()).unwrap_or(end);
    lines[start..end].join("\n")
}

fn read(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let id = which(cx, args)?;
    let info = info(cx, id)?;
    let lines = usize::try_from(number(args, "lines", 40).clamp(1, 400)).unwrap_or(40);
    let raw = match tabs().get(&id) {
        Some(tab) if tab.chat == cx.chat.id => {
            let log = locked(&tab.log);
            let start = log.end().saturating_sub(64 * 1024);
            log.since(start).to_string()
        }
        Some(_) => return Err(format!("Terminal {id} belongs to another chat").into()),
        None => {
            cx.confirm(
                &format!("Read terminal {id}?"),
                &format!(
                    "The agent wants to read output from your terminal ({}).",
                    info.name
                ),
            )?;
            // The person's terminal: read its screen and hand typing straight back.
            let attached = cx
                .core
                .terminals
                .attach(id, Box::new(|_: &TerminalFrame| false))?;
            cx.core.terminals.detach(id, attached.attachment);
            attached.screen
        }
    };
    let text = screen_text(&raw);
    let all: Vec<&str> = text.lines().collect();
    let tail = all[all.len().saturating_sub(lines)..].join("\n");
    let status = if info.running {
        "Running".to_string()
    } else {
        info.exit_code
            .map_or_else(|| "Ended".to_string(), |c| format!("Ended with code {c}"))
    };
    Ok(output_card(
        &format!("Terminal {id}, {}", info.name),
        id,
        &tail,
        &status,
        info.exit_code.and_then(|c| i32::try_from(c).ok()),
    ))
}

fn list(cx: &Cx<'_>) -> String {
    let open = cx.core.terminals.list();
    let tabs = tabs();
    let mut card = ToolCard::new(
        CardKind::Monitor,
        if open.is_empty() {
            "No terminals are open".to_string()
        } else {
            count(open.len(), "terminal", "terminals")
        },
    );
    let mut listed = Vec::new();
    for t in &open {
        let whose = match tabs.get(&t.id) {
            Some(tab) if tab.chat == cx.chat.id => "yours",
            Some(_) => "another chat's",
            None => "the person's",
        };
        let state = if t.running {
            "running".to_string()
        } else {
            t.exit_code
                .map_or_else(|| "ended".to_string(), |c| format!("ended with code {c}"))
        };
        card = card.row(row(
            format!("Terminal {}, {}", t.id, t.name),
            format!("{}, {whose}, {state}", t.cwd),
        ));
        listed.push(json!({"terminal": t.id, "name": t.name, "cwd": t.cwd, "running": t.running, "whose": whose}));
    }
    card.data(json!({"terminals": listed})).to_json()
}

fn stop(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let id = which(cx, args)?;
    own_log(cx, id)?;
    cx.core.terminals.close(id)?;
    tabs().remove(&id);
    Ok(
        ToolCard::new(CardKind::Monitor, format!("Closed terminal {id}"))
            .body("Its shell and what it started have ended.")
            .to_json(),
    )
}

/// Closes every terminal tab opened by `chat_id` in the background, for archive/delete.
pub(super) fn stop_chat(core: &Core, chat_id: &str) {
    let owned: Vec<u32> = {
        let mut map = tabs();
        let ids: Vec<u32> = map
            .iter()
            .filter(|(_, tab)| tab.chat == chat_id)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            map.remove(id);
        }
        ids
    };
    for id in owned {
        core.terminals.close_async(id);
    }
}

/// Clears tracked agent-opened terminal tabs on app quit; `terminals.kill_all()` ends the
/// underlying PTYs without waiting for graceful per-tab shutdown.
pub(super) fn stop_all() {
    tabs().clear();
}
