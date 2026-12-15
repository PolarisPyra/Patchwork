# Agent CLIs

Patchwork has no model access of its own. It runs the `claude`, `codex`, `agy`, and `opencode` CLIs that are
installed and signed in on the machine, and reads some of their files. This page lists every
point where it touches them.

## System prompts

Settings → Providers gives each agent a system prompt of its own: a System Prompt button on each
CLI's row, and a field in each API provider's form. Each agent gets it last, after Patchwork's own
instructions:

| Agent | How | A chat already started |
| --- | --- | --- |
| Claude Code | The end of `--append-system-prompt`, with `--system-prompt-snapshot off` | Gets the new prompt. Without the flag, Claude resumes with the prompt it recorded on the conversation's first request. A saved change also stops idle Claude processes, which were launched with the old one. |
| Codex | The end of `developerInstructions` on `thread/start` and `thread/resume` | Keeps the prompt it started with: `thread/resume` and `collaborationMode.settings.developer_instructions` do not replace it (checked with codex-cli 0.165.0). |
| OpenCode 2.x | The `patchwork-system-prompt` instruction entry on the session (`PUT /api/experimental/session/:id/instructions/entries/:key`), removed when the prompt is cleared. A server without the API runs the turn without it and says so on the bridge's stderr, in the agents' log. | Gets the new prompt. |
| `opencode run` | A file in its `instructions` config | Gets the new prompt. |
| Antigravity | Not sent: Antigravity runs without a Patchwork system prompt or chat personality (`takes_persona: false`). | — |
| API providers | The end of Patchwork's system prompt, after the project's `AGENTS.md` or `CLAUDE.md` | Gets the new prompt. |

Antigravity's `hooks.json` keys each hook by a name (`patchwork-pretooluse-0`, …): a tool event
holds `{matcher, hooks}` groups, and non-tool events list their commands directly. It refuses a
file in Claude Code's shape.

## Concurrent agents

Settings > General > Agents includes **Allow concurrent agents in the same folder**. It is off by
default. Turning it on lets agents write in the same folder at the same time, bypassing Patchwork's
write-conflict guard. Each agent's access mode and permission rules still apply. Agents cannot
enable this setting through Patchwork's settings tool.

## The shell each agent runs

Each CLI picks the shell its commands run in, so the shell chosen in Settings is not always the
one an agent gets. `provider::agent_shell` follows each CLI's rule, the turn sets `SHELL` to it,
and the agent's instructions name it:

| Agent | Shell |
| --- | --- |
| Claude Code | Only bash or zsh: the chosen shell if it is one of them, else zsh, else bash |
| Codex | The account's login shell, whatever `SHELL` says |
| OpenCode, Antigravity, API providers | The chosen shell if it reads POSIX commands, else bash, else `sh`. OpenCode refuses fish and Nushell itself, and Patchwork's own agent calls its tool `bash` |

On Windows every agent gets the chosen shell. Hook commands run in the user's shell, or
bash when it is fish or Nushell. The terminal panel always runs the chosen shell.

## Claude Code (`claude`)

