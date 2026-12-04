# Architecture

## Repo layout

The repo is a Cargo workspace. `apps/` holds only the runnable targets, which are thin shells.
Every library crate is under `crates/`, ordered by layer (see [layers.md](layers.md)). GPUI comes
from crates.io through Longbridge's `gpui-kit`, which bundles GPUI, gpui-base and gpui-component;
`use gpui::...` resolves to it.

### Applications (`apps/`)

- `apps/desktop` (`patchwork`, default workspace member) — the native window, drawn with GPUI. It
  calls `Core` directly and applies its agent events on the UI thread.
  - `src/main.rs` — opens the core, starts the server phones connect to, background tasks, and the
    window
  - `src/window.rs` — the `Workspace`: the window's state, its regions, and the constructor. It
    holds the chat's `ChatUi`, derefs to it, and implements `ChatWindow` for the chat feature
  - `src/nav/` — `Page`, `View` and `Place`; back and forward and the place saved for the next
    launch (`history.rs`); opening a chat, a chat looked in on, or a page (`open.rs`)
  - `src/panels/` — the window's frame and keys, and its panels: `panels.home`, `panels.chat`,
    `panels.details` and `panels.dock`
  - `src/screens/` — one file per feature crate (`sidebar.rs`, `chat.rs`, `agents.rs`, `canvas.rs`,
    `orchestrator.rs`, `source_control.rs`, `usage.rs`, …) that makes its view,
    implements its host trait over the `Workspace`, and does what its events ask
  - `src/bars.rs`, `src/dialogs.rs`, `src/shortcuts.rs`, `src/updates.rs` —
    the toolbar and activity bar, the dialogs, what shortcuts and menus do, the update card
    and restart
  - `src/row_menu/`, `src/machines.rs` — the sidebar rows' context menu and the machines view
- `apps/android` (`patchwork-android`) — the Android client, a GPUI app that connects to a running
  Patchwork. It runs on `crates/loom/loom-android`, GPUI's Android backend, and is built
  into an APK by `scripts/cargo-android`. It reads `patchwork_client::Session`, draws with
  the design and view crates, and never links the engine.
  - `src/app.rs` — loads the shared fonts and theme and opens the window
  - `src/nav.rs` — the root view, which switches between the `mobile_*` crates' screens on their
    events
- `crates/patchwork-services/src/bin/patchwork-remote` (`patchwork-remote`) — helper binary copied to SSH hosts to run agents, their hooks,
  and their relays remotely. It is a binary of `patchwork-services`, built with `--no-default-features`, so it links only the
  `platform` and `harness` modules and the providers the harness runs.

### Features (`crates/patchwork-features/`)

One crate per screen area. Each takes an `Rc<dyn …Host>` for what it reads from the window and
emits an event enum for what it asks the window to do; shared data comes from `AppState`. A
feature depends on no other feature and reaches the core only through
`patchwork_client::local::core`.

- `desktop_sidebar` (`patchwork-desktop-sidebar`) — projects, tasks, archived chats, and issues
- `desktop_chat` (`patchwork-desktop-chat`) — the chat: the transcript, the panes and tabs, the
  strips above the composer, and the composer (draft, pickers, chips, menus, and sending). Its
  state is `ChatUi`; what it needs from the window is the `ChatWindow` trait (`window.rs`), and its
  code is extension traits over any `ChatWindow`, re-exported by `prelude.rs`
- `desktop_agents` (`patchwork-desktop-agents`) — an agent's home page and its details
- `desktop_orchestrator` (`patchwork-desktop-orchestrator`) — the orchestrator page and its
  backdrop
- `desktop_canvas` (`patchwork-desktop-canvas`) — the file panel beside the chat: code, diffs, and
  plans
- `desktop_dock` (`patchwork-desktop-dock`) — the tabbed dock under the chat: terminals, the Output
  log, and the screen
- `desktop_source_control` (`patchwork-desktop-source-control`) — the commit box, changed files,
  and commit graph
