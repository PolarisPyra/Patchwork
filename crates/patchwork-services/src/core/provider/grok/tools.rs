//! Reading Grok's ACP tool calls: names, kinds, arguments, diffs, output, and permission targets.

use serde_json::Value;

use crate::core::chats::{EditLines, SubAgent};
use crate::core::permissions::{PermissionKind, Target};
use crate::core::provider::{changed_lines, one_line, relative, summarize};

/// The raw argument object of a Grok tool call: `rawInput` in its updates and permission
/// requests.
#[must_use]
fn raw_args(tool: &Value) -> &Value {
    if tool["rawInput"].is_object() {
        &tool["rawInput"]
    } else {
        &tool["args"]
    }
}

/// Whether `tool` is Grok 2.x's `use_tool` wrapper around a deferred or MCP tool call.
fn is_use_tool(tool: &Value) -> bool {
    meta_tool(tool)["name"].as_str() == Some("use_tool")
        || tool["name"].as_str() == Some("use_tool")
        || raw_args(tool)["variant"].as_str() == Some("MCPTool")
}

/// The argument object of a Grok tool call: `rawInput.tool_input` for `use_tool` wrappers,
/// otherwise `rawInput` (or `args`).
#[must_use]
pub(super) fn tool_args(tool: &Value) -> &Value {
    let raw = raw_args(tool);
    if is_use_tool(tool) && raw["tool_input"].is_object() {
        &raw["tool_input"]
    } else {
        raw
    }
}

/// The first non-empty string field matching one of `keys`.
#[must_use]
pub(super) fn arg_str<'a>(args: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| args[*key].as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Grok's own metadata about the tool, `_meta["x.ai/tool"]`.
fn meta_tool(tool: &Value) -> &Value {
    &tool["_meta"]["x.ai/tool"]
}

/// The tool's own name, such as `run_terminal_command`, `write`, `spawn_subagent` or an MCP
/// tool's name (unwrapping Grok 2.x's `use_tool` wrapper when present).
#[must_use]
pub(super) fn tool_name(tool: &Value) -> &str {
    if is_use_tool(tool) {
        if let Some(name) = raw_args(tool)["tool_name"]
            .as_str()
            .filter(|name| !name.is_empty())
        {
            return name;
        }
        if let Some(title) = tool["title"]
            .as_str()
            .filter(|title| !title.is_empty() && *title != "use_tool")
        {
            return title;
        }
    }
    meta_tool(tool)["name"]
        .as_str()
        .or_else(|| tool["name"].as_str())
        .filter(|name| !name.is_empty())
        .or_else(|| tool["title"].as_str().filter(|title| !title.is_empty()))
        .or_else(|| tool["kind"].as_str().filter(|kind| !kind.is_empty()))
        .unwrap_or("tool")
}

/// The tool kind, as Grok classifies it: `execute`, `edit`, `read`, `search`, `fetch`, `task`,
/// `ask_user`, or a tool's own kind like `write`.
#[must_use]
pub(super) fn tool_kind(tool: &Value) -> &str {
    tool["kind"]
        .as_str()
        .filter(|kind| !kind.is_empty())
        .or_else(|| meta_tool(tool)["kind"].as_str())
        .unwrap_or("")
}

/// The name of the input variant Grok filled in its later updates, such as `Bash` or `Write`.
fn variant(tool: &Value) -> &str {
    tool["rawInput"]["variant"].as_str().unwrap_or("")
}

pub(super) fn is_command(tool: &Value) -> bool {
    matches!(tool_kind(tool), "execute") || variant(tool) == "Bash"
}

pub(super) fn is_edit(tool: &Value) -> bool {
    matches!(tool_kind(tool), "edit" | "write" | "delete" | "move")
        || matches!(
            variant(tool),
            "Write" | "SearchReplace" | "Delete" | "Edit" | "ApplyPatch" | "HashlineEdit"
        )
}

