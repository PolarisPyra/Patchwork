# effects - what a change hits

If you are changing X, open these cards before you start. Each card's `If you change this` has
the detail; this index only routes.

| Changing | Open |
| --- | --- |
| A type in `patchwork-domain` | `objects/layers/data-and-protocol.md`, then every layer it names |
| A protocol method, push or frame | `objects/layers/data-and-protocol.md`, `objects/layers/client.md`, `objects/layers/phone-app.md` |
| The database schema | `objects/data/database.md` |
| How processes, shells, paths or SSH work | `objects/layers/runtime.md` |
| The SSH helper (`patchwork-remote`) | `objects/layers/runtime.md` (it runs an older copy on hosts until replaced) |
| How a turn runs, or an agent's wiring | `processes/turn.md`, `objects/layers/engine.md`, `_shared/agent-clis.md` |
| Where a task works, or worktree cleanup | `objects/data/worktrees.md` |
| File watching or which reply changed a file | `processes/file-changes.md` |
| A project's checks | `processes/checks.md` |
| Approvals or questions | `processes/approvals.md` |
| The composer | `processes/composer.md` |
| Where state lives | `objects/data/state-ownership.md` |
| Files on disk or their folders | `objects/data/config-folders.md` |
| A token, widget or icon | `objects/layers/ui.md`, `_shared/ui.md` |
| A desktop screen | `objects/layers/desktop-app.md`, `_shared/ui.md` |
| A phone screen | `objects/layers/phone-app.md`, `_shared/android.md` |

## From outside the repo

Paths outside the code depend on these names and break silently if they move:

- `.github/workflows/*.yml` name `_tools/` scripts, `packaging/` and `assets/`.
- `justfile` names `_tools/` scripts.
- The release (`stages/04_release/references/release.md`) publishes files by name; the updater in
  `crates/patchwork-services/src/lifecycle/updates/` looks for them by those names.
