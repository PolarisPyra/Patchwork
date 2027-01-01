# Multi-account management

Patchwork manages several legitimately authorized accounts for each provider that officially
supports it: **OpenAI Codex**, **Claude Code** and **Google Antigravity**. Every account is used
only for identity, workspace and billing selection. Patchwork never rotates accounts to get around
usage limits, never combines quotas, never moves a running task to another identity, and never
reads, copies, stores or intermediates a provider credential.

This document records the provider research, the capability and compliance matrix, the
architecture, the security boundaries, migration, and the restrictions the providers themselves
impose.

## 1. Provider research and compliance matrix

Documentation and terms reviewed (current as of 2027-01-01):

- OpenAI Terms of Use: https://openai.com/policies/terms-of-use/
- OpenAI Codex: https://developers.openai.com/codex/
  - Authentication: https://developers.openai.com/codex/auth
  - Codex app-server: https://developers.openai.com/codex/app-server
  - Configuration (`CODEX_HOME`): https://developers.openai.com/codex/config-basic
- Anthropic Claude Code legal and compliance: https://code.claude.com/docs/en/legal-and-compliance
  - Authentication: https://code.claude.com/docs/en/authentication
  - CLI reference: https://code.claude.com/docs/en/cli-reference
  - Headless/stream-json: https://code.claude.com/docs/en/headless
  - Agent SDK types: https://code.claude.com/docs/en/agent-sdk/typescript
- Google Antigravity Additional Terms of Service: https://antigravity.google/terms/
  - Authentication docs: https://antigravity.google/docs/cli/authentication (CLI authentication page)

### What each provider's own documentation says

**OpenAI Terms of Use and Codex**

- OpenAI Terms of Use (published 2026-01-01): the person must not "share your account
  credentials or make your account available to anyone else" and must not "interfere with or
  disrupt our Services, including circumvent any rate limits or restrictions or bypass any
  protective measures or safety mitigations we put on our Services". Patchwork therefore only
  runs accounts the person signed in to themselves, never shares or exports a credential, and
  never rotates accounts to increase permitted consumption; account selection is only for
  identity, workspace and billing.
- Authentication modes: Sign in with ChatGPT (browser flow or device code) and API key. Login is
  cached in `$CODEX_HOME/auth.json` or the OS credential store, configured with
  `cli_auth_credentials_store` (`file | keyring | auto | ephemeral`). `CODEX_HOME` (default
  `~/.codex`) is the documented place Codex keeps configuration, login, sessions and logs. Running
  `codex login`, `codex login status` and `codex logout` against a given `CODEX_HOME` is the
  documented way to sign in, check and sign out a profile.
- `codex app-server` (JSON-RPC 2.0 over stdio) documents the account surface:
  `account/read` (account type, email when present, plan type), `account/login/start` with
  `type: "chatgptDeviceCode"` (`verificationUrl`, `userCode`, `loginId`),
  `account/login/completed` notifications, `account/login/cancel`, `account/logout`,
  `account/updated` notifications, `account/rateLimits/read`, `account/rateLimits/updated`,
  `account/usage/read`, and `account/sendAddCreditsNudgeEmail`.
- The `chatgptAuthTokens` login type is experimental and intended for host apps that already own a
  ChatGPT auth lifecycle; Patchwork does not use it. It also never uses API keys as a way to
  create more accounts; API-key sign-in remains the user's choice inside Codex itself.

**Anthropic Claude Code**

- "To stay signed in to multiple accounts at once ... give each account its own configuration
  directory" via `CLAUDE_CONFIG_DIR`. Each directory has its own settings, session history and
  login. Separate directories do not keep two Claude Console sign-ins without an API key apart,
  because Claude Code stores that sign-in outside the configuration directory.
- Official account commands: `claude auth login` (including `--email`, `--sso`, `--console`),
  `claude auth status` (JSON: `loggedIn`, `authMethod`, `configDirectory`, `loginExpiresAt`),
  `claude auth logout`.
- Legal and compliance: the Claude Code binary must not be modified and no built-in
  authentication method may be removed, disabled or restricted. Customers may not pay for,
  resell or intermediate Claude usage on end users' behalf. Developers "may not collect, store, or
  intermediate Claude.ai credentials or session tokens — sign-in to a Claude account must
  complete through Anthropic's own flow."
