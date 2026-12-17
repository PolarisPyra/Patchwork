# Adding a command

Steps to wire a new user action into keyboard shortcuts, the Command Palette, and (when relevant) the composer slash-command menu.

## Global actions and shortcuts

1. **Define the GPUI action** in `crates/patchwork-ui/src/actions.rs` using `gpui::actions!`.
2. **Register a customizable shortcut** (if keyboard-bound) in `crates/patchwork-app/src/shortcuts.rs` with a stable id (for example `view.<name>` or `chat.<name>`), default keystroke, label, and category.
3. **Handle the action** in the target view or `crates/patchwork-app/src/panels/` (such as `dock.rs` or `frame.rs`) via `.on_action(...)`.
4. **Expose in the Command Palette** by adding a variant to `Action` and an entry in `crates/patchwork-app/src/search.rs`, then handling that action where `SearchEvent::Run` is dispatched.

## Composer slash commands

Local composer commands (invoked with `/` or the user's configured command sigil) live in `crates/patchwork-app/src/chat/composer/sigil_menu/commands.rs`:

1. Add the command entry and description to the local command table.
2. Parse and dispatch it in `local_command` and `Composer::run_local` in `crates/patchwork-app/src/chat/composer/`.
3. Keep destructive or irreversible actions explicit rather than silently altering the draft or repository.