- `desktop_usage` (`patchwork-desktop-usage`) — the sidebar's Usage button and plan limits popover
- `desktop_settings` (`patchwork-desktop-settings`) — Settings dialog, its panes, and the
  background picker
- `desktop_search` (`patchwork-desktop-search`) — command palette and search modal
- `desktop_onboarding` (`patchwork-desktop-onboarding`) — first-run setup flow
- `desktop_dialogs` (`patchwork-desktop-dialogs`) — workspace dialogs (`add_project`,
  `credential`, `granular`, and `interrupted`)
The phone's crates sit together in `crates/patchwork-features/mobile/`:

- `mobile_chat` (`patchwork-mobile-chat`) — the phone's chat screen, its turn rail and voice
  mode, and the approvals screen
- `mobile_drawer` (`patchwork-mobile-drawer`) — the phone's menu drawer and lists: projects, a
  project's chats, archived chats, and search
- `mobile_settings` (`patchwork-mobile-settings`) — the phone's settings screen and frame-rate HUD
- `mobile_pairing` (`patchwork-mobile-pairing`) — the phone's pairing screen and QR scanner
- `mobile_shared` (`patchwork-mobile-shared`) — not a feature: what the phone's features share
  (controls and list rows, the overlay with its menus and usage card, row actions, the version
  check and installer, preferences, pull to refresh, times, and the app's globals). The phone's
  crates build without the client's `local` feature

### Design (`crates/patchwork-ui/`)

One crate, `patchwork-ui` (`patchwork_design_theme` in code), with a module per part. Its design
modules are domain-free drawing shared by every app's features. None of them knows about a window
or reads `patchwork-domain` or an engine crate.

- `icons` — build-time packed, compressed SVG icon pool (`icons.pack`),
  the compile-time typed `IconName` registry (with debug-mode disk reload), and drawing an icon
- `theme` — palette, sizes, fonts, the in-scheme wrapper, and the
  embedded assets the window loads
- `tasks` — view task helpers: work off the UI thread, timers, and the
  file picker
- `text` — Markdown layout, syntax highlighting, selectable text, and
  formatting
- `editor` — multi-line text area and composer editor
- `backgrounds` — animated backdrops, ambient scenes, and
  background presets

### Views (`crates/patchwork-ui/`)

Modules of `patchwork-ui` drawn from Patchwork's data. They may read `patchwork-domain`, never the
client or the core.

- `logos` — agent, platform and API provider logos for the kinds in
  `patchwork-domain`
- `chat` — transcript pieces drawn from data alone: turn contents, turn
  splitting, note pills, the usage line, sigils, pills, attachment chips, and chat drag payloads
- `actions` — the desktop's actions and the app title

### Engine and platform crates (`crates/`)

The engine is one crate, `crates/patchwork-services` (`patchwork_services`), with one module per
part. Its default `engine` feature holds every module but `platform`, `harness` and the providers
the harness runs; the SSH helper builds without it.

- `crates/patchwork-domain` (`patchwork-domain`) — plain domain types shared by the engine, the
  client, and the views: chats, messages, agents, providers, platforms, and settings values. Its
  `themes` module holds theme and scene files as data.
- `crates/patchwork-services/src/platform` (`patchwork_services::platform`) — the user's machine, with no knowledge of
  chats or providers: processes and their environment, login shells, paths (`files/dirs.rs`),
  opening files on the desktop, the system credential store (`keychain`: Secret Service through
  `oo7` on Linux, `keyring` elsewhere), machines reached over SSH (`ssh/`), and the shared `Error`.
- `crates/patchwork-services/src/lifecycle` (`patchwork_services::lifecycle`) — app lifecycle: signed updates
  (`updates/release.rs`), restarts, crash containment, and logging.
- `crates/patchwork-protocol` (`patchwork-protocol`) — the typed methods, pushes and frames
  Patchwork's server and its clients exchange.
- `crates/patchwork-socket` (`patchwork-socket`) — how a websocket's thread sleeps until the
  other side sent something or another thread has something for it to send, which the server's
  sockets and `RemoteTransport` both wait with, so neither wakes on a timer.
- `crates/patchwork-client` (`patchwork-client`) — what features read. `Session`, kept from
  protocol pushes through a `Transport` (`RemoteTransport` over a websocket), is what the phone
  draws. The transport numbers every frame as it came, so a list loaded while pushes arrive is
  put in the order the Patchwork sent them; a push that never came reloads the lists, and a
  lost connection is connected again, at once and then with a growing wait. With the `local` feature, `AppState` (settings, chats, projects, agents, chat
  apps) and `GitModel` are kept current from an in-process `Core` for the desktop, and
  `local::core` re-exports the core, the server and the gateway for the features.
- `crates/loom/loom-android` (`loom-android`) — GPUI's platform on Android:
  the activity's looper, input, fonts, and a Vulkan surface through wgpu.
- `crates/patchwork-services/src/vault` (`patchwork_services::vault`) — encrypted secret vault (XChaCha20-Poly1305,
  Argon2id passwords, and recovery keys).
- `crates/patchwork-services/src/git` (`patchwork_services::git`) — git repository operations, hunk staging, conflict
  resolution, and askpass helpers.
- `crates/patchwork-services/src/providers/core` (`patchwork_services::providers::core`) — shared agent provider schema, capability
  flags, CLI discovery, probing, and diagnostics.
- `crates/patchwork-services/src/providers/acp`, `crates/patchwork-services/src/providers/api`, `crates/patchwork-services/src/providers/claude`, `crates/patchwork-services/src/providers/codex`,
  `crates/patchwork-services/src/providers/antigravity`, `crates/patchwork-services/src/providers/opencode` (`patchwork_services::providers::*`) — per-provider
  CLI/API discovery, configuration, model catalogs, probing, and bridges.
- `crates/patchwork-services/src/harness` (`patchwork_services::harness`) — Patchwork's own API-provider agent loop
  (`agent/`) and built-in tools, and the helpers its binary runs as: the permission and prompt
  hooks, the MCP proxy, and the relays, on this machine or an SSH host.
- `crates/patchwork-services/src/sidecars` (`patchwork_services::sidecars`) — the machines beside the core: the
  integrated terminal (`terminal/`) and the computer itself (`computer/`).
- `crates/patchwork-services/src/core` (`patchwork_services::core`) — the core backend module with no UI dependency:
  - `mod.rs` — the module list, `Core`, and how it opens. Every other module is one domain,
    holding its wire types, its `impl Core` operations, and its logic:
  - `chats/` — chats, messages, and chat tools (`tools.rs`); `projects/` — projects, their
    folders, and file watching (`watch.rs`); `settings/` — app settings; `agents/` — custom
    agents
  - `provider/` — provider turn wiring, hooks, and parsing built on top of `crates/patchwork-services/src/providers/*`
  - `orchestration/` — runs turns, grouped by feature: `turn/` (the `Runner`, starting and
    ending a turn, its process, turns cut off by a restart), `messages/` (sending, steering, and
    queueing), `output/` (reading agent output into agent events and streaming them), `approvals/`,
    `changes/` (which files each reply changed, and per-turn checkpoints), `tasks/` (background
    tasks and subagents), `capabilities/` (chat-app dispatcher capabilities), and `goal.rs`
  - `permissions/` — approval rules and the permission hook Codex and Antigravity run
  - `extensions/` — user extensions: `agents.rs`, `skills.rs`, and hook bundles (`hooks/`)
  - `persistence/` — SQLite store (`store.rs`) and schema migrations (`migrations/mod.rs`)
  - `gateway/` — the core's side of the chat apps: pairings and bindings (`records.rs`),
    personalities, credentials, and the runs they start
  - `checks/` — post-turn project check detection, execution, and failure parsing
  - `accounts/` — Claude accounts beside Claude Code's own: a config folder each, given as
    `CLAUDE_CONFIG_DIR`, a chat's account in `app_state`, and signing a new folder in
  - `leases/` and `orchestration/approvals/clash.rs` — what each chat is writing, taken in the
    permission hook, so two chats in one folder don't overwrite each other
  - `board/` — a project's task board, which its chats add to and claim from
  - `rooms/` — shared chats: one chat whose replies come from several accounts, each with its
    own session, handed over by `@name`
  - `merge_queue/` and `worktree/queued.rs` — tasks merged into their project one at a time,
    with the project's branch brought in and its checks passing
  - `desktop/` — Claude Desktop windows in shared chats: their config, the MCP server they
    start (`--desktop-bridge`), and its tools
  - `import/`, `usage/`, `costs/`, `scheduled/`, `themes/`,
    `source_control/`, `worktree/`, `vault/`, `updates/`, `logging/`,
    `events.rs`, `backgrounds.rs`, `notifications.rs`, `service.rs`
- `crates/patchwork-services/src/server` (`patchwork_services::server`) — the server phones and browsers connect to: the
  listener, HTTP and websocket, pairing and scopes, `requests.rs` (the `Handler` answering
  protocol methods over `Core`) and `events.rs` (the pushes each core event sends). The
  listener's pusher sends a chat or a streaming message only when it changed, and to a client
  with the `DELTAS` feature only the text a streaming message gained (`message.appended`).
- `crates/patchwork-services/src/gateway` (`patchwork_services::gateway`) — chat app connections (Telegram, Discord,
  Slack, Matrix, Mattermost, Signal, QQ), inbound routing, outbound replies, and handoff.

## Data model

Everything the sidebar shows comes from one SQLite database, `patchwork.db`, in the data folder. The store loads it into memory at startup and writes each change through before it is visible (`crates/patchwork-services/src/core/persistence/store.rs`).

| Table | What it holds |
| --- | --- |
| `settings` | App settings as JSON: theme, connected agents, integrations. |
| `projects` | One row per project folder: `name`, `path` (unique), and `position` for sidebar order. |
| `folders` | Sub-folders inside a project: `project_id`, `name`, `position`. Organisation only; no directory is created on disk. |
| `chats` | Tasks and chats. `project_id` NULL makes it a chat. `folder_id` NULL puts it at the top level of its project. `session_id` lets the agent resume. |
| `messages` | The messages of each chat, with text, tool calls, plan, file changes, approvals, attachments, and what the project's checks made of the turn. |
| `scheduled_tasks` | Prompts that start a task on a schedule: its shape as JSON, the project, agent and access mode to run with, and when it last and next runs. |
| `app_state` | Small key/value state that is not settings, such as the chat that was open last. |

Where a chat runs:

- **Task:** in its own git worktree, which its first turn makes with `git worktree add -b patchwork/<id>` into `.patchwork/worktrees/<repo>-<id>` in the project's repository (kept out of `git status` by the repository's `info/exclude`; a project on an SSH host keeps them in the host's Patchwork folder), unless the project edits in place, isn't a git repository on this computer, or the turn only plans. The task's `app_state` key `worktree:<id>` records it; a fork and the subagents work in their task's worktree unless the settings give a fork its own. If making it fails, that turn runs in the project's `path` and the task shows why. Once a task has a worktree, it never works in the project's `path` instead: a turn whose worktree can't be used or made again doesn't start, and checkpoints and Source Control refuse while it is gone.
  - **Moved:** worktrees an earlier version made under the app's local data directory are moved into their repository's `.patchwork/worktrees` by the hourly cleanup, with `git worktree move`, once their task is idle. A moved task's next message starts a new agent session, sent the transcript.
  - **Parked:** cleanup removed the folder and kept the branch, by the settings' rule or because it found the folder deleted or git's record of it gone. The next turn makes it again from its branch at the same path.
  - **Broken:** the folder is there but isn't linked to its repository, and `git worktree repair` can't link it. Nothing commits in it, removes it, or makes it again until the user moves the folder away.
  - **Deleted task:** what it hadn't committed is committed to its branch, then the folder goes while no other task shares it, if the settings remove worktrees with deleted tasks. The branch goes only once the project, or the remote's default branch, has all of it.
  - **Settled:** an idle, clean worktree whose branch landed on the default branch, by its changes or a merged pull request into it, has its branch moved there.
- **Chat:** in `chats/<chat id>` under the app's local data directory (`app_local_data_dir`). The folder is deleted with the chat.

Sidebar order is the `position` column. A new chat gets `-created_at`, so the newest is first until it is dragged. Dropping rows calls `reorder_chats`, which numbers that list `0..n`.

Schema changes go in as a new entry appended to `MIGRATIONS` in `crates/patchwork-storage/src/migrations/mod.rs`. Never edit one that has shipped.

## File changes

The open project is watched for changes, and the UI never polls git.

- **Watching** (`crates/patchwork-services/src/core/projects/watch.rs`). On Linux, inotify watches one folder at a time, so its `linux` module adds a watch for each folder git keeps. On macOS and Windows, FSEvents and ReadDirectoryChangesW cover a whole tree with one watch, so its `tree` module watches the project root. On every platform, its `Filter` drops paths git ignores, `node_modules`, `target`, and everything in `.git` below its top level. The top level is kept because commits, staging, and checkouts change it.
- **Refreshing.** Events are merged until 250 ms pass without one, or for at most 1 s. Then `Core::watch_project` runs one `git status`. It runs one `git diff HEAD --numstat` for line counts only when a tracked file changed. The result goes to the UI as a `project-changed` event. Git runs with `GIT_OPTIONAL_LOCKS=0`, so its own reads do not rewrite `.git/index` and trigger another refresh.
- **Which files a reply changed** (`crates/patchwork-services/src/core/orchestration/changes/attribution.rs`).
  - **Edit tools.** They name their files, and those files are listed as soon as the tool reports them.
  - **Other changes.** Changes made any other way, such as a shell `rm`, are found by comparing `git status` with how it stood when the reply started.
  - **Who made a change.** No platform reports which process wrote a file. A change therefore counts only if it happened while one of the reply's calls that could write it was running:
    - A read or search call writes nothing.
    - An edit writes only the files it names.
    - A shell command can write anything, and a background command keeps that window open until it ends. Each window gets 1 s of grace after it closes, because FSEvents can report late.
  - **Two replies at once.** A file that two replies could claim goes to the reply whose call named it: an edit of that file, or a command that mentions its path or name. When two shell commands could both have written it and neither names it, it goes to neither rather than to both: one file under two replies reads as work each of them did. It still shows in the sidebar's Changes view, which lists the project as git sees it.
  - **Late reports.** Some agents report a call only after it finishes. OpenCode in `run` mode is one, and it gives the call's real start time. A change that no call covers yet is held until one does, or until the reply ends.
  - **Projects that are not open.** Their files are not watched, so their replies are settled by the `git status` comparison alone when the turn ends.
- **What attribution still cannot separate.** These cases would need the writing process's ID:
  - A file the user saves while the agent's shell command is running.
  - Which of two replies' concurrent shell commands wrote a file when neither names it, so neither reply lists it.
  - Writes from a process an agent left running outside a tool call and outside a background task it reported.
- **Deleted files.** The reply's file list and the Changes view strike these through. A file with a git status of `deleted` shows its line counts. A deleted file git never tracked has no status, so the UI asks `missing_files` and labels it "Deleted".

## Checks

A reply can say whether the project's own tests still pass, so a change is judged by something
other than how it reads. It is off by default and turned on in Settings → Checks
(`Settings::checks`), because running a test suite after every task is the user's call, not the
app's. There is one default for projects that have not answered, and a project can answer for
itself: a suite too slow to run every time can be off while the others are on.

- **What runs** (`crates/patchwork-services/src/core/checks/detect.rs`). The first of: a `check` script in `package.json`, else its `test` script, run with the package manager the lockfile names when that tool is installed; `cargo test`; `python -m pytest`; `go test ./...`; a Makefile's `check` or `test` target; `mix test`. A project with none of them has nothing to check, and its replies show no card at all.
- **When** (`crates/patchwork-services/src/core/orchestration/turn/end.rs`). When a turn finishes with `Complete` and its reply changed at least one file. A stopped or failed turn changed nothing to judge.
- **How** (`crates/patchwork-services/src/core/checks/run.rs`). Through the same shell an agent's commands run in, in the project folder, with `CI=1` and colour off. Output keeps its last 16 KB; the process group is killed at 5 minutes, and that is never a pass.
- **What it means** (`TurnChecks` in `crates/patchwork-services/src/core/chats/messages.rs`). `passed`, `failed`, `timedOut`, or `notRun`, with the command, how long it took, one `CheckFailure` per thing that failed (`crates/patchwork-services/src/core/checks/parse.rs` reads cargo's, Node's, Jest's, Vitest's, pytest's and Go's shapes), and the tail of the output. A check that did not finish is `timedOut` or `notRun`, never `passed`. A check left running when the app closed is `notRun` at the next start (`turn/recovery.rs`).
- **What a reply shows** (`crates/patchwork-features/desktop_chat/src/transcript/reply/checks.rs`). Under the files a reply changed: the outcome, each failure by name, and the output behind a disclosure. Its button runs the command again; its footer turns the project's checks on or off without leaving the chat. A reply shows a card only when checks ran or are running for it, so with them off there is no card at all: the switch is in Settings → Checks, which is one place to look rather than a card in every reply saying it did not check. The result arrives as a `checksRecorded` event, saved on the message like an approval.
- **Asking another way**. The command palette's "Run checks for the open task" runs them for the reply on screen, whether or not the project has them on, and the card it produces is where they can be turned on.

## Approvals and questions

An agent that wants permission, or an answer, sends a request the turn then waits on
(`crates/patchwork-services/src/core/orchestration/approvals/`). The user's answer normally goes back down the
process's stdin, or through the hook waiter, and the turn carries on.

- **When no turn is waiting** (`answer.rs`, `answer_in_new_turn`). The app closed under the request,
  or the reply it belonged to was stopped, and the request is still on screen above the composer.
  The answer is recorded on the stored approval either way, so the card stops asking. For a
  question, its answer is also sent as a message from the user — "My answer to …: …" — which starts
  a new turn. The agent it reaches may be a new session, which is why the answer repeats the
  question it belongs to.
- **A permission request is not resent.** There is no call left to allow, so answering one only
  records the answer.

## Config location

`crates/patchwork-services/src/platform/files/dirs.rs` splits Patchwork's files by who owns them, each in a `patchwork` folder inside the platform's own:

| Holds | Linux | macOS | Windows |
|---|---|---|---|
| Config: what the user edits, `skills/`, `agents/`, `hooks/`, `personalities/`, `mcp/` (one `<name>.json` per MCP server), `providers.json` | `~/.config/patchwork` | `~/Library/Application Support/patchwork` | `%APPDATA%\patchwork` |
| Data: what Patchwork keeps, `patchwork.db` and `api-sessions/` | `~/.local/share/patchwork` | `~/Library/Application Support/patchwork/data` | `%LOCALAPPDATA%\patchwork` |
| Cache: what Patchwork rebuilds, `launch/<cli>/` (the skills, agents and hooks each CLI is launched with), `mcp-cli-tools.json`, `screenshots/` | `~/.cache/patchwork` | `~/Library/Caches/patchwork` | `%LOCALAPPDATA%\patchwork\cache` |
| State: `mcp-relay.json` | `~/.local/state/patchwork` | the data folder | the data folder |
| Logs, one folder per launch | `~/.local/state/patchwork/logs` | `~/Library/Logs/patchwork` | `%LOCALAPPDATA%\patchwork\logs` |

macOS has one folder for config and data, and Windows one for data and cache, so the second is a subfolder of the first. Chats' scratch folders and pasted images stay in the app-identifier data folder.

On launch, `Dirs::adopt_old_layout` moves what older versions kept in the config folder to its new folder and deletes what nothing reads any more; something already in its new place wins. Patchwork also moves its database from the older `~/.config/dev.patchwork.ade` folder, and converts any older `settings.json` / `threads.json` into the database, keeping them as `*.json.bak`.
