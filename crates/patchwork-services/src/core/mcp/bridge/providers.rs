//! Strongly typed MCP capability matrix and config path resolution for every registered provider.
//!
//! Each provider declares what its native CLI supports: config file locations, project trust
//! rules, non-destructive CLI export (`add`/`remove`), CLI OAuth (`login`/`logout`), and how
//! Patchwork relays its own servers into local turns. Unsupported capabilities are represented
//! explicitly rather than emulated.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::core::provider::AgentKind;

/// How Patchwork attaches its own and shared MCP servers to a local session for this provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionRelayMode {
    /// Per-turn CLI flags (`--mcp-config` for Claude Code, `-c mcp_servers.*` for Codex).
    CliFlags,
    /// Agent Client Protocol `session/new` / `session/resume` `mcpServers` parameter.
    Acp,
    /// Merged `OPENCODE_CONFIG_CONTENT` JSON environment variable.
    ConfigEnv,
    /// Patchwork's built-in API harness calls MCP tools directly.
    Direct,
}

/// What MCP capabilities a registered provider natively supports.
#[expect(
    clippy::struct_excessive_bools,
    reason = "explicit per-provider MCP capability flags serialized for settings"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderMcpCapabilities {
    pub agent: AgentKind,
    /// Whether Patchwork discovers servers from the provider's native config files.
    pub native_config: bool,
    /// Whether the provider supports project-scoped MCP config files.
    pub project_scope: bool,
    /// Whether Patchwork can safely add and remove user-scoped entries via the CLI's own commands.
    pub cli_export: bool,
    /// Whether the provider supports an external header helper command (keeping header secrets out
    /// of CLI arguments and config files).
    pub export_headers: bool,
    /// Whether the provider's CLI supports starting an OAuth sign-in for a remote MCP server.
    pub cli_sign_in: bool,
    /// Whether the provider's CLI supports signing out / removing stored MCP OAuth credentials.
    pub cli_sign_out: bool,
    /// Whether the provider's native remote transport supports legacy HTTP+SSE (2024-11-05).
    pub legacy_sse: bool,
    /// How Patchwork relays its own MCP servers into local sessions for this provider.
    pub session_relay: SessionRelayMode,
    /// Explicit note for notable upstream limitations, if any.
    pub limitation: Option<&'static str>,
}

/// All CLI providers that may have native MCP configurations, in display order.
pub const CLI_PROVIDERS: [AgentKind; 8] = [
    AgentKind::Claude,
    AgentKind::Codex,
    AgentKind::Antigravity,
    AgentKind::Grok,
    AgentKind::OpenCode,
    AgentKind::Qwen,
    AgentKind::Kimi,
    AgentKind::Auggie,
];

/// Returns the explicit MCP capability descriptor for `agent`.
#[must_use]
pub const fn capabilities(agent: AgentKind) -> ProviderMcpCapabilities {
    match agent {
        AgentKind::Claude => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: true,
            cli_export: true,
            export_headers: true,
            cli_sign_in: true,
            cli_sign_out: true,
            legacy_sse: true,
            session_relay: SessionRelayMode::CliFlags,
            limitation: None,
        },
        AgentKind::Codex => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: true,
            cli_export: true,
            export_headers: false,
            cli_sign_in: true,
            cli_sign_out: true,
            legacy_sse: false,
            session_relay: SessionRelayMode::CliFlags,
            limitation: Some("Remote servers with custom headers are not exported to Codex"),
        },
        AgentKind::Antigravity => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: false,
            cli_export: true,
            export_headers: false,
            cli_sign_in: false,
            cli_sign_out: false,
            legacy_sse: false,
            session_relay: SessionRelayMode::Acp,
            limitation: Some(
                "Antigravity CLI has no standalone mcp login command; authenticate inside /mcp",
            ),
        },
        AgentKind::Grok => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: true,
            cli_export: true,
            export_headers: false,
            cli_sign_in: true,
            cli_sign_out: false,
            legacy_sse: true,
            session_relay: SessionRelayMode::Acp,
            limitation: Some("Grok CLI supports mcp login but has no mcp logout command"),
        },
        AgentKind::OpenCode => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: true,
            cli_export: false,
            export_headers: false,
            cli_sign_in: true,
            cli_sign_out: true,
            legacy_sse: true,
            session_relay: SessionRelayMode::ConfigEnv,
            limitation: Some(
                "OpenCode CLI has no mcp remove subcommand; Patchwork shares servers per session instead of modifying opencode.jsonc",
            ),
        },
        AgentKind::Qwen => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: true,
            cli_export: false,
            export_headers: false,
            cli_sign_in: false,
            cli_sign_out: false,
            legacy_sse: true,
            session_relay: SessionRelayMode::Acp,
            limitation: Some("Patchwork reads Qwen settings and relays servers into ACP sessions"),
        },
        AgentKind::Kimi => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: true,
            cli_export: false,
            export_headers: false,
            cli_sign_in: false,
            cli_sign_out: false,
            legacy_sse: true,
            session_relay: SessionRelayMode::Acp,
            limitation: Some(
                "Patchwork reads Kimi MCP config and relays servers into ACP sessions",
            ),
        },
        AgentKind::Auggie => ProviderMcpCapabilities {
            agent,
            native_config: true,
            project_scope: true,
            cli_export: false,
            export_headers: false,
            cli_sign_in: false,
            cli_sign_out: false,
            legacy_sse: true,
            session_relay: SessionRelayMode::Acp,
            limitation: Some(
                "Patchwork reads Auggie settings and relays servers into ACP sessions",
            ),
        },
        AgentKind::Api => ProviderMcpCapabilities {
            agent,
            native_config: false,
            project_scope: false,
            cli_export: false,
            export_headers: false,
            cli_sign_in: false,
            cli_sign_out: false,
            legacy_sse: true,
            session_relay: SessionRelayMode::Direct,
            limitation: None,
        },
    }
}

