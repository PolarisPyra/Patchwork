//! Patchwork's agent tools: what an agent uses to hand the person files, show them pictures and
//! pages, drive a browser and dev servers, schedule work and change its own chat.
//!
//! They are served on Patchwork's own MCP server beside the chat tools. A tool that has
//! something to show returns a [`ToolCard`], which the window draws under the call.

// Rust guideline compliant 2026-10-09

mod artifacts;
mod browser;
pub use browser::live;
mod computer;
mod delivery;
mod desktop;
mod media;
mod plugins;
mod preview;
mod review;
mod schedule;
mod session;
mod history;
mod terminal;
mod upkeep;
mod workspace;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use patchwork_domain::chats::{CardAction, CardKind, CardRow, ToolCard};
use serde_json::{Value, json};

use crate::core::chats::{AccessMode, Chat};
use crate::core::mcp::builtin::registry::{BuiltinToolSet, ToolContext};
use crate::core::permissions::{self, PermissionKind, Target, Unasked};
use crate::core::{Core, Error};

/// What a tool call runs with: the core, the chat that called and how to tell it was stopped.
pub(crate) struct Cx<'a> {
    pub(crate) core: &'a Arc<Core>,
    /// Metadata for the calling chat (`messages` is empty). Tools that need transcript messages
    /// must load them via `cx.core.chat(&cx.chat.id)` (as `workspace::export` does).
    pub(crate) chat: Chat,
    pub(crate) stopped: &'a dyn Fn() -> bool,
    /// The person clicked a card's button for this call, so it needs no confirmation.
    pub(crate) clicked: bool,
}

impl Cx<'_> {
    /// The folder the chat works in: its worktree, its project, or its own scratch folder.
    pub(crate) fn workdir(&self) -> PathBuf {
        self.core
            .chat_root(&self.chat.id)
            .map_or_else(|_| self.core.chat_dir(&self.chat.id), PathBuf::from)
    }

    /// A folder of the chat's own for what the tools make, such as screenshots, made on use.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder cannot be made.
    pub(crate) fn out_dir(&self, kind: &str) -> Result<PathBuf, Error> {
        let dir = self.core.chat_dir(&self.chat.id).join(kind);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
        Ok(dir)
    }

    /// `path` as an absolute path, a relative one taken from the work folder.
    pub(crate) fn resolve(&self, path: &str) -> PathBuf {
        let path = path
            .strip_prefix("~/")
            .map_or_else(|| PathBuf::from(path), |rest| home().join(rest));
        if path.is_absolute() {
            path
        } else {
            self.workdir().join(path)
        }
    }

    /// Asks the person before something that reaches outside the chat, unless the chat has
    /// full access or the person started the call themselves.
    ///
    /// # Errors
    ///
    /// Returns an error when the person declines or the turn ends first.
    pub(crate) fn confirm(&self, title: &str, detail: &str) -> Result<(), Error> {
        if self.clicked || self.chat.access_mode == AccessMode::FullAccess {
            return Ok(());
        }
        self.core
            .runner
            .confirm(self.core, &self.chat.id, title, detail)
    }

    /// Checks command permission rules (enforcing Deny rules even in full access) and asks
    /// the person for confirmation when required.
    ///
    /// # Errors
    ///
    /// Returns an error when a permission rule refuses the command or the person declines.
    pub(crate) fn authorize_commands(
        &self,
        commands: &[&str],
        title: &str,
        detail: &str,
    ) -> Result<(), Error> {
        let settings = self.core.store.settings();
        let root = self.workdir();
        let target = Target::new(PermissionKind::Command, commands.iter().copied());
        match permissions::unasked(
            &settings.permissions,
            self.chat.project_id.as_deref(),
            &root,
            &target,
            &[],
            self.chat.access_mode != AccessMode::FullAccess,
        ) {
            Unasked::Refuse(_) => Err("Blocked by permission rules".into()),
            Unasked::Ask => self
                .core
                .runner
                .confirm(self.core, &self.chat.id, title, detail),
            Unasked::Run => self.confirm(title, detail),
        }
    }

    /// Checks permission rules for a single shell command and asks when required.
    pub(crate) fn authorize_command(
        &self,
        command: &str,
        title: &str,
        detail: &str,
    ) -> Result<(), Error> {
        self.authorize_commands(&[command], title, detail)
    }

    /// Rejects UNC/network paths, checks permission rules for `paths`, and asks when required.
    ///
    /// # Errors
    ///
    /// Returns an error when any path is a UNC path, refused by permission rules, or declined.
    pub(crate) fn authorize_paths(
        &self,
        kind: PermissionKind,
        paths: &[PathBuf],
        title: &str,
        detail: &str,
    ) -> Result<(), Error> {
        if paths.iter().any(|p| is_unc_path(p)) {
            return Err("Network/UNC paths are not allowed".into());
        }
        let settings = self.core.store.settings();
        let root = self.workdir();
        let target = Target::new(kind, paths.iter().map(|p| p.to_string_lossy().into_owned()));
        match permissions::unasked(
            &settings.permissions,
            self.chat.project_id.as_deref(),
            &root,
            &target,
            &[],
            self.chat.access_mode != AccessMode::FullAccess,
        ) {
            Unasked::Refuse(_) => Err("Blocked by permission rules".into()),
            Unasked::Ask => self
                .core
                .runner
                .confirm(self.core, &self.chat.id, title, detail),
            Unasked::Run => self.confirm(title, detail),
        }
    }

    /// Rejects UNC/network paths, checks permission rules for `path`, and asks when required.
    pub(crate) fn authorize_path(
        &self,
        kind: PermissionKind,
        path: &Path,
        title: &str,
        detail: &str,
    ) -> Result<(), Error> {
        self.authorize_paths(kind, &[path.to_path_buf()], title, detail)
    }

    /// The `app_state` key of something this chat keeps, such as its drafts.
    pub(crate) fn key(&self, what: &str) -> String {
        format!("agent-tools:{what}:{}", self.chat.id)
    }

    /// The JSON list this chat keeps under `what`, empty when there is none.
    pub(crate) fn list_state(&self, what: &str) -> Vec<Value> {
        self.core
            .store
            .state(&self.key(what))
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Keeps `items` as this chat's list `what`.
    ///
    /// # Errors
    ///
    /// Returns an error when the list cannot be saved.
    pub(crate) fn set_list_state(&self, what: &str, items: &[Value]) -> Result<(), Error> {
        self.core
            .store
            .set_state(&self.key(what), &Value::from(items.to_vec()).to_string())
    }
}

