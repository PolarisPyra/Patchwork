# Running a project's checks

status: verified 2026-12-17 at 58e02c1c

Input: a turn finishes having changed a file -> Movement -> Output: `TurnChecks` saved on the reply.
A reply can say whether the project's own tests still pass, so a change is judged by something other
than how it reads. Off by default; turned on in Settings → Checks (`Settings::checks`), with one
default and a per-project answer.

## Steps

- **What runs** (`crates/patchwork-services/src/core/checks/detect.rs`). The first of: a `check` script in `package.json`, else its `test` script, run with the package manager the lockfile names when that tool is installed; `cargo test`; `python -m pytest`; `go test ./...`; a Makefile's `check` or `test` target; `mix test`. A project with none of them has nothing to check, and its replies show no card at all.
- **When** (`crates/patchwork-services/src/core/orchestration/turn/end.rs`). When a turn finishes with `Complete` and its reply changed at least one file. A stopped or failed turn changed nothing to judge.
- **How** (`crates/patchwork-services/src/core/checks/run.rs`). Through the same shell an agent's commands run in, in the project folder, with `CI=1` and colour off. Output keeps its last 16 KB; the process group is killed at 5 minutes, and that is never a pass.
- **What it means** (`TurnChecks` in `crates/patchwork-services/src/core/chats/messages.rs`). `passed`, `failed`, `timedOut`, or `notRun`, with the command, how long it took, one `CheckFailure` per thing that failed (`crates/patchwork-services/src/core/checks/parse.rs` reads cargo's, Node's, Jest's, Vitest's, pytest's and Go's shapes), and the tail of the output. A check that did not finish is `timedOut` or `notRun`, never `passed`. A check left running when the app closed is `notRun` at the next start (`turn/recovery.rs`).
- **What a reply shows** (`crates/patchwork-app/src/chat/transcript/reply/checks.rs`). Under the files a reply changed: the outcome, each failure by name, and the output behind a disclosure. Its button runs the command again; its footer turns the project's checks on or off without leaving the chat. A reply shows a card only when checks ran or are running for it, so with them off there is no card at all: the switch is in Settings → Checks, which is one place to look rather than a card in every reply saying it did not check. The result arrives as a `checksRecorded` event, saved on the message like an approval.
- **Asking another way**. The command palette's "Run checks for the open task" runs them for the reply on screen, whether or not the project has them on, and the card it produces is where they can be turned on.

## If you change this

- Hits: the reply's check card and the `checksRecorded` event.
- Does not hit: this repo's own checks, which are `stages/03_verify/`.

See: `crates/patchwork-services/src/core/checks/`
