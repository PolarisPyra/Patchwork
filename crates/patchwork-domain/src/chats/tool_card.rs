//! What one of Patchwork's agent tools shows the person in the transcript.
//!
//! A tool that has something to show returns a [`ToolCard`] as its JSON output. The agent reads
//! the same JSON, and the window draws it as a card under the tool call.

// Rust guideline compliant 2026-10-09

use serde::{Deserialize, Serialize};

/// The key every card's JSON starts with, so a reader can tell a card from other output.
pub const CARD_KEY: &str = "card";

/// The Patchwork tools whose results the transcript draws as a [`ToolCard`].
///
/// Kept by name, so a running call already has its place in the turn before it returns.
pub const CARD_TOOLS: &[&str] = &[
    "send_user_file",
    "push_notification",
    "send_message_to_user",
    "create_artifact",
    "update_artifact",
    "get_artifact",
    "list_artifacts",
    "rename_artifact",
    "duplicate_artifact",
    "delete_artifact",
    "render_artifact",
    "verify_artifact",
    "screenshot_artifact",
    "list_artifact_templates",
    "run_artifact_code",
    "browser_navigate",
    "browser_tabs",
    "browser_get_page_text",
    "browser_read_page",
    "browser_find",
    "browser_click",
    "browser_form_input",
    "browser_type",
    "browser_press_key",
    "browser_scroll",
    "browser_javascript",
    "browser_screenshot",
    "browser_read_console_messages",
    "browser_read_network_requests",
    "browser_gif_creator",
    "browser_resize",
    "browser_bookmarks",
    "browser_close",
    "preview_start",
    "preview_stop",
    "preview_list",
    "preview_screenshot",
    "preview_snapshot",
    "preview_click",
    "preview_fill",
    "preview_inspect",
    "preview_resize",
    "preview_console_logs",
    "preview_network",
    "preview_eval",
    "preview_logs",
    "computer_screenshot",
    "computer_click",
    "computer_move",
    "computer_type",
    "computer_key",
    "computer_scroll",
    "computer_actions",
    "create_scheduled_task",
    "update_scheduled_task",
    "list_scheduled_tasks",
    "delete_scheduled_task",
    "run_scheduled_task",
    "cron_create",
    "remote_trigger",
    "schedule_wakeup",
    "suggest_automation",
    "set_session_model",
    "set_session_effort",
    "set_session_fast_mode",
    "mark_chapter",
    "spawn_task",
    "dismiss_task",
    "send_to_draft",
    "show_draft",
    "discard_drafts",
    "try_drafts",
    "set_auto_merge",
    "handoff_thread",
    "subagent_handback",
    "report_findings",
    "monitor",
    "mcp_events",
    "run_workflow",
    "suggest_skills",
    "visualize",
    "latex",
    "image_gen",
    "hatch_pet",
    "list_available_plugins_to_install",
    "request_plugin_install",
    "suggest_plugin_install",
    "load_workspace_dependencies",
    "deep_research",
    "list_task_runs",
    "browser_file_upload",
    "memory_list",
    "memory_read",
    "memory_write",
    "memory_append",
    "memory_str_replace",
    "memory_delete",
    "get_pr_status",
    "bind_pr",
    "unbind_pr",
    "open_in_editor",
    "reveal_path",
    "set_chat_title",
    "export_transcript",
    "search_chats",
    "archive_chat",
    "get_usage",
    "open_terminal_tab",
    "run_in_terminal",
    "read_terminal",
    "list_terminal_tabs",
    "stop_terminal_tab",
    "read_clipboard",
    "write_clipboard",
    "request_keep_awake",
    "list_apps",
    "open_application",
    "sync_with_base_branch",
    "get_storage_usage",
];

/// What starts the line Patchwork adds to an MCP tool's result when the tool has an app view: the
/// rest of the line is the page that shows it.
pub const APP_VIEW: &str = "Patchwork app view: ";

/// The page showing the app view of an MCP tool's result, when the result has one.
#[must_use]
pub fn app_view(output: &str) -> Option<&str> {
    // Every call of a chat is asked as the chat opens, and nearly none has a view.
    let line = memchr::memmem::find_iter(output.as_bytes(), APP_VIEW)
        .filter(|&at| at == 0 || output.as_bytes()[at - 1] == b'\n')
        .last()?;
    let page = output[line + APP_VIEW.len()..].lines().next()?.trim();
    (!page.is_empty()).then_some(page)
}

/// The tool an agent tells the person something with while it keeps working. What it says is
/// shown as the reply's own text, as an agent's words between its calls are.
pub const MESSAGE_TOOL: &str = "send_message_to_user";

/// Whether a call with `name` and `summary` is to [`MESSAGE_TOOL`], by any agent's name for it.
///
/// Agents name the tool differently: `send_message_to_user` (the API provider),
/// `mcp__patchwork__send_message_to_user` (Claude Code), `patchwork_send_message_to_user`
/// (OpenCode), or `MCP` with the summary `patchwork.send_message_to_user` (Codex).
#[must_use]
pub fn is_message_call(name: &str, summary: &str) -> bool {
    name.ends_with(MESSAGE_TOOL)
        || (name == "MCP" && summary.strip_prefix("patchwork.") == Some(MESSAGE_TOOL))
}

