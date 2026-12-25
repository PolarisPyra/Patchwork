//! The agent reaching the person's desktop: the clipboard, keeping the computer awake through
//! long work, and the applications installed.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use chrono::{Local, TimeDelta};
use patchwork_domain::chats::{CardAction, CardKind, ToolCard};
use serde_json::{Value, json};

use super::{Cx, count, number, required, row, spec, text};
use crate::core::Error;

pub(super) const READ_CLIPBOARD: &str = "read_clipboard";
pub(super) const WRITE_CLIPBOARD: &str = "write_clipboard";
pub(super) const KEEP_AWAKE: &str = "request_keep_awake";
pub(super) const LIST_APPS: &str = "list_apps";
pub(super) const OPEN_APP: &str = "open_application";

/// The most of the clipboard a tool hands back.
const CLIPBOARD_LIMIT: usize = 64 * 1024;

/// How much of the clipboard a card shows.
const SHOWN: usize = 600;

/// The most apps a list shows.
const APPS_LIMIT: usize = 60;

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            READ_CLIPBOARD,
            "Read the text on the person's clipboard. Patchwork asks the person first.",
            json!({}),
            &[],
        ),
        spec(
            WRITE_CLIPBOARD,
            "Put text on the person's clipboard, ready to paste.",
            json!({
                "text": {"type": "string", "description": "The text to copy"},
            }),
            &["text"],
        ),
        spec(
            KEEP_AWAKE,
            "Keep the computer from sleeping while long work runs, for a number of minutes. Give 0 minutes to let it sleep again.",
            json!({
                "minutes": {"type": "integer", "minimum": 0, "maximum": 720, "description": "How long to keep it awake; 60 by default, 0 to stop"},
                "reason": {"type": "string", "description": "What the work is, shown to the system"},
            }),
            &[],
        ),
        spec(
            LIST_APPS,
            "List the applications installed on the computer that can be opened, optionally only those whose name has some words.",
            json!({
                "query": {"type": "string", "description": "Words the app's name or description must have"},
            }),
            &[],
        ),
        spec(
            OPEN_APP,
            "Open an installed application, optionally with files. Patchwork asks the person first.",
            json!({
                "app": {"type": "string", "description": "The app's name or id, as list_apps gives it"},
                "files": {"type": "array", "items": {"type": "string"}, "description": "Files or addresses to open in it"},
            }),
            &["app"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        READ_CLIPBOARD => read_clipboard(cx),
        WRITE_CLIPBOARD => write_clipboard(args),
        KEEP_AWAKE => keep_awake(args),
        LIST_APPS => Ok(list_apps(args)),
        OPEN_APP => open_app(cx, args),
        _ => return None,
    })
}

/// The first `limit` characters of `text`, with a mark when it was cut.
pub(super) fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// The clipboard, opened once and kept for as long as Patchwork runs.
///
/// Read and written in-process on every desktop, so no pbcopy, xclip, wl-copy or PowerShell
/// starts, and text in any script is kept as it is. On X11 the text copied is served only while
/// the clipboard that copied it is open, so it is never closed; on Wayland and the other systems
/// the copy outlives it anyway.
fn clipboard() -> Result<std::sync::MutexGuard<'static, Option<arboard::Clipboard>>, Error> {
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let mut kept = CLIPBOARD.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.is_none() {
        let opened =
            arboard::Clipboard::new().map_err(|e| format!("Could not open the clipboard: {e}"))?;
        *kept = Some(opened);
    }
    Ok(kept)
}

/// The clipboard's text once `ask` agrees to reading it, or `None` when it holds no text.
fn clipboard_text(ask: impl FnOnce() -> Result<(), Error>) -> Result<Option<String>, Error> {
    ask()?;
    let mut kept = clipboard()?;
    let Some(clipboard) = kept.as_mut() else {
        return Err("Could not open the clipboard".into());
    };
    match clipboard.get_text() {
        Ok(text) => Ok(Some(text)),
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(e) => Err(format!("Could not read the clipboard: {e}").into()),
    }
}

