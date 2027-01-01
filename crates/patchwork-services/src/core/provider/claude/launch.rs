//! Launch arguments for Claude Code turns.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::core::accounts::Account;
use crate::core::extensions::agents::{self, Agent};
use crate::core::extensions::hooks::AgentHook;
use crate::core::provider::AgentKind;
use crate::core::settings::Settings;
use crate::core::chats::ResumePoint;
use crate::core::system::Locked;

/// Builds the arguments that configure Claude's system prompt, skills, and hooks.
///
/// Arguments that append the checklist and shell instructions to Claude's system prompt, and load
/// Patchwork's skills and the user's hooks from the `claude` folder as a plugin. Claude records
/// a conversation's system prompt on its first request and resumes with that record, so each
/// turn's process reuses the prompt cache instead of sending the whole conversation again. When
/// the user has given Claude a system prompt of their own the record is off, so an edit to it
/// reaches chats already started on their next message; the cache still holds the prompt while it
/// stays the same.
/// `instructions` is what is appended: Patchwork's instructions for Claude.
#[must_use]
pub fn launch_args(settings: &Settings, hooks: &[AgentHook], instructions: String) -> Vec<String> {
    let mut args = Vec::new();
    if settings
        .system_prompts
        .get(&AgentKind::Claude)
        .is_some_and(|text| !text.trim().is_empty())
    {
        args.extend(["--system-prompt-snapshot".to_string(), "off".to_string()]);
    }
    args.extend([
        "--append-system-prompt".to_string(),
        instructions,
        "--disallowedTools".to_string(),
        "Artifact".to_string(),
    ]);
    if let Some(plugin) = crate::core::extensions::skills::sync(settings, "claude") {
        write_hooks(&plugin.join("hooks").join("hooks.json"), hooks);
        args.extend([
            "--plugin-dir".to_string(),
            plugin.to_string_lossy().into_owned(),
        ]);
    }
    args
}

/// Builds the arguments that launch a chat app's dispatcher.
///
/// `prompt` replaces Claude's own system prompt, and Claude gets none of its built-in tools,
/// slash commands or skills, and none of the user's settings, plugins or hooks, so the only tools
/// left are the ones on Patchwork's server.
#[must_use]
pub fn dispatcher_args(prompt: &str) -> Vec<String> {
    [
        "--system-prompt-snapshot",
        "off",
        "--system-prompt",
        prompt,
        "--tools",
        "",
        "--disable-slash-commands",
        "--setting-sources",
        "",
    ]
    .map(String::from)
    .into()
}

/// Arguments that pick a resumed session up from `point` rather than from its newest message,
/// branching it into a new session for a fork.
#[must_use]
pub fn resume_point_args(point: &ResumePoint) -> Vec<String> {
    let mut args = vec!["--resume-session-at".to_string(), point.at.clone()];
    if point.fork {
        args.push("--fork-session".to_string());
    }
    args
}

/// Writes the hooks Claude runs to `file` in its plugin folder, or removes the file when there are
/// none. Turns share the folder, so the file is only written when it changes.
fn write_hooks(file: &Path, hooks: &[AgentHook]) {
    let config = crate::core::provider::hooks::hooks_json(hooks);
    if config["hooks"]
        .as_object()
        .is_none_or(serde_json::Map::is_empty)
    {
        let _ = std::fs::remove_file(file);
        return;
    }
    let Ok(text) = serde_json::to_string_pretty(&config) else {
        return;
    };
    if std::fs::read_to_string(file).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, text));
    if let Err(e) = written {
        log::warn!(error:% = e; "could not write Claude's plugin hooks: {{error}}");
    }
}

/// `--agents` with the custom agents, so Claude can start them as subagents by name. They go
/// in a file, since a long list could pass the size an argument may have.
#[must_use]
pub fn agents_args(agents: &[Agent], root: &str) -> Vec<String> {
    if agents.is_empty() {
        return Vec::new();
    }
    let models = crate::core::provider::claude::models();
    let ids = || models.iter().filter_map(|m| m.id.as_deref());
    let list: serde_json::Map<String, serde_json::Value> = agents
        .iter()
        .map(|agent| {
            let mut entry =
                serde_json::json!({ "description": agent.about(), "prompt": agent.prompt.trim() });
            // Claude can't run another CLI's model, so the agent takes the chat's.
            if let Some(model) = agent
                .model
                .as_deref()
                .and_then(|m| agents::offered(m, ids()))
            {
                entry["model"] = model.into();
            }
            (agent.name.clone(), entry)
        })
        .collect();
    match agents::launch_file(
        "claude",
        root,
        "agents.json",
        &serde_json::Value::Object(list).to_string(),
    ) {
        Ok(file) => vec!["--agents".to_string(), file.to_string_lossy().into_owned()],
        Err(e) => {
            log::warn!(error:% = e; "failed to hand Claude the custom agents: {{error}}");
            Vec::new()
        }
    }
}