/// What a call to [`MESSAGE_TOOL`] told the person, read from its `input` as it starts; None
/// for any other call.
///
/// `input` is the call's arguments, as a JSON object or as JSON text, which some agents send.
#[must_use]
pub fn said_in(name: &str, summary: &str, input: &serde_json::Value) -> Option<String> {
    if !is_message_call(name, summary) {
        return None;
    }
    let parsed: serde_json::Value;
    let input = match input.as_str() {
        Some(text) => {
            parsed = serde_json::from_str(text).ok()?;
            &parsed
        }
        None => input,
    };
    let message = input["message"].as_str()?.trim();
    (!message.is_empty()).then(|| message.to_owned())
}

/// What a call to [`MESSAGE_TOOL`] told the person, read from what it returned.
///
/// None for any other call. For an agent whose call starts without its input, or a chat saved
/// before the words were kept at the start.
#[must_use]
pub fn said_by(name: &str, summary: &str, output: &str) -> Option<String> {
    if !is_message_call(name, summary) {
        return None;
    }
    let card = ToolCard::parse(output)?;
    (card.card == CardKind::Message && !card.title.trim().is_empty()).then_some(card.title)
}

/// Whether `name`, without the MCP server prefix, is a tool drawn as a card.
#[must_use]
pub fn shows_card(name: &str) -> bool {
    CARD_TOOLS.contains(&name)
}

/// What a card is about, which picks its icon and layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    /// A file the agent handed to the person.
    File,
    /// A message the agent sent while it works.
    Message,
    /// A desktop notification the agent sent.
    Notification,
    /// A saved artifact, such as a page, a diagram or a document.
    Artifact,
    /// A picture: a screenshot, a chart, a generated image.
    Image,
    /// Review findings, each pointing at a file and line.
    Findings,
    /// A dev server or a page the browser has open.
    Preview,
    /// A scheduled task, a wakeup or a trigger.
    Schedule,
    /// A heading that starts a new part of the conversation.
    Chapter,
    /// Text kept as a draft for the composer.
    Draft,
    /// A task the agent suggests starting in its own chat.
    Task,
    /// A plugin, MCP server or skill to add.
    Plugin,
    /// A research or workflow run handed to other chats.
    Research,
    /// A change to this chat's model, effort or mode.
    Session,
    /// The result of a watched command.
    Monitor,
    /// Anything else that lists rows.
    List,
}

/// One line of a card: a label, an optional detail and an optional place it opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRow {
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// A file the row opens, absolute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The line in `path` the row points at, 1-based.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// A web address the row opens, when it has no `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// How serious the row is: "high", "medium", "low", or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub level: String,
}

/// What a button on a card does when the person clicks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum CardAction {
    /// Opens a file in the canvas, at a line when given.
    OpenPath {
        label: String,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
    },
    /// Shows a file in the system's file manager.
    Reveal { label: String, path: String },
    /// Asks where to save a copy of a file.
    SaveAs { label: String, path: String },
    /// Opens a web address in the person's browser.
    OpenUrl { label: String, url: String },
    /// Shows a web address in the canvas's Browser tab, the chat's own browser, live; a page
    /// already there is shown as it is.
    OpenBrowser { label: String, url: String },
    /// Starts a new chat in this chat's project with `prompt`.
    StartChat { label: String, prompt: String },
    /// Opens a chat.
    OpenChat { label: String, chat_id: String },
    /// Puts `text` in this chat's composer.
    UseDraft { label: String, text: String },
    /// Copies `text` to the clipboard.
    Copy { label: String, text: String },
    /// Runs one of Patchwork's agent tools for this chat, with `args` as JSON text.
    RunTool {
        label: String,
        tool: String,
        args: String,
    },
}

impl CardAction {
    /// The button's text.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::OpenPath { label, .. }
            | Self::Reveal { label, .. }
            | Self::SaveAs { label, .. }
            | Self::OpenUrl { label, .. }
            | Self::OpenBrowser { label, .. }
            | Self::StartChat { label, .. }
            | Self::OpenChat { label, .. }
            | Self::UseDraft { label, .. }
            | Self::Copy { label, .. }
            | Self::RunTool { label, .. } => label,
        }
    }
}

/// A card a tool shows under its call in the transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCard {
    pub card: CardKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// A picture to show, as an absolute path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<CardRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<CardAction>,
    /// What only the agent reads, such as ids to pass to later calls.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub data: serde_json::Value,
}

impl ToolCard {
    /// A card of `kind` titled `title`, with nothing else on it yet.
    #[must_use]
    pub fn new(kind: CardKind, title: impl Into<String>) -> Self {
        Self {
            card: kind,
            title: title.into(),
            body: String::new(),
            image: None,
            rows: Vec::new(),
            actions: Vec::new(),
            data: serde_json::Value::Null,
        }
    }

    /// This card with `body` under its title.
    #[must_use]
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    /// This card showing the picture at `path`.
    #[must_use]
    pub fn image(mut self, path: impl Into<String>) -> Self {
        self.image = Some(path.into());
        self
    }

    /// This card with `row` added.
    #[must_use]
    pub fn row(mut self, row: CardRow) -> Self {
        self.rows.push(row);
        self
    }

    /// This card with the button `action` added.
    #[must_use]
    pub fn action(mut self, action: CardAction) -> Self {
        self.actions.push(action);
        self
    }

    /// This card carrying `data` for the agent.
    #[must_use]
    pub fn data(mut self, data: serde_json::Value) -> Self {
        self.data = data;
        self
    }

    /// The card as the JSON a tool returns.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The card in a tool's output, or None when the output is something else.
    #[must_use]
    pub fn parse(output: &str) -> Option<Self> {
        let output = output.trim_start();
        if !output.starts_with('{') || !output.contains(CARD_KEY) {
            return None;
        }
        serde_json::from_str(output).ok()
    }
}