/// Puts `text` on the clipboard.
fn set_clipboard_text(text: &str) -> Result<(), Error> {
    let mut kept = clipboard()?;
    let Some(clipboard) = kept.as_mut() else {
        return Err("Could not open the clipboard".into());
    };
    clipboard
        .set_text(text)
        .map_err(|e| format!("Could not copy: {e}").into())
}

/// Whether `program` is on PATH.
fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}

fn read_clipboard(cx: &Cx<'_>) -> Result<String, Error> {
    let said = clipboard_text(|| {
        cx.confirm(
            "Read the clipboard",
            "The agent wants to read the text you copied.",
        )
    })?;
    let Some(said) = said else {
        return Ok(
            ToolCard::new(CardKind::Message, "The clipboard has no text")
                .data(json!({"text": ""}))
                .to_json(),
        );
    };
    let lines = said.lines().count().max(1);
    Ok(ToolCard::new(
        CardKind::Message,
        format!("Read the clipboard, {}", count(lines, "line", "lines")),
    )
    .body(clip(&said, SHOWN))
    .data(json!({"text": clip(&said, CLIPBOARD_LIMIT)}))
    .to_json())
}

fn write_clipboard(args: &Value) -> Result<String, Error> {
    let Some(text) = args["text"].as_str().filter(|t| !t.is_empty()) else {
        return Err("Give text".into());
    };
    set_clipboard_text(text)?;
    Ok(ToolCard::new(CardKind::Message, "Copied to the clipboard")
        .body(clip(text, SHOWN))
        .action(CardAction::Copy {
            label: "Copy again".into(),
            text: text.to_string(),
        })
        .to_json())
}

/// The process that keeps the computer awake, while one does.
fn awake() -> std::sync::MutexGuard<'static, Option<Child>> {
    static AWAKE: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
    AWAKE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Ends `child` and what it started.
fn end(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        let _ = crate::platform::command("kill")
            .args(["-TERM", &format!("-{pid}")])
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The command that holds the computer awake for `seconds`.
fn inhibitor(seconds: u64, reason: &str) -> Result<Command, Error> {
    if cfg!(target_os = "macos") {
        let mut command = crate::platform::command("caffeinate");
        command.args(["-dims", "-t", &seconds.to_string()]);
        return Ok(command);
    }
    if cfg!(target_os = "linux") && has("systemd-inhibit") {
        let mut command = crate::platform::command("systemd-inhibit");
        command.args([
            "--what=idle:sleep",
            "--who=Patchwork",
            &format!("--why={reason}"),
            "--mode=block",
            "sleep",
            &seconds.to_string(),
        ]);
        return Ok(command);
    }
    Err("Keeping the computer awake needs systemd-inhibit on Linux or caffeinate on macOS".into())
}

fn keep_awake(args: &Value) -> Result<String, Error> {
    let minutes = number(args, "minutes", 60).min(720);
    let mut held = awake();
    let was = held.take().map(|mut child| end(&mut child)).is_some();
    if minutes == 0 {
        let title = if was {
            "The computer may sleep again"
        } else {
            "Nothing was keeping the computer awake"
        };
        return Ok(ToolCard::new(CardKind::Schedule, title).to_json());
    }
    let reason = match text(args, "reason") {
        "" => "An agent is working",
        reason => reason,
    };
    let mut command = inhibitor(minutes * 60, reason)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not keep the computer awake: {e}"))?;
    std::thread::sleep(Duration::from_millis(200));
    if let Ok(Some(status)) = child.try_wait() {
        return Err(format!("The system refused to stay awake ({status})").into());
    }
    *held = Some(child);
    let until = Local::now() + TimeDelta::minutes(i64::try_from(minutes).unwrap_or(720));
    Ok(ToolCard::new(
        CardKind::Schedule,
        format!("Keeping the computer awake until {}", until.format("%H:%M")),
    )
    .body(reason)
    .action(CardAction::RunTool {
        label: "Let it sleep".into(),
        tool: KEEP_AWAKE.into(),
        args: json!({"minutes": 0}).to_string(),
    })
    .data(json!({"minutes": minutes, "until": until.to_rfc3339()}))
    .to_json())
}

/// An installed application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct App {
    /// Its desktop entry id, such as "org.gnome.Calculator", or its bundle name on macOS.
    pub(super) id: String,
    pub(super) name: String,
    pub(super) comment: String,
    /// The desktop entry's Exec line; empty on macOS.
    pub(super) exec: String,
    pub(super) terminal: bool,
}