- Consequence for usage: Claude Code's OAuth usage/profile endpoints are not a third-party
  interface. Patchwork makes **no** network call with a Claude account token and never reads
  `.credentials.json` for accounts. Claude Code reports its session and weekly limits in its
  `rate_limit_event` stream (`rate_limit_info`), and those provider-reported values are what
  Patchwork shows.

**Google Antigravity**

- Terms explicitly permit "running the unmodified Antigravity harness through its supported
  interfaces—such as wrapping it with a third-party user interface (e.g., via agent client
  protocol), calling it as a tool or subagent from another harness, using the Antigravity CLI in
  headless mode, or configuring it through supported customization and extension mechanisms".
- Terms prohibit: "using entitlements or credentials (such as OAuth tokens) provided by the
  Antigravity service directly within third-party software, tools, or services outside the
  official Antigravity runtime"; modifying or bypassing the Antigravity runtime; and "sharing,
  pooling, or reselling individual entitlements across multiple users".
- Authentication: one unified sign-in layer across App, CLI and IDE extensions. The CLI's own
  sign-in uses the OS secure keyring (Keychain, Secret Service/dbus, Windows Credential Manager) and
  documents `agy login`, `agy login --no-browser`, `agy login --status`, `agy logout`, `/logout`, and
  `/usage` (quota).
