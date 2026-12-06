//! The MCP servers Claude Code's plugins bring, read from each enabled plugin's own files.
//!
//! An installed plugin is listed in `plugins/installed_plugins.json` in Claude Code's folder, and
//! is on when the user's `settings.json` has it under `enabledPlugins`. Its manifest,
//! `.claude-plugin/plugin.json`, names its servers in `mcpServers`: inline, or as a file or files
//! in the plugin, else they are in the plugin's `.mcp.json`. Claude Code knows each server as
//! `plugin:<plugin>:<server>`, and fills in `${CLAUDE_PLUGIN_ROOT}` and other variables.

// Rust guideline compliant 2026-11-29

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Each enabled plugin's servers: the file they are in, and the servers under Claude Code's
/// names for them, with their variables filled in.
pub(super) fn claude_plugin_servers(
    home: &Path,
    user_settings: &Value,
    var: &dyn Fn(&str) -> Option<String>,
) -> Vec<(PathBuf, Value)> {
    let installed: Value = std::fs::read_to_string(home.join("plugins/installed_plugins.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let mut out = Vec::new();
    for (id, installs) in installed["plugins"].as_object().into_iter().flatten() {
        if user_settings["enabledPlugins"][id] != true {
            continue;
        }
        let plugin = id.split('@').next().unwrap_or(id);
        let Some(root) = installs
            .as_array()
            .into_iter()
            .flatten()
            .find(|i| i["scope"] == "user")
            .and_then(|i| i["installPath"].as_str())
            .map(PathBuf::from)
        else {
            continue;
        };
        for (file, servers) in declared(&root) {
            let named: Map<String, Value> = servers
                .into_iter()
                .map(|(name, server)| {
                    let server = expand(server, &root, var);
                    (format!("plugin:{plugin}:{name}"), server)
                })
                .collect();
            if !named.is_empty() {
                out.push((file, Value::Object(named)));
            }
        }
    }
    out
}

/// The servers a plugin declares, by the file each set is in: its manifest's `mcpServers`, else
/// its `.mcp.json`.
fn declared(root: &Path) -> Vec<(PathBuf, Map<String, Value>)> {
    let manifest_file = root.join(".claude-plugin/plugin.json");
    let manifest = read(&manifest_file);
    let file = |rel: &str| {
        let path = root.join(rel.trim_start_matches("./"));
        servers_in(&read(&path)).map(|servers| (path, servers))
    };
    match &manifest["mcpServers"] {
        Value::String(rel) => file(rel).into_iter().collect(),
        Value::Array(rels) => rels
            .iter()
            .filter_map(Value::as_str)
            .filter_map(file)
            .collect(),
        Value::Object(_) => servers_in(&manifest)
            .map(|servers| (manifest_file, servers))
            .into_iter()
            .collect(),
        _ => file(".mcp.json").into_iter().collect(),
    }
}

/// The servers in a file of them: under `mcpServers`, or the file's own top level.
fn servers_in(json: &Value) -> Option<Map<String, Value>> {
    match &json["mcpServers"] {
        Value::Object(servers) => Some(servers.clone()),
        _ => json
            .as_object()
            .filter(|o| !o.contains_key("mcpServers") && !o.contains_key("name"))
            .cloned(),
    }
}

fn read(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

/// `value` with `${CLAUDE_PLUGIN_ROOT}`, `${VAR}` and `${VAR:-default}` filled in, in every
/// string it holds.
fn expand(value: Value, root: &Path, var: &dyn Fn(&str) -> Option<String>) -> Value {
    match value {
        Value::String(text) => Value::String(expand_text(&text, root, var)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| expand(v, root, var)).collect())
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k, expand(v, root, var)))
                .collect(),
        ),
        other => other,
    }
}

fn expand_text(text: &str, root: &Path, var: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after[..end];
        let (name, default) = inner
            .split_once(":-")
            .map_or((inner, None), |(n, d)| (n, Some(d)));
        let value = if name == "CLAUDE_PLUGIN_ROOT" {
            Some(root.display().to_string())
        } else {
            var(name)
        };
        out.push_str(&value.or(default.map(String::from)).unwrap_or_default());
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}
