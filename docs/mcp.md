# MCP in Patchwork

In Settings, open MCP servers and add a command or an HTTPS URL. Plain HTTP is limited to loopback. Put secrets in environment variables or headers. Patchwork stores secret values in its vault and clears them from config files and UI snapshots. Arguments, working directories, and URLs are visible in configuration and can appear in process listings or the UI, so never place tokens there.

Only import or enable commands you trust. Enabling a command lets it run locally with your account's permissions, including during capability discovery. Agent permission prompts do not sandbox a server process.

## Import and configuration

Paste one server, a JSON or JSONC server map, or TOML beginning with an MCP table. Imports create named Patchwork servers. The importer validates every server definition and checks for existing names before saving. Writes are per server, so a storage failure can leave earlier entries saved.

| Input | Recognized settings |
| --- | --- |
| JSON or JSONC with `mcpServers` or `servers` | `command`, `args`, `env`, `cwd`, `url`, `headers`, `timeout` / `timeoutSecs` / `timeout_secs`, `disabled` |
| Antigravity and Qwen JSON | Also accepts `serverUrl` and `httpUrl` as URL fields |
| OpenCode JSON or JSONC | `mcp` or `mcp.servers`, local command arrays, `environment`, remote URLs, `timeout` (ms or s), `enabled` or `disabled` |
| Codex or Grok TOML | `mcp_servers` tables with `command`, `args`, `env`, `cwd`, `url`, `http_headers` or `headers`, `tool_timeout_sec` / `timeout_secs` / `timeout`, `enabled` |

Provider-specific helpers, shell expansion rules, and provider OAuth registrations are outside this import format. Use literal values in supported fields, or keep configurations that depend on provider features in the native client. A copied definition is independent of its source; do not import a project-only server if it must remain project-only.

Each Patchwork server also supports an optional stdio working directory (`cwd`), per-server tool timeout (`timeoutSecs`, 1 to 3600 seconds), and optional pre-registered OAuth client credentials (`oauthClientId` and vault-backed `oauthClientSecret`) for servers that do not expose Dynamic Client Registration.

## Providers, precedence, and trust

Patchwork maintains a strongly typed capability matrix across every registered provider (`bridge/providers.rs`) and discovers native configurations across all eight CLI providers without overwriting user-owned files.

| Provider | Native config paths | Project trust check | CLI export (`add`/`remove`) | CLI OAuth | Session relay |
| --- | --- | --- | --- | --- | --- |
| Claude Code | `~/.claude.json`, `<project>/.mcp.json`, plugins | Claude project approval in `~/.claude.json` | Yes (including `headersHelper`) | Sign in & sign out | CLI flags (`--mcp-config`) |
| Codex | `~/.codex/config.toml`, `<project>/.codex/config.toml` | `[projects."<path>"] trust_level = "trusted"` | Yes (stdio & headerless URLs) | Sign in & sign out | CLI flags (`-c mcp_servers.*`) |
| Antigravity | `~/.gemini/config/mcp_config.json` | N/A (user scope only) | Yes (stdio & headerless URLs) | Unsupported (use `/mcp` in CLI) | ACP `mcpServers` |
| Grok | `~/.grok/config.toml`, `<project>/.grok/config.toml` | `[folders."<path>"] trusted = true` in `~/.grok/trusted_folders.toml` | Yes (stdio & headerless URLs) | Sign in only (`grok mcp login`) | ACP `mcpServers` |
| OpenCode | `opencode.jsonc` / `opencode.json` (user & project) | Repo configs marked unapproved | Unsupported (no `mcp remove`) | Sign in & sign out | `OPENCODE_CONFIG_CONTENT` (opt-in) |
| Qwen | `~/.qwen/settings.json`, `<project>/.qwen/settings.json` | Repo configs marked unapproved | Unsupported | Unsupported | ACP `mcpServers` |
| Kimi | `~/.kimi-code/mcp.json` or `~/.kimi/mcp.json`, `<project>/.kimi/mcp.json` | Repo configs marked unapproved | Unsupported | Unsupported | ACP `mcpServers` |
| Auggie | `~/.augment/settings.json`, `<project>/.augment/settings.json` | Repo configs marked unapproved | Unsupported | Unsupported | ACP `mcpServers` |
| Patchwork API | Patchwork's own server store | Managed in Settings | N/A | Patchwork OAuth PKCE | Direct |

Scope precedence is deterministic: `local` > `project` > `user` > `plugin`. When Patchwork attaches shared servers to a new local session, it checks the provider's effective native servers for that project root and skips relaying any server name where the provider already defines a distinct active native server. Session sharing toggles affect new local sessions only; they do not alter running sessions or rewrite provider files.

Unapproved project-scoped servers are never probed or started by Patchwork until trusted in the provider's native trust store. For providers without a verifiable on-disk project trust ledger (OpenCode, Qwen, Kimi, Auggie), project-level server entries are surfaced as unapproved rather than auto-executed.

### Upstream limitations