| | |
| --- | --- |
| Detect | `claude --version`, then `claude auth status`, whose JSON says whether and how it is signed in. Home is `$CLAUDE_CONFIG_DIR` or `~/.claude`. |
| Default model | `$ANTHROPIC_MODEL`, else `model` in `~/.claude/settings.json`. |
| Run | `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-mode <mode> --permission-prompt-tool stdio [--resume <session>] [--model <m>] [--effort <e>] --system-prompt-snapshot off --append-system-prompt <installed shells, then the system prompt from Settings → Providers>` |
| Access modes | Supervised `manual`, Auto-accept edits `acceptEdits`, Auto `auto`, Full access `bypassPermissions`. |
| Prompt | A stream-json `user` line on stdin, with images as base64 blocks. stdin stays open for the turn. |
| Output used | `stream_event` text and reasoning deltas; `assistant` tool calls, token usage, and synthetic command output; `user` tool results; `system` init (session id) and the task events `task_started`, `task_updated`, `task_progress`, and `task_notification`; `rate_limit_event` (usage limits); `result` (end of turn, errors). `TodoWrite` becomes the plan, edit tools become touched files, `Task`/`Agent` calls become subagents. |
| Approvals | `control_request` `can_use_tool` becomes an Allow / Deny request, answered with a `control_response`. In Full access every request is allowed at once, except `AskUserQuestion`. |
| Questions | `AskUserQuestion` arrives as `can_use_tool` in every mode. The answers go back in `updatedInput.answers`, by question text. |
| Permission rules | A `PreToolUse` hook from `--settings` runs Patchwork's binary before every `Bash`, `Edit`, `Write`, `MultiEdit`, `NotebookEdit`, `Read`, `Glob`, `Grep`, `LS`, `WebFetch`, and MCP call, and asks the relay. It is installed on every turn, and the rules are read at each call: a rule saved or changed mid-turn decides the calls after it, and answers one already held. It is also the only way to stop a call in full access, which auto-approves every tool before `can_use_tool` is consulted. |
| Steer | A `user` line with `"priority": "now"`, taken at the next tool boundary. |
| Subagents | Stopped with a `stop_task` control request. |
| Goals | `/goal <objective>` and `/goal clear` are sent as messages and handled by Claude; its `Goal set` / `Goal active` / `Goal cleared` replies and `Stop hook feedback` checks are read from the stream. Whether a goal was met is read from the session transcript, `~/.claude/projects/*/<session>.jsonl`. |
| Compaction | `/compact` is sent as a message, when the user sends it. |
| Import | Sessions in `~/.claude/projects/<folder>/*.jsonl`: titles, user and assistant text, session id, and folder. |
| Usage limits | The OAuth token from `~/.claude/.credentials.json` (or the macOS keychain), sent to `api.anthropic.com/api/oauth/usage` and `/profile`; during a turn, `rate_limit_event` updates them. The token is never refreshed or written. |
| Accounts | Each added account is a config folder, given to its `claude` processes as `CLAUDE_CONFIG_DIR`, with the variables that would sign it in elsewhere or move it to another provider removed (`CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL`, `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX`, `CLAUDE_CODE_USE_FOUNDRY`). Before each launch, `oauthAccount.accountUuid` in the folder's `.claude.json` is compared with the one it had when it was added; a turn that would run on another account is refused. |

## Codex (`codex`)

| | |
| --- | --- |
| Detect | `codex --version`, then `codex login status`. Home is `$CODEX_HOME` or `~/.codex`. |
| Default model | `model` in `~/.codex/config.toml`, or in its selected `profile`. |
| Run | `codex app-server`, spoken to in JSON-RPC over stdin and stdout: `initialize`, `initialized`, then `thread/start` or `thread/resume` (with the saved thread id), then `turn/start` with the prompt, attachments, model, and effort. |
| Access modes | Sent with `turn/start` as approval policy / sandbox: Supervised `untrusted` / `readOnly`, Auto-accept edits `on-request` / `workspaceWrite`, Auto `on-request` / `workspaceWrite` with Codex's own reviewer, Full access `never` / `dangerFullAccess`. |
| Output used | `item/started` and `item/completed` for messages, commands (with their output), MCP calls, web searches, and file changes; `item/reasoning/summaryTextDelta` (reasoning); `turn/started`, `turn/plan/updated`, `turn/completed`, `error`; `thread/goal/updated` and `thread/goal/cleared`. Token usage is not read from the stream. |
| Approvals | `item/commandExecution/requestApproval` and `item/fileChange/requestApproval`, answered `accept` or `decline`. Any other request is refused. |
| Permission rules | A `PreToolUse` hook runs Patchwork's binary before every `Bash`, `apply_patch`, and MCP call and asks the relay. It is installed on every turn, whether or not a rule guards anything yet, and the rules are read at each call: a rule saved or changed mid-turn decides the calls after it, and answers one already held. |
| Questions | `item/tool/requestUserInput`, answered with the picks by question id. |
| Steer | `turn/steer` with the running turn's id. Without one, the message waits for the next turn. |
| Goals | `/goal` commands become `thread/goal/set`, `get`, and `clear`. A new goal is set paused, its first turn starts, and then it is set active. When a turn ends with the goal active, stdin stays open 5 seconds so Codex can start its next turn itself. **Stop** first sets the goal paused. |
| Import | Rollouts in `~/.codex/sessions/**/*.jsonl` and titles from `~/.codex/session_index.jsonl`. |
| Usage limits | The newest `token_count` rate limits in the most recent rollout files. Nothing is fetched. |

