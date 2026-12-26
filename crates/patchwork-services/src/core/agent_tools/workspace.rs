//! The agent working with the person's workspace: notes it keeps between chats, the pull
//! request a chat works on, opening files in the person's editor or file manager, naming the
//! chat and saving its transcript.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use patchwork_domain::chats::{CardAction, CardKind, CardRow, Message, Role, ToolCard};
use serde_json::{Value, json};

use super::{Cx, count, notice, open, required, row, spec, text};
use crate::core::Error;

pub(super) const MEMORY_LIST: &str = "memory_list";
pub(super) const MEMORY_READ: &str = "memory_read";
pub(super) const MEMORY_WRITE: &str = "memory_write";
pub(super) const MEMORY_APPEND: &str = "memory_append";
pub(super) const MEMORY_REPLACE: &str = "memory_str_replace";
pub(super) const MEMORY_DELETE: &str = "memory_delete";
pub(super) const PR_STATUS: &str = "get_pr_status";
pub(super) const BIND_PR: &str = "bind_pr";
pub(super) const UNBIND_PR: &str = "unbind_pr";
pub(super) const EDITOR: &str = "open_in_editor";
pub(super) const REVEAL: &str = "reveal_path";
pub(super) const TITLE: &str = "set_chat_title";
pub(super) const EXPORT: &str = "export_transcript";

/// The longest a note may grow, so a runaway append cannot fill the database.
const NOTE_LIMIT: usize = 64 * 1024;

/// The fields of a pull request that the status card reads.
const PR_FIELDS: &str = "number,title,state,url,isDraft,headRefName,baseRefName,reviewDecision,mergeable,autoMergeRequest,statusCheckRollup";

pub(super) fn tools() -> Vec<Value> {
    let scope = json!({"type": "string", "enum": ["project", "global"], "description": "project (the default) keeps the note with this chat's project; global shares it with every chat"});
    let name = json!({"type": "string", "description": "The note's name, such as conventions or deploy-steps"});
    let pr = json!({"type": "string", "description": "The pull request's number or address"});
    let path = json!({"type": "string", "description": "Absolute, or relative to the work folder"});
    vec![
        spec(
            MEMORY_LIST,
            "List the notes kept for this project and for every chat. Read them when starting work in a project, so what was learned before is not learned again.",
            json!({"scope": scope}),
            &[],
        ),
        spec(
            MEMORY_READ,
            "Read a note kept with memory_write.",
            json!({"name": name, "scope": scope}),
            &["name"],
        ),
        spec(
            MEMORY_WRITE,
            "Keep a note for later chats, replacing one of the same name: how the project builds, the person's preferences, decisions and their reasons.",
            json!({"name": name, "text": {"type": "string"}, "scope": scope}),
            &["name", "text"],
        ),
        spec(
            MEMORY_APPEND,
            "Add a line to the end of a note, making it when there is none.",
            json!({"name": name, "text": {"type": "string"}, "scope": scope}),
            &["name", "text"],
        ),
        spec(
            MEMORY_REPLACE,
            "Replace text that appears once in a note.",
            json!({"name": name, "old": {"type": "string"}, "new": {"type": "string"}, "scope": scope}),
            &["name", "old", "new"],
        ),
        spec(
            MEMORY_DELETE,
            "Delete a note that is no longer true.",
            json!({"name": name, "scope": scope}),
            &["name"],
        ),
        spec(
            PR_STATUS,
            "Show a pull request's state: its checks, review decision, whether it can merge and whether auto-merge is on. Without pr, the chat's bound pull request or the one for the current branch.",
            json!({"pr": pr}),
            &[],
        ),
        spec(
            BIND_PR,
            "Tie a pull request to this chat, so get_pr_status uses it when none is named.",
            json!({"pr": pr}),
            &["pr"],
        ),
        spec(
            UNBIND_PR,
            "Untie the pull request bound with bind_pr from this chat.",
            json!({}),
            &[],
        ),
        spec(
            EDITOR,
            "Open a file in the person's own code editor, such as VS Code or Zed.",
            json!({"path": path}),
            &["path"],
        ),
        spec(
            REVEAL,
            "Show a file or folder in the person's file manager.",
            json!({"path": path}),
            &["path"],
        ),
        spec(
            TITLE,
            "Rename this chat in the person's chat list, when its first title no longer says what it is about.",
            json!({"title": {"type": "string"}}),
            &["title"],
        ),
        spec(
            EXPORT,
            "Save this chat's conversation as a Markdown file and hand it to the person.",
            json!({"path": {"type": "string", "description": "Where to save it; the chat's exports folder when left out"}}),
            &[],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        MEMORY_LIST => Ok(memory_list(cx, args)),
        MEMORY_READ => memory_read(cx, args),
        MEMORY_WRITE => memory_change(cx, args, Change::Write),
        MEMORY_APPEND => memory_change(cx, args, Change::Append),
        MEMORY_REPLACE => memory_change(cx, args, Change::Replace),
        MEMORY_DELETE => memory_delete(cx, args),
        PR_STATUS => pr_status(cx, args),
        BIND_PR => bind(cx, args),
        UNBIND_PR => unbind(cx),
        EDITOR => open_editor(cx, args),
        REVEAL => reveal(cx, args),
        TITLE => set_title(cx, args),
        EXPORT => export(cx, args),
        _ => return None,
    })
}

