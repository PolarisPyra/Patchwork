# Architecture

How the repo is laid out, which crate may depend on which, and where to look for a given piece.
The sections after the layout cover the data model, file watching, checks, approvals and the
config folders.

## Where to find X

| Looking for | Go to |
| --- | --- |
| The desktop binary's `main` | `apps/desktop/src/main.rs` (calls `patchwork_app::run`) |
| The window, its panels and navigation | `crates/patchwork-app/src/`: `window.rs`, `panels/`, `nav/`, `screens/` |
| A desktop screen (sidebar, chat, dock, settings, …) | `crates/patchwork-app/src/<area>/` |
| The phone app | `apps/android/guest/` (Rust) and `apps/android/host/` (Kotlin) |
| Colors, sizes, fonts, icons, shared widgets | `crates/patchwork-ui/src/` (`theme/`, `tokens/`, `icons/`) |
| Plain data types (chats, messages, providers, settings) | `crates/patchwork-domain/src/` |
| What the screens read (`AppState`, `Session`) | `crates/patchwork-client/src/` |
| The engine: chats, turns, approvals, projects | `crates/patchwork-services/src/core/` |
| Running a turn | `crates/patchwork-services/src/core/orchestration/turn/` |
| A provider's CLI wiring | `crates/patchwork-services/src/core/provider/<name>/` and `src/providers/<name>/` |
| The SQLite store | `crates/patchwork-services/src/core/persistence/store/` |
| Schema migrations | `crates/patchwork-storage/src/migrations/` |
| The server phones connect to | `crates/patchwork-services/src/server/` |
| The wire protocol | `crates/patchwork-protocol/src/` |
| Chat apps (Telegram, Discord, …) | `crates/patchwork-services/src/gateway/` |
| Processes, paths, SSH, the keychain | `crates/patchwork-runtime/src/platform/` |
| Patchwork's own agent loop and hooks | `crates/patchwork-runtime/src/harness/` |
| The SSH helper binary | `crates/patchwork-runtime/src/bin/patchwork-remote/` |
| GPUI on Android | `crates/loom/loom-android/` |

## Changing the composer

The desktop entry point is `crates/patchwork-app/src/chat/composer/`. The editor in
`crates/patchwork-ui/src/editor/` owns text input, selection and undo. Keep task and
provider behavior in the composer and client so other text fields stay independent.

| Change | Starting point |
| --- | --- |
| Desktop writing surface and expansion | `layout.rs`, `footer.rs` and `draft.rs` in the desktop composer |
| File mention ranking | `sigil_menu/commands.rs` builds candidates on the worker launched in `sigil_menu/open_menu.rs` |
| Prompt recall and attachment restoration | `recall.rs` in the desktop composer |
| Empty drafts and send, queue or steer intent | `crates/patchwork-client/src/composer.rs` |
| Local commands, answers and queued overrides | Desktop composer `send.rs` |
| Remote upload readiness and retry | `apps/android/guest/screens/chat/composer/send.rs` |
| Remote turn dispatch | `crates/patchwork-client/src/ops/turns.rs` |

Desktop handles answers and the shortcut for steering an already queued message before
ordinary submission. Android counts only ready uploads and selected chat context and
queues follow-ups while a turn runs. Keep these platform decisions at the call sites.

## Layers

Each layer depends only on the ones above it.

1. **Data and protocol** (`crates/patchwork-domain`, `crates/patchwork-protocol`): plain serde
   types (chats, messages, agents, providers, settings values, theme files) and the typed
   methods, pushes and frames a client and the server exchange. No GPUI, no I/O.
2. **Runtime** (`crates/patchwork-runtime`): what runs agents on a machine, with no knowledge of
   chats or storage. `platform` (processes, login shells, paths, opening files, the credential
   store, SSH), `harness` (Patchwork's own API-provider agent loop, its built-in tools, the
   permission and prompt hooks, the MCP proxy and the relays), and the providers the harness runs
   (`providers::{core, claude, opencode}`). Its binary, `patchwork-remote`, is the helper
   Patchwork copies to SSH hosts, so this crate stays small enough to cross-compile for them.
3. **Engine** (`crates/patchwork-services`, plus `crates/patchwork-storage` for the schema and
   `crates/patchwork-socket` for socket wake-ups): everything else with no UI. It re-exports
   `platform` and `harness` from the runtime, so engine code says `crate::platform::…`.
