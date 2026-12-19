# Patchwork

A desktop and phone app for running coding agents, written in Rust on GPUI. Agents build it, and
the repo is laid out for them (ICM): start here, follow one row, and read only what that row names.

## Where things live

| Folder | Holds |
| --- | --- |
| `apps/`, `crates/` | The code: the desktop and Android apps and the workspace crates |
| `assets/`, `packaging/`, `site/` | Icons, fonts and themes; the installers; the website |
| `map/` | The system map: what each part of the code is, and what a change to it hits |
| `stages/` | The work, in order: `01_plan`, `02_build`, `03_verify`, `04_release` |
| `_shared/` | Reference every stage may need: UI rules, agent CLIs, tools, Android, startup |
| `_templates/` | Blank starters for a plan and a check |
| `_tools/` | The scripts the stages run, kept local; the release workflow's are in `.github/scripts/` |

`CONTEXT.md` shows the pipeline in one screen.

## Route by what just happened

| Situation | Read | Stop when |
| --- | --- | --- |
| A new bug, feature or question | `stages/01_plan/CONTEXT.md` | The plan is written |
| A plan was approved | `stages/02_build/CONTEXT.md` | The change builds |
| The code changed | `stages/03_verify/CONTEXT.md` | `check.md` says pass |
| The user asks to push, open a PR or release | `stages/04_release/CONTEXT.md` | The PR or release is up |
| PRs merged | `stages/04_release/references/git-sync.md` | Local `main` matches `origin/main` |
| "Where is X?" or "What does a change to X hit?" | `map/AGENTS.md` | The card is found |
| Anything the user sees will change | `_shared/ui.md`, before writing code | |

## Rules for every task

- For now, never write, add, regenerate, or restore tests anywhere in this repository. Use build, lint, formatting, and manual checks until the user lifts this rule.

Run all Git commands from the repository root.

- **Leave changes uncommitted until reviewed.** No commits, branches, worktrees, or pushes unless explicitly asked ("push", "push to git", "release").
- **Every change reaches `main` through a squash-merged PR.** Branch every PR from fresh `origin/main`, never from another PR's branch or local `main`. One PR per change.
- **Avoid destructive Git operations:** `reset --hard`, `checkout -- <file>`, `restore`, `stash`, `clean -f`, force-push, moving or deleting pushed tags, or rewriting pushed history.
- **No AI attribution.** Never add `Co-Authored-By: Claude` or "Generated with" lines to commits or PRs.
- **Don't watch GitHub Actions runs** unless explicitly asked.
- **One home per fact.** Code is the source of truth. A map card cites it and never restates it; when they disagree, fix the card.

## An agent-owned ICM codebase

Agents build and maintain Patchwork, and the repo follows Interpretable Context Methodology (ICM).
Every change keeps it that way:

- Reference goes in a stage's `references/`, or `_shared/` when more than one stage reads it. Never a new `docs/` folder.
- A reference file stays under 200 lines, a `CONTEXT.md` under 80; split by topic and add a routing row.
- `CONTEXT.md` and `AGENTS.md` files route and hold no content of their own.
- A new script goes in `_tools/` with a row in `_tools/CONTEXT.md`.
- A change that adds, moves or removes a part of the code updates its `map/` card in the same change.

## The one rule

Nothing moves to the next stage until the last stage's check passes.