/// Environment for Claude's process.
///
/// The claude.ai connectors are left out, since their tool lists and instructions are added to the
/// context again whenever a session resumes. Claude only offers its task list tools to newer models
/// when asked, and they are what fills the plan above the chat box. A set compact window, the
/// chat's or Settings', makes Claude compact once its context reaches it.
#[must_use]
pub fn launch_env(compact_window: u64) -> Vec<(&'static str, String)> {
    let mut env = vec![
        ("ENABLE_CLAUDEAI_MCP_SERVERS", "false".to_string()),
        ("CLAUDE_CODE_ENABLE_TODO_TOOLS", "1".to_string()),
    ];
    if compact_window > 0 {
        env.push((
            "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
            compact_window.to_string(),
        ));
    }
    env
}

/// Variables the shell-environment file leaves out: Patchwork passes the PATH itself, and the rest
/// would change how bash starts or which shell Claude runs.
const NOT_IN_ENV_FILE: [&str; 5] = [
    "PATH",
    "SHELL",
    "BASH_ENV",
    "ENV",
    crate::core::system::ENV_READ,
];

/// Writes the file Claude Code sources before each Bash command, and returns its path.
///
/// A file of what the user's shell sets up beyond Patchwork's own environment, which Claude Code
/// sources before each Bash command (`CLAUDE_ENV_FILE`). Its commands run in bash, whose startup
/// files are the ones Claude reads, so without it they would miss what `.zshrc` or `config.fish`
/// exports. Only the commands read it, so a key exported there does not change which account
/// Claude itself uses. Readable only by the user, since exports can hold secrets. None when the
/// shell adds nothing or the file can't be written.
#[must_use]
pub fn shell_env_file() -> Option<PathBuf> {
    // The keys of other providers, which the turn leaves out of Claude's environment too.
    let withheld = crate::core::provider::withheld_env(AgentKind::Claude, None);
    let text: String = crate::core::system::login_env()
        .iter()
        .filter(|(key, value)| {
            !NOT_IN_ENV_FILE.contains(&key.as_str())
                && !withheld.contains(key)
                && std::env::var(key).ok().as_deref() != Some(value.as_str())
        })
        .fold(String::new(), |mut text, (key, value)| {
            let _ = writeln!(text, "export {key}='{}'", value.replace('\'', r"'\''"));
            text
        });
    if text.is_empty() {
        return None;
    }
    let file = crate::core::system::dirs().cache.join("shell-env.sh");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        crate::core::system::files::paths::write_private(&file, &text)
            .inspect_err(|e| {
                log::warn!(
                    error:% = e;
                    "could not write the shell environment for Claude: {{error}}"
                );
            })
            .ok()?;
    }
    Some(file)
}

/// The matcher for the Claude tools a permission rule can answer.
///
/// The tools a permission rule can answer in Claude, as the matcher of the hook that asks
/// Patchwork before each of them. The rest of Claude's tools, such as `TodoWrite`, have no rule
/// and are left to Claude.
pub const PERMISSION_TOOLS: &str =
    "^(Bash|Edit|Write|MultiEdit|NotebookEdit|Read|Glob|Grep|LS|WebFetch|mcp__.*)$";

/// Builds the `--settings` argument: Patchwork's permission hook, and Code Mode when it is on.
///
/// The permission hook asks the app before every call a rule can answer. It is installed on every
/// turn, whether or not a rule guards anything yet, so a rule saved while the turn runs decides
/// the calls after it: the hook asks at each call, and the app reads its rules then. This is also
/// the only way to gate a call in full access, which auto-approves every tool before asking
/// anything (`--permission-prompt-tool` is never consulted). It is left out when there is no relay
/// for the hook to ask.
///
/// `code_mode` opts the run into Code Mode, which a run without a terminal takes only through
/// `--settings`; see [`crate::providers::claude::env::code_mode`]. Empty when there is neither.
#[must_use]
pub fn settings_args(code_mode: bool, fast: bool) -> Vec<String> {
    let hook = crate::core::ipc::relay_endpoint().and_then(|_| {
        crate::core::provider::hooks::patchwork_command(
            AgentKind::Claude,
            &[crate::core::permissions::hook::HOOK_ARG, "claude"],
        )
    });
    launch_settings(hook.as_deref(), code_mode, fast)
        .map(|settings| vec!["--settings".into(), settings.to_string()])
        .unwrap_or_default()
}