/// Where a note is kept, and for whom: with the chat's project, or for every chat.
fn memory_key(cx: &Cx<'_>, args: &Value) -> (String, &'static str) {
    match (text(args, "scope"), cx.chat.project_id.as_deref()) {
        ("global", _) | (_, None) => ("agent-tools:memory:global".into(), "every chat"),
        (_, Some(project)) => (
            format!("agent-tools:memory:project:{project}"),
            "this project",
        ),
    }
}

/// The notes kept under `key`, by name.
fn notes(cx: &Cx<'_>, key: &str) -> BTreeMap<String, String> {
    cx.core
        .store
        .state(key)
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Keeps `notes` under `key`.
fn save_notes(cx: &Cx<'_>, key: &str, notes: &BTreeMap<String, String>) -> Result<(), Error> {
    cx.core
        .store
        .set_state(key, &serde_json::to_string(notes).unwrap_or_default())
}

/// A note's name as it is kept: trimmed, lowercase, spaces as dashes.
fn note_name(args: &Value) -> Result<String, Error> {
    let name = required(args, "name")?
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    if name.len() > 80 {
        return Err("Keep a note's name under 80 characters".into());
    }
    Ok(name)
}

/// The first line of a note, as a row's detail.
pub(super) fn first_line(note: &str) -> String {
    let line = note
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() > 90 {
        format!("{}...", line.chars().take(90).collect::<String>())
    } else {
        line.to_string()
    }
}

fn memory_list(cx: &Cx<'_>, args: &Value) -> String {
    let mut scopes = vec![memory_key(cx, args)];
    if text(args, "scope").is_empty() && cx.chat.project_id.is_some() {
        scopes.push(memory_key(cx, &json!({"scope": "global"})));
    }
    let mut rows = Vec::new();
    let mut data = Vec::new();
    for (key, whose) in scopes {
        for (name, note) in notes(cx, &key) {
            rows.push(row(name.clone(), first_line(&note)));
            let scope = if whose == "every chat" {
                "global"
            } else {
                "project"
            };
            data.push(json!({"name": name, "scope": scope}));
        }
    }
    let mut card = ToolCard::new(CardKind::List, count(rows.len(), "note", "notes"));
    if rows.is_empty() {
        card = card.body("None kept yet.");
    }
    for r in rows {
        card = card.row(r);
    }
    card.data(Value::Array(data)).to_json()
}

fn memory_read(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (key, _) = memory_key(cx, args);
    let name = note_name(args)?;
    let note = notes(cx, &key)
        .remove(&name)
        .ok_or_else(|| format!("No note is called {name}; memory_list lists them"))?;
    Ok(ToolCard::new(CardKind::List, name).body(note).to_json())
}

/// How a note changes.
#[derive(Clone, Copy)]
enum Change {
    Write,
    Append,
    Replace,
}

/// `note` with the one place `old` appears replaced by `new`.
pub(super) fn replace_once(note: &str, old: &str, new: &str) -> Result<String, Error> {
    if old.is_empty() {
        return Err("Give old".into());
    }
    match note.matches(old).count() {
        1 => Ok(note.replacen(old, new, 1)),
        0 => Err("The note does not contain that text".into()),
        n => Err(format!("The note has that text {n} times; give more of it").into()),
    }
}

fn memory_change(cx: &Cx<'_>, args: &Value, change: Change) -> Result<String, Error> {
    let (key, whose) = memory_key(cx, args);
    let name = note_name(args)?;
    let mut all = notes(cx, &key);
    let note = match change {
        Change::Write => required(args, "text")?.to_string(),
        Change::Append => {
            let mut note = all.get(&name).cloned().unwrap_or_default();
            if !note.is_empty() && !note.ends_with('\n') {
                note.push('\n');
            }
            note.push_str(required(args, "text")?);
            note
        }
        Change::Replace => {
            let note = all
                .get(&name)
                .ok_or_else(|| format!("No note is called {name}"))?;
            replace_once(
                note,
                args["old"].as_str().unwrap_or_default(),
                args["new"].as_str().unwrap_or_default(),
            )?
        }
    };
    if note.len() > NOTE_LIMIT {
        return Err(format!("A note may hold {NOTE_LIMIT} bytes; split it up").into());
    }
    all.insert(name.clone(), note.clone());
    save_notes(cx, &key, &all)?;
    let verb = match change {
        Change::Write => "Kept",
        Change::Append => "Added to",
        Change::Replace => "Changed",
    };
    Ok(ToolCard::new(CardKind::List, format!("{verb} note {name}"))
        .body(note)
        .row(row("Kept for", whose))
        .to_json())
}

fn memory_delete(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (key, _) = memory_key(cx, args);
    let name = note_name(args)?;
    let mut all = notes(cx, &key);
    if all.remove(&name).is_none() {
        return Err(format!("No note is called {name}").into());
    }
    save_notes(cx, &key, &all)?;
    Ok(notice(CardKind::List, format!("Deleted note {name}"), ""))
}

/// The pull request bound to the chat, or empty.
fn bound_pr(cx: &Cx<'_>) -> String {
    cx.core.store.state(&cx.key("pr")).unwrap_or_default()
}

/// Runs `gh` with `args` in the work folder and returns what it printed.
fn gh(cx: &Cx<'_>, args: &[&str]) -> Result<String, Error> {
    let out = patchwork_runtime::platform::host_command("gh")
        .current_dir(cx.workdir())
        .args(args)
        .output()
        .map_err(|e| format!("Could not run gh, which this needs: {e}"))?;
    if !out.status.success() {
        return Err(format!("gh: {}", String::from_utf8_lossy(&out.stderr).trim()).into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What a pull request's checks come to, as one line, and the names of those that failed.
fn checks_summary(checks: &[Value]) -> (String, Vec<String>) {
    let mut passed = 0;
    let mut waiting = 0;
    let mut failed = Vec::new();
    for check in checks {
        let outcome = check["conclusion"]
            .as_str()
            .filter(|c| !c.is_empty())
            .or_else(|| check["state"].as_str())
            .unwrap_or("")
            .to_uppercase();
        match outcome.as_str() {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => passed += 1,
            "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED"
            | "STARTUP_FAILURE" => {
                failed.push(
                    check["name"]
                        .as_str()
                        .or_else(|| check["context"].as_str())
                        .unwrap_or("A check")
                        .to_string(),
                );
            }
            _ => waiting += 1,
        }
    }
    let line = if checks.is_empty() {
        "None".to_string()
    } else if !failed.is_empty() {
        format!("{} failed: {}", failed.len(), failed.join(", "))
    } else if waiting > 0 {
        format!("{passed} passed, {waiting} running")
    } else {
        format!("{passed} passed")
    };
    (line, failed)
}

/// The card of a pull request as `gh pr view --json` gives it.
pub(super) fn pr_card(pr: &Value, bound: bool) -> ToolCard {
    let checks = pr["statusCheckRollup"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let (checks_line, failed) = checks_summary(&checks);
    let state = match (pr["state"].as_str().unwrap_or(""), pr["isDraft"].as_bool()) {
        ("OPEN", Some(true)) => "Draft",
        ("OPEN", _) => "Open",
        ("MERGED", _) => "Merged",
        ("CLOSED", _) => "Closed",
        (other, _) => other,
    };
    let review = match pr["reviewDecision"].as_str().unwrap_or("") {
        "APPROVED" => "Approved",
        "CHANGES_REQUESTED" => "Changes requested",
        "REVIEW_REQUIRED" => "Review required",
        _ => "None needed",
    };
    let mergeable = match pr["mergeable"].as_str().unwrap_or("") {
        "MERGEABLE" => "Yes",
        "CONFLICTING" => "No, it conflicts",
        _ => "Not known yet",
    };
    let auto = if pr["autoMergeRequest"].is_object() {
        "On"
    } else {
        "Off"
    };
    let number = pr["number"].as_u64().unwrap_or_default();
    let branches = format!(
        "{state}, {} into {}",
        pr["headRefName"].as_str().unwrap_or_default(),
        pr["baseRefName"].as_str().unwrap_or_default()
    );
    let mut card = ToolCard::new(
        CardKind::List,
        format!("#{number} {}", pr["title"].as_str().unwrap_or_default()),
    )
    .row(row("State", branches))
    .row(row("Checks", checks_line))
    .row(row("Review", review));
    if matches!(state, "Open" | "Draft") {
        card = card
            .row(row("Can merge", mergeable))
            .row(row("Auto-merge", auto));
    }
    if bound {
        card = card.row(row("Bound to this chat", ""));
    }
    if let Some(url) = pr["url"].as_str().filter(|u| !u.is_empty()) {
        card = card.action(CardAction::OpenUrl {
            label: "Open on GitHub".into(),
            url: url.to_string(),
        });
    }
    card.data(json!({"number": number, "state": state, "failed": failed}))
}

/// Validates a GitHub pull request reference: either a positive PR number or an `https://` URL.
fn validate_pr_ref(pr: &str) -> Result<(), Error> {
    if pr.is_empty()
        || pr.starts_with('-')
        || pr.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("Invalid pull request reference: {pr}").into());
    }
    if pr.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(());
    }
    if let Ok(parsed) = url::Url::parse(pr)
        && parsed.scheme() == "https"
        && parsed.host_str().is_some()
    {
        return Ok(());
    }
    Err(format!("Pull request must be a number or https:// URL, not {pr}").into())
}

fn pr_status(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let bound = bound_pr(cx);
    let pr = match text(args, "pr") {
        "" => bound.clone(),
        pr => pr.trim_start_matches('#').to_string(),
    };
    if !pr.is_empty() {
        validate_pr_ref(&pr)?;
    }
    let mut gh_args = vec!["pr", "view"];
    if !pr.is_empty() {
        gh_args.push(&pr);
    }
    gh_args.extend(["--json", PR_FIELDS]);
    let said = gh(cx, &gh_args)?;
    let view: Value = serde_json::from_str(&said).map_err(|e| format!("gh answered oddly: {e}"))?;
    let is_bound = !bound.is_empty()
        && (bound.parse::<u64>().ok() == view["number"].as_u64()
            || Some(bound.as_str()) == view["url"].as_str());
    Ok(pr_card(&view, is_bound).to_json())
}

fn bind(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let pr = required(args, "pr")?.trim_start_matches('#').to_string();
    validate_pr_ref(&pr)?;
    cx.core.store.set_state(&cx.key("pr"), &pr)?;
    let shown = pr
        .rsplit_once("/pull/")
        .map_or(pr.as_str(), |(_, n)| n.trim_end_matches('/'));
    Ok(notice(
        CardKind::Session,
        format!("Pull request #{shown} bound to this chat"),
        "",
    ))
}

fn unbind(cx: &Cx<'_>) -> Result<String, Error> {
    let was = bound_pr(cx);
    if was.is_empty() {
        return Err("No pull request is bound to this chat".into());
    }
    cx.core.store.set_state(&cx.key("pr"), "")?;
    Ok(notice(
        CardKind::Session,
        format!(
            "Pull request #{} unbound",
            was.rsplit_once("/pull/").map_or(was.as_str(), |(_, n)| n)
        ),
        "",
    ))
}

/// The path `args` names, which must exist and must not be a UNC/network path.
fn existing(cx: &Cx<'_>, args: &Value) -> Result<PathBuf, Error> {
    let raw = required(args, "path")?;
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return Err("Network/UNC paths are not allowed".into());
    }
    let path = cx.resolve(raw);
    if super::is_unc_path(&path) {
        return Err("Network/UNC paths are not allowed".into());
    }
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()).into());
    }
    Ok(path)
}

