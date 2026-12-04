//! The tools a script can call, as the namespaces and methods it sees, with the TypeScript
//! declarations the model reads to call them and the search it finds them with.

// Rust guideline compliant 2026-10-09

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

/// The namespace Patchwork's own tools are under.
pub const TOOLS_SPACE: &str = "tools";

/// Most results `codemode.search` gives.
pub const SEARCH_LIMIT: usize = 50;

/// Namespaces that would hide a global the script needs.
const RESERVED: &[&str] = &[
    "codemode",
    "console",
    "globalThis",
    "Object",
    "Array",
    "String",
    "Number",
    "Boolean",
    "Symbol",
    "Math",
    "JSON",
    "Date",
    "RegExp",
    "Promise",
    "Error",
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "Reflect",
    "Proxy",
    "BigInt",
    "Intl",
    "eval",
    "undefined",
    "NaN",
    "Infinity",
    "input",
    "arguments",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// What the model is told `codemode` offers.
pub const CODEMODE_DECLARATION: &str = r"declare namespace codemode {
  /** Tools whose name or description matches the words of query, best first, at most 50. */
  function search(query: string): Promise<{ name: string; description: string }[]>;
  /** The TypeScript declaration of a namespace (`tools`) or a method (`tools.read_file`). */
  function describe(target: string): Promise<string>;
  /** Runs fn once and records its value: a resumed execution gets the recorded value instead of running it again. Wrap anything that differs between runs, such as Date.now() or Math.random(). */
  function step<T>(name: string, fn: () => T | Promise<T>): Promise<T>;
  /** Runs a saved snippet with input, and returns what it returns. */
  function run(name: string, input?: unknown): Promise<unknown>;
  /** Saves source, the body of an async function given `input`, as a snippet of this project for later scripts. */
  function saveSnippet(name: string, source: string, description?: string): Promise<void>;
  /** The project's saved snippets. */
  function snippets(): Promise<{ name: string; description: string }[]>;
}";

/// One tool a script can call, as `space.method(args)`.
#[derive(Debug, Clone)]
pub struct Method {
    pub space: String,
    pub method: String,
    /// The tool's name in the agent's tool list, which the call runs.
    pub tool: String,
    pub description: String,
    pub parameters: Value,
}

/// The tools a script can call.
#[derive(Debug, Default, Clone)]
pub struct Catalog {
    methods: Vec<Method>,
}

impl Catalog {
    /// Builds the catalog from each tool's name in the tool list, the MCP server it comes from,
    /// its name on that server, its description and its parameters. Patchwork's own tools go in
    /// `tools`; an MCP server's go in a namespace named after the server.
    #[must_use]
    pub fn new<'a>(
        entries: impl IntoIterator<Item = (&'a str, Option<&'a str>, &'a str, &'a str, &'a Value)>,
    ) -> Self {
        let mut taken: HashSet<(String, String)> = HashSet::new();
        let mut methods = Vec::new();
        for (tool, server, name, description, parameters) in entries {
            let space = server.map_or_else(|| TOOLS_SPACE.to_string(), space_name);
            let base = identifier(name);
            let mut method = base.clone();
            let mut n = 2;
            while taken.contains(&(space.clone(), method.clone())) {
                method = format!("{base}_{n}");
                n += 1;
            }
            taken.insert((space.clone(), method.clone()));
            methods.push(Method {
                space,
                method,
                tool: tool.to_string(),
                description: description.to_string(),
                parameters: parameters.clone(),
            });
        }
        Catalog { methods }
    }

    #[must_use]
    pub fn methods(&self) -> &[Method] {
        &self.methods
    }

    /// Each namespace's methods and the tools they run, for the sandbox's prelude.
    #[must_use]
    pub fn spaces(&self) -> Value {
        let mut spaces: BTreeMap<&str, serde_json::Map<String, Value>> = BTreeMap::new();
        for m in &self.methods {
            spaces
                .entry(&m.space)
                .or_default()
                .insert(m.method.clone(), json!(m.tool));
        }
        json!(spaces)
    }

    /// The namespaces as the tool's description lists them: each one's methods, or only how many
    /// there are when they are too many to list.
    #[must_use]
    pub fn overview(&self) -> String {
        let mut spaces: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for m in &self.methods {
            spaces.entry(&m.space).or_default().push(&m.method);
        }
        let mut out = String::new();
        for (space, methods) in spaces {
            if methods.len() <= 24 {
                let _ = writeln!(out, "- {space}: {}", methods.join(", "));
            } else {
                let _ = writeln!(out, "- {space}: {} methods", methods.len());
            }
        }
        out
    }