## Antigravity (`agy`)

| | |
| --- | --- |
| Install | **Settings** can install it: Patchwork downloads `https://antigravity.google/cli/install.sh` (or `install.ps1` on Windows) and runs it with `--dir ~/.config/patchwork/clis`. That copy is used before one on `PATH`. |
| Detect | `agy --version`, then an `agy acp --stdio` probe (`initialize`, `session/new`, `session/close`) to read sign-in status, tier, and models (falling back to `agy models`). Sign-in runs `agy acp --login`; sign-out sends ACP `logout`. |
| Run | `agy acp --stdio [--add-dir=<hooks dir>]`, spoken to in ACP JSON-RPC over stdin and stdout: `initialize`, `session/new` or `session/resume` (with `mcpServers`), `session/set_config_option` / `session/set_mode`, then `session/prompt`. |
| Access modes | Set via ACP `session/set_mode`: Supervised `default`, Auto-accept edits `accept-edits`, Auto `auto`, Full access `auto` (with Patchwork answering prompts that still arrive). |
| Output used | `session/update` notifications for text/thought chunks, plans, tool calls and results, context usage, and `session/prompt` completion. Subagent and swarm transcripts are read read-only under `~/.gemini/antigravity-cli/`. |
| Approvals and questions | ACP `session/request_permission` becomes an Allow / Deny request or question prompt, answered over stdin. |
| Steering | Sends `session/cancel` to stop the current reply and follows with the new `session/prompt`. |
| Permission rules | A `PreToolUse` hook before every tool call, in the `.agents/hooks.json` of a per-chat folder `--add-dir` adds. Rewritten before each turn, so the rules in force decide each call as it happens. |
| Compaction | When a compact window is set, Patchwork stops the reply between tool calls via `session/cancel`, sends `/compact`, and resumes the reply. |
| Goals | `/goal <objective>` is sent as the prompt. Clearing sends "Stop the current goal." |
| Import | Conversations in `~/.gemini/antigravity-cli/conversation_summaries.db` (opened read-only) and transcripts under `brain/<id>/.system_generated/logs/transcript.jsonl`, plus earlier Gemini CLI chats under `~/.gemini/tmp/<project>/chats`. |
| Usage limits | `agy -p /usage --output-format json`. |

## OpenCode (`opencode`)