/// Whether `path` uses a UNC or network share prefix (`\\server\share` or `//server/share`).
pub(crate) fn is_unc_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    raw.starts_with(r"\\") || raw.starts_with("//")
}

/// The home folder, or the current one when there is none.
pub(crate) fn home() -> PathBuf {
    crate::core::system::files::paths::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// One tool's listing: its name, what it does and the arguments it takes.
#[expect(
    clippy::needless_pass_by_value,
    reason = "callers build the properties inline with json!"
)]
pub(crate) fn spec(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

/// The string argument `key`, trimmed, or empty.
pub(crate) fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or_default().trim()
}

/// The string argument `key`, which the call must give.
///
/// # Errors
///
/// Returns an error naming `key` when it is missing or empty.
pub(crate) fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, Error> {
    let value = text(args, key);
    if value.is_empty() {
        return Err(format!("Give {key}").into());
    }
    Ok(value)
}

/// The whole-number argument `key`, or `default`.
pub(crate) fn number(args: &Value, key: &str, default: u64) -> u64 {
    args[key]
        .as_u64()
        .or_else(|| args[key].as_f64().map(|n| n.max(0.0).round() as u64))
        .unwrap_or(default)
}

/// A card row with just a label and a detail.
pub(crate) fn row(label: impl Into<String>, detail: impl Into<String>) -> CardRow {
    CardRow {
        label: label.into(),
        detail: detail.into(),
        ..CardRow::default()
    }
}

/// `n` with the noun for it, as "1 chat" or "2 chats".
pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A card's button that opens `path` in the canvas.
pub(crate) fn open(label: &str, path: &Path) -> CardAction {
    CardAction::OpenPath {
        label: label.into(),
        path: path.to_string_lossy().into_owned(),
        line: None,
    }
}

/// A card with only a title and a body, as a tool's plain answer.
pub(crate) fn notice(kind: CardKind, title: impl Into<String>, body: impl Into<String>) -> String {
    ToolCard::new(kind, title).body(body).to_json()
}

