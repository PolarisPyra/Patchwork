# Patchwork system map

What each part of the code is, where it lives, and what a change to it hits. The code is the
source of truth: cards cite it and never restate it. `map/CONTEXT.md` explains how to walk the map.

## Where to find X

| Looking for | Go to | Card |
| --- | --- | --- |
| The desktop binary's `main` | `apps/desktop/src/main.rs` (calls `patchwork_app::run`) | `objects/layers/desktop-app.md` |
| The window, its panels and navigation | `crates/patchwork-app/src/`: `window.rs`, `panels/`, `nav/`, `screens/` | `objects/layers/desktop-app.md` |
| A desktop screen (sidebar, chat, dock, settings, …) | `crates/patchwork-app/src/<area>/` | `objects/layers/desktop-app.md` |
| The phone app | `apps/android/guest/` (Rust) and `apps/android/host/` (Kotlin) | `objects/layers/phone-app.md` |
| Colors, sizes, fonts, icons, shared widgets | `crates/quilt/quilt-swatch/` (tokens), `crates/patchwork-ui/src/` (`theme/`, `icons/`, widgets) | `objects/layers/ui.md` |
| Plain data types (chats, messages, providers, settings) | `crates/patchwork-domain/src/` | `objects/layers/data-and-protocol.md` |
| What the screens read (`AppState`, `Session`) | `crates/patchwork-client/src/` | `objects/layers/client.md` |
| The engine: chats, turns, approvals, projects | `crates/patchwork-services/src/core/` | `objects/layers/engine.md` |
| Running a turn | `crates/patchwork-services/src/core/orchestration/turn/` | `processes/turn.md` |
| A provider's CLI wiring | `crates/patchwork-services/src/core/provider/<name>/` and `src/providers/<name>/` | `objects/layers/engine.md` |
| The SQLite store | `crates/patchwork-services/src/core/persistence/store/` | `objects/data/database.md` |
| Schema migrations | `crates/patchwork-storage/src/migrations/` | `objects/data/database.md` |
| The server phones connect to | `crates/patchwork-services/src/server/` | `objects/layers/engine.md` |
| The wire protocol | `crates/patchwork-protocol/src/` | `objects/layers/data-and-protocol.md` |
| Chat apps (Telegram, Discord, …) | `crates/patchwork-services/src/gateway/` | `objects/layers/engine.md` |
| Processes, paths, SSH, the keychain | `crates/patchwork-runtime/src/platform/` | `objects/layers/runtime.md` |
| Patchwork's own agent loop and hooks | `crates/patchwork-runtime/src/harness/` | `objects/layers/runtime.md` |
| The SSH helper binary | `crates/patchwork-runtime/src/bin/patchwork-remote/` | `objects/layers/runtime.md` |
| GPUI on Android | `crates/loom/loom-android/` | `objects/layers/phone-app.md` |
| Where files and settings are kept on disk | `crates/patchwork-runtime/src/platform/files/dirs.rs` | `objects/data/config-folders.md` |

## Names that collide

- Package names match the names in code (`patchwork-ui` is `patchwork_ui`), except GPUI: the
  `gpui` dependency is the `gpui-kit` package, so `use gpui::…` resolves to it.
- `apps/desktop` is the `patchwork` package and the workspace's default member.
- A **task** is a chat with a project (`project_id` set); a **chat** has none. Both are rows in `chats`.
- **Provider** (`core/provider/`, how Patchwork wires an agent) is not **providers** (`providers/`,
  the agent loops the engine runs itself).

## Shelves

- `objects/`: the nouns, by cluster (`objects/CONTEXT.md`).
- `processes/`: the movements that actually run (`processes/CONTEXT.md`).
- `effects/CONTEXT.md`: "if you change X, open these cards".