4. **Client** (`crates/patchwork-client`): the state screens read, with no drawing.
   - `Session` is a GPUI global kept from protocol pushes: pairing, the chat list, the open chat,
     pending approvals. A `Transport` feeds it; the phone uses `RemoteTransport` over a
     websocket. The transport numbers every frame, reloads the lists when a push went missing,
     and reconnects with a growing wait.
   - With the `local` feature, `AppState` and `GitModel` hold the desktop's view of an
     in-process `Core`, and `local::core` re-exports the core for the screens. The phone builds
     without `local` and never links the engine.
5. **Design and views** (`crates/patchwork-ui`): drawing that knows nothing of a window. It may
   read `patchwork-domain`, never the client or the core.
   - Design modules (`theme`, `tokens`, `icons`, `text`, `editor`, `backgrounds`, `tasks`,
     and the small widget modules) read no domain types.
   - View modules (`logos`, `chat`, `actions`) are drawn from Patchwork's data.
6. **App** (`crates/patchwork-app` on the desktop, `apps/android/guest` on the phone): the
   window or activity, navigation, and every screen.
7. **Binaries** (`apps/desktop`, `apps/android`): thin shells. `apps/desktop` is the
   `patchwork` package and the workspace's default member.

### Naming

Package names match the names used in code: `patchwork-domain` is `patchwork_domain`,
`patchwork-ui` is `patchwork_ui`. The one exception is GPUI: the `gpui` dependency is the
`gpui-kit` package from crates.io (Longbridge's bundle of GPUI, gpui-base and gpui-component), so
`use gpui::…` resolves to it.

### State ownership

Every piece of state belongs to one layer so desktop and phone screens do not duplicate sources of truth:

| Category | Examples | Owner |
| --- | --- | --- |
| Persistent | Projects, chats, messages, settings, KV app state | `patchwork-services` + `patchwork-storage` |
| Session | Active selection, connection state, cached lists, approvals | `patchwork-client` (`AppState`, `Session`) |
| Feature | Unsent draft, picker selections, composer queue override | Feature view or client operation |
| Presentation | Hover, focus, popover open state, scroll offsets | `patchwork-app` / `apps/android` view |

Pure validation, formatting, and capability helpers shared by desktop and Android belong in `crates/patchwork-domain/src/` so neither app layer re-implements domain rules.

## Desktop app (`crates/patchwork-app/src/`)

- `lib.rs` (`run`): opens the core, starts the server phones connect to, background tasks, and
  the window.
- `window.rs`: the `Workspace`, the window's state and regions. It holds the chat's `ChatUi`,
  derefs to it, and implements `ChatWindow`.
- `nav/`: `Page`, `View` and `Place`; back and forward, and the place saved for the next launch.
- `panels/`: the window's frame and keys, and its panels (`panels.home`, `panels.chat`,
  `panels.details`, `panels.dock`).
- `screens/`: one file per screen area that makes its view, implements its host trait over the
  `Workspace`, and does what its events ask.
- Screen areas, each a module that takes an `Rc<dyn …Host>` for what it reads from the window and
  emits an event enum for what it asks the window to do:
  - `sidebar/`: projects, tasks, archived chats, and issues
  - `chat/`: the transcript, panes and tabs, the strips above the composer, and the composer
  - `orchestrator/`: the orchestrator page and its backdrop
  - `canvas/`: the file panel beside the chat: code, diffs, and plans
  - `dock/`: terminals and the Output log
  - `source_control/`: the commit box, changed files, and commit graph
  - `usage/`: the Usage button and plan limits popover
  - `settings/`, `background.rs`, `background_picker.rs`: Settings and the background picker
  - `search.rs`, `onboarding/`, `dialogs/`, `bars.rs`, `row_menu/`, `machines.rs`,
    `shortcuts.rs`, `updates.rs`
- A screen area never names another; `screens/<area>.rs` wires one area's events to another.
- The chat is drawn by the window itself: its code is written over the `ChatWindow` trait, which
  the `Workspace` implements.

## Phone app (`apps/android/`)

A GPUI app that connects to a running Patchwork. It runs on `crates/loom/loom-android`, GPUI's
Android backend, and the Gradle project in `apps/android` packs it into an APK beside the Kotlin
host. It reads `patchwork_client::Session`, draws with `patchwork-ui`, and never links the
engine. See [Android app](android.md).

