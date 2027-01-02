//! The plugin and workspace tools: finding and adding MCP servers, readying the workspace's
//! dependencies, and handing a question to a research chat.

// Rust guideline compliant 2026-10-09

use std::path::Path;

use patchwork_domain::chats::{CardAction, CardKind, CardRow, ToolCard};
use serde_json::{Value, json};

use super::session::{chat_row, start_chat};
use super::{Cx, required, row, spec, text};
use crate::core::Error;
use crate::core::mcp::client::{self as config, McpServer};

const LIST: &str = "list_available_plugins_to_install";
const INSTALL: &str = "request_plugin_install";
const SUGGEST: &str = "suggest_plugin_install";
const DEPENDENCIES: &str = "load_workspace_dependencies";
const RESEARCH: &str = "deep_research";

/// A catalog entry: name, what it does, command, arguments and the environment it needs.
type Plugin = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

/// MCP servers anyone can add: name, what it does, command and arguments, and the
/// environment variables it needs.
const CATALOG: [Plugin; 10] = [
    (
        "github",
        "Issues, pull requests and code on GitHub",
        "npx",
        &["-y", "@modelcontextprotocol/server-github"],
        &["GITHUB_PERSONAL_ACCESS_TOKEN"],
    ),
    (
        "playwright",
        "A browser it drives to test web pages",
        "npx",
        &["-y", "@playwright/mcp@latest"],
        &[],
    ),
    (
        "fetch",
        "Reads web pages as text",
        "uvx",
        &["mcp-server-fetch"],
        &[],
    ),
    (
        "filesystem",
        "Reads and writes files in chosen folders",
        "npx",
        &["-y", "@modelcontextprotocol/server-filesystem", "~"],
        &[],
    ),
    (
        "memory",
        "A knowledge graph kept between chats",
        "npx",
        &["-y", "@modelcontextprotocol/server-memory"],
        &[],
    ),
    (
        "sequential-thinking",
        "Step by step reasoning it can revise",
        "npx",
        &["-y", "@modelcontextprotocol/server-sequential-thinking"],
        &[],
    ),
    (
        "context7",
        "Current library documentation",
        "npx",
        &["-y", "@upstash/context7-mcp"],
        &[],
    ),
    (
        "sqlite",
        "Queries a SQLite database",
        "uvx",
        &["mcp-server-sqlite", "--db-path", "./data.db"],
        &[],
    ),
    (
        "postgres",
        "Queries a PostgreSQL database",
        "npx",
        &[
            "-y",
            "@modelcontextprotocol/server-postgres",
            "postgresql://localhost/postgres",
        ],
        &[],
    ),
    (
        "time",
        "Time zones and conversions",
        "uvx",
        &["mcp-server-time"],
        &[],
    ),
];

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            LIST,
            "List MCP servers that can be added to Patchwork, and which are added already.",
            json!({"query": {"type": "string"}}),
            &[],
        ),
        spec(
            INSTALL,
            "Add an MCP server, after the person agrees: one from list_available_plugins_to_install by name, or any by command or url.",
            json!({
                "name": {"type": "string"},
                "command": {"type": "string"},
                "args": {"type": "array", "items": {"type": "string"}},
                "cwd": {"type": "string"},
                "url": {"type": "string"},
                "env": {"type": "object", "additionalProperties": {"type": "string"}},
                "headers": {"type": "object", "additionalProperties": {"type": "string"}},
                "timeout_secs": {"type": "integer", "minimum": 1, "maximum": 3600},
            }),
            &["name"],
        ),
        spec(
            SUGGEST,
            "Suggest an MCP server to the person with a button that adds it, without adding it yet.",
            json!({"name": {"type": "string"}, "reason": {"type": "string"}}),
            &["name"],
        ),
        spec(
            DEPENDENCIES,
            "List the workspace's dependencies from its package files, and install them when asked.",
            json!({"install": {"type": "boolean"}, "cwd": {"type": "string"}}),
            &[],
        ),
        spec(
            RESEARCH,
            "Hand a question to a research chat that searches widely, compares sources and writes a cited report.",
            json!({"question": {"type": "string"}, "depth": {"type": "string", "enum": ["quick", "thorough"]}}),
            &["question"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        LIST => Ok(list(args)),
        INSTALL => install(cx, args),
        SUGGEST => suggest(args),
        DEPENDENCIES => dependencies(cx, args),
        RESEARCH => research(cx, args),
        _ => return None,
    })
}

fn list(args: &Value) -> String {
    let query = text(args, "query").to_lowercase();
    let added: Vec<String> = config::list().into_iter().map(|s| s.name).collect();
    let mut card = ToolCard::new(CardKind::Plugin, "MCP servers to add");
    for (name, about, ..) in CATALOG.iter().filter(|(n, a, ..)| {
        query.is_empty() || n.contains(&query) || a.to_lowercase().contains(&query)
    }) {
        let state = if added.iter().any(|a| a == name) {
            "added"
        } else {
            "not added"
        };
        card = card.row(row(*name, format!("{about}, {state}")));
    }
    card.data(json!({"added": added})).to_json()
}