- Added Antigravity accounts: each is its own Antigravity CLI profile home (a hidden
  `~/.antigravity-account*` folder containing the CLI's `.gemini` directory). The unmodified CLI
  runs with `--gemini-dir` for ACP and with `HOME` for its one-shot `login`/`logout`/`usage`
  commands, plus the CLI's own `AGY_CLI_FORCE_FILE_TOKEN_STORAGE` switch so its file-backed OAuth
  token storage lives inside that profile folder (the same storage the CLI uses on headless and SSH
  hosts without a usable keyring). Patchwork never opens, copies or moves that token file; the CLI
  owns sign-in, refresh and writes it. The built-in account keeps Antigravity's unified keyring
  sign-in and is never touched by added profiles.
- Consequence: Patchwork wraps the unmodified runtime through ACP/CLI, never reads the keyring or a
  token file, never extracts or reuses Antigravity credentials, and never shares an account across
  users. Each added profile signs in through Antigravity's own Google flow.
- ToS check: this uses only the unmodified Antigravity CLI's supported interfaces and flags, each
  user's own account entitlements, and the CLI's own credential storage; it does not use tokens
  outside the runtime, proxy the model, or share/pool entitlements.

### Capability and compliance matrix

`AccountCapabilities` in `crates/patchwork-services/src/core/accounts/capabilities.rs` defaults to
all-false (`UNSUPPORTED`) for any provider without an explicit entry. Unsupported operations are
rejected in the engine, not only hidden in the UI.

| Capability | Claude Code | Codex | Antigravity | Mechanism / source |
| --- | --- | --- | --- | --- |
| Simultaneous signed-in accounts (`simultaneous_profiles`) | Yes | Yes | Yes | Claude `CLAUDE_CONFIG_DIR`; Codex `CODEX_HOME`; Antigravity profile homes with `--gemini-dir` and the CLI's `AGY_CLI_FORCE_FILE_TOKEN_STORAGE`; built-in account uses the unified keyring sign-in |
| Per-task account selection (`per_task_selection`) | Yes | Yes | Yes | Each chat/task binds an account id in Patchwork's app state |
| Project account preference (`project_preference`) | Yes | Yes | Yes | Per project + provider default for new tasks |
| Provider-native sign-in (`native_sign_in`) | Yes | Yes | Yes | `claude auth login`; `account/login/start` (`chatgptDeviceCode`); `agy acp --login` |
| Sign-in completed inside Patchwork (`in_app_sign_in`) | **No** | Yes | Yes | Claude Code's sign-in stays in the unmodified CLI in a terminal; Codex device code and Antigravity ACP login have documented URL/code flows |
| Native sign-out (`native_sign_out`) | Yes | Yes | Yes | `claude auth logout`; `account/logout`; ACP `logout` RPC |
| Signed-in account label (`identity_info`) | Yes | Yes | Yes | `.claude.json` `oauthAccount` metadata (no token); `account/read` email; `agy login --status` |
| Plan / subscription tier (`plan_info`) | When reported by `claude auth status` | Yes (`planType`) | Yes (ACP session tier) | Provider reports only; never inferred |
| Live usage read (`live_usage`) | **No** | Yes | Yes | Codex `account/rateLimits/read` (`CODEX_HOME` scoped); Antigravity `/usage`; Claude has no permitted third-party call |
| Usage reported during runs (`event_usage`) | Yes | Yes | Yes | Claude `rate_limit_event`; Codex rate-limit events; Antigravity quota events + `/usage` |
| Native session transfer between accounts (`native_session_transfer`) | **No** | **No** | **No** | Provider sessions stay with their account; Patchwork carries local conversation context into a new session with confirmation |
| Credentials read or stored by Patchwork | **Never** | **Never** | **Never** | Provider CLIs own all credential storage and refresh |

Explicitly not implemented because no provider supports them officially:

- Automatic account rotation, round-robin selection, quota aggregation or usage combining.
- Transferring provider-side sessions, tokens or credentials between accounts.
- Reading browser cookies or extracting credentials from unrelated applications.
- Manipulating undocumented credential files (`~/.claude/.credentials.json`,
  `~/.codex/auth.json`, Antigravity keyring entries or token files).

## 2. Architecture

### Modules

`crates/patchwork-services/src/core/accounts/`

| Module | Responsibility |
| --- | --- |
| `types.rs` | `Account`, `AccountKind`, `AccountStatus`, `AccountProbe`, `AccountView`, stable own-account ids (`<provider>:own`), legacy Claude account record for migration |
| `capabilities.rs` | `AccountCapabilities` and the per-provider matrix, all-false default |
| `providers/mod.rs` | `AccountAdapter` trait, adapter lookup, default-deny checks, 60 s probe cache |
| `providers/claude.rs` | Claude profile adapter: probe via `claude auth status` + identity metadata, check, apply (`CLAUDE_CONFIG_DIR`, remove sign-in override vars), `claude auth logout` |
| `providers/codex.rs` | Codex profile adapter: probe via `account/read`, check via `codex login status`, apply (`CODEX_HOME`, remove OpenAI/Codex env keys), `account/logout` |
| `providers/antigravity.rs` | Antigravity adapter: built-in keyring account or a profile home, cached ACP probe, `agy login --status` identity, profile `--gemini-dir` and file-token-storage launch, `agy logout` / ACP sign-out |
| `registry.rs` | Account list and views, add/remove/rename, defaults, project preferences, sign-in/out entry points, capability enforcement, account summary for gateways |
| `binding.rs` | Chat/task account binding, default resolution, subagent inheritance, switch confirmation, session reset on switch |
| `folders.rs` | Discovery of signed-in `~/.claude-*`, `~/.codex-*`, `~/.grok-*` and `~/.antigravity-*` profile folders that were not added yet |
| `sign_in.rs` | Provider-native sign-in descriptors: Claude terminal `auth login`; Codex device-code `CodexLogin` |
| `usage.rs` | Per-account usage caches and recording; routes each chat's usage to the account it runs on |
| `mod.rs` | Public API, legacy migration, the account-operations lock |

Provider transport code lives with each provider:

- `crates/patchwork-services/src/providers/codex/account.rs`: `codex app-server` JSON-RPC client
  used for `account/read`, `account/login/start` (device code), `account/login/cancel`,
  `account/logout`, and probe. It never opens `auth.json`.
- `crates/patchwork-runtime/src/providers/claude/config.rs`: `auth_status`, `sign_out`, and
  non-credential identity metadata (`identity`) for Claude config folders.
- `crates/patchwork-services/src/providers/antigravity/`: ACP login/logout and probe for the
  built-in sign-in and for profile homes (`--gemini-dir`, `AGY_CLI_FORCE_FILE_TOKEN_STORAGE`,
  `agy logout`), plus read-only identity from `agy login --status`.

Execution and UI integration:

- `core/orchestration/turn/start/launch.rs`: resolves and checks the chat's account before
  spawning a turn, applies its profile last, and holds the account-operations lock until the
  process starts. Applies to the desktop, background jobs, gateway-started chats and subagents.
- `core/provider/*`, `core/chats/title.rs`, `core/chats/handoff.rs`, `core/orchestration/goal/`:
  one-off model calls (titles, handoff briefs, goal review) run on the chat's account.
- `core/orchestration/turn/limit.rs` + `core/notifications.rs` + `gateway/notify.rs`: per-account
  limit waits, resume on the same account, notifications for limit reached/reset and sign-in
  expiry.
- `core/orchestration/capabilities/accounts.rs`: read-only `accounts` capability and
  confirmation-gated `set_account` capability for agent tools and chat apps.
- `gateway/commands.rs`: `/accounts` (read-only, non-sensitive).
- Desktop UI: `settings/accounts.rs` (dedicated Accounts page),
  `chat/composer/account_picker.rs` + `chips.rs` + `layout.rs` (compact switcher and confirmation
  bar), and provider pages updated to route Antigravity sign-in/out through the engine.

### Identifiers and records

- Primary identifier: Patchwork-generated stable id (`new_id()`, UUID v4), never an email address.
  Each provider also has one implied own account with a stable id (`claude:own`, `codex:own`,
  `antigravity:own`).
- Provider labels (email, organization) are display metadata only.
- Added accounts persist in `Settings.accounts` with their provider, display name, provider label,
  plan, kind, profile folder and provider-reported account id (Claude `accountUuid`). Built-in
  accounts are synthesized and never stored.
- `Settings.default_accounts`, `Settings.project_accounts` and `Settings.account_names` hold
  defaults, project preferences and custom display names.

### Resolution and invariants

1. A chat's binding is `app_state["account:<chat>"]`; absence means the provider's own account.
   `app_state["claude-account:<chat>"]` from earlier versions is read as a fallback.
2. A subagent chat without its own binding inherits the parent's binding.
3. New chats bind at creation to the project's choice for their provider, else the provider's
   default, else the own account.
4. A binding that belongs to another provider (after switching the chat's agent) is ignored for
   the current provider; switching back keeps the earlier per-provider choice.
5. A binding to a removed account is an explicit error ("pick another under the message box"); it
   never falls through to another identity.
6. Changing a started chat's account clears the provider session (`session_id = None`,
   `context_pending = true`, and Claude's resume point), so the next turn starts a new provider
   session and Patchwork reconstructs the conversation as local context. The provider-side old
   session is never transferred.
7. Changing a chat account requires confirmation when the chat has started (new session, context
   carry-over) and whenever the account kind changes (personal/business/enterprise organization
   boundary). Antigravity has no per-chat binding; its active identity is switched only by
   Antigravity's own sign-out and sign-in.
8. Antigravity sign-in, sign-out or externally detected identity change clears Antigravity
   sessions of started chats so no session crosses Google accounts; those chats continue with
   local context in a new session.
9. Concurrent operations: `accounts::auth_guard()` serializes sign-in, sign-out, account removal
   and turn launch. Sign-out/removal are refused while a turn runs on that account; idle agents on
   it are retired. Antigravity identity changes are refused while any Antigravity turn runs.

### Usage and rate limits

- Every provider's usage is stored per account id: the provider-wide cache for the own account,
  and a profile-scoped `UsageCache` for added Claude/Codex accounts (`CODEX_HOME` passed to
  `account/rateLimits/read`).
- Provider-event readings (`rate_limit_event`, Codex rate-limit notifications, Antigravity quota
  errors) are recorded against the account the chat is bound to.
- Unavailable information is distinguished from exhausted usage: a missing reading is `None` with
  a provider-specific "not reported yet" note; an exhausted window is `used_percent >= 99.5`.
  Quotas, reset times, plans and entitlements are only ever copied from provider responses.
- When a limit ends a turn, the turn stays, resumes when the same account resets (existing
  `limit.rs`), and notifies the desktop and chat apps when it continues. When a turn fails on an
  authentication error, the account is marked expired and the desktop is told to sign in again.
- Codex's reported `credits` balance and `rateLimitUpsell` text are shown verbatim as billing
  information when Codex sends them.

## 3. Security boundaries

- **No credential reads or writes for accounts.** Claude: `.claude.json` identity metadata only;
  never `.credentials.json`. Codex: `account/read` and `codex login status` only; never
  `auth.json`. Antigravity: never the OS keyring or `acp-auth-state.json` contents (only file
  metadata to notice a sign-in change).
- **Pre-existing MCP bridge note.** The unrelated MCP bridge calls `claude::credentials()` only to
  mark which imported MCP servers already have third-party MCP OAuth entries. That function now
  removes `claudeAiOauth` immediately after parsing, so no caller can obtain a Claude subscription
  token; account management never calls it.
- **Secret storage.** Patchwork stores no provider secrets at all: provider CLIs keep their
  credentials in their own stores (OS keychain/credential manager or the provider's own profile
  file). Patchwork's vault continues to hold only user-entered values (API keys, chat app tokens,
  agent env vars).
- **Subprocess isolation.** For an added Claude profile, the launch sets `CLAUDE_CONFIG_DIR` and
  removes `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`,
  `ANTHROPIC_BASE_URL`, `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX`,
  `CLAUDE_CODE_USE_FOUNDRY`. For an added Codex profile, the launch sets `CODEX_HOME` and removes
  `OPENAI_API_KEY`, `OPENAI_BASE_URL`, `CODEX_ACCESS_TOKEN`, `CODEX_API_KEY`. Existing
  `withheld_env` removes other providers' API keys from every agent subprocess. Profile env is
  applied last, after Details-page variables, so nothing above can sign the process in elsewhere.
- **Removal.** Removing an account deletes its Patchwork record, display name, default and project
  references, its usage cache, cached probes, and retires its idle agents. Provider sign-in and
  profile folders are left untouched because they belong to the provider. Chat bindings remain as
  tombstones so no chat silently moves to another identity.
- **Remote interfaces.** Gateway `/accounts`, the `accounts` capability and notifications expose
  only non-sensitive data (provider, name, label, plan, kind, status, defaults, usage windows and
  credits/billing notes). No credential, token or profile path is ever sent. `set_account` is a
  `Permission::Change` capability that confirms with the person and runs through the same engine
  checks, so chat apps cannot bypass provider restrictions.
- **Logs.** Account operations log names/providers only; no token, email or profile file content
  is logged. Turn logs continue to carry chat id, agent, model, effort and counts only.

## 4. Migration and compatibility

- Existing `claudeAccounts` and `claudeAccount` settings are migrated once in `Settings::upgrade`
  into `accounts`, `default_accounts["claude"]` and the same ids, so existing chat bindings
  (`claude-account:<chat>`) and shared-chat room members keep pointing at the same accounts. The
  legacy fields are no longer written.
- Existing chats without a Claude account binding keep running on Claude Code's own folder
  (`None` = own account). No existing chat is silently moved to another account.
- Existing provider preferences (Details-page variables, system prompts, models, room sharing)
  are untouched.
- An existing signed-in Claude config folder, Codex home, or Antigravity sign-in is recognized
  through the provider's own status (`.claude.json` identity + `claude auth status`,
  `codex login status`/`account/read`, ACP probe/`agy login --status`) without reauthentication
  and without reading credentials. Signed-in `~/.claude-*` / `~/.codex-*` folders not added yet
  appear on the Accounts page to add.
