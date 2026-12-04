//! Code mode: the model writes one script that calls its tools as typed functions.
//!
//! One script replaces a tool call per round trip. The script runs in a sandbox with no way out but the tools; every
//! call it makes goes through the agent, with the approvals and hooks a direct call gets, and is
//! recorded, so an execution cut short can be resumed and its file changes undone.

// Rust guideline compliant 2026-10-09

pub mod catalog;
pub mod records;
pub mod sandbox;

use std::fmt::Write as _;

use serde_json::{Value, json};

use catalog::{CODEMODE_DECLARATION, Catalog};
use records::{Execution, Status};

/// The tool the model runs scripts with.
pub const TOOL: &str = "code";

/// The `code` tool as the model is offered it, listing the namespaces of `catalog`.
#[must_use]
pub fn definition(catalog: &Catalog) -> Value {
    let seconds = sandbox::SCRIPT_TIME.as_secs();
    let description = format!(
        "Run JavaScript in a sandbox that calls your tools as functions. Use it for work that takes several dependent calls, loops, filtering, or many calls whose results you need only part of: one script replaces a round trip per call, and only what it returns and logs comes back. A single simple call is better made directly.

The code is the body of an async function: await the tools and return the result, which comes back as JSON. console.log lines come back too. Each method takes one object of the tool's arguments and returns its text result; a call that fails throws. Calls ask for the same approvals as direct calls, and one the user denies ends the execution. The sandbox has no files, network, processes, timers, or modules except through the tools. Your own code may run {seconds} seconds; time waiting on tools does not count.

Namespaces:
{}
codemode.describe(\"tools.grep\") gives a method's TypeScript declaration and codemode.describe(\"tools\") a namespace's; codemode.search(\"words\") finds tools.

{CODEMODE_DECLARATION}

Each execution is recorded with the results of its calls. action \"resume\" with an execution's id runs its code again after a stop or a failure: the calls it already made get their recorded results instead of running again, and a call that differs from the record ends it. Wrap values that change between runs in codemode.step. action \"rollback\" undoes the file writes and edits an execution made, newest first; changes made any other way stay. \"list\" shows recent executions and \"delete\" removes one.",
        catalog.overview().trim_end()
    );
    json!({"type": "function", "function": {"name": TOOL, "description": description, "parameters": {
        "type": "object",
        "properties": {
            "action": {"type": "string", "enum": ["run", "resume", "rollback", "list", "delete"], "description": "run by default"},
            "code": {"type": "string", "description": "For run: the body of an async function"},
            "id": {"type": "string", "description": "For resume, rollback and delete: the execution's id"}
        }
    }}})
}

/// What a call of the tool shows the user: the script's first line, or the action and its
/// execution.
#[must_use]
pub fn summary(args: &Value) -> String {
    match args["action"].as_str().unwrap_or("run") {
        "run" => args["code"]
            .as_str()
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_string(),
        action => format!("{action} {}", args["id"].as_str().unwrap_or_default())
            .trim()
            .to_string(),
    }
}

/// The script that sets up a sandbox's globals: a namespace of methods for each of
/// `catalog`'s, `codemode`, and `console`. It hides the host function inside them.
#[must_use]
pub fn prelude(catalog: &Catalog) -> String {
    format!(
        r#""use strict";
(() => {{
  const host = globalThis.__host;
  delete globalThis.__host;
  const ask = (op, payload) => {{
    const reply = JSON.parse(host(op, JSON.stringify(payload === undefined ? null : payload)));
    if ("error" in reply) throw new Error(reply.error);
    return reply.value;
  }};
  const text = (value) => {{
    if (typeof value === "string") return value;
    try {{ const json = JSON.stringify(value); return json === undefined ? String(value) : json; }}
    catch {{ return String(value); }}
  }};
  const log = (...values) => {{ host("log", JSON.stringify(values.map(text).join(" "))); }};
  globalThis.console = Object.freeze({{ log, info: log, debug: log, warn: log, error: log }});
  const spaces = {spaces};
  for (const [space, methods] of Object.entries(spaces)) {{
    const namespace = {{}};
    for (const [method, tool] of Object.entries(methods)) {{
      namespace[method] = async (args) => ask("call", {{ tool, args: args === undefined ? {{}} : args }});
    }}
    globalThis[space] = Object.freeze(namespace);
  }}
  const evaluate = globalThis.eval;
  globalThis.codemode = Object.freeze({{
    search: async (query) => ask("search", String(query ?? "")),
    describe: async (target) => ask("describe", String(target ?? "")),
    step: async (name, fn) => {{
      const recorded = ask("step_get", String(name));
      if (recorded.found) return recorded.value;
      const value = await fn();
      ask("step_put", {{ name: String(name), value: value === undefined ? null : value }});
      return value;
    }},
    run: async (name, input) => {{
      const source = ask("snippet", String(name));
      const snippet = evaluate("(async (input) => {{\n" + source + "\n}})");
      return await snippet(input);
    }},
    saveSnippet: async (name, source, description) => {{
      ask("save_snippet", {{ name: String(name), source: String(source), description: String(description ?? "") }});
    }},
    snippets: async () => ask("snippets", null),
  }});
}})();
"#,
        spaces = catalog.spaces()
    )
}

/// The script as an expression that evaluates to a promise of its result. Code that is already
/// a function, as `async () => {{ ... }}`, is called; anything else is the body of one.
#[must_use]
pub fn normalize(code: &str) -> String {
    let code = strip_fences(code.trim());
    let function =
        regex::Regex::new(r"^(async\s+)?(function\b|\([^()]*\)\s*=>|[A-Za-z_$][\w$]*\s*=>)")
            .is_ok_and(|re| re.is_match(code));
    if function {
        format!("({code}\n)()")
    } else {
        format!("(async () => {{\n{code}\n}})()")
    }
}

/// Code without the Markdown fence a model sometimes wraps it in.
fn strip_fences(code: &str) -> &str {
    let Some(rest) = code.strip_prefix("```") else {
        return code;
    };
    let body = rest.split_once('\n').map_or("", |(_, body)| body);
    body.trim_end().strip_suffix("```").unwrap_or(body).trim()
}

/// An execution as the model reads it once it has run.
#[must_use]
pub fn report(execution: &Execution, replayed: usize) -> String {
    let mut out = format!(
        "Execution {} {} after {} tool calls",
        execution.id,
        execution.status.label(),
        execution.calls.len()
    );
    if replayed > 0 {
        let _ = write!(out, " ({replayed} replayed from its record)");
    }
    out.push('.');
    match execution.status {
        Status::Paused => {
            let _ = write!(
                out,
                " Resume it with action \"resume\" and id \"{}\".",
                execution.id
            );
        }
        Status::Failed if !execution.calls.is_empty() => {
            let _ = write!(
                out,
                " Fix the cause and resume it with id \"{}\", or undo its file changes with action \"rollback\".",
                execution.id
            );
        }
        Status::Rejected if !execution.calls.is_empty() => {
            let _ = write!(
                out,
                " The calls before it stay applied; action \"rollback\" undoes its file changes."
            );
        }
        _ => {}
    }
    if let Some(error) = &execution.error {
        let _ = write!(out, "\n\nError: {error}");
    }
    if !execution.logs.is_empty() {
        let _ = write!(out, "\n\nLogs:\n{}", execution.logs.join("\n"));
    }
    if let Some(result) = &execution.result {
        let shown = match result {
            Value::String(text) => text.clone(),
            other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
        };
        let _ = write!(out, "\n\nResult:\n{shown}");
    }
    out
}

/// Recent executions, newest first, one per line.
#[must_use]
pub fn listing(executions: &[Execution]) -> String {
    if executions.is_empty() {
        return "No executions are recorded in this session.".into();
    }
    executions
        .iter()
        .map(|e| {
            format!(
                "{}  {}  {} calls  {}",
                e.id,
                e.status.label(),
                e.calls.len(),
                summary(&json!({"code": e.code}))
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_and_functions_both_normalize() {
        assert_eq!(normalize("return 1"), "(async () => {\nreturn 1\n})()");
        assert_eq!(
            normalize("async () => { return 1 }"),
            "(async () => { return 1 }\n)()"
        );
        assert_eq!(
            normalize("```js\nreturn 2\n```"),
            "(async () => {\nreturn 2\n})()"
        );
    }

    #[test]
    fn scripts_call_tools_and_snippets_through_the_host() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        let schema = json!({"type": "object"});
        let catalog = Catalog::new([("grep", None, "grep", "Search", &schema)]);
        let script = sandbox::start(
            prelude(&catalog),
            normalize(
                "const found = await tools.grep({pattern: \"x\"});\nreturn await codemode.run(\"twice\", found);",
            ),
            sandbox::SCRIPT_TIME,
            Arc::new(AtomicBool::new(false)),
        )
        .expect("the sandbox starts");
        let mut asked = Vec::new();
        let outcome = loop {
            match script.messages.recv().expect("the script reports") {
                sandbox::Message::Host { op, payload, reply } => {
                    let answer = match op.as_str() {
                        "call" => json!("a.rs:1: x").to_string(),
                        "snippet" => json!("// twice\nreturn input + input;").to_string(),
                        _ => json!(null).to_string(),
                    };
                    asked.push((op, payload));
                    reply.send(Ok(answer)).expect("the script waits");
                }
                sandbox::Message::Done(outcome) => break outcome,
            }
        };
        script.join();
        assert_eq!(
            outcome.result,
            Ok(Some(json!("a.rs:1: xa.rs:1: x").to_string()))
        );
        assert_eq!(asked[0].0, "call");
        assert_eq!(
            serde_json::from_str::<Value>(&asked[0].1).expect("json"),
            json!({"tool": "grep", "args": {"pattern": "x"}})
        );
    }

    #[test]
    fn the_description_lists_namespaces() {
        let schema = json!({"type": "object"});
        let catalog = Catalog::new([("grep", None, "grep", "Search", &schema)]);
        let text = definition(&catalog)["function"]["description"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(text.contains("- tools: grep"), "{text}");
    }
}