pub(super) fn is_read(tool: &Value) -> bool {
    matches!(tool_kind(tool), "read" | "list_dir" | "search") || variant(tool) == "ReadFile"
}

pub(super) fn is_fetch(tool: &Value) -> bool {
    matches!(tool_kind(tool), "web_search" | "web_fetch" | "fetch") || variant(tool) == "WebFetch"
}

pub(super) fn is_subagent(tool: &Value) -> bool {
    matches!(tool_kind(tool), "task") || matches!(tool_name(tool), "spawn_subagent" | "task")
}

/// The shell command a command call runs.
#[must_use]
pub(super) fn tool_command(tool: &Value) -> Option<&str> {
    let args = tool_args(tool);
    arg_str(args, &["command", "CommandLine", "command_line", "cmd"])
}

/// The paths a call touches, from its locations, diff content, and arguments.
#[must_use]
pub(super) fn tool_paths(tool: &Value) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let add = |paths: &mut Vec<String>, path: &str| {
        let path = path.trim();
        if !path.is_empty() && !paths.iter().any(|existing| existing == path) {
            paths.push(path.to_string());
        }
    };
    for location in tool["locations"].as_array().into_iter().flatten() {
        if let Some(path) = location["path"].as_str() {
            add(&mut paths, path);
        }
    }
    for entry in tool["content"].as_array().into_iter().flatten() {
        if let Some(path) = entry["path"].as_str() {
            add(&mut paths, path);
        }
    }
    let args = tool_args(tool);
    if let Some(path) = arg_str(
        args,
        &[
            "file_path",
            "path",
            "target_file",
            "TargetFile",
            "filePath",
            "AbsolutePath",
            "absolute_path",
            "directory",
        ],
    ) {
        add(&mut paths, path);
    }
    if paths.is_empty()
        && let Some(path) = arg_str(&meta_tool(tool)["input"], &["path", "file_path"])
    {
        add(&mut paths, path);
    }
    paths
}

/// A concise one-line summary for a tool call, as Patchwork's transcript shows it.
#[must_use]
pub(super) fn tool_summary(tool: &Value, root: &str) -> String {
    let args = tool_args(tool);
    if is_subagent(tool)
        && let Some(description) = arg_str(args, &["description", "prompt"])
    {
        return one_line(description);
    }
    if is_edit(tool) {
        let paths = tool_paths(tool);
        if !paths.is_empty() {
            return paths
                .iter()
                .map(|path| relative(root, path))
                .collect::<Vec<_>>()
                .join(", ");
        }
    }
    if is_command(tool)
        && let Some(command) = tool_command(tool)
    {
        return one_line(command);
    }
    let paths = tool_paths(tool);
    if let Some(first) = paths.first() {
        return relative(root, first);
    }
    if let Some(description) = arg_str(args, &["description"]) {
        return one_line(description);
    }
    if let Some(pattern) = arg_str(args, &["pattern", "query", "url", "Path", "TargetFile"]) {
        return one_line(pattern);
    }
    if is_use_tool(tool) {
        if let Some(inner) = arg_str(args, &["name", "tool_name", "ToolName"]) {
            return one_line(inner);
        }
        let summarized = summarize(args, root);
        if !summarized.is_empty() {
            return summarized;
        }
        let name = tool_name(tool);
        return tool["title"]
            .as_str()
            .filter(|title| !title.is_empty() && *title != "use_tool" && *title != name)
            .map(one_line)
            .unwrap_or_default();
    }
    tool["title"]
        .as_str()
        .filter(|title| !title.is_empty())
        .map_or_else(|| summarize(args, root), one_line)
}

/// The subagent a `spawn_subagent` call starts.
#[must_use]
pub(super) fn subagent_descriptor(tool: &Value) -> SubAgent {
    let args = tool_args(tool);
    let description = arg_str(args, &["description", "prompt"]).map_or_else(
        || {
            tool["title"]
                .as_str()
                .map_or_else(|| "Subagent".into(), one_line)
        },
        one_line,
    );
    SubAgent {
        kind: arg_str(args, &["subagent_type", "agent_type", "type"])
            .unwrap_or("general-purpose")
            .to_string(),
        description,
        model: arg_str(args, &["model"]).map(String::from),
        prompt: args["prompt"].as_str().map(String::from),
    }
}

