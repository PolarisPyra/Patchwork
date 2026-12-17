# Data and protocol (`patchwork-domain`, `patchwork-protocol`)

status: verified 2026-12-17 at 58e02c1c

Layer 1: the plain serde types every other layer shares, and the messages a client and the server exchange.

## Why this shape

No GPUI and no I/O, so the phone, the desktop and the SSH helper can all build it.

## Shape

- `crates/patchwork-domain/src/`: chats, messages, agents, providers, settings values, theme files.
  Pure validation, formatting and capability helpers shared by desktop and Android also live here,
  so neither app re-implements a domain rule.
- `crates/patchwork-protocol/src/`: the typed methods, pushes and frames.

## Connected to

- Owned by: nothing; every crate above reads it.
- Looks like but is not: [engine.md](engine.md), which owns the saved state these types describe.

## If you change this

- Hits: every crate that serializes the type. A protocol change hits [client.md](client.md), the
  server in [engine.md](engine.md) and a phone running an older build.
- Does not hit: the database schema; that is [../data/database.md](../data/database.md).

See: `crates/patchwork-domain/src/lib.rs`
