# Where a chat runs (worktrees)

status: verified 2026-12-17 at 58e02c1c

A task runs in its own git worktree; a chat runs in its own scratch folder.

## Shape

- **Task:** in its own git worktree, which its first turn makes with `git worktree add -b patchwork/<id>` into `.patchwork/worktrees/<repo>-<id>` in the project's repository (kept out of `git status` by the repository's `info/exclude`; a project on an SSH host keeps them in the host's Patchwork folder), unless the project edits in place, isn't a git repository on this computer, or the turn only plans. The task's `app_state` key `worktree:<id>` records it; a fork and the subagents work in their task's worktree unless the settings give a fork its own. If making it fails, that turn runs in the project's `path` and the task shows why. Once a task has a worktree, it never works in the project's `path` instead: a turn whose worktree can't be used or made again doesn't start, and checkpoints and Source Control refuse while it is gone.
  - **Moved:** worktrees an earlier version made under the app's local data directory are moved into their repository's `.patchwork/worktrees` by the hourly cleanup, with `git worktree move`, once their task is idle. A moved task's next message starts a new agent session, sent the transcript.
  - **Parked:** cleanup removed the folder and kept the branch, by the settings' rule or because it found the folder deleted or git's record of it gone. The next turn makes it again from its branch at the same path.
  - **Broken:** the folder is there but isn't linked to its repository, and `git worktree repair` can't link it. Nothing commits in it, removes it, or makes it again until the user moves the folder away.
  - **Deleted task:** what it hadn't committed is committed to its branch, then the folder goes while no other task shares it, if the settings remove worktrees with deleted tasks. The branch goes only once the project, or the remote's default branch, has all of it.
  - **Settled:** an idle, clean worktree whose branch landed on the default branch, by its changes or a merged pull request into it, has its branch moved there.
- **Chat:** in `chats/<chat id>` under the app's local data directory (`app_local_data_dir`). The folder is deleted with the chat.

## Connected to

- Owned by: [../layers/engine.md](../layers/engine.md) (`crates/patchwork-services/src/core/worktree/`).
- Looks like but is not: the project's own `path`, which a task with a worktree never works in.

## If you change this

- Hits: checkpoints, Source Control and the hourly cleanup, which all find a task's folder through
  its `worktree:<id>` key.
- Does not hit: chats without a project; they never get a worktree.

See: `crates/patchwork-services/src/core/worktree/`