/// Whether a tool call's content holds a diff, and the lines it adds and removes.
#[must_use]
pub(super) fn diff_lines(tool: &Value) -> Option<EditLines> {
    let diffs: Vec<EditLines> = tool["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["type"] == "diff")
        .filter_map(|entry| {
            let new = entry["newText"].as_str()?;
            Some(changed_lines(
                entry["oldText"].as_str().unwrap_or_default(),
                new,
            ))
        })
        .collect();
    if diffs.is_empty() {
        return None;
    }
    Some(diffs.into_iter().fold(
        EditLines {
            added: 0,
            removed: 0,
        },
        |sum, lines| EditLines {
            added: sum.added.saturating_add(lines.added),
            removed: sum.removed.saturating_add(lines.removed),
        },
    ))
}

/// The text output of a completed tool call.
#[must_use]
pub(super) fn tool_output(update: &Value) -> String {
    let blocks: Vec<&str> = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["type"] != "diff")
        .filter_map(|entry| {
            entry["content"]["text"]
                .as_str()
                .or_else(|| entry["text"].as_str())
        })
        .collect();
    if !blocks.is_empty() {
        return blocks.join("\n");
    }
    let raw = &update["rawOutput"];
    raw["output_for_prompt"]
        .as_str()
        .or_else(|| raw["output"].as_str())
        .or_else(|| raw["output"]["OkayOutput"].as_str())
        .or_else(|| raw["output"]["ErrOutput"].as_str())
        .or_else(|| raw["output"]["ErrorOutput"].as_str())
        .or_else(|| raw["Content"]["content"].as_str())
        .or_else(|| raw["EditsApplied"]["tool_output_for_prompt"].as_str())
        .or_else(|| raw["FileContent"]["content"].as_str())
        .or_else(|| raw["message"].as_str())
        .or_else(|| raw["error"].as_str())
        .or_else(|| raw.as_str())
        .unwrap_or_default()
        .to_string()
}

/// Whether a finished call failed: an explicit failure, a failed status, or a non-zero exit.
#[must_use]
pub(super) fn failed(update: &Value) -> bool {
    if update["status"].as_str() == Some("failed") {
        return true;
    }
    let raw = &update["rawOutput"];
    if raw["exit_code"].as_i64().is_some_and(|code| code != 0)
        || raw["exitCode"].as_i64().is_some_and(|code| code != 0)
    {
        return true;
    }
    if raw["timed_out"].as_bool() == Some(true)
        || raw["signal"].as_str().is_some_and(|s| !s.is_empty())
    {
        return true;
    }
    if raw["output"]["ErrOutput"]
        .as_str()
        .is_some_and(|error| !error.is_empty())
        || raw["output"]["ErrorOutput"]
            .as_str()
            .is_some_and(|error| !error.is_empty())
    {
        return true;
    }
    raw["error"].as_str().is_some_and(|error| !error.is_empty())
}

/// Whether a finished call changed files, so its paths are touched.
#[must_use]
pub(super) fn touches_files(tool: &Value) -> bool {
    is_edit(tool)
        || matches!(
            tool["rawOutput"]["type"].as_str(),
            Some("SearchReplace" | "Write" | "Delete" | "ApplyPatch" | "HashlineEdit")
        )
}