| | |
| --- | --- |
| Install | Not installed by Patchwork. `opencode` on `PATH` or in the usual install folders is used, else `~/.opencode/bin/opencode`, where its installer puts it. |
| Detect | `opencode --version` (`1.19.4`, or `v2.1.3` for 2.x). Its free models need no account, so an installed CLI counts as signed in; other providers are added with `opencode auth login`. |
| Models | `opencode models`, one `provider/model` per line. |
| Run (2.x) | Each turn starts Patchwork's own binary with `--opencode-bridge` (`crates/patchwork-runtime/src/providers/opencode/bridge.rs`). The bridge starts a private `opencode serve --hostname 127.0.0.1 --port 0` in the task's folder, with `PWD` set to it and a password it generates in `OPENCODE_PASSWORD`, and stops it when the turn ends. It creates or resumes the session (`POST /api/session`, `GET /api/session/<id>`, then `POST .../model` and `.../agent`), writes its permission rules (`PATCH /api/session/<id>`), subscribes to `GET /api/event`, and sends the message (`POST /api/session/<id>/prompt`, with images as `files`). The turn's first stdin line is the turn; later lines are approval answers and steering messages. |
| Run (1.x) | `opencode run --format json --thinking [--auto] [--agent plan] [--session <id>] [--model <provider/model>] [--variant <effort>] [--file <image>]... -- <prompt>`. The prompt is an argument and stdin is closed, since `run` otherwise waits to read it. |
| Effort | 2.x sends it as the model's `variant`, 1.x as `--variant`. |
| Access modes | 2.x: every session rule names an action a permission rule can answer (`shell`, `edit`, `external_directory`, `webfetch`, MCP ids) and makes it `ask`, in every mode, so Patchwork decides each call when it arrives, by the rules in force then and the access mode. Full access and Auto also allow everything else; a tool caught in a loop stays OpenCode's own call. Plan mode denies `edit`. 1.x: Full access `--auto`; Auto-accept edits and Supervised pass the same checks in `OPENCODE_CONFIG_CONTENT`, and since a run cannot ask, an `ask` rule refuses the call and the rules are only as fresh as the launch. |
| Approvals and questions | 2.x only. `permission.asked` becomes an approval; it is answered with `POST /api/session/<id>/permission/<request>/reply` and `{"decision": "once"}` or `"reject"`. `question.asked` is answered with `.../question/<request>/reply` and the answers in order, or `.../reject`. |
| Steering | 2.x only. A message sent during a turn is posted to `/prompt` with `"delivery": "steer"`; `session.inbox.delivered` confirms it was taken. 1.x waits for the next turn. |
| Output used | 2.x, from the event stream: `session.text.delta`, `session.reasoning.delta`, `session.tool.called` / `.success` / `.failed` (the name comes from `session.tool.input.started`), `session.step.ended` (token counts), `session.execution.succeeded` / `.failed` / `.interrupted` (the turn ends). 1.x: `step_start` (session id), `reasoning`, `text`, `tool_use`, `step_finish` (token counts), `error`. |
| Not available | Slash commands, `/goal` included. |
| Import | Sessions from its SQLite database, `~/.local/share/opencode/opencode.db`. |
| Usage limits | None to show: it bills through the providers it is signed in to. |

## Background tasks

Work an agent starts that runs past its reply is listed under the message it started in until it
ends, with a stop button when the agent can stop it.