/// The `--settings` document that runs `hook` as Claude's permission hook and turns on Code
/// Mode when `code_mode` is set. None when it would set nothing.
///
/// Claude Code takes one `--settings`, so both go in the same document.
/// `fast` turns on Claude's fast mode, which the chat's agent asked for.
fn launch_settings(hook: Option<&str>, code_mode: bool, fast: bool) -> Option<serde_json::Value> {
    use crate::providers::claude::env::CODE_MODE;

    let mut settings = serde_json::Map::new();
    if let Some(command) = hook {
        // The user may take a while to answer a request the hook holds.
        settings.insert(
            "hooks".into(),
            serde_json::json!({ "PreToolUse": [{
                "matcher": PERMISSION_TOOLS,
                "hooks": [{ "type": "command", "command": command, "timeout": 86400 }],
            }] }),
        );
    }
    if code_mode {
        settings.insert("env".into(), serde_json::json!({ CODE_MODE: "1" }));
    }
    if fast {
        settings.insert("fastMode".into(), serde_json::Value::Bool(true));
    }
    (!settings.is_empty()).then_some(serde_json::Value::Object(settings))
}

/// Longest the one-off `/goal clear` may take: it is answered without the model.
const GOAL_CLEAR_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Clears the goal Claude keeps in session `session_id` from before Patchwork ran goals itself.
///
/// Claude restores an unmet goal of its own when a session resumes, and would pursue it beside
/// Patchwork's. The session's transcript says whether it holds one: its last `goal_status` is
/// neither met nor failed. Then `/goal clear` runs in the session, in `root` where it was started,
/// which records the goal as cleared, so this runs once per session. Failures are logged, and the
/// turn starts anyway.
pub fn clear_own_goal(
    session_id: &str,
    root: &str,
    compact_window: u64,
    account: Option<&Account>,
) {
    if !holds_goal(session_id, account) {
        return;
    }
    let Some(binary) = super::cli::binary() else {
        return;
    };
    let mut cmd = crate::core::system::host_command(binary);
    cmd.args(["-p", "--resume", session_id, "/goal clear"])
        .envs(launch_env(compact_window))
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(account) = account {
        crate::core::accounts::apply_command(account, &mut cmd);
    }
    let child = crate::core::provider::command_size::spawn(&mut cmd, "Claude to clear its goal");
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            log::warn!(error:% = e; "could not clear Claude's own goal: {{error}}");
            return;
        }
    };
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if started.elapsed() < GOAL_CLEAR_LIMIT => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                log::warn!("clearing Claude's own goal took too long");
                return;
            }
            Err(e) => {
                log::warn!(error:% = e; "could not clear Claude's own goal: {{error}}");
                return;
            }
        }
    }
}

/// Whether the session's transcript ends with a goal of Claude's own still being pursued.
fn holds_goal(session_id: &str, account: Option<&Account>) -> bool {
    goal_status(session_id, account)
        .is_some_and(|status| status["met"] == false && status["failed"].as_bool() != Some(true))
}

const GOAL_STATUS_CHUNK: usize = 64 * 1024;
const GOAL_STATUS_NEEDLE: &[u8] = b"\"goal_status\"";

fn goal_status(session_id: &str, account: Option<&Account>) -> Option<serde_json::Value> {
    let file = format!("{session_id}.jsonl");
    let home = account
        .and_then(|account| account.profile().map(std::path::Path::to_path_buf))
        .or_else(super::home);
    let projects = home.map(|h| h.join("projects"))?;
    let (file, len) = std::fs::read_dir(projects)
        .into_iter()
        .flatten()
        .flatten()
        .find_map(|dir| {
            let file = std::fs::File::open(dir.path().join(&file)).ok()?;
            let meta = file.metadata().ok()?;
            meta.is_file().then_some((file, meta.len()))
        })?;
    last_goal_status(file, len)
}

/// Scans a Claude session transcript backwards from EOF in 64 KiB chunks for the latest
/// `goal_status` attachment, avoiding loading multi-megabyte transcripts into memory.
fn last_goal_status(mut file: std::fs::File, len: u64) -> Option<serde_json::Value> {
    use std::io::{Read as _, Seek as _, SeekFrom};

    let mut offset = len;
    if offset == 0 {
        return None;
    }

    let finder = memchr::memmem::Finder::new(GOAL_STATUS_NEEDLE);
    let buf_len = usize::try_from(len.min(GOAL_STATUS_CHUNK as u64)).unwrap_or(GOAL_STATUS_CHUNK);
    let mut buf = vec![0u8; buf_len];
    // Segments of a line spanning backwards across chunk boundaries, stored right-to-left.
    let mut tail_parts = Vec::new();

    while offset > 0 {
        let read_len =
            usize::try_from(offset.min(GOAL_STATUS_CHUNK as u64)).unwrap_or(GOAL_STATUS_CHUNK);
        offset -= read_len as u64;
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut buf[..read_len]).ok()?;
        let chunk = &buf[..read_len];

        let mut end = read_len;
        while let Some(pos) = memchr::memrchr(b'\n', &chunk[..end]) {
            if let Some(status) =
                check_goal_status_line(&chunk[pos + 1..end], &mut tail_parts, &finder)
            {
                return Some(status);
            }
            end = pos;
        }

        if end > 0 {
            if offset == 0 {
                return check_goal_status_line(&chunk[..end], &mut tail_parts, &finder);
            }
            tail_parts.push(chunk[..end].to_vec());
        }
    }

    None
}

