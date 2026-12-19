# Engine (`patchwork-services`, `patchwork-storage`, `patchwork-socket`)

status: verified 2026-12-17 at 58e02c1c

Layer 3: everything else with no UI: chats, turns, approvals, projects, the server and chat apps.

## Why this shape

It re-exports `platform` and `harness` from the runtime, so engine code says `crate::platform::…`.

## Shape

- `crates/patchwork-services/src/core/`: `Core` and one module per domain, each holding its wire
  types, its `impl Core` operations and its logic:
  - `chats/`, `projects/` (file watching in `watch.rs`), `settings/`
  - `provider/`: turn wiring, hooks and parsing for each provider
  - `orchestration/`: `turn/`, `messages/` (sending, steering, queueing), `output/` (agent
    output into events), `approvals/`, `changes/` (files each reply changed, checkpoints),
    `tasks/` (background tasks and subagents), `capabilities/`, `goal/`
  - `permissions/`: approval rules and the permission hook Codex and Antigravity run
  - `persistence/`: the SQLite store
  - `checks/`, `accounts/`, `leases/`, `board.rs`, `rooms/`, `merge_queue/`, `desktop/`,
    `extensions/`, `import/`, `usage/`, `costs/`, `scheduled/`, `themes/`,
    `source_control/`, `worktree/`, `vault/`, `updates.rs`, `logging/`
  - `drafts.rs`: each chat's unsent composer text, which the window and paired phones share
  - `mcp/client/`: the MCP servers Patchwork runs; `pool.rs` holds each tool's schema as JSON
    text. `orchestration/messages/send.rs` refuses a send that needs the network when offline.
- `crates/patchwork-services/src/providers/`: the API and CLI providers only the engine runs
  (`acp`, `api`, `codex`, `antigravity`), and a re-export of the runtime's.
- `crates/patchwork-services/src/server/`: the HTTP and websocket listener, pairing and scopes,
  `requests.rs` (protocol methods over `Core`), `events.rs` (the pushes each core event sends) and
  `sends.rs` (recent sends by id, so one sent again is not posted twice).
- `crates/patchwork-services/src/gateway/`: chat app connections, routing, replies and handoff.
- `crates/patchwork-services/src/git/`, `vault/`, `sidecars/` (the integrated terminal),
  `lifecycle/` (signed updates, restarts, crash containment, logging).
- Update channel selection: `core/updates.rs` and `lifecycle/updates/{channel,manager,release}.rs`.
- `crates/patchwork-storage/`: the schema and migrations. `crates/patchwork-socket/`: waiting on a
  websocket and other threads at once. `crates/patchwork-webview/`: browser pages in a window.

## Connected to

- Owns: [../data/database.md](../data/database.md), [../data/worktrees.md](../data/worktrees.md).
- Owned by: [client.md](client.md) with its `local` feature (the desktop only).
- Looks like but is not: [client.md](client.md), which holds what screens show, not what is saved.

## If you change this

- Hits: the desktop through `patchwork-client`'s `local` feature, and the phone through
  `server/requests.rs` and `server/events.rs` when a method or push changes.
- Does not hit: the phone's build; it never links the engine.

See: `crates/patchwork-services/src/lib.rs`