/// Discovery and invocation tools exposed directly in `tools/list` so agents do not pay
/// ~11k tokens of unused workspace tool schemas on every turn.
pub(crate) const FIND_TOOL: &str = "find_patchwork_tools";
pub(crate) const CALL_TOOL: &str = "call_patchwork_tool";

/// Everyday tools kept directly in `tools/list` alongside [`FIND_TOOL`] and [`CALL_TOOL`].
const DIRECT_AGENT_TOOLS: &[&str] = &["preview_start", "send_user_file", "send_message_to_user"];

struct Category {
    name: &'static str,
    summary: &'static str,
    tools: fn() -> Vec<Value>,
}

const CATEGORIES: &[Category] = &[
    Category {
        name: "artifacts",
        summary: "create, edit, render, verify, and screenshot saved artifacts",
        tools: artifacts::tools,
    },
    Category {
        name: "board",
        summary: "list, add, claim, finish, release, read, and comment on project task board items",
        tools: crate::core::board::listed,
    },
    Category {
        name: "browser",
        summary: "drive the built-in browser: navigate, read pages, click, type, screenshot, console/network",
        tools: browser::tools,
    },
    Category {
        name: "computer",
        summary: "desktop screen capture and mouse/keyboard input",
        tools: computer::tools,
    },
    Category {
        name: "delivery",
        summary: "send files, messages, and desktop notifications to the user",
        tools: delivery::tools,
    },
    Category {
        name: "desktop",
        summary: "clipboard, keep-awake, and launching local applications",
        tools: desktop::tools,
    },
    Category {
        name: "history",
        summary: "search chats, export transcripts, rename/archive chats, inspect usage",
        tools: history::tools,
    },
    Category {
        name: "media",
        summary: "diagrams, LaTeX, image generation, and pets",
        tools: media::tools,
    },
    Category {
        name: "plugins",
        summary: "discover and install plugins, load workspace dependencies, deep research",
        tools: plugins::tools,
    },
    Category {
        name: "preview",
        summary: "start/stop dev servers and inspect, click, screenshot, and read logs from live previews",
        tools: preview::tools,
    },
    Category {
        name: "review",
        summary: "drafts, findings, monitoring, workflows, PR auto-merge, and thread handoff",
        tools: review::tools,
    },
    Category {
        name: "schedule",
        summary: "scheduled tasks, cron jobs, wakeups, and remote triggers",
        tools: schedule::tools,
    },
    Category {
        name: "session",
        summary: "switch model/effort/fast mode, mark chapters, spawn/dismiss tasks",
        tools: session::tools,
    },
    Category {
        name: "terminal",
        summary: "open, run commands in, read, list, and stop integrated terminal tabs",
        tools: terminal::tools,
    },
    Category {
        name: "upkeep",
        summary: "sync with base branch and inspect storage usage",
        tools: upkeep::tools,
    },
    Category {
        name: "workspace",
        summary: "persistent memory, PR status/binding, open in editor, reveal paths",
        tools: workspace::tools,
    },
];

/// Every tool with its category, built once.
fn catalog() -> &'static [(&'static str, Value)] {
    static CATALOG: OnceLock<Vec<(&'static str, Value)>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut items = Vec::new();
        for cat in CATEGORIES {
            for tool in (cat.tools)() {
                items.push((cat.name, tool));
            }
        }
        items
    })
}

/// Every tool, listed once.
fn all_tools() -> &'static [Value] {
    static TOOLS: OnceLock<Vec<Value>> = OnceLock::new();
    TOOLS.get_or_init(|| catalog().iter().map(|(_, tool)| tool.clone()).collect())
}