/// The folders desktop entries are installed in, most specific first.
fn entry_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map_or_else(|| super::home().join(".local/share"), PathBuf::from);
    let shared = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::iter::once(home)
        .chain(shared.split(':').map(PathBuf::from))
        .map(|d| d.join("applications"))
        .collect()
}

/// Reads a desktop entry, or None for one that is hidden or not an application.
pub(super) fn parse_entry(id: &str, content: &str) -> Option<App> {
    let mut in_entry = false;
    let mut app = App {
        id: id.to_string(),
        name: String::new(),
        comment: String::new(),
        exec: String::new(),
        terminal: false,
    };
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_entry) else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Type" if value != "Application" => return None,
            "NoDisplay" | "Hidden" if value == "true" => return None,
            "Name" => app.name = value.to_string(),
            "Comment" => app.comment = value.to_string(),
            "Exec" => app.exec = value.to_string(),
            "Terminal" => app.terminal = value == "true",
            _ => {}
        }
    }
    (!app.name.is_empty() && !app.exec.is_empty()).then_some(app)
}

/// Every app installed, each id once, by name.
fn apps() -> Vec<App> {
    let mut found: Vec<App> = Vec::new();
    if cfg!(target_os = "macos") {
        for dir in ["/Applications", "/System/Applications"] {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(name) = name.strip_suffix(".app") {
                    found.push(App {
                        id: name.to_string(),
                        name: name.to_string(),
                        comment: String::new(),
                        exec: String::new(),
                        terminal: false,
                    });
                }
            }
        }
    } else {
        let mut seen = std::collections::HashSet::new();
        for dir in entry_dirs() {
            collect_entries(&dir, &dir, &mut seen, &mut found);
        }
    }
    found.sort_by_key(|a| a.name.to_lowercase());
    found
}

/// Adds the entries under `dir` whose ids are not yet in `seen`.
fn collect_entries(
    root: &Path,
    dir: &Path,
    seen: &mut std::collections::HashSet<String>,
    found: &mut Vec<App>,
) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_entries(root, &path, seen, found);
            continue;
        }
        let Some(rel) = path
            .strip_prefix(root)
            .ok()
            .and_then(|p| p.to_str())
            .and_then(|p| p.strip_suffix(".desktop"))
        else {
            continue;
        };
        // An entry in a folder has the folder in its id, joined by a dash.
        let id = rel.replace('/', "-");
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(app) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|content| parse_entry(&id, &content))
        {
            found.push(app);
        }
    }
}

