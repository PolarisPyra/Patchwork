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
use crate::core::{Core, Error};

/// What a tool call runs with: the core, the chat that called and how to tell it was stopped.
pub(crate) struct Cx<'a> {
    pub(crate) core: &'a Arc<Core>,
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

/// Every tool, listed once.
fn all_tools() -> &'static [Value] {
    static TOOLS: OnceLock<Vec<Value>> = OnceLock::new();
    TOOLS.get_or_init(|| {
        [
            delivery::tools(),
            artifacts::tools(),
            browser::tools(),
            preview::tools(),
            computer::tools(),
            schedule::tools(),
            session::tools(),
            review::tools(),
            media::tools(),
            plugins::tools(),
            workspace::tools(),
            history::tools(),
            terminal::tools(),
            desktop::tools(),
            upkeep::tools(),
        ]
        .concat()
    })
}

/// Whether `tool` is one of these.
#[must_use]
pub(crate) fn is_tool(tool: &str) -> bool {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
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

/// Stops the previews of chat `chat_id` and closes its browser, for when it is archived or
/// deleted.
pub(crate) fn end_chat(chat_id: &str) {
    preview::stop_chat(chat_id);
}

/// Stops every preview server and closes every chat's browser, for quitting the app.
pub(crate) fn stop_all() {
    preview::stop_all();
    browser::end_all_sessions();
}

/// The names of every tool, in the order they are listed.
#[must_use]
pub fn names() -> Vec<String> {
    all_tools()
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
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

impl Core {
    /// Runs the agent tool `tool` for the chat `chat_id` because the person clicked a card's
    /// button, so it asks nothing first.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown, the tool is not one of these, or it fails.
    pub fn run_card_tool(
        self: &Arc<Self>,
        chat_id: &str,
        tool: &str,
        args: &Value,
    ) -> Result<String, Error> {
        if !is_tool(tool) {
            return Err(format!("Patchwork has no tool {tool}").into());
        }
        let chat = self.store.chat(chat_id).ok_or("The chat is gone")?;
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
        if ctx.core.store.settings().chat_tools_off
            && ctx
                .core
                .store
                .chat(ctx.chat_id)
                .is_some_and(|c| c.parent.is_none())
        {
            // Settings → Chat turns Patchwork's own tools off; the agent tools go with them.
            return Vec::new();
        }
        all_tools().to_vec()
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
        let chat = ctx.core.store.chat(ctx.chat_id).ok_or("The chat is gone")?;
        let cx = Cx {
            core: ctx.core,
            chat,
            stopped,
            clicked: false,
        };
        dispatch(&cx, tool, args)
    }
}

#[cfg(test)]
mod tests;
