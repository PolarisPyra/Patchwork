# Database (`patchwork.db`)

status: verified 2026-12-17 at 58e02c1c

The one SQLite database everything the sidebar shows comes from, in the data folder.

## Why this shape

The store writes each change through before it is visible. At startup it reads every chat's row
but only each chat's last turn and what is still live, without tool outputs. A chat is read whole
when it is opened, and the few most recently used stay whole; the rest go back to their last turn
(`Held::lighten`, `WHOLE_CHATS` and `RECENT` in `store/mod.rs`). An opened chat holds a long tool
output as an excerpt and reads it whole when its row opens (`HeldOutput` in
`persistence/chats.rs`). Messages decode on the thread that reads them: data built on a
short-lived thread outlives it and pins the memory that thread took.

## Shape

| Table | What it holds |
| --- | --- |
| `settings` | App settings as JSON: theme, connected agents, integrations. |
| `projects` | One row per project folder: `name`, `path` (unique), and `position` for sidebar order. |
| `folders` | Sub-folders inside a project: `project_id`, `name`, `position`. Organisation only; no directory is created on disk. |
| `chats` | Tasks and chats. `project_id` NULL makes it a chat. `folder_id` NULL puts it at the top level of its project. `session_id` lets the agent resume. |
| `messages` | The messages of each chat, with text, tool calls, plan, file changes, approvals, attachments, and what the project's checks made of the turn. |
| `scheduled_tasks` | Prompts that start a task on a schedule: its shape as JSON, the project, agent and access mode to run with, and when it last and next runs. |
| `app_state` | Small key/value state that is not settings, such as the chat that was open last. |

Sidebar order is the `position` column. A new chat gets `-created_at`, so the newest is first until
it is dragged. Dropping rows calls `reorder_chats`, which numbers that list `0..n`.

## Connected to

- Owned by: [../layers/engine.md](../layers/engine.md) (`crates/patchwork-services/src/core/persistence/store/`).
- Looks like but is not: [config-folders.md](config-folders.md), the files beside the database.

## If you change this

- Hits: a schema change goes in as a new entry appended to `MIGRATIONS` in
  `crates/patchwork-storage/src/migrations/mod.rs`. Never edit one that has shipped.
- Does not hit: the wire protocol; a new column reaches the phone only if a protocol type carries it.

See: `crates/patchwork-services/src/core/persistence/store/`