- Claude: a task is listed when it starts in the background, or when `task_updated` moves it there
  (a foreground command that overruns its timeout is moved this way). Each task is named by the
  top-level `task_id` of its `task_started`, `task_updated`, `task_progress`, and
  `task_notification`. A status in `task_updated` and the notification both end it. The CLI sent the
  status first in both captures, but either order works; each adds what it has (the notification carries the output file, which is
  empty for a subagent's own command). Progress is the line text `summary` or `description`.
  Every task the CLI reports holds stdin open until it ends, whatever its kind, because the CLI
  reports the end to the model and the turn's reply can end before it. Stopped with `stop_task`.
- Codex: a command or subagent thread still open when its turn completes is listed without a stop
  button, since Codex has no request that stops one. Its only stop is Stop, which ends the turn. It
  holds nothing open, so its turn ends with it as before. Codex does not wake the agent when one
  ends; the agent sees the result only when it polls.

Not done yet: tailing a task's output file in the UI, resuming a task by sending it a message
(`send_task_message`), keeping tasks alive across an app restart, and Monitor's per-line events.

## API providers

Not a CLI: Patchwork runs these itself, for any OpenAI-compatible Chat Completions endpoint.

| | |
|---|---|
| Configuration | `providers.json` in the config folder: each provider's id, name, preset, base URL, models, extra header names, and its system prompt, and a custom provider's logo (a PNG `data:` URL scaled to 128px), with no keys or header values. The base URL must start with `http://` or `https://`. Saving, fetching models, and each turn check it. Model ids are `<provider id>/<model id>`. |
| Keys | The vault: the `secrets` table of the database, each value sealed with XChaCha20-Poly1305 under a data key that is itself sealed in the `vault` table. The key that opens it is in the system credential store (`patchwork_system::keychain`, service `dev.patchwork.ade`, account `vault-key:patchwork`, or `vault-key:patchwork-dev` for a debug build), and nowhere else. A system without a store has no vault until a password is set in Settings, under Vault, which Patchwork opens at launch: nothing is saved before that, and the password cannot be removed there. A vault an earlier version made without a store, its key in `vault.key` in the config folder, still opens, and Settings opens at each launch until it has a password, which deletes the file. With a password set, nothing holds the key: the key is derived from the password with Argon2id (64 MiB, 3 passes, 4 lanes) and a salt in the `vault` table, and the vault stays shut on each launch until the password is entered. Setting, changing or removing the password seals every secret again under a new data key, so an earlier key opens nothing. Setting the password also makes a recovery key, shown once: 32 letters and digits (160 random bits) whose SHA-256 seals a second copy of the data key in the `vault` table's `recovery_key` column. A vault that waits for its password opens with that key under "Use recovery key", which sets a new password and makes a new key; "New recovery key" replaces it with the current password. "Lock now" there shuts the vault without quitting: running replies are stopped and idle agent processes ended, the chat apps disconnect, and keys, MCP values and terminal variables are unavailable until the password is entered. "Lock when idle" does the same once no key or mouse press has reached the window for the time chosen and no reply is running. "Lock with the screen and on sleep" (Linux, on by default) does the same when the session is locked or the computer goes to sleep: Patchwork listens for logind's `Lock` and `PrepareForSleep` signals and for a screen saver's `ActiveChanged`, and a reply that is running then ends first. The app turns off its own core dumps (`RLIMIT_CORE`), and pins the vault's key in memory so it is not written to swap. While the vault is open, every value it holds (a whole key or token of 8 characters or more; in headers, MCP values and terminal variables, the words of 16 or more with a letter and a digit) is replaced with `[REDACTED]` in the log and in a reply as it is saved. A locked vault knows no values, so it replaces none. A provider's key is the secret `<id>`, and its header values a JSON array under `<id>:headers`. Chat app credentials (`gateway:<platform>:<field>`), MCP server values (`mcp/<name>`) and terminal variable values (`terminal:env`) are kept the same way. A vault whose key is missing or wrong is never replaced: Settings says it is locked and nothing new is saved. A secret an earlier version left in the credential store (account `api-provider:<name>`) is copied into the vault at launch and when the vault is unlocked, and left where it was; "Remove old copies" in Settings, under Vault, deletes those copies in the released app. The `api-keys.json` an early version wrote in the config folder is not a store any more: at launch and when the vault is unlocked its keys are moved into the vault (one the vault already holds stays as it is) and the file is deleted, and nothing reads or writes it otherwise. A file that cannot be read or is not valid JSON is left in place, with a line in the log. A debug build has its own vault: it takes API and MCP secrets from those older places, never chat app credentials, and writes to neither. Settings shows a saved secret only under Vault, when its eye button is pressed, and a vault with a password asks for it first unless it was entered in the last five minutes; no tool an agent or a chat app has can read one. A process that is not the app (the MCP proxy, a helper) has no vault and saves to the credential store, or fails where there is none. A provider can name an environment variable instead, read from the app's environment or else the login shell's. Such a variable is taken out of the environment of every agent that does not sign in with it: Patchwork's own agent gets its key with the turn, Claude keeps `ANTHROPIC_API_KEY` and `ANTHROPIC_AUTH_TOKEN`, Codex `OPENAI_API_KEY` and `CODEX_API_KEY`, Antigravity `GEMINI_API_KEY` and `GOOGLE_API_KEY`, and OpenCode keeps them all, since it reads its own providers' keys from them. A command one of those agents runs does not see the variable either. |
| Run | Each turn starts Patchwork's own binary with `--api-bridge`, which runs Patchwork's harness (`crates/patchwork-runtime/src/harness/agent/`: the loop in `agent`, the tools in `tools`). The first stdin line carries the connection, key included, so the key is never in the arguments or environment. It posts to `<base URL>/chat/completions` with `stream: true` and the tools, runs the calls the model makes, and repeats until a reply makes none. Failed requests (429, 5xx, network), empty replies, and replies that broke off before any of them was shown are retried 3 times, after what `Retry-After` asks for (up to 60 s) or 2, 4, then 8 s, plus up to 1 s at random. A reply that sends nothing for 180 s is stopped; a long reply that keeps streaming is not. When the provider refuses a request as too long for its context (a 413, or a 400, 415, or 422 whose body names the context or prompt length, as OpenAI, DeepSeek, OpenRouter, Groq, Mistral, xAI, Fireworks, vLLM, LM Studio, and llama.cpp word it), all but the last 8 tool results are cut to a note and the request is sent again, then all but the last 2, then all of them. If it is still too long, the conversation is summarized as `/compact` does, leaving out the oldest messages until the summary request fits, and the user's latest message follows the summary word for word. Ollama does not refuse: it drops the oldest messages itself. A request refused for its images is sent again without them, with a note in their place; DeepSeek gets that note from the start, since its API takes text only. `bash` keeps at most 1 MB of each output stream, the start and the latest. A tool result over 40 KB is saved whole to `api-sessions/<id>/<call id>.txt`, and the model is shown its start and end with that path, which `read_file` and `grep` read without asking; `read_file` itself stops at a whole line under 40 KB and says where to read on. The 3rd, 5th, and 8th identical call in a row gets a note telling the model to try something else. `grep` stops at 200 matches. |
| Tools | `read_file`, `list_dir`, `glob`, `grep`, `fetch_url`, `ask_user`, `update_plan`, and, outside plan mode, `write_file`, `edit_file`, `bash` (`crates/patchwork-runtime/src/harness/tools/`). The system prompt adds the project's `AGENTS.md` or `CLAUDE.md`. |
| Sessions | The conversation is saved as JSON in `api-sessions/<id>.json` in the data folder after every reply and tool result. A save adds a line with the new messages; the file is written whole only when it is new or messages already in it changed, as after a compaction. |
| Effort | Sent as `reasoning_effort`. |
| Access modes | Full access runs everything. Auto asks only before touching paths outside the project. Auto-accept edits also asks before `bash`, and Supervised before edits and `fetch_url` too. Plan mode offers only the read-only tools and `propose_plan`. |
| Steering | A message sent during a turn joins the conversation after the current tool calls. |
| Output used | `reasoning_content` (DeepSeek) or `reasoning`, `content`, `tool_calls`, and `usage` (with `prompt_tokens_details.cached_tokens` or DeepSeek's `prompt_cache_hit_tokens`). |
| Slash commands | `/compact` summarizes the conversation and keeps the summary. No `/goal`. |
| Compacting | `/compact`, and the compact window or 80% of the model's own window, summarize the conversation. The summary is asked for after the conversation itself, with the same system prompt and tools as every request, so the provider's prompt cache covers it; when the model calls a tool instead, or the endpoint refuses, it is asked for the old way, as a quoted transcript without tools. The latest messages stay as they were, up to a fifth of the compact window and a third of the conversation, starting at a message that is not a tool result. |

## Against the official docs

Checked on 2026-10-30 against [Claude Code and the Claude API](https://platform.claude.com/docs/en/home),
the [Codex app-server and OpenAI API](https://developers.openai.com/api/docs), and the
[OpenCode v2 API](https://opencode.ai/v2/docs/api). Everything not listed here uses the documented
call. *Unconfirmed* means the docs did not say either way.

### Claude Code

Not as documented:

- **Output tokens.** Each `assistant` message's `usage` carries only the placeholder
  `output_tokens` from `message_start`; the `result` message's `usage.output_tokens` then corrects
  the turn's total. `modelUsage`, which also counts subagents and compaction, is not read.
- **Steering.** It sends `priority: "now"` with no `origin`, which the SDK documents as an
  interrupt. `origin: {kind: "human"}` reads the message in the same turn, and `next` waits for
  the next tool boundary, as this page says steering does.
- **Approvals.** `--permission-prompt-tool stdio` and the raw `control_request` shapes are not
  documented values; the allow and deny answers match the SDK's `canUseTool`.
- **Usage limits.** The `api/oauth/usage` and `/profile` endpoints and `rate_limit_event` are
  undocumented.
- **Fork** branches the session with `--resume-session-at <message> --fork-session` when the
  message has a place in Claude's own session. Otherwise it copies the messages into a new
  session, which loses the cache and the CLI's own history.

Not used yet:

- The token count before compaction on `compact_boundary`, which is read only as the end of a
  compaction, and the `get_context_usage` control request, which reports the context percentage
  and the auto-compact threshold.
- `set_permission_mode` and `set_model`, which change mode and model without a respawn; the `plan`
  and `dontAsk` modes.
- `updatedPermissions` from a request's `suggestions`, the documented "always allow".
- The interrupt receipt and `cancel_queued`, which say which queued messages a stop dropped.
- `permission_denied` messages and `permission_denials` on `result`.
- `total_cost_usd`, `tool_progress` heartbeats, `subagent_retry`, and the goal being cleared after
  an unrecoverable error.

Unconfirmed: whether any structured goal event exists. Not passed: `--thinking-display summarized`,
which holds back a reply's text after a think and sends it in one burst as the think ends.

### Codex

Not as documented:

- **Reply text.** It is read only from `item/completed`, so a reply appears whole;
  `item/agentMessage/delta` streams it.
- **Usage limits.** They are read from rollout files on disk, not `account/rateLimits/read` and
  `account/rateLimits/updated`, which also give per-model buckets.
- **Models.** They come from `codex debug models`, not `model/list`, which gives each model's
  efforts, default and input types. `model/list` may not carry the context window (unconfirmed).
- **Subagents.** They are read from `subAgentActivity` items, which the docs do not list; the
  documented item is `collabToolCall`.
- **Approval policy.** It is sent as `on-request`, while the docs spell it `onRequest`.

Not used yet:

- `acceptForSession` and `acceptWithExecpolicyAmendment` on approvals. `item/permissions/requestApproval`
  and `mcpServer/elicitation/request` are refused.
- `thread/fork`, `thread/revert`, and `review/start`.
- `thread/backgroundTerminals/list` and `terminate`, which would let background tasks be stopped.
- Reasoning section breaks (`summaryPartAdded`), raw reasoning (`textDelta`), and `tokenBudget` on
  `thread/goal/set`.

Unconfirmed: `developerInstructions` on `thread/start`, `approvalsReviewer`, and the
`<proposed_plan>` convention.

### OpenCode

Every route Patchwork calls exists with the documented method and body. Not as documented:

- **Questions.** `question.asked` and its reply routes are not in the v2 docs, which use forms
  (`form.created`, `POST .../form/{id}/reply`). Both are handled.
- **Plan.** It is read from the `todowrite` tool's input; the docs list no todo route or event.
- **Event stream.** A dropped `/api/event` stream fails the turn. The documented
  `/api/experimental/session/{id}/log?after=` resumes from a cursor.

Not used yet:

- Child sessions (`parentID`), so subagents are not shown.
- `fork`, `revert`, `diff`, and the steering inbox (cancel or re-queue, `delivery: "queue"`).
- `always` and a message on permission replies, and saved permissions.
- `session.usage.updated` and `cost`, and `step.failed`.
- `GET /api/agent`, `/api/model` and `/api/provider`.

Unconfirmed: the event field names Patchwork reads (`tokens`, `delta`, the tool events), and
whether OpenCode's own automatic compaction runs alongside Patchwork's.

### API providers

They speak only Chat Completions. For OpenAI's reasoning models the docs point to the Responses
API instead. Through Chat Completions those models return no reasoning text, and their reasoning
is not carried across tool calls. Since GPT-5.4 they also reject tools with any effort but `none`,
and every turn sends tools. No provider speaks Anthropic's Messages API, so thinking signatures,
`pause_turn`, prompt caching, and server-side compaction are out of reach.

## T3 Code

Imports only: `~/.t3/userdata/statev2.sqlite` is opened read-only, and its Claude and Codex
threads are copied in with their session ids, so follow-ups resume the original CLI session.
