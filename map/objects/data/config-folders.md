# Config folders (`Dirs`)

status: verified 2026-12-17 at 58e02c1c

Where Patchwork keeps its files on each platform, split by who owns them, each in a `patchwork`
folder inside the platform's own.

## Shape

| Holds | Linux | macOS | Windows |
|---|---|---|---|
| Config: what the user edits, `skills/`, `agents/`, `hooks/`, `personalities/`, `mcp/` (one `<name>.json` per MCP server), `providers.json` | `~/.config/patchwork` | `~/Library/Application Support/patchwork` | `%APPDATA%\patchwork` |
| Data: what Patchwork keeps, `patchwork.db` and `api-sessions/` | `~/.local/share/patchwork` | `~/Library/Application Support/patchwork/data` | `%LOCALAPPDATA%\patchwork` |
| Cache: what Patchwork rebuilds, `launch/<cli>/` (the skills, agents and hooks each CLI is launched with), `mcp-cli-tools.json` | `~/.cache/patchwork` | `~/Library/Caches/patchwork` | `%LOCALAPPDATA%\patchwork\cache` |
| State: `mcp-relay.json` | `~/.local/state/patchwork` | the data folder | the data folder |
| Logs, one folder per launch | `~/.local/state/patchwork/logs` | `~/Library/Logs/patchwork` | `%LOCALAPPDATA%\patchwork\logs` |

macOS has one folder for config and data, and Windows one for data and cache, so the second is a subfolder of the first. Chats' scratch folders and pasted images stay in the app-identifier data folder.


## Connected to

- Owned by: [../layers/runtime.md](../layers/runtime.md).
- Looks like but is not: [database.md](database.md), which lives in the data folder but has its own card.

## If you change this

- Hits: on launch, `Dirs::adopt_old_layout` moves what older versions kept in the config folder to
  its new folder and deletes what nothing reads any more; something already in its new place wins.
  Patchwork also moves its database from the older `~/.config/dev.patchwork.ade` folder, and
  converts any older `settings.json` / `threads.json` into the database, keeping them as
  `*.json.bak`. A move needs a new step there.
- Does not hit: the agent CLIs' own config folders; `_shared/agent-clis.md` lists those.

See: `crates/patchwork-runtime/src/platform/files/dirs.rs`