- Providers without account support (OpenCode, API providers, Qwen, Kimi, Auggie) keep their
  existing behavior; their capability is `UNSUPPORTED` and the engine refuses account operations
  for them.

## 5. UI

- **Settings → Accounts** (new page, group Agents): provider-grouped sections with the provider's
  own account and each added account; identity, organization kind, plan, sign-in status and
  per-account usage shown in muted text; states for signed in, signed out, expired, usage limit
  reached and unavailable; actions to add (native sign-in), sign in again, rename, make default,
  sign out and remove; Antigravity's built-in account also offers Switch account with confirmation;
  found-but-not-added folders are listed with Add; a Project accounts section sets per-project
  defaults (Claude, Codex, Antigravity, Grok).
- **Composer switcher**: the account chip appears beside the model/role controls for providers
  that support per-task selection when more than one account exists, lists the provider's own
  account and added accounts with the active one checked, and keeps Claude's shared-chat invite
  rows. Selecting an account that needs confirmation shows a compact confirmation bar above the
  footer describing the new session and organization change; nothing switches until confirmed.
- **Providers page**: keeps CLI management and Antigravity's inline Google sign-in panel; its
  sign-in/out buttons now route through the engine's guarded methods. The old Claude-only accounts
  section was removed in favour of the Accounts page.
