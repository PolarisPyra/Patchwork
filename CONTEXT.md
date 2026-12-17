# Patchwork pipeline

Every change goes through four stages. A stage reads the previous stage's `output/` and its own
`references/`, does one job, and writes to its own `output/`. Its `CONTEXT.md` is the contract.

| Stage | One job | Reads | Writes | Check |
| --- | --- | --- | --- | --- |
| `stages/01_plan` | Turn a request into a plan | The request, `map/` | `output/plan.md` | The user approves it |
| `stages/02_build` | Make the planned change | `01_plan/output/plan.md` | The code, `output/notes.md` | It compiles |
| `stages/03_verify` | Prove the change works | The diff, the plan | `output/check.md` | First line is `pass` |
| `stages/04_release` | Ship it, when asked | `03_verify/output/check.md` | A PR or release, `output/shipped.md` | CI's `check` job passes |

## Status from disk

- No `stages/01_plan/output/plan.md`: start at `01_plan`.
- A plan but no `stages/03_verify/output/check.md`: the change is in `02_build`.
- `check.md` starting with `fail:`: back to `02_build` with its reason.
- `check.md` starting with `pass`: done, unless the user asked to ship.

`output/` folders are working files, ignored by Git. Clear them when a new task starts.

## Shelves every stage may read

- `map/`: what a part of the code is and what changing it hits. Open it before touching code.
- `_shared/`: rules and reference that hold for every task (`_shared/CONTEXT.md` routes it).
- `_tools/`: scripts, run from the repository root (`_tools/CONTEXT.md` lists them).
- `_templates/`: the blank `plan.md` and `check.md`.
