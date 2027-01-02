//! Explicit imports only. Never execute helpers or expand provider variables while parsing.
use std::collections::{BTreeMap, HashSet};
use serde::Deserialize;
use serde_json::Value;

use super::McpServer;
use crate::core::Error;

#[derive(Deserialize)]
#[serde(untagged)]
enum Command {
    Program(String),
    Argv(Vec<String>),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Transport {
    Stdio,
    Http,
    Sse,
    Local,
    Remote,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    #[serde(rename = "type")]
    transport: Option<Transport>,
    command: Option<Command>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default, alias = "environment")]
    env: BTreeMap<String, String>,
    cwd: Option<String>,
    #[serde(alias = "serverUrl", alias = "httpUrl")]
    url: Option<String>,
    #[serde(default, alias = "http_headers")]
    headers: BTreeMap<String, String>,
    #[serde(
        alias = "timeoutSecs",
        alias = "timeout_secs",
        alias = "tool_timeout_sec"
    )]
    timeout: Option<u64>,
    #[serde(alias = "oauthClientId", alias = "oauth_client_id")]
    oauth_client_id: Option<String>,
    #[serde(alias = "oauthClientSecret", alias = "oauth_client_secret")]
    oauth_client_secret: Option<String>,
    enabled: Option<bool>,
    disabled: Option<bool>,
    #[serde(default, rename = "disabledTools")]
    disabled_tools: Vec<String>,
}

impl Definition {
    fn into_server(self) -> Result<McpServer, Error> {
        if self.enabled.is_some() && self.disabled.is_some() {
            return Err("Choose either enabled or disabled".into());
        }
        let (command, args) = match self.command {
            Some(Command::Program(program)) => (Some(program), self.args),
            Some(Command::Argv(argv)) if self.args.is_empty() => {
                let mut words = argv.into_iter();
                (
                    Some(words.next().ok_or("Empty MCP command")?),
                    words.collect(),
                )
            }
            Some(Command::Argv(_)) => return Err("Command array already includes arguments".into()),
            None => (None, self.args),
        };
        if let Some(kind) = self.transport
            && matches!(kind, Transport::Local | Transport::Stdio) != command.is_some()
        {
            return Err("Transport does not match the MCP command or URL".into());
        }
        let timeout_secs = self.timeout.map(|value| {
            if value > 3600 {
                value.div_ceil(1000)
            } else {
                value
            }
        });
        let server = McpServer {
            command,
            args,
            env: self.env,
            cwd: self.cwd,
            url: self.url,
            headers: self.headers,
            timeout_secs,
            oauth_client_id: self
                .oauth_client_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            oauth_client_secret: self.oauth_client_secret.filter(|s| !s.is_empty()),
            disabled: self.disabled.unwrap_or(self.enabled == Some(false)),
            disabled_tools: self.disabled_tools,
            ..Default::default()
        };
        super::config::validate(&server)?;
        Ok(server)
    }
}

/// Parse a single definition, JSON/JSONC server map, or native TOML server tables.
/// Check every destination before starting any writes.
pub fn parse_servers(text: &str, name: &str) -> Result<Vec<(String, McpServer)>, Error> {
    let trimmed = text.trim_start();
    let document: Value =
        if trimmed.starts_with('{') || trimmed.starts_with("//") || trimmed.starts_with("/*") {
            let stripped = crate::core::mcp::bridge::providers::strip_jsonc(text);
            serde_json::from_str(&stripped).map_err(|error| {
                format!(
                    "Invalid JSON at line {}, column {}",
                    error.line(),
                    error.column()
                )
            })?
        } else {
            toml::from_str(text).map_err(|_error| "Invalid MCP TOML")?
        };
    let sources = document
        .get("mcpServers")
        .or_else(|| document.get("mcp_servers"))
        .or_else(|| document.get("mcp"))
        .unwrap_or(&document);
    let sources = sources
        .get("servers")
        .filter(|v| v.is_object() && !v["command"].is_string() && !v["url"].is_string())
        .unwrap_or(sources);
    let mut names = HashSet::new();
    let mut parse = |key: &str, value: &Value| -> Result<(String, McpServer), Error> {
        let key = key.trim();
        if key.is_empty()
            || key == crate::core::mcp::OWN_SERVER
            || !crate::core::system::files::paths::is_plain_file_name(key)
        {
            return Err("Give each imported MCP server a valid name".into());
        }
        if !names.insert(key.to_owned())
            || super::dir()
                .join(format!("{key}.json"))
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            return Err(format!("An MCP server already uses the name {key}").into());
        }
        let definition:Definition=serde_json::from_value(value.clone()).map_err(|_error|format!("{key} has invalid or unsupported settings. Import the command, arguments and environment or the URL and headers."))?;
        Ok((key.to_string(), definition.into_server()?))
    };
    if sources["command"].is_string()
        || sources["command"].is_array()
        || ["url", "httpUrl", "serverUrl"]
            .iter()
            .any(|k| sources[*k].is_string())
    {
        return Ok(vec![parse(name, sources)?]);
    }
    let map = sources
        .as_object()
        .filter(|m| !m.is_empty())
        .ok_or("No MCP servers found")?;
    map.iter().map(|(key, value)| parse(key, value)).collect()
}
