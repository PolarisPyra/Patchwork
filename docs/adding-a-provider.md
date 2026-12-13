# Adding a provider

Steps to register a new coding agent provider across Patchwork's layers without leaking provider-specific checks into UI components.

## Layer checklist

| Layer | Files | Responsibility |
| --- | --- | --- |
| Domain identity | `crates/patchwork-domain/src/provider/identity.rs` | Add the `AgentKind` variant, display label, and serialization name |
| Domain commands | `crates/patchwork-domain/src/provider/commands.rs` | Declare provider command capabilities |
| Runtime (if harness-compatible) | `crates/patchwork-runtime/src/providers/` | CLI binary detection, version probe, and process helpers |
| Service provider | `crates/patchwork-services/src/providers/` | Config file reading, sign-in checks, and model catalog |
| Turn wiring | `crates/patchwork-services/src/core/provider/` | Turn launch arguments, stdin/stdout parsing, approvals, and steering |
| Branding and icons | `crates/patchwork-ui/src/logos/` | Agent label and monochrome logo asset |
| Desktop pickers | `crates/patchwork-app/src/chat/composer/model_picker/` | Ensure capability-driven pickers surface models and effort levels |

## Guidelines

1. **Drive UI from capabilities, not `AgentKind` switches.** Expose support flags (images, files, steering, reasoning effort, usage reporting) from the provider/domain layer so the composer does not hardcode provider lists.
2. **Keep `patchwork-runtime` small.** Only put logic in `crates/patchwork-runtime/src/providers/` if the SSH remote helper (`patchwork-remote`) needs it. Engine-only provider logic belongs in `crates/patchwork-services/src/providers/` and `crates/patchwork-services/src/core/provider/`.
3. **Preserve backward compatibility.** Keep `AgentKind` serde names stable so existing SQLite `chats` rows and `settings` JSON deserialize cleanly.
4. **Verify across targets.** Run `./scripts/check.sh --no-android` (or `./scripts/check.sh` when the Android NDK is installed) to verify all exhaustive `match` arms across desktop and Android.
