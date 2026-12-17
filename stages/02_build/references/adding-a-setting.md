# Adding a setting

Steps to add a new persisted application setting with safe defaults, settings UI wiring, and search discoverability.

## Layer checklist

| Layer | Files | Responsibility |
| --- | --- | --- |
| Settings struct | `crates/patchwork-services/src/core/settings/types.rs` | Add the field with `#[serde(default)]` so existing databases deserialize without migration |
| Persistence | `crates/patchwork-services/src/core/settings/save.rs` | Verify validation or side effects on save if needed |
| Desktop UI section | `crates/patchwork-app/src/settings/` | Add the control to the appropriate settings category (`general.rs`, `chat.rs`, `appearance.rs`, etc.) |
| Settings search | `crates/patchwork-app/src/settings/` | Add search keywords so users can locate the setting from Settings search |

## Guidelines

1. **Always provide `#[serde(default)]`.** Settings are stored as JSON in the SQLite `settings` table. Any new field must deserialize cleanly from older settings payloads without breaking startup.
2. **Keep transient UI state out of `Settings`.** Window geometry, last-opened chat, and per-view toggles that do not belong in user preferences go in the `app_state` key/value table instead.
3. **Follow Patchwork UI rules.** Use design tokens from `crates/patchwork-ui/src/tokens/sizes.rs`, omit decorative borders/dividers, and avoid micro helper text beneath self-explanatory controls.
4. **Verify before pushing.** Run `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