- Design rules followed: theme tokens only, existing `token_row`/`action_button`/`select`
  components, no pills, no new divider lines, no micro-text, no accent fills on selection, short
  key SVG nav motion only for the new page.

## 6. Provider-imposed restrictions and official alternatives

| Restriction | Provider | Official alternative Patchwork implements |
| --- | --- | --- |
| No third-party use of Claude subscription tokens; no usage endpoint calls | Anthropic | Read limits from Claude Code's own stream events; sign-in and sign-out via the unmodified CLI |
| Claude Console keyless sign-ins are not separated by `CLAUDE_CONFIG_DIR` | Anthropic | Documented limitation of the CLI; use claude.ai logins per folder or API-key accounts as Claude Code itself allows |
| Built-in Antigravity sign-in is one unified keyring session | Google | Keep it as the provider's own account; switch it by Antigravity's own `logout` then `login`, with confirmation and session reset |
| No Antigravity OAuth token reuse outside the runtime | Google | Added accounts use isolated CLI profile homes and the CLI's own file token storage; all calls go through the unmodified `agy` CLI/ACP and Patchwork never reads a token or keyring entry |
| No provider supports resuming a session under another account | All | New provider session + Patchwork's local context reconstruction, with explicit confirmation |

## 7. Validation

- `cargo fmt --all -- --check` passes.
- `cargo clippy --workspace --exclude patchwork-android --all-targets -- -D warnings` passes.
- `cargo check --workspace --exclude patchwork-android`, `cargo check -p patchwork-runtime --bin patchwork-remote`, `cargo check -p patchwork` and `cargo build -p patchwork` pass.
  (`just` is not installed in this environment, so its recipes were run as the equivalent cargo
  commands above.)
