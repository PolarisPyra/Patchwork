# Runtime (`patchwork-runtime`)

status: verified 2026-12-17 at 58e02c1c

Layer 2: what runs agents on a machine, with no knowledge of chats or storage.

## Why this shape

Its binary, `patchwork-remote`, is the helper Patchwork copies to SSH hosts, so this crate stays
small enough to cross-compile for them.

## Shape

- `crates/patchwork-runtime/src/platform/`: processes, login shells, paths, opening files, the
  credential store, SSH, and whether the machine is offline (`machine/network.rs`).
- `crates/patchwork-runtime/src/harness/`: Patchwork's own API-provider agent loop, its built-in
  tools, the permission and prompt hooks, the MCP proxy and the relays.
- `crates/patchwork-runtime/src/providers/`: the providers the harness runs (`core`, `claude`, `opencode`).
- `crates/patchwork-runtime/src/bin/patchwork-remote/`: the SSH helper.
- Child processes start through `platform::command` or `host_command`; clippy refuses
  `std::process::Command::new` (`clippy.toml`).

## Connected to

- Owned by: [engine.md](engine.md), which re-exports `platform` and `harness`.
- Looks like but is not: `crates/patchwork-services/src/providers/`, the providers only the engine runs.

## If you change this

- Hits: the engine, and the SSH helper on every remote host (it is copied there, so its requests
  must stay compatible).
- Does not hit: the UI; nothing above the engine imports the runtime directly.

See: `crates/patchwork-runtime/src/lib.rs`
