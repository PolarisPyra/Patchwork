# 01_plan - turn a request into a plan

One job: decide what will change, where, and how it will be checked, before any code changes.

## Inputs

- Working: the user's request (a message, an issue, a bug report or a log).
- Reference: `map/AGENTS.md`, then the cards it routes to; `map/effects/CONTEXT.md` for what a change hits.
- Reference, when it applies: `_shared/ui.md` (anything the user sees), `_shared/agent-clis.md` (how an agent CLI is started, read or approved), `_shared/android.md` (the phone app), `_shared/dependency-policy.md` (a new crate).
- Template: `_templates/plan.md`.
- Do NOT load: `stages/02_build/references/` or `stages/04_release/`; they are for later stages.

## Process

1. If the request is missing or can be read two ways, stop and ask which one is meant.
2. Find the cards for every part the request touches in `map/`, and read the code they cite.
3. Find the root cause of a bug in the code; a plan that hides a symptom is not a plan.
4. Copy `_templates/plan.md` to `output/plan.md` and fill it in: the change, the files, what it hits and does not hit, and the check.
5. Show the plan to the user.

## Outputs

- `plan.md` -> `output/`

## Check

The user approves `output/plan.md`. A small, obvious fix the user asked for directly counts as approved.
