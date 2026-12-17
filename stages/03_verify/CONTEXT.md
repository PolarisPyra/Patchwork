# 03_verify - prove the change works

One job: run the checks the plan names and the ones CI runs, and record one verdict.

## Inputs

- Working: the diff (`git diff`), `stages/01_plan/output/plan.md`, `stages/02_build/output/notes.md`.
- Reference: `stages/03_verify/references/ci.md` (what CI runs and where).
- Template: `_templates/check.md`.
- Do NOT load: `stages/02_build/references/`; verify the change, don't redesign it.

## Process

1. If there is no diff, stop and say there is nothing to verify.
2. Run `just check` (`_tools/check.sh --no-android`: format, clippy, the SSH helper), or `_tools/check.sh` when the Android NDK is installed.
3. Run `cargo test -p <crate>` for each crate touched.
4. Run the plan's own check. For a change the user sees, run the app and look at it in light and dark.
5. Copy `_templates/check.md` to `output/check.md`; its first line is `pass` or `fail: <why>`.

## Outputs

- `check.md` -> `output/`

## Check

The first line of `output/check.md` is `pass`. On `fail:`, go back to `stages/02_build/CONTEXT.md`.