- `guest/start.rs`, `guest/shell/`: startup and the root view that switches between screens
- `guest/screens/`: one module per screen; `guest/shared/` and `guest/ui/`: what they share
- `guest/storage/`, `guest/device/`: saved pairing and preferences, and the phone itself

## Engine (`crates/patchwork-services/src/`)

- `core/`: `Core` and one module per domain, each holding its wire types, its `impl Core`
  operations, and its logic:
  - `chats/`, `projects/` (with file watching in `watch.rs`), `settings/`
  - `provider/`: turn wiring, hooks, and parsing for each provider
  - `orchestration/`: running turns: `turn/`, `messages/` (sending, steering, queueing),
    `output/` (reading agent output into events), `approvals/`, `changes/` (which files each
    reply changed, checkpoints), `tasks/` (background tasks and subagents), `capabilities/`,
    `goal/`
  - `permissions/`: approval rules and the permission hook Codex and Antigravity run
  - `persistence/`: the SQLite store
  - `gateway/`: the core's side of the chat apps
  - `checks/`, `accounts/`, `leases/`, `board.rs`, `rooms/`, `merge_queue/`, `desktop/`,
    `extensions/`, `import/`, `usage/`, `costs/`, `scheduled/`, `themes/`,
    `source_control/`, `worktree/`, `vault/`, `updates.rs`, `logging/`
- `providers/`: the API and CLI providers only the engine runs (`acp`, `api`, `codex`,
  `antigravity`), and a re-export of the runtime's.
- `server/`: the listener (HTTP and websocket), pairing and scopes, `requests.rs` (protocol
  methods over `Core`) and `events.rs` (the pushes each core event sends).
- `gateway/`: chat app connections, inbound routing, outbound replies, and handoff.
- `git/`, `vault/`, `sidecars/` (the integrated terminal), `lifecycle/`
  (signed updates, restarts, crash containment, logging).

## Data model

Everything the sidebar shows comes from one SQLite database, `patchwork.db`, in the data folder. The store loads it into memory at startup and writes each change through before it is visible (`crates/patchwork-services/src/core/persistence/store/`).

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
- **What a reply shows** (`crates/patchwork-app/src/chat/transcript/reply/checks.rs`). Under the files a reply changed: the outcome, each failure by name, and the output behind a disclosure. Its button runs the command again; its footer turns the project's checks on or off without leaving the chat. A reply shows a card only when checks ran or are running for it, so with them off there is no card at all: the switch is in Settings → Checks, which is one place to look rather than a card in every reply saying it did not check. The result arrives as a `checksRecorded` event, saved on the message like an approval.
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

`crates/patchwork-runtime/src/platform/files/dirs.rs` splits Patchwork's files by who owns them, each in a `patchwork` folder inside the platform's own:

| Holds | Linux | macOS | Windows |
|---|---|---|---|
| Config: what the user edits, `skills/`, `agents/`, `hooks/`, `personalities/`, `mcp/` (one `<name>.json` per MCP server), `providers.json` | `~/.config/patchwork` | `~/Library/Application Support/patchwork` | `%APPDATA%\patchwork` |
| Data: what Patchwork keeps, `patchwork.db` and `api-sessions/` | `~/.local/share/patchwork` | `~/Library/Application Support/patchwork/data` | `%LOCALAPPDATA%\patchwork` |
| Cache: what Patchwork rebuilds, `launch/<cli>/` (the skills, agents and hooks each CLI is launched with), `mcp-cli-tools.json` | `~/.cache/patchwork` | `~/Library/Caches/patchwork` | `%LOCALAPPDATA%\patchwork\cache` |
| State: `mcp-relay.json` | `~/.local/state/patchwork` | the data folder | the data folder |
| Logs, one folder per launch | `~/.local/state/patchwork/logs` | `~/Library/Logs/patchwork` | `%LOCALAPPDATA%\patchwork\logs` |

macOS has one folder for config and data, and Windows one for data and cache, so the second is a subfolder of the first. Chats' scratch folders and pasted images stay in the app-identifier data folder.

On launch, `Dirs::adopt_old_layout` moves what older versions kept in the config folder to its new folder and deletes what nothing reads any more; something already in its new place wins. Patchwork also moves its database from the older `~/.config/dev.patchwork.ade` folder, and converts any older `settings.json` / `threads.json` into the database, keeping them as `*.json.bak`.