/// Returns the capability matrix for every registered provider.
#[must_use]
pub fn all_capabilities() -> Vec<ProviderMcpCapabilities> {
    AgentKind::ALL.into_iter().map(capabilities).collect()
}

/// Stable short key used in ledgers, logs, and CLI error messages.
#[must_use]
pub const fn cli_key(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Claude => "claude",
        AgentKind::Codex => "codex",
        AgentKind::Antigravity => "agy",
        AgentKind::Grok => "grok",
        AgentKind::OpenCode => "opencode",
        AgentKind::Qwen => "qwen",
        AgentKind::Kimi => "kimi",
        AgentKind::Auggie => "auggie",
        AgentKind::Api => "api",
    }
}

/// Primary user-scoped native MCP configuration file path for `agent`.
#[must_use]
pub fn user_config_file(agent: AgentKind) -> Option<PathBuf> {
    match agent {
        AgentKind::Claude => Some(crate::core::provider::claude::settings_file()),
        AgentKind::Codex => Some(crate::core::provider::codex::config_file()),
        AgentKind::Antigravity => {
            crate::providers::antigravity::home().map(|h| h.join("config").join("mcp_config.json"))
        }
        AgentKind::Grok => crate::providers::grok::home().map(|h| h.join("config.toml")),
        AgentKind::OpenCode => opencode_user_config_file(),
        AgentKind::Qwen => {
            crate::platform::files::paths::home_dir().map(|h| h.join(".qwen").join("settings.json"))
        }
        AgentKind::Kimi => kimi_user_config_file(),
        AgentKind::Auggie => crate::platform::files::paths::home_dir()
            .map(|h| h.join(".augment").join("settings.json")),
        AgentKind::Api => None,
    }
}

fn opencode_config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("OPENCODE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return Some(dir);
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return Some(xdg.join("opencode"));
    }
    crate::platform::files::paths::home_dir().map(|h| h.join(".config").join("opencode"))
}

pub(super) fn opencode_user_config_file() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("OPENCODE_CONFIG")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return Some(explicit);
    }
    let dir = opencode_config_dir()?;
    let jsonc = dir.join("opencode.jsonc");
    let json = dir.join("opencode.json");
    if jsonc.is_file() {
        Some(jsonc)
    } else if json.is_file() {
        Some(json)
    } else {
        Some(jsonc)
    }
}

pub(super) fn opencode_project_config_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for rel in ["opencode.json", "opencode.jsonc"] {
        let candidate = root.join(rel);
        if candidate.is_file() {
            out.push(candidate);
        }
    }
    out
}

fn kimi_user_config_file() -> Option<PathBuf> {
    let home = crate::platform::files::paths::home_dir()?;
    let primary = home.join(".kimi-code").join("mcp.json");
    let legacy = home.join(".kimi").join("mcp.json");
    if primary.is_file() {
        Some(primary)
    } else if legacy.is_file() {
        Some(legacy)
    } else {
        Some(primary)
    }
}

/// Strips JSONC `//` line comments, `/* ... */` block comments, and trailing commas outside string
/// literals so OpenCode's `opencode.jsonc` and pasted JSONC configs parse cleanly as JSON.
#[must_use]
pub fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut no_comments = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        if in_string {
            let ch = input[i..].chars().next().unwrap_or('\0');
            no_comments.push(ch);
            if ch == '\\' && i + 1 < bytes.len() {
                i += ch.len_utf8();
                let escaped = input[i..].chars().next().unwrap_or('\0');
                no_comments.push(escaped);
                i += escaped.len_utf8();
                continue;
            }
            if ch == '"' {
                in_string = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
            no_comments.push('"');
            i += 1;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    no_comments.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        let ch = input[i..].chars().next().unwrap_or('\0');
        no_comments.push(ch);
        i += ch.len_utf8();
    }

    // Remove trailing commas before `}` or `]` outside strings.
    let nb = no_comments.as_bytes();
    let mut out = String::with_capacity(no_comments.len());
    let mut j = 0;
    let mut in_str = false;
    while j < nb.len() {
        if in_str {
            let ch = no_comments[j..].chars().next().unwrap_or('\0');
            out.push(ch);
            if ch == '\\' && j + 1 < nb.len() {
                j += ch.len_utf8();
                let escaped = no_comments[j..].chars().next().unwrap_or('\0');
                out.push(escaped);
                j += escaped.len_utf8();
                continue;
            }
            if ch == '"' {
                in_str = false;
            }
            j += ch.len_utf8();
            continue;
        }
        if nb[j] == b'"' {
            in_str = true;
            out.push('"');
            j += 1;
            continue;
        }
        if nb[j] == b',' {
            let mut look = j + 1;
            while look < nb.len() && nb[look].is_ascii_whitespace() {
                look += 1;
            }
            if look < nb.len() && matches!(nb[look], b'}' | b']') {
                j += 1;
                continue;
            }
        }
        let ch = no_comments[j..].chars().next().unwrap_or('\0');
        out.push(ch);
        j += ch.len_utf8();
    }
    out
}