- The desktop binary was launched for 15 s against temporary `XDG_CONFIG_HOME` /
  `XDG_DATA_HOME` folders; the boot trace reached `WorkspaceRender`/`WorkspaceSubmit` with no
  panic, and exit 124 was the timeout. The Antigravity/Claude/Codex probes, the Accounts page
  load and the account engine start without blocking window construction.
- A temporary, non-test diagnostic example (removed afterwards) opened the real `Core` against
  temporary data and printed, among other things:
  - `provider=claude simultaneous=true per_task=true live_usage=false in_app_sign_in=false`,
    account `Claude Code's own sign-in`, status `Unavailable` ("Claude Code is not installed" in
    this environment), usage error "Claude Code reports its limits while it runs…".
  - `provider=codex simultaneous=true per_task=true live_usage=true in_app_sign_in=true`,
    account `Codex's own sign-in`, status `RateLimited`, plan `Some("plus")`, kind `Personal`,
    identity present, windows parsed from `account/rateLimits/read`, credits and billing note
    present.
  - `provider=antigravity simultaneous=false per_task=false live_usage=true in_app_sign_in=true`,
    account `Antigravity`, status `RateLimited`, plan `Some("Google AI Ultra")`, identity present,
    two model-family quota groups from `/usage`.
  - Legacy settings migration: `migrated accounts=1 legacy_fields_empty=true
    default=Some("legacy-claude")`, lookup `Some("work")` with the profile folder and provider
    account id preserved, and the old `claude-account:chat-legacy` binding resolving to `work`.
- Live read-only checks against the installed Codex and Antigravity CLIs:
  - `codex app-server` answered `account/read` with `{type:"chatgpt", email, planType:"plus"}`
    and `account/rateLimits/read` with `rateLimits`/`rateLimitsByLimitId`/`credits`/`planType`,
    matching the parsers.
  - `account/login/start` with `chatgptDeviceCode` returned `verificationUrl`, `userCode`,
    `loginId`; `account/login/cancel` returned `{"status":"canceled"}`.
  - `CODEX_HOME=<empty>` `codex login status` printed `Not logged in` and exited 1; the parser
    requires a `Logged in` line and exit 0.
  - `agy login --status` printed `Signed in as <email> (Google OAuth).`; `agy acp --stdio`
    `session/new` returned `_meta.antigravity.tier`, matching the probe.
- No test files were added or changed, per the repository's no-tests rule. The temporary
  diagnostic example was deleted; it is not part of the change.
- Not run in this environment: Windows and macOS builds, and interactive clicking through the
  Accounts page and composer confirmation bar. The code paths use the existing cross-platform
  helpers (including the Windows console sign-in path) and compile on Linux.
