//! What an agent is told when it starts: to keep its checklist with its own tool, which shell
//! runs its commands, and the system prompt the user gave it.

use std::fmt::Write as _;
use crate::core::provider::{AgentKind, ProviderKind};
use crate::core::settings::Settings;

/// What an agent that takes instructions at launch is told: to keep its task list with its own
/// tool, so the Tasks badge fills in, then which shells are installed and which one runs its
/// commands, then the user's own system prompt for it.
pub(crate) fn agent_instructions(settings: &Settings, agent: AgentKind) -> String {
    [
        checklist_instructions(agent),
        Some(shell_instructions(agent)),
        Some(PREVIEW_INSTRUCTIONS.to_string()),
        system_prompt(settings, agent).map(str::to_string),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n")
}

/// The system prompt the user gave `agent` in Settings, if any and the agent may take one.
pub(crate) fn system_prompt(settings: &Settings, agent: AgentKind) -> Option<&str> {
    if !agent.takes_persona() {
        return None;
    }
    settings
        .system_prompts
        .get(&agent)
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
}

/// The line that tells `agent` to keep a checklist with its own tools, for one that has them.
///
/// Patchwork's own agent is told in its own guidance.
fn checklist_instructions(agent: AgentKind) -> Option<String> {
    let tools = agent.capabilities().checklist_tool?;
    let mut guidance = format!(
        "For any task with more than one step, keep a checklist with your {tools}: add every step \
         before you start, mark each one in progress before you work on it, and mark it done as \
         soon as it is finished."
    );
    if agent == AgentKind::Claude {
        guidance.push_str(
            " When asked to use update_plan for a checklist, use TaskCreate for each step and \
             TaskUpdate for status changes. These tools populate the same Patchwork checklist. \
             Do not search for a separate update_plan tool.\n\n\
             When you need the user to choose between options, call AskUserQuestion with the \
             question and labeled options. Wait for the returned answers before proceeding. \
             Never wait in a shell for input.",
        );
    }
    Some(guidance)
}

/// Which shells are installed and which one runs `agent`'s commands, which is the one its CLI
/// picks.
fn shell_instructions(agent: AgentKind) -> String {
    let mut prompt = String::new();
    let installed = crate::core::system::available_shells();
    if !installed.is_empty() {
        let _ = write!(prompt, "Shells on this machine: {}.", installed.join(", "));
    }
    if let Some(shell) = crate::core::provider::agent_shell(agent) {
        let _ = write!(prompt, " Shell commands run in {shell}; write them for it.");
        if crate::core::system::shell_name(&shell) == "zsh" {
            prompt.push_str(ZSH_NOTES);
        }
    }
    prompt.trim_start().to_string()
}

/// The line that sends an agent's dev servers through Patchwork's preview tools, so every
/// provider's sites open in the chat's browser and stop with the chat.
pub(crate) const PREVIEW_INSTRUCTIONS: &str = "To run a website or web app, use the preview_start \
     tool when you have it instead of starting a dev server in the shell: it starts the server, \
     shows the site to the user in Patchwork's browser, and the other preview tools can look at \
     and use it. A project's servers can be named in .patchwork/launch.json.";

/// Where zsh reads a command written for bash differently, each of which has failed agents'
/// commands outright.
const ZSH_NOTES: &str = " Unlike bash, zsh refuses to run a command with a glob that matches \
     nothing, so quote patterns meant for the program (`--include='*.rs'`, `find -name '*.ts'`); \
     reads a word starting with `=` as a program's path and stops the whole command line when \
     there is none, so quote it (`echo '===='`); and does not split an unquoted `$var` into words.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checklist_guidance_maps_update_plan_only_for_claude() {
        let claude = checklist_instructions(AgentKind::Claude).expect("Claude checklist");
        assert!(claude.contains("update_plan"));
        assert!(claude.contains("TaskCreate"));
        assert!(claude.contains("TaskUpdate"));
        assert!(claude.contains("AskUserQuestion"));
        assert!(!claude.contains("```choices"));
        assert!(!claude.contains("TodoWrite"));
        let codex = checklist_instructions(AgentKind::Codex).expect("Codex checklist");
        assert!(codex.contains("update_plan tool"));
        assert!(!codex.contains("TaskCreate"));
    }
}
