# Seeing file changes

status: verified 2026-12-17 at 58e02c1c

Input: a file changes in the open project -> Movement -> Output: a `project-changed` event, and the
files each reply changed. The UI never polls git.

## Steps

- **Watching** (`crates/patchwork-services/src/core/projects/watch.rs`). On Linux, inotify watches one folder at a time, so its `linux` module adds a watch for each folder git keeps. On macOS and Windows, FSEvents and ReadDirectoryChangesW cover a whole tree with one watch, so its `tree` module watches the project root. On every platform, its `Filter` drops paths git ignores, `node_modules`, `target`, and everything in `.git` below its top level. The top level is kept because commits, staging, and checkouts change it.
- **Refreshing.** Events are merged until 250 ms pass without one, or for at most 1 s. Then `Core::watch_project` runs one `git status`. It runs one `git diff HEAD --numstat` for line counts only when a tracked file changed. The result goes to the UI as a `project-changed` event. Git runs with `GIT_OPTIONAL_LOCKS=0`, so its own reads do not rewrite `.git/index` and trigger another refresh.
- **Which files a reply changed** (`crates/patchwork-services/src/core/orchestration/changes/attribution.rs`).
  - **Edit tools.** They name their files, and those files are listed as soon as the tool reports them.
  - **Other changes.** Changes made any other way, such as a shell `rm`, are found by comparing `git status` with how it stood when the reply started.
  - **Who made a change.** No platform reports which process wrote a file. A change therefore counts only if it happened while one of the reply's calls that could write it was running:
    - A read or search call writes nothing.
    - An edit writes only the files it names.
    - A shell command can write anything, and a background command keeps that window open until it ends. Each window gets 1 s of grace after it closes, because FSEvents can report late.
  - **Two replies at once.** A file that two replies could claim goes to the reply whose call named it: an edit of that file, or a command that mentions its path or name. When two shell commands could both have written it and neither names it, it goes to neither rather than to both: one file under two replies reads as work each of them did. It still shows in the sidebar's Changes view, which lists the project as git sees it.
  - **Late reports.** Some agents report a call only after it finishes. OpenCode in `run` mode is one, and it gives the call's real start time. A change that no call covers yet is held until one does, or until the reply ends.
  - **Projects that are not open.** Their files are not watched, so their replies are settled by the `git status` comparison alone when the turn ends.
- **What attribution still cannot separate.** These cases would need the writing process's ID:
  - A file the user saves while the agent's shell command is running.
  - Which of two replies' concurrent shell commands wrote a file when neither names it, so neither reply lists it.
  - Writes from a process an agent left running outside a tool call and outside a background task it reported.
- **Deleted files.** The reply's file list and the Changes view strike these through. A file with a git status of `deleted` shows its line counts. A deleted file git never tracked has no status, so the UI asks `missing_files` and labels it "Deleted".

## Consumes and produces

- Consumes: the project folder, [../objects/data/worktrees.md](../objects/data/worktrees.md).
- Produces: each reply's changed files, saved on the message in [../objects/data/database.md](../objects/data/database.md).

## If you change this

- Hits: the sidebar's Changes view, each reply's file list, and checks (which only run when a
  reply changed a file).
- Does not hit: Source Control's commit box, which reads `git status` itself.

See: `crates/patchwork-services/src/core/projects/watch.rs`, `crates/patchwork-services/src/core/orchestration/changes/attribution.rs`