/// How a permission request for `tool` reads in Patchwork: a title, a detail line, and the
/// permission rule target it stands for, when a rule can answer it.
#[must_use]
pub(super) fn permission_call(tool: &Value, root: &str) -> (String, String, Option<Target>) {
    let args = tool_args(tool);
    let name = tool_name(tool);

    if is_command(tool) {
        let command = tool_command(tool)
            .or_else(|| tool["title"].as_str())
            .unwrap_or_default();
        let target = (!command.is_empty())
            .then(|| Target::new(PermissionKind::Command, [command.to_string()]));
        return ("Run command".into(), command.into(), target);
    }

    if is_edit(tool) {
        let paths = tool_paths(tool);
        let detail = if paths.is_empty() {
            tool["title"]
                .as_str()
                .unwrap_or("Edit workspace files")
                .to_string()
        } else {
            paths
                .iter()
                .map(|path| relative(root, path))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let detail = match diff_lines(tool) {
            Some(lines) => format!("{detail} (+{} −{})", lines.added, lines.removed),
            None => detail,
        };
        let target = (!paths.is_empty()).then(|| Target::new(PermissionKind::Edit, paths));
        return ("Edit files".into(), detail, target);
    }

    if is_subagent(tool) {
        let description = arg_str(args, &["description", "prompt"])
            .map_or_else(|| tool_summary(tool, root), one_line);
        return ("Run subagent".into(), description, None);
    }

    if is_read(tool) {
        let paths = tool_paths(tool);
        if let Some(first) = paths.first() {
            let folder = std::path::Path::new(first).parent().map_or_else(
                || first.clone(),
                |parent| parent.to_string_lossy().into_owned(),
            );
            return (
                "Read outside the project".into(),
                relative(root, first),
                Some(Target::new(PermissionKind::Folder, [folder])),
            );
        }
    }

    if is_fetch(tool)
        && let Some(url) = arg_str(args, &["url", "Url", "query", "pattern"])
    {
        return (
            if tool_kind(tool) == "web_search" {
                "Search the web".into()
            } else {
                "Fetch a web page".into()
            },
            url.into(),
            Some(Target::new(PermissionKind::Web, [url.to_string()])),
        );
    }

    if let Some((server, tool_name)) = mcp_tool(tool, name) {
        return (
            format!("Use {tool_name} from {server}"),
            one_line(&args.to_string()),
            Some(Target::new(
                PermissionKind::Mcp,
                [format!("{server}/{tool_name}")],
            )),
        );
    }

    let title = if name.is_empty() || name == "tool" {
        "Allow action".into()
    } else {
        format!("Run {name}")
    };
    (title, tool_summary(tool, root), None)
}

/// The MCP server and tool a call names, when it calls one.
fn mcp_tool(tool: &Value, name: &str) -> Option<(String, String)> {
    if let Some((server, tool_name)) =
        crate::core::mcp::naming::parse_cli_tool(name, tool_args(tool))
    {
        return Some((server.to_string(), tool_name.to_string()));
    }
    let meta = &tool["_meta"];
    if meta["is_mcp_tool_call"] == true || meta_tool(tool)["namespace"] == "mcp" {
        let server = ["serverName", "mcpServer", "server"]
            .iter()
            .find_map(|key| meta[*key].as_str())
            .or_else(|| meta_tool(tool)["server"].as_str())
            .filter(|server| !server.is_empty());
        if let Some(server) = server {
            let stripped = name
                .strip_prefix(&format!("mcp__{server}__"))
                .or_else(|| name.strip_prefix(&format!("mcp_{server}_")))
                .unwrap_or(name);
            if !stripped.is_empty() {
                return Some((server.to_string(), stripped.to_string()));
            }
        }
    }
    if is_use_tool(tool) {
        if let (Some(server), Some(tool_name)) = (
            tool["rawOutput"]["server_name"]
                .as_str()
                .filter(|server| !server.is_empty()),
            tool["rawOutput"]["tool_name"]
                .as_str()
                .filter(|tool| !tool.is_empty()),
        ) {
            return Some((server.to_string(), tool_name.to_string()));
        }
        if let Some((server, tool_name)) = name.split_once("__")
            && !server.is_empty()
            && !tool_name.is_empty()
        {
            return Some((server.to_string(), tool_name.to_string()));
        }
    }
    crate::core::mcp::naming::parse_cli_name(name)
        .map(|(server, tool)| (server.into(), tool.into()))
}
