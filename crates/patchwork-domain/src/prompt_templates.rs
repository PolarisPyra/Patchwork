use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptTemplate {
    pub id: &'static str,
    pub title: &'static str,
    pub body: &'static str,
}

pub const BUILTIN_TEMPLATES: &[PromptTemplate] = &[
    PromptTemplate {
        id: "code-review",
        title: "Code review",
        body: "Review {{files}} for:\n\n- Incorrect behavior or edge cases\n- Performance problems\n- Unnecessary complexity\n- Missing error handling\n\nExplain each issue before making changes.",
    },
    PromptTemplate {
        id: "root-cause-debug",
        title: "Debug an issue",
        body: "Investigate {{symptom}} in {{scope}}.\n\nTrace the root cause before editing any files, list the evidence, and propose the smallest fix.",
    },
    PromptTemplate {
        id: "implementation-plan",
        title: "Implementation plan",
        body: "Plan how to implement {{goal}} in {{project}}.\n\nList the files to change, public API or schema impacts, edge cases, and verification steps before writing code.",
    },
    PromptTemplate {
        id: "refactor-scope",
        title: "Targeted refactor",
        body: "Refactor {{target}} to {{objective}}.\n\nKeep behavior identical, stay strictly within {{target}}, and report any remaining follow-ups.",
    },
    PromptTemplate {
        id: "explain-area",
        title: "Explain architecture",
        body: "Explain how {{topic}} works in {{project}}.\n\nCover data flow, ownership boundaries, and the exact files involved.",
    },
];

#[must_use]
pub fn extract_placeholders(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some((_, after_open)) = rest.split_once("{{") {
        let Some((inside, after_close)) = after_open.split_once("}}") else {
            break;
        };
        let key = inside.trim();
        if !key.is_empty()
            && !key.contains('\n')
            && !out.iter().any(|existing: &String| existing == key)
        {
            out.push(key.to_owned());
        }
        rest = after_close;
    }
    out
}

#[must_use]
pub fn render_template<S: std::hash::BuildHasher>(
    body: &str,
    values: &HashMap<String, String, S>,
) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some((before, after_open)) = rest.split_once("{{") {
        out.push_str(before);
        let Some((inside, after_close)) = after_open.split_once("}}") else {
            out.push_str("{{");
            out.push_str(after_open);
            return out;
        };
        let key = inside.trim();
        if let Some(value) = values.get(key).map(|v| v.trim()).filter(|v| !v.is_empty()) {
            out.push_str(value);
        } else {
            out.push_str("{{");
            out.push_str(inside);
            out.push_str("}}");
        }
        rest = after_close;
    }
    out.push_str(rest);
    out
}
