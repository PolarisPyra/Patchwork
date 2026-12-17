# 02_build - make the planned change

One job: change the code the plan names, and nothing else.

## Inputs

- Working: `stages/01_plan/output/plan.md`, approved.
- Reference: `stages/02_build/references/development.md` (building and running).
- Reference, when it applies: `references/adding-a-provider.md`, `references/adding-a-setting.md`, `references/adding-a-command.md`; `_shared/ui.md` for anything the user sees; `_shared/dependency-policy.md` before adding a crate.
- Reference: the `map/` cards the plan names, and the code they cite.
- Do NOT load: `stages/04_release/`.

## Process

1. If there is no approved plan, stop and go to `stages/01_plan/CONTEXT.md`.
2. Change the files the plan names. A file the plan did not name goes back to the plan first.
3. Keep each fact in one home: update the `map/` card whose code changed, in the same change.
4. Run `cargo check -p <crate>` for each crate touched, from the repository root.
5. Write what changed and anything left undone to `output/notes.md`.

## Outputs

- The change, in the working tree (`git diff`), left uncommitted.
- `notes.md` -> `output/`

## Check

`cargo check -p <crate>` passes for every crate the change touched.