fn list_apps(args: &Value) -> String {
    let words: Vec<String> = text(args, "query")
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let matched: Vec<App> = apps()
        .into_iter()
        .filter(|a| {
            let hay = format!("{} {} {}", a.name, a.comment, a.id).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    let title = match (matched.len(), words.is_empty()) {
        (0, true) => "No applications are installed".to_string(),
        (0, false) => format!("No application matches {}", text(args, "query")),
        (n, _) => count(n, "application", "applications"),
    };
    let mut card = ToolCard::new(CardKind::List, title);
    for app in matched.iter().take(APPS_LIMIT) {
        card = card.row(row(app.name.clone(), app.comment.clone()));
    }
    if matched.len() > APPS_LIMIT {
        card = card.body(format!("The first {APPS_LIMIT} are shown."));
    }
    let listed: Vec<Value> = matched
        .iter()
        .map(|a| json!({"id": a.id, "name": a.name, "comment": a.comment}))
        .collect();
    card.data(json!({"apps": listed})).to_json()
}

/// The app `asked` names: by id, by exact name, or the one whose name has it.
pub(super) fn find_app(apps: &[App], asked: &str) -> Result<App, Error> {
    let lower = asked.to_lowercase();
    let id = asked.strip_suffix(".desktop").unwrap_or(asked);
    if let Some(app) = apps
        .iter()
        .find(|a| a.id == id || a.name.to_lowercase() == lower)
    {
        return Ok(app.clone());
    }
    let near: Vec<&App> = apps
        .iter()
        .filter(|a| a.name.to_lowercase().contains(&lower))
        .collect();
    match near.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("No installed application is called {asked}").into()),
        many => Err(format!(
            "Several applications match {asked}: {}",
            many.iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
        .into()),
    }
}

/// The command line a desktop entry's `exec` runs for `files`, its field codes filled in.
pub(super) fn exec_args(exec: &str, files: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for word in split_exec(exec) {
        match word.as_str() {
            "%f" | "%u" => out.extend(files.first().cloned()),
            "%F" | "%U" => out.extend(files.iter().cloned()),
            "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            _ => {
                let mut filled = String::new();
                let mut chars = word.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '%' {
                        if chars.next() == Some('%') {
                            filled.push('%');
                        }
                    } else {
                        filled.push(c);
                    }
                }
                if !filled.is_empty() {
                    out.push(filled);
                }
            }
        }
    }
    out
}

/// Splits an Exec line into words, by the desktop entry rules for quotes and escapes.
fn split_exec(exec: &str) -> Vec<String> {
    let exec = exec
        .replace("\\s", " ")
        .replace("\\n", "\n")
        .replace("\\t", "\t")
        .replace("\\\\", "\\");
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => word.extend(chars.next()),
            c if c.is_whitespace() && !quoted => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            c => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

fn open_app(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let asked = required(args, "app")?;
    let mut files = Vec::new();
    if let Some(items) = args["files"].as_array() {
        for raw in items.iter().filter_map(Value::as_str) {
            if raw.starts_with(r"\\") || raw.starts_with("//") {
                return Err("Network/UNC paths are not allowed".into());
            }
            if raw.contains("://") {
                let parsed =
                    url::Url::parse(raw).map_err(|e| format!("Invalid address {raw}: {e}"))?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err(format!(
                        "Only http:// and https:// URLs can be passed to applications, not {}",
                        parsed.scheme()
                    )
                    .into());
                }
                files.push(raw.to_string());
            } else {
                let resolved = cx.resolve(raw);
                if super::is_unc_path(&resolved) {
                    return Err("Network/UNC paths are not allowed".into());
                }
                files.push(resolved.to_string_lossy().into_owned());
            }
        }
    }
    if cfg!(windows) {
        return Err("Opening applications is not supported on Windows yet".into());
    }
    let app = find_app(&apps(), asked)?;
    if app.terminal {
        return Err(format!(
            "{} runs in a terminal; run it with run_in_terminal instead",
            app.name
        )
        .into());
    }
    let detail = if files.is_empty() {
        format!("The agent wants to open {}", app.name)
    } else {
        format!(
            "The agent wants to open {} with {}",
            app.name,
            files.join(", ")
        )
    };
    cx.authorize_command(&app.name, &format!("Open {}", app.name), &detail)?;
    let mut command = if cfg!(target_os = "macos") {
        let mut command = crate::platform::command("open");
        command.args(["-a", &app.name]).args(&files);
        command
    } else {
        let words = exec_args(&app.exec, &files);
        let (program, rest) = words
            .split_first()
            .ok_or("The application has no command")?;
        let mut command = crate::platform::command(program);
        command.args(rest);
        command
    };
    command
        .current_dir(cx.workdir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not open {}: {e}", app.name))?;
    // Reap it when it ends, so it leaves no zombie behind.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    let mut card = ToolCard::new(CardKind::Notification, format!("Opened {}", app.name));
    for file in &files {
        card = card.row(row(file.clone(), String::new()));
    }
    Ok(card
        .data(json!({"app": app.id, "name": app.name, "files": files}))
        .to_json())
}