    /// The method a dotted name such as `tools.read_file` names.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Method> {
        let (space, method) = name.split_once('.')?;
        self.methods
            .iter()
            .find(|m| m.space == space && m.method == method)
    }

    /// The method that runs `tool`.
    #[must_use]
    pub fn by_tool(&self, tool: &str) -> Option<&Method> {
        self.methods.iter().find(|m| m.tool == tool)
    }

    /// Tools whose names and descriptions hold the most of the query's words, best first.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<Value> {
        let words: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        let mut scored: Vec<(usize, &Method)> = self
            .methods
            .iter()
            .filter_map(|m| {
                let name = format!("{}.{}", m.space, m.method).to_lowercase();
                let description = m.description.to_lowercase();
                let score: usize = words
                    .iter()
                    .map(|w| {
                        usize::from(name.contains(w.as_str())) * 3
                            + usize::from(description.contains(w.as_str()))
                    })
                    .sum();
                (words.is_empty() || score > 0).then_some((score, m))
            })
            .collect();
        scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        scored
            .into_iter()
            .take(SEARCH_LIMIT)
            .map(|(_, m)| {
                json!({"name": format!("{}.{}", m.space, m.method), "description": first_sentence(&m.description)})
            })
            .collect()
    }

    /// The declaration of a namespace, a method, or `codemode`.
    #[must_use]
    pub fn describe(&self, target: &str) -> Option<String> {
        let target = target.trim();
        if target == "codemode" {
            return Some(CODEMODE_DECLARATION.to_string());
        }
        if let Some(method) = self.find(target) {
            return Some(format!(
                "declare namespace {} {{\n{}}}",
                method.space,
                declaration(method)
            ));
        }
        let methods: Vec<&Method> = self.methods.iter().filter(|m| m.space == target).collect();
        if methods.is_empty() {
            return None;
        }
        let mut out = format!("declare namespace {target} {{\n");
        for method in methods {
            out.push_str(&declaration(method));
        }
        out.push('}');
        Some(out)
    }
}

/// A method's declaration inside its namespace.
fn declaration(method: &Method) -> String {
    let mut out = String::new();
    if !method.description.trim().is_empty() {
        let _ = writeln!(out, "  /** {} */", doc(&method.description));
    }
    let _ = writeln!(
        out,
        "  function {}(args: {}): Promise<string>;",
        method.method,
        ts_type(&method.parameters, 1)
    );
    out
}

/// A JSON Schema as a TypeScript type. What it cannot express becomes `unknown`.
#[must_use]
pub fn ts_type(schema: &Value, depth: usize) -> String {
    if depth > 8 {
        return "unknown".into();
    }
    let Some(object) = schema.as_object() else {
        return if schema == &Value::Bool(false) {
            "never".into()
        } else {
            "unknown".into()
        };
    };
    if let Some(value) = object.get("const") {
        return value.to_string();
    }
    if let Some(values) = object.get("enum").and_then(Value::as_array) {
        let parts: Vec<String> = values.iter().map(Value::to_string).collect();
        if !parts.is_empty() {
            return parts.join(" | ");
        }
    }
    for (key, joiner) in [("anyOf", " | "), ("oneOf", " | "), ("allOf", " & ")] {
        if let Some(list) = object.get(key).and_then(Value::as_array) {
            let parts: Vec<String> = list
                .iter()
                .map(|s| format!("({})", ts_type(s, depth + 1)))
                .collect();
            if !parts.is_empty() {
                return parts.join(joiner);
            }
        }
    }
    match object.get("type") {
        Some(Value::Array(types)) => {
            let parts: Vec<String> = types
                .iter()
                .map(|t| {
                    let mut single = object.clone();
                    single.insert("type".into(), t.clone());
                    ts_type(&Value::Object(single), depth + 1)
                })
                .collect();
            parts.join(" | ")
        }
        Some(Value::String(t)) => match t.as_str() {
            "string" => "string".into(),
            "number" | "integer" => "number".into(),
            "boolean" => "boolean".into(),
            "null" => "null".into(),
            "array" => match object.get("items") {
                Some(items) => format!("({})[]", ts_type(items, depth + 1)),
                None => "unknown[]".into(),
            },
            "object" => object_type(object, depth),
            _ => "unknown".into(),
        },
        _ if object.contains_key("properties") => object_type(object, depth),
        _ => "unknown".into(),
    }
}