/// The server `args` describes: the catalog's one by name, or the command or url given.
fn server_of(args: &Value) -> Result<(String, McpServer), Error> {
    let name = required(args, "name")?.to_string();
    let mut server = McpServer::default();
    if let Some((_, _, command, list, _)) = CATALOG.iter().find(|(n, ..)| *n == name) {
        server.command = Some((*command).to_string());
        server.args = list
            .iter()
            .map(|a| a.replace('~', &super::home().to_string_lossy()))
            .collect();
    }
    if !text(args, "command").is_empty() {
        server.command = Some(text(args, "command").to_string());
        server.args = args["args"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
    }
    if !text(args, "cwd").is_empty() {
        server.cwd = Some(text(args, "cwd").to_string());
    }
    if !text(args, "url").is_empty() {
        server.url = Some(text(args, "url").to_string());
        server.command = None;
    }
    if let Some(env) = args["env"].as_object() {
        server.env = env
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect();
    }
    if let Some(headers) = args["headers"].as_object() {
        server.headers = headers
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect();
    }
    if let Some(secs) = args["timeout_secs"]
        .as_u64()
        .or_else(|| args["timeoutSecs"].as_u64())
    {
        server.timeout_secs = Some(secs);
    }
    if server.command.is_none() && server.url.is_none() {
        return Err(format!("{name} is not in the catalog; give command or url").into());
    }
    Ok((name, server))
}

fn install(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (name, server) = server_of(args)?;
    if config::list().iter().any(|s| s.name == name) {
        return Ok(format!("{name} is added already."));
    }
    let what = server.url.clone().unwrap_or_else(|| {
        format!(
            "{} {}",
            server.command.clone().unwrap_or_default(),
            server.args.join(" ")
        )
    });
    cx.confirm(&format!("Add the MCP server {name}?"), &what)?;
    let missing: Vec<&str> = CATALOG
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(.., env)| {
            env.iter()
                .copied()
                .filter(|k| !server.env.contains_key(*k))
                .collect()
        })
        .unwrap_or_default();
    config::save(&name, None, server)?;
    let mut card = ToolCard::new(CardKind::Plugin, format!("Added {name}")).body(what);
    if !missing.is_empty() {
        card = card.row(CardRow {
            level: "warning".into(),
            ..row(format!("Set {}", missing.join(", ")), "in Settings, MCP")
        });
    }
    Ok(card.data(json!({"name": name, "next": "New chats get its tools; this chat gets them on its next turn"})).to_json())
}

fn suggest(args: &Value) -> Result<String, Error> {
    let (name, server) = server_of(args)?;
    let about = CATALOG
        .iter()
        .find(|(n, ..)| *n == name)
        .map_or("", |(_, a, ..)| *a);
    let reason = match text(args, "reason") {
        "" => about,
        r => r,
    };
    let mut tool_args = json!({"name": name});
    if CATALOG.iter().all(|(n, ..)| *n != name) {
        tool_args = json!({"name": name, "command": server.command, "args": server.args, "url": server.url});
    }
    Ok(ToolCard::new(CardKind::Plugin, name.clone())
        .body(reason)
        .action(CardAction::RunTool {
            label: "Add".into(),
            tool: INSTALL.into(),
            args: tool_args.to_string(),
        })
        .to_json())
}