/// The slim tool list advertised up front in `tools/list`: core conversational tools plus
/// on-demand discovery and invocation for the rest of the workspace catalog.
fn direct_tools() -> &'static [Value] {
    static DIRECT: OnceLock<Vec<Value>> = OnceLock::new();
    DIRECT.get_or_init(|| {
        let mut out: Vec<Value> = all_tools()
            .iter()
            .filter(|t| {
                t["name"]
                    .as_str()
                    .is_some_and(|name| DIRECT_AGENT_TOOLS.contains(&name))
            })
            .cloned()
            .collect();
        out.push(spec(
            FIND_TOOL,
            "Search Patchwork's workspace tools and get their exact JSON parameter schemas before calling them with call_patchwork_tool. Categories: artifacts, board, browser, computer, delivery, desktop, history, media, plugins, preview, review, schedule, session, terminal, upkeep, workspace. Call with no arguments for a compact directory of all categories.",
            json!({
                "category": {"type": "string", "description": "Category name to list all tools in that group"},
                "query": {"type": "string", "description": "Space-separated keywords to match tool names and descriptions"},
                "names": {"type": "array", "items": {"type": "string"}, "description": "Exact tool names to fetch full schemas for"},
                "limit": {"type": "integer", "description": "Maximum tools to return (default 25, max 50)"}
            }),
            &[],
        ));
        out.push(spec(
            CALL_TOOL,
            "Invoke any Patchwork workspace tool found via find_patchwork_tools.",
            json!({
                "name": {"type": "string", "description": "Exact Patchwork tool name"},
                "arguments": {"type": "object", "description": "Arguments matching the tool's inputSchema"}
            }),
            &["name"],
        ));
        out
    })
}