fn object_type(object: &serde_json::Map<String, Value>, depth: usize) -> String {
    let required: HashSet<&str> = object
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let properties = object.get("properties").and_then(Value::as_object);
    let extra = match object.get("additionalProperties") {
        Some(Value::Bool(false)) => None,
        Some(Value::Object(schema)) => Some(ts_type(&Value::Object(schema.clone()), depth + 1)),
        _ if properties.is_none_or(serde_json::Map::is_empty) => Some("unknown".into()),
        _ => None,
    };
    let pad = "  ".repeat(depth + 1);
    let mut out = String::from("{\n");
    for (name, schema) in properties.into_iter().flatten() {
        if let Some(description) = schema["description"]
            .as_str()
            .filter(|d| !d.trim().is_empty())
        {
            let _ = writeln!(out, "{pad}/** {} */", doc(description));
        }
        let optional = if required.contains(name.as_str()) {
            ""
        } else {
            "?"
        };
        let _ = writeln!(
            out,
            "{pad}{}{optional}: {};",
            property_name(name),
            ts_type(schema, depth + 1)
        );
    }
    if let Some(extra) = extra {
        let _ = writeln!(out, "{pad}[key: string]: {extra};");
    }
    let _ = write!(out, "{}}}", "  ".repeat(depth));
    out
}

/// A property name as TypeScript writes it: bare when it is an identifier, quoted otherwise.
fn property_name(name: &str) -> String {
    if identifier(name) == name {
        name.to_string()
    } else {
        Value::String(name.to_string()).to_string()
    }
}

/// Text that is safe inside a `/** */` comment, on one line.
fn doc(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("*/", "* /")
}

fn first_sentence(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.find(". ") {
        Some(end) => text[..=end].to_string(),
        None => text,
    }
}

/// A name as a JavaScript identifier: anything else becomes `_`, and a leading digit gets one.
#[must_use]
pub fn identifier(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

/// The namespace an MCP server's tools go in: its name as an identifier, kept clear of the
/// globals a script needs and of Patchwork's own tools.
fn space_name(server: &str) -> String {
    let name = identifier(server);
    if name == TOOLS_SPACE || RESERVED.contains(&name.as_str()) {
        format!("{name}_mcp")
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let read = json!({"type": "object", "properties": {
            "path": {"type": "string", "description": "Where it is"},
            "limit": {"type": "integer"}
        }, "required": ["path"]});
        let issue = json!({"type": "object", "properties": {
            "state": {"enum": ["open", "closed"]},
            "labels": {"type": "array", "items": {"type": "string"}},
            "my-field": {"type": ["string", "null"]}
        }});
        Catalog::new([
            (
                "read_file",
                None,
                "read_file",
                "Read a file. Returns lines.",
                &read,
            ),
            (
                "mcp__github__list-issues",
                Some("github"),
                "list-issues",
                "List the issues of a repository",
                &issue,
            ),
            ("mcp__json__x", Some("JSON"), "x", "", &issue),
        ])
    }

    #[test]
    fn mcp_servers_get_namespaces_of_identifiers() {
        let catalog = catalog();
        assert_eq!(
            catalog.spaces()["github"]["list_issues"],
            "mcp__github__list-issues"
        );
        assert_eq!(catalog.spaces()["JSON_mcp"]["x"], "mcp__json__x");
        assert_eq!(catalog.spaces()["tools"]["read_file"], "read_file");
    }

    #[test]
    fn schemas_become_typescript() {
        let text = catalog().describe("tools.read_file").expect("declared");
        assert!(text.contains("/** Where it is */"), "{text}");
        assert!(text.contains("path: string;"), "{text}");
        assert!(text.contains("limit?: number;"), "{text}");
        let issues = catalog().describe("github").expect("declared");
        assert!(
            issues.contains("state?: \"open\" | \"closed\";"),
            "{issues}"
        );
        assert!(issues.contains("labels?: (string)[];"), "{issues}");
        assert!(issues.contains("\"my-field\"?: string | null;"), "{issues}");
    }

    #[test]
    fn search_ranks_name_matches_first() {
        let found = catalog().search("issues");
        assert_eq!(found[0]["name"], "github.list_issues");
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn unknown_targets_have_no_declaration() {
        assert!(catalog().describe("nothing").is_none());
        assert!(catalog().describe("codemode").is_some());
    }
}
