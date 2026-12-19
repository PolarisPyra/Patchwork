# Running a turn

status: verified 2026-12-19 at 38e88dbd

Input: a message sent to a chat -> Movement -> Output: the agent's reply saved and published, and
the next queued message started.

## Steps

All paths are under `crates/patchwork-services/src/core/orchestration/`.

1. `messages/send.rs` (`send_message`, `send_message_from`) saves the user's message and starts the
   turn in the background; `messages/queue.rs` holds messages sent while a turn runs.
2. `turn/runner.rs`: the `Runner` holds the agent processes up in each chat, and hands a message to
   one, stops one, or stops them all. `turn/chat_run.rs` is what it keeps of one chat's run.
3. `turn/start/launch.rs` (`start_turn`) builds the agent's command, arguments and input from the
   chat, with `turn/instructions.rs` (checklist, shell, the user's system prompt) and
   `turn/cli_env.rs` (the variables set on the agent's Details page), and spawns the process.
4. `turn/process.rs` starts and stops the agent process, reads its output and writes its stdin.
   `output/` turns that output into events; `turn/start/turn.rs` saves and publishes them into the
   reply.
5. `turn/start/watch.rs` tells the chat when the agent goes quiet and notices when it exits;
   `turn/stuck.rs` stops a turn caught in a loop of identical tool calls.
6. `turn/end.rs` saves the final status, runs the turn hooks, starts the project's checks
   ([checks.md](checks.md)) and the next queued message. Before it, `goal.rs` (`settle`) decides
   whether a `/goal` goes on: a review's blocked verdict, or Claude's own goal marked failed
   (`goal/claude_review.rs`), ends it at once, and only an active verdict sends the carry-on.
7. After a restart, `turn/recovery.rs` ends what a cut-off reply left running, and `turn/resume.rs`
   resumes it once by itself; `turn/limit.rs` resumes a turn a usage limit ended, when asked.

## Consumes and produces

- Consumes: the chat and its messages ([../objects/data/database.md](../objects/data/database.md)),
  the task's folder ([../objects/data/worktrees.md](../objects/data/worktrees.md)).
- Produces: the reply's events, its changed files ([file-changes.md](file-changes.md)), approvals
  ([approvals.md](approvals.md)).

## If you change this

- Hits: every provider, since each is started here; the wiring for one agent is in
  `crates/patchwork-services/src/core/provider/<name>/`, and `_shared/agent-clis.md` says how each
  is started and read.
- Does not hit: Patchwork's own API-provider loop, which runs inside the agent process
  (`crates/patchwork-runtime/src/harness/`).

See: `crates/patchwork-services/src/core/orchestration/turn/mod.rs`
