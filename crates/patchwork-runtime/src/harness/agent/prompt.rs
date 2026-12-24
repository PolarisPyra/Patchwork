//! The system prompt the agent runs with: Patchwork's guidance, the project's instructions, and the provider's own prompt from Settings.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use super::Request;

pub(super) fn system_prompt(
    request: &Request,
    root_dir: &Path,
    deferred_mcp_servers: &BTreeMap<String, usize>,
) -> String {
    let root = &request.root;
    let git = root_dir.join(".git").exists();
    let today =
        crate::platform::time::format_rfc3339_ms(crate::platform::now_ms()).unwrap_or_default();
    let today = today.get(..10).unwrap_or(&today);
    let custom = request.system_prompt.trim();
    if request.dispatcher {
        let instructions = request.instructions.as_deref().unwrap_or_default();
        let mut prompt = format!("{instructions}\n\nToday is {today}.");
        if !custom.is_empty() {
            let _ = write!(prompt, "\n\n{custom}");
        }
        return prompt;
    }
    let mut prompt = format!(
        "You are a coding agent working in Patchwork, a desktop workspace, on the user's own machine.\n\
         You are working in {root}{}. Today is {today}. The platform is {}.\n\n{GUIDANCE}",
        if git { ", a git repository" } else { "" },
        std::env::consts::OS,
    );
    if !deferred_mcp_servers.is_empty() {
        let servers = deferred_mcp_servers
            .iter()
            .map(|(name, count)| {
                format!(
                    "{name} ({count} {})",
                    if *count == 1 { "tool" } else { "tools" }
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let _ = write!(
            prompt,
            "\n\nExternal MCP servers available on demand via search_mcp_tools and call_mcp_tool: {servers}."
        );
    }
    if let Some(instructions) = &request.instructions {
        let _ = write!(prompt, "\n\n{instructions}");
    }
    for name in ["AGENTS.md", "CLAUDE.md"] {
        if let Ok(text) = std::fs::read_to_string(root_dir.join(name)) {
            let _ = write!(
                prompt,
                "\n\nThe project's instructions, from {name}:\n\n{text}"
            );
            break;
        }
    }
    // The user's own prompt comes last, as it does for the CLIs, so a project's file does not
    // override it.
    if !custom.is_empty() {
        let _ = write!(prompt, "\n\n{custom}");
    }
    prompt
}

const GUIDANCE: &str = "\
Help with software engineering tasks: fixing bugs, adding features, refactoring, explaining code.
- Use the tools to look before you act: read files before you edit them, and search the code instead of guessing.
- Make the smallest change that does what was asked, in the style of the code around it.
- Prefer edit_file for changes to existing files; write_file is for new files or full rewrites.
- Run the project's own build, lint, or test commands with bash when they help you check your work.
- For a task of several steps, keep a checklist with update_plan: list every step before you start, then call it again with the whole list each time a step starts or finishes.
- Ask with ask_user only when a decision is genuinely the user's; otherwise make the sensible choice.
- When a tool is denied, do not retry it; find another way or ask.
- Be brief. Write in Markdown, and say what you changed and anything left undone when you finish.";
