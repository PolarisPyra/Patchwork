# Sending from the composer

status: verified 2026-12-17 at 58e02c1c

Input: the user writes and sends -> Movement -> Output: a message sent, queued or steered into a turn.

## Steps

The desktop entry point is `crates/patchwork-app/src/chat/composer/`. The editor in
`crates/patchwork-ui/src/editor/` owns text input, selection and undo. Keep task and provider
behavior in the composer and client so other text fields stay independent.

| Change | Starting point |
| --- | --- |
| Desktop writing surface and expansion | `layout.rs`, `footer.rs` and `draft.rs` in the desktop composer |
| File mention ranking | `sigil_menu/commands.rs` builds candidates on the worker launched in `sigil_menu/open_menu.rs` |
| Prompt recall and attachment restoration | `recall.rs` in the desktop composer |
| Empty drafts and send, queue or steer intent | `crates/patchwork-client/src/composer.rs` |
| Local commands, answers and queued overrides | Desktop composer `send.rs` |
| First-message dispatch and permissions | Desktop composer `send.rs`, `screens/chat.rs` and `screens/granular.rs` |
| Remote upload readiness and retry | `apps/android/guest/screens/chat/composer/send.rs` |
| Remote turn dispatch | `crates/patchwork-client/src/ops/turns.rs` |
| Drafts shared between desktop and phone | `core/drafts.rs` in the engine, `above_composer/queued_messages.rs` on the desktop, `ops/drafts.rs` in the client |

Desktop handles answers and the shortcut for steering an already queued message before
ordinary submission. Android counts only ready uploads and selected chat context and
queues follow-ups while a turn runs. Keep these platform decisions at the call sites.

## If you change this

- Hits: both apps when the change is in `crates/patchwork-client/src/composer.rs`.
- Does not hit: other text fields; they share the editor, not the composer.

See: `crates/patchwork-app/src/chat/composer/`