/// Answers `find_patchwork_tools`: returns either the compact category directory or matching
/// tools with full schemas.
fn find_tools(args: &Value) -> String {
    let category = text(args, "category").to_lowercase();
    let query = text(args, "query").to_lowercase();
    let terms: Vec<&str> = query.split_whitespace().collect();
    let names: Vec<String> = args["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect();
    if category.is_empty() && terms.is_empty() && names.is_empty() {
        let directory: Vec<Value> = CATEGORIES
            .iter()
            .map(|cat| {
                let tool_names: Vec<&str> = catalog()
                    .iter()
                    .filter(|(c, _)| *c == cat.name)
                    .filter_map(|(_, t)| t["name"].as_str())
                    .collect();
                json!({
                    "category": cat.name,
                    "summary": cat.summary,
                    "tools": tool_names,
                })
            })
            .collect();
        return json!({
            "categories": directory,
            "hint": "Call find_patchwork_tools with category, query, or names to get exact inputSchema definitions, then invoke with call_patchwork_tool."
        })
        .to_string();
    }
    let limit = number(args, "limit", 25).clamp(1, 50) as usize;
    let mut matches = Vec::new();
    let mut total = 0usize;
    for (cat, tool) in catalog() {
        let name = tool["name"].as_str().unwrap_or_default();
        let desc = tool["description"].as_str().unwrap_or_default();
        if !category.is_empty() && *cat != category {
            continue;
        }
        if !names.is_empty() && !names.iter().any(|n| name.eq_ignore_ascii_case(n)) {
            continue;
        }
        if !terms.is_empty() {
            let hay = format!("{cat} {name} {desc}").to_lowercase();
            if !terms.iter().all(|term| hay.contains(term)) {
                continue;
            }
        }
        total += 1;
        if matches.len() < limit {
            matches.push(json!({
                "category": cat,
                "name": name,
                "description": desc,
                "inputSchema": tool["inputSchema"],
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

/// Whether `tool` is one of these (including the discovery and invocation meta-tools).
#[must_use]
pub(crate) fn is_tool(tool: &str) -> bool {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    if matches!(tool, FIND_TOOL | CALL_TOOL) {
        return true;
    }
    if crate::core::board::is_tool(tool) {
        return false;
    }
    NAMES
        .get_or_init(|| {
            all_tools()
                .iter()
                .filter_map(|t| t["name"].as_str().map(str::to_string))
                .collect()
        })
        .contains(tool)
}

/// Whether the chat `chat_id` asked for fast mode with `set_session_fast_mode`.
#[must_use]
pub(crate) fn fast_mode(core: &Core, chat_id: &str) -> bool {
    session::fast_mode(core, chat_id)
}

/// Stops the previews and agent terminals of chat `chat_id` and closes its browser, for when it
/// is archived or deleted.
pub(crate) fn end_chat(core: &Core, chat_id: &str) {
    preview::stop_chat(chat_id);
    terminal::stop_chat(core, chat_id);
}

/// Stops every preview server, closes every agent terminal, and closes every chat's browser,
/// for quitting the app.
pub(crate) fn stop_all() {
    std::thread::scope(|s| {
        s.spawn(preview::stop_all);
        s.spawn(terminal::stop_all);
        s.spawn(browser::end_all_sessions);
    });
}

/// Runs `tool` for `cx`.
fn dispatch(cx: &Cx<'_>, tool: &str, args: &Value) -> Result<String, Error> {
    delivery::call(cx, tool, args)
        .or_else(|| artifacts::call(cx, tool, args))
        .or_else(|| browser::call(cx, tool, args))
        .or_else(|| preview::call(cx, tool, args))
        .or_else(|| computer::call(cx, tool, args))
        .or_else(|| schedule::call(cx, tool, args))
        .or_else(|| session::call(cx, tool, args))
        .or_else(|| review::call(cx, tool, args))
        .or_else(|| media::call(cx, tool, args))
        .or_else(|| plugins::call(cx, tool, args))
        .or_else(|| workspace::call(cx, tool, args))
        .or_else(|| history::call(cx, tool, args))
        .or_else(|| terminal::call(cx, tool, args))
        .or_else(|| desktop::call(cx, tool, args))
        .or_else(|| upkeep::call(cx, tool, args))
        .unwrap_or_else(|| Err(format!("Patchwork has no tool {tool}").into()))
}

/// The explicit allowlist of agent tools that card action buttons may invoke directly.
const CARD_BUTTON_TOOLS: &[&str] = &[
    "stop_terminal_tab",
    "read_terminal",
    "dismiss_task",
    "preview_screenshot",
    "preview_stop",
    "request_plugin_install",
    "load_workspace_dependencies",
    "request_keep_awake",
    "screenshot_artifact",
    "archive_chat",
    "run_scheduled_task",
    "create_scheduled_task",
];

impl Core {
    /// Runs the agent tool `tool` for the chat `chat_id` because the person clicked a card's
    /// button, so it asks nothing first.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown, the tool is not allowed for card buttons,
    /// or it fails.
    pub fn run_card_tool(
        self: &Arc<Self>,
        chat_id: &str,
        tool: &str,
        args: &Value,
    ) -> Result<String, Error> {
        if !is_tool(tool) || !CARD_BUTTON_TOOLS.contains(&tool) {
            return Err(format!("Tool {tool} cannot be invoked from a card button").into());
        }
        let chat = self
            .store
            .with_chat_as_held(chat_id, |c| c.with_messages(Vec::new()))
            .ok_or("The chat is gone")?;
        let cx = Cx {
            core: self,
            chat,
            stopped: &|| false,
            clicked: true,
        };
        dispatch(&cx, tool, args)
    }
}

/// The agent tools as one of the builtin server's sets.
pub(crate) struct AgentTools;

impl BuiltinToolSet for AgentTools {
    fn tools(&self, ctx: &ToolContext<'_>) -> Vec<Value> {
        if ctx.core.store.with_settings(|s| s.chat_tools_off)
            && ctx
                .core
                .store
                .with_chat_as_held(ctx.chat_id, |c| c.parent.is_none())
                .unwrap_or(false)
        {
            // Settings → Chat turns Patchwork's own tools off; the agent tools go with them.
            return Vec::new();
        }
        direct_tools().to_vec()
    }

    fn handles(&self, tool: &str) -> bool {
        is_tool(tool)
    }

    fn call(
        &self,
        ctx: &ToolContext<'_>,
        tool: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        if tool == FIND_TOOL {
            return Ok(find_tools(args));
        }
        let chat = ctx
            .core
            .store
            .with_chat_as_held(ctx.chat_id, |c| c.with_messages(Vec::new()))
            .ok_or("The chat is gone")?;
        let cx = Cx {
            core: ctx.core,
            chat,
            stopped,
            clicked: false,
        };
        if tool == CALL_TOOL {
            let inner = required(args, "name")?;
            if matches!(inner, FIND_TOOL | CALL_TOOL) {
                return Err(format!("Call {inner} directly instead of through {CALL_TOOL}").into());
            }
            let inner_args = match args.get("arguments") {
                Some(Value::Object(_)) => args["arguments"].clone(),
                Some(Value::Null) | None => json!({}),
                Some(_) => return Err("arguments must be a JSON object".into()),
            };
            if crate::core::board::is_tool(inner) {
                return ctx.core.run_board_tool(ctx.chat_id, inner, &inner_args);
            }
            return dispatch(&cx, inner, &inner_args);
        }
        dispatch(&cx, tool, args)
    }
}