/// The last part of `path`'s name.
fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A row for `path` that opens it in the canvas.
fn file_row(path: &Path) -> CardRow {
    let mut r = row(
        base_name(path),
        path.parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    r.path = Some(path.to_string_lossy().into_owned());
    r
}

fn open_editor(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let path = existing(cx, args)?;
    cx.authorize_path(
        crate::core::permissions::PermissionKind::Folder,
        &path,
        "Open file in external editor?",
        &path.display().to_string(),
    )?;
    let root = path.parent().unwrap_or_else(|| Path::new("/"));
    let name = base_name(&path);
    patchwork_runtime::platform::open_in_editor(&root.to_string_lossy(), &name, None)
        .map_err(|e| e.to_string())?;
    Ok(
        ToolCard::new(CardKind::File, format!("Opened {name} in the editor"))
            .row(file_row(&path))
            .to_json(),
    )
}

/// The command that shows `path` in the system's file manager.
fn file_manager(path: &Path) -> std::process::Command {
    if cfg!(target_os = "macos") {
        let mut cmd = patchwork_runtime::platform::host_command("open");
        cmd.arg("-R").arg(path);
        cmd
    } else if cfg!(windows) {
        let mut cmd = patchwork_runtime::platform::host_command("explorer");
        cmd.arg(format!("/select,{}", path.display()));
        cmd
    } else {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let mut cmd = patchwork_runtime::platform::host_command("xdg-open");
        cmd.arg(folder);
        cmd
    }
}

fn reveal(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let path = existing(cx, args)?;
    cx.authorize_path(
        crate::core::permissions::PermissionKind::Folder,
        &path,
        "Reveal path in file manager?",
        &path.display().to_string(),
    )?;
    let mut child = file_manager(&path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not open the file manager: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(ToolCard::new(CardKind::File, "Shown in the file manager")
        .row(file_row(&path))
        .to_json())
}

fn set_title(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let title = required(args, "title")?;
    cx.core.rename_chat(&cx.chat.id, title)?;
    let now = cx
        .core
        .store()
        .with_chat_as_held(&cx.chat.id, |c| c.title.clone())
        .unwrap_or_else(|| title.to_string());
    Ok(notice(
        CardKind::Session,
        format!("Chat renamed to {now}"),
        "",
    ))
}

/// A conversation as Markdown: each message under who said it, with the tools it used.
pub(super) fn transcript(title: &str, messages: &[Arc<Message>]) -> String {
    let mut out = format!("# {title}\n");
    for m in messages {
        let who = match m.role {
            Role::User => "You",
            Role::Assistant => "Agent",
        };
        let _ = write!(out, "\n## {who}\n\n");
        let body = m.text.trim();
        if !body.is_empty() {
            out.push_str(body);
            out.push('\n');
        }
        if !m.tools.is_empty() {
            let names: Vec<&str> = m.tools.iter().map(|t| t.name.as_str()).collect();
            let _ = write!(out, "\nTools used: {}\n", names.join(", "));
        }
    }
    out
}

/// A file name made from a chat's title: lowercase words joined by dashes.
pub(super) fn slug(title: &str) -> String {
    let slug = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() { "chat".into() } else { slug }
}

fn export(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let chat = cx.core.chat(&cx.chat.id)?;
    let markdown = transcript(&chat.title, &chat.messages);
    let path = match text(args, "path") {
        "" => cx
            .out_dir("exports")?
            .join(format!("{}.md", slug(&chat.title))),
        given => {
            if given.starts_with(r"\\") || given.starts_with("//") {
                return Err("Network/UNC paths are not allowed".into());
            }
            let resolved = cx.resolve(given);
            cx.authorize_path(
                crate::core::permissions::PermissionKind::Edit,
                &resolved,
                "Export transcript to file?",
                &resolved.display().to_string(),
            )?;
            resolved
        }
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    }
    std::fs::write(&path, &markdown)
        .map_err(|e| format!("Could not save {}: {e}", path.display()))?;
    Ok(ToolCard::new(CardKind::File, base_name(&path))
        .row(row(
            count(chat.messages.len(), "message", "messages"),
            format!("{} KB", markdown.len().div_ceil(1024)),
        ))
        .action(open("Open", &path))
        .action(CardAction::SaveAs {
            label: "Save as".into(),
            path: path.to_string_lossy().into_owned(),
        })
        .to_json())
}
