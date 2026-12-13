use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowStep {
    pub title: &'static str,
    pub instruction: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub steps: &'static [WorkflowStep],
}

pub const BUILTIN_WORKFLOWS: &[WorkflowTemplate] = &[
    WorkflowTemplate {
        id: "plan-implement-review",
        name: "Plan, implement, verify, review",
        summary: "Inspect relevant files, outline a plan, apply minimal edits, and verify.",
        steps: &[
            WorkflowStep {
                title: "Inspect relevant files",
                instruction: "Read the files directly involved and note existing conventions.",
            },
            WorkflowStep {
                title: "Outline a concise plan",
                instruction: "State the exact files to change and any assumptions before editing.",
            },
            WorkflowStep {
                title: "Implement minimal changes",
                instruction: "Apply surgical edits that stay strictly within scope.",
            },
            WorkflowStep {
                title: "Run configured checks",
                instruction: "Run project formatting, lint, and build checks until they pass.",
            },
            WorkflowStep {
                title: "Review the final diff",
                instruction: "Verify edge cases, error handling, and cleanliness before reporting.",
            },
        ],
    },
    WorkflowTemplate {
        id: "root-cause-fix",
        name: "Investigate and fix bug",
        summary: "Reproduce the failure, isolate the root cause, fix surgically, and verify.",
        steps: &[
            WorkflowStep {
                title: "Reproduce and inspect",
                instruction: "Locate the failing code path and confirm how the bug triggers.",
            },
            WorkflowStep {
                title: "Isolate root cause",
                instruction: "Explain the underlying cause rather than masking symptoms.",
            },
            WorkflowStep {
                title: "Apply targeted fix",
                instruction: "Fix the root cause with minimal changes to surrounding code.",
            },
            WorkflowStep {
                title: "Verify behavior and checks",
                instruction: "Confirm the fix and run the workspace checks.",
            },
        ],
    },
    WorkflowTemplate {
        id: "safe-refactor",
        name: "Safe refactor",
        summary: "Map dependencies and invariants before simplifying structure.",
        steps: &[
            WorkflowStep {
                title: "Map callers and invariants",
                instruction: "List public APIs, callers, and invariants that must stay intact.",
            },
            WorkflowStep {
                title: "Simplify incrementally",
                instruction: "Refactor in clean steps while keeping behavior unchanged.",
            },
            WorkflowStep {
                title: "Verify build and diff",
                instruction: "Run checks and confirm no unrelated formatting or behavioral drift.",
            },
        ],
    },
    WorkflowTemplate {
        id: "independent-review",
        name: "Code review",
        summary: "Audit current changes for bugs, regressions, and missing error handling.",
        steps: &[
            WorkflowStep {
                title: "Inspect diff and context",
                instruction: "Review modified files along with their surrounding callers.",
            },
            WorkflowStep {
                title: "Check correctness and edge cases",
                instruction: "Look for logic bugs, unhandled errors, race conditions, and leaks.",
            },
            WorkflowStep {
                title: "Report prioritized findings",
                instruction: "List issues with file and line references before suggesting edits.",
            },
        ],
    },
];

#[must_use]
pub fn render_workflow(workflow: &WorkflowTemplate, objective: &str) -> String {
    let mut out = String::new();
    let trimmed = objective.trim();
    if !trimmed.is_empty() {
        let _ = writeln!(out, "{trimmed}\n");
    }
    let _ = writeln!(out, "Follow this workflow ({}):", workflow.name);
    for (ix, step) in workflow.steps.iter().enumerate() {
        let num = ix + 1;
        let _ = writeln!(out, "{num}. **{}**: {}", step.title, step.instruction);
    }
    out
}