fn check_goal_status_line(
    prefix: &[u8],
    tail_parts: &mut Vec<Vec<u8>>,
    finder: &memchr::memmem::Finder<'_>,
) -> Option<serde_json::Value> {
    if tail_parts.is_empty() {
        if prefix.len() < GOAL_STATUS_NEEDLE.len() || finder.find(prefix).is_none() {
            return None;
        }
        return parse_goal_status(prefix);
    }

    if !slices_contain(prefix, tail_parts, finder) {
        tail_parts.clear();
        return None;
    }

    let total_len = prefix.len() + tail_parts.iter().map(Vec::len).sum::<usize>();
    let mut line = Vec::with_capacity(total_len);
    line.extend_from_slice(prefix);
    for part in tail_parts.drain(..).rev() {
        line.extend_from_slice(&part);
    }
    parse_goal_status(&line)
}

fn slices_contain(
    prefix: &[u8],
    tail_parts: &[Vec<u8>],
    finder: &memchr::memmem::Finder<'_>,
) -> bool {
    const OVERLAP: usize = GOAL_STATUS_NEEDLE.len() - 1;
    let mut carry = [0u8; OVERLAP];
    let mut carry_len = 0;
    let mut junction = [0u8; OVERLAP * 2];

    for slice in std::iter::once(prefix).chain(tail_parts.iter().rev().map(Vec::as_slice)) {
        if slice.is_empty() {
            continue;
        }
        if carry_len > 0 {
            let take = slice.len().min(OVERLAP);
            junction[..carry_len].copy_from_slice(&carry[..carry_len]);
            junction[carry_len..carry_len + take].copy_from_slice(&slice[..take]);
            if finder.find(&junction[..carry_len + take]).is_some() {
                return true;
            }
        }
        if finder.find(slice).is_some() {
            return true;
        }
        if slice.len() >= OVERLAP {
            carry.copy_from_slice(&slice[slice.len() - OVERLAP..]);
            carry_len = OVERLAP;
        } else {
            let keep = carry_len.min(OVERLAP - slice.len());
            if keep > 0 {
                carry.copy_within(carry_len - keep..carry_len, 0);
            }
            carry[keep..keep + slice.len()].copy_from_slice(slice);
            carry_len = keep + slice.len();
        }
    }

    false
}

fn parse_goal_status(line: &[u8]) -> Option<serde_json::Value> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let mut v: serde_json::Value = serde_json::from_slice(line).ok()?;
    let status = v["attachment"].take();
    (status["type"] == "goal_status").then_some(status)
}

const OWN_GOAL_SINCE: &str = "2.1.274";

#[must_use]
pub fn runs_goals() -> bool {
    type Known = (PathBuf, Option<std::time::SystemTime>, bool);
    static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);
    let Some(binary) = super::cli::binary() else {
        return false;
    };
    let path = std::fs::canonicalize(&binary).unwrap_or(binary);
    let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut known = KNOWN.locked();
    if let Some((seen, at, runs)) = known.as_ref()
        && *seen == path
        && *at == changed
    {
        return *runs;
    }
    let runs = crate::core::provider::cli_version(AgentKind::Claude).is_some_and(|version| {
        crate::providers::core::version_parts(&version).is_some()
            && !crate::providers::core::is_older(&version, OWN_GOAL_SINCE)
    });
    *known = Some((path, changed, runs));
    runs
}

/// Where Claude's own `/goal` stands, from the last `goal_status` in its transcript.
#[derive(Debug)]
pub enum OwnGoal {
    /// Claude's checker found the goal met.
    Met(Option<String>),
    /// Claude's checker gave up on the goal; the official CLI ends the goal there.
    Failed(Option<String>),
    /// The goal is still being pursued.
    Unmet(Option<String>),
}

#[must_use]
pub fn own_goal(session_id: &str, account: Option<&Account>) -> Option<OwnGoal> {
    let status = goal_status(session_id, account)?;
    let reason = status["reason"].as_str().map(String::from);
    if status["met"] == true {
        return (status["sentinel"] != true).then_some(OwnGoal::Met(reason));
    }
    if status["failed"].as_bool() == Some(true) {
        return Some(OwnGoal::Failed(reason));
    }
    Some(OwnGoal::Unmet(reason))
}