- **Codex, Antigravity, Grok**: None of these CLIs support an external `headersHelper` command, so Patchwork does not export remote servers that carry custom secret headers to them (avoiding writing secrets to CLI arguments or plaintext configs).
- **Antigravity**: No standalone `mcp login` CLI command; authenticate inside `/mcp`.
- **Grok**: Supports `grok mcp login <name>` but has no `mcp logout` command.
- **OpenCode**: Has no `mcp remove` subcommand and uses commented JSONC (`opencode.jsonc`), so Patchwork does not mutate user files and instead injects opted-in servers per session via `OPENCODE_CONFIG_CONTENT`.
- **Qwen, Kimi, Auggie**: Patchwork reads native configurations and relays Patchwork servers into ACP sessions without mutating their CLI configs or invoking unsupported CLI auth subcommands.

## Protocol, transports, and TLS

Patchwork requests MCP `2025-11-25` and negotiates down to `2025-06-18`, `2025-03-26`, or `2024-11-05` as advertised by the server. On connection, Patchwork discovers paginated tools (`tools/list`), resources (`resources/list`), resource templates (`resources/templates/list`), and prompts (`prompts/list`) according to negotiated server capabilities, and refreshes cached lists on `notifications/*/list_changed`. Settings displays the negotiated protocol version, advertised capabilities, tools, resources, templates, prompts, and captured stdio `stderr` diagnostics when a server exits or fails.

Through the local IPC relay (`bridge/proxy.rs`), CLI clients can call tools, read resources and prompts, cancel in-flight requests, receive progress and list-change notifications, and manage `resources/subscribe` / `resources/unsubscribe`. Patchwork refcounts active subscriptions per server across relay sessions and automatically unsubscribes upstream when the last subscribing session disconnects. Idempotent read-only discovery requests retry once after an unexpected disconnect; `tools/call` is never auto-replayed so side-effecting calls cannot execute twice.

For remote servers, Patchwork first attempts Streamable HTTP (`POST` with `MCP-Protocol-Version` and `Mcp-Session-Id`, plus a background `GET` SSE notification stream that tracks `Last-Event-ID` and server `retry:` hints with bounded exponential-backoff reconnect, stopping on `404`/`405` or shutdown). If initialization returns `404` or `405`, Patchwork falls back to legacy HTTP+SSE (`2024-11-05`) and enforces that the advertised POST endpoint shares the same origin as the server URL. On disconnect or removal, Patchwork sends a best-effort HTTP `DELETE` to terminate the remote session.

HTTP and OAuth connections use `rustls-platform-verifier` so certificates trusted by the operating system trust store (including corporate CAs and local development certificates) are accepted automatically. Redirects are disabled, so configure the final endpoint URL. OAuth authorization probes both `POST` and legacy `GET` challenges, validates matching issuer metadata, requires advertised `S256` PKCE support, supports pre-registered client credentials alongside Dynamic Client Registration, and performs single-flight token refresh on expiry or `401`. Native CLI OAuth credentials remain separate from Patchwork's vault (Patchwork detects existing file-backed sign-in state for Claude Code, Codex `.credentials.json`, and OpenCode `mcp-auth.json`).

## Verification boundaries

Live integration checks ran on Linux against `@modelcontextprotocol/server-everything@2.5.1` and locally installed CLIs in isolated `$HOME` environments:

- **Transports and protocol**: Verified stdio (with `cwd` and custom timeout), Streamable HTTP (including `DELETE` session teardown on removal), and legacy HTTP+SSE (`2024-11-05` fallback). All three discovered 16 tools, 8 resources, 4 resource templates, and 4 prompts, executed `echo`, and returned `structuredContent` (`get-structured-content`). Crashing stdio servers surfaced sanitized `stderr` diagnostics in `ServerView.error`.
- **TLS**: Verified local HTTPS with a self-signed CA failed with `UnknownIssuer` when untrusted and succeeded (`16` tools) once trusted via process certificate trust (`SSL_CERT_FILE`).
- **Import and validation**: Verified JSONC comments, trailing commas, `cwd`, and millisecond-to-second timeout normalization, and confirmed rejection of non-loopback plain `http://` URLs.
- **Installed CLIs**: Verified real `codex mcp add/list/remove`, `agy mcp add/list/remove`, `grok mcp add/list/remove`, `opencode --standalone debug config` accepting Patchwork's generated `OPENCODE_CONFIG_CONTENT`, native config discovery across all 8 CLI providers, Codex and Grok project trust transitions, and ACP/OpenCode session override precedence.
- **Not verified live on this host**: `claude`, `qwen`, `kimi`, and `auggie` CLIs were not installed in this environment, so only their config parsing, scope precedence, and trust boundaries were verified (not live CLI subprocess invocation). Live third-party OAuth provider login flows and long-running multi-hour reconnects were not executed.

References include the [MCP lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle), [transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports), [authorization](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization), [ACP session setup](https://agentclientprotocol.com/protocol/session-setup), [OpenCode MCP settings](https://opencode.ai/docs/mcp-servers/), and [Qwen Code MCP settings](https://qwenlm.github.io/qwen-code-docs/en/users/features/mcp/).