/// The workspace's package files, what each lists, and the command that installs them.
fn package_files(dir: &Path) -> Vec<(String, Vec<String>, Option<&'static str>)> {
    let mut found = Vec::new();
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    if let Some(text) = read("package.json")
        && let Ok(doc) = serde_json::from_str::<Value>(&text)
    {
        let deps: Vec<String> = ["dependencies", "devDependencies"]
            .iter()
            .flat_map(|k| {
                doc[k]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(n, v)| format!("{n} {}", v.as_str().unwrap_or_default()))
            })
            .collect();
        let install = if dir.join("pnpm-lock.yaml").exists() {
            "pnpm install"
        } else if dir.join("yarn.lock").exists() {
            "yarn install"
        } else if dir.join("bun.lock").exists() || dir.join("bun.lockb").exists() {
            "bun install"
        } else {
            "npm install"
        };
        found.push(("package.json".into(), deps, Some(install)));
    }
    if let Some(text) = read("Cargo.toml") {
        let deps = section_names(
            &text,
            &[
                "[dependencies]",
                "[dev-dependencies]",
                "[workspace.dependencies]",
            ],
        );
        found.push(("Cargo.toml".into(), deps, Some("cargo fetch")));
    }
    if let Some(text) = read("requirements.txt") {
        let deps = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect();
        found.push((
            "requirements.txt".into(),
            deps,
            Some("python3 -m pip install -r requirements.txt"),
        ));
    }
    if let Some(text) = read("pyproject.toml") {
        let mut deps = Vec::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let trimmed = line.trim();
            let Some((key, rest)) = trimmed.split_once('=') else {
                continue;
            };
            if key.trim() != "dependencies" {
                continue;
            }
            let Some(start) = rest.find('[') else {
                break;
            };
            let mut body = rest[start + 1..].to_string();
            while !body.contains(']') {
                let Some(next) = lines.next() else {
                    break;
                };
                body.push(' ');
                body.push_str(next.trim());
            }
            let body = body.split(']').next().unwrap_or_default();
            deps.extend(
                body.split(',')
                    .map(|item| item.trim().trim_matches(['"', '\'']).to_string())
                    .filter(|item| !item.is_empty()),
            );
            break;
        }
        let install = if dir.join("uv.lock").exists() {
            "uv sync"
        } else {
            "python3 -m pip install -e ."
        };
        found.push(("pyproject.toml".into(), deps, Some(install)));
    }
    if let Some(text) = read("go.mod") {
        let deps = text
            .lines()
            .map(str::trim)
            .filter(|l| l.contains(" v") && !l.starts_with("module") && !l.starts_with("go "))
            .map(|l| l.trim_start_matches("require ").to_string())
            .collect();
        found.push(("go.mod".into(), deps, Some("go mod download")));
    }
    found
}

/// The keys under the TOML tables `headers`.
fn section_names(toml: &str, headers: &[&str]) -> Vec<String> {
    let mut names = Vec::new();
    let mut inside = false;
    for line in toml.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = headers.contains(&line);
        } else if inside && let Some((name, _)) = line.split_once('=') {
            names.push(name.trim().to_string());
        }
    }
    names
}

fn dependencies(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let dir = match text(args, "cwd") {
        "" => cx.workdir(),
        d => cx.resolve(d),
    };
    let files = package_files(&dir);
    if files.is_empty() {
        return Ok(format!("{} has no package files.", dir.display()));
    }
    let mut card = ToolCard::new(CardKind::List, "Workspace dependencies");
    let mut said = Vec::new();
    for (file, deps, _) in &files {
        card = card.row(CardRow {
            path: Some(dir.join(file).to_string_lossy().into_owned()),
            ..row(
                file.clone(),
                super::count(deps.len(), "dependency", "dependencies"),
            )
        });
        said.push(format!(
            "{file}:\n{}",
            deps.iter()
                .take(200)
                .map(|d| format!("  {d}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    if args["install"].as_bool().unwrap_or(false) {
        let commands: Vec<&str> = files.iter().filter_map(|(.., c)| *c).collect();
        cx.authorize_commands(
            &commands,
            "Install the workspace's dependencies?",
            &commands.join("\n"),
        )?;
        for command in commands {
            // An install command such as `npm install` reads the same in every shell, so it
            // runs in the one agents' commands do; Windows has no `sh`.
            let out = crate::platform::shell_command(command)
                .ok_or_else(|| format!("No shell was found to run {command} in"))?
                .current_dir(&dir)
                .output()
                .map_err(|e| format!("Could not run {command}: {e}"))?;
            let tail: String = String::from_utf8_lossy(&out.stderr)
                .lines()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" ");
            card = card.row(CardRow {
                level: if out.status.success() {
                    String::new()
                } else {
                    "warning".into()
                },
                ..row(
                    command,
                    if out.status.success() {
                        "done".to_string()
                    } else {
                        format!("failed: {tail}")
                    },
                )
            });
        }
    } else {
        card = card.action(CardAction::RunTool {
            label: "Install".into(),
            tool: DEPENDENCIES.into(),
            args: json!({"install": true, "cwd": dir}).to_string(),
        });
    }
    Ok(card.data(json!({"listing": said.join("\n\n")})).to_json())
}

fn research(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let question = required(args, "question")?;
    let thorough = text(args, "depth") != "quick";
    let prompt = format!(
        "Research this and write a report: {question}\n\n\
         Search {} sources, read the most relevant ones in full and compare what they say. \
         Note where they disagree and how recent each is. \
         Write the report as a Markdown artifact with create_artifact: a summary first, then findings by theme, then the sources as links. \
         Cite each claim with its source.",
        if thorough { "at least 15" } else { "5 to 8" }
    );
    let id = start_chat(cx, prompt)?;
    Ok(ToolCard::new(CardKind::Research, question)
        .row(chat_row("Research chat"))
        .action(CardAction::OpenChat {
            label: "Open".into(),
            chat_id: id.clone(),
        })
        .data(json!({"chat_id": id}))
        .to_json())
}
