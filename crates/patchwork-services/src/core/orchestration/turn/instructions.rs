//! What an agent is told when it starts: to keep its checklist with its own tool, which shell
//! runs its commands, how to talk with the user while it works, and the system prompt the user
//! gave it.

use std::fmt::Write as _;
use crate::core::provider::{AgentKind, ProviderKind};
use crate::core::settings::Settings;

/// What an agent that takes instructions at launch is told: to keep its task list with its own
/// tool, so the Tasks badge fills in, then which shells are installed and which one runs its
/// commands, then what every agent is told.
pub(crate) fn agent_instructions(settings: &Settings, agent: AgentKind) -> String {
    [
        checklist_instructions(agent),
        Some(shell_instructions(agent)),
        Some(shared_instructions(settings, agent)),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n")
}

/// What every agent that takes instructions is told, whichever way its CLI takes them: how to
/// talk with the user while it works, to run sites through the preview tools, and the user's own
/// system prompt for it, last so it can change the rest.
pub(crate) fn shared_instructions(settings: &Settings, agent: AgentKind) -> String {
    [
        Some(CONVERSATION_INSTRUCTIONS),
        Some(PREVIEW_INSTRUCTIONS),
        Some(DELIVERY_INSTRUCTIONS),
        system_prompt(settings, agent),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n\n")
}

/// The system prompt the user gave `agent` in Settings, if any and the agent may take one.
fn system_prompt(settings: &Settings, agent: AgentKind) -> Option<&str> {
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
         soon as it is finished. Before your final reply, check the plan against the results and \
         send any missing status updates with {tools}. Leave blocked or unverified work open."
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

/// How an agent talks with the user while it works: in short messages at the points that matter,
/// so the chat reads as a conversation and its tool calls stay in the background.
const CONVERSATION_INSTRUCTIONS: &str = "Work with the user like a teammate pairing one on one, \
     and keep them with you as you work instead of going quiet behind long runs of tool calls. \
     Before you start an investigation or an edit across several files, say in one or two \
     sentences what you are about to do. Talk in findings and decisions, not tool logs: the chat \
     already shows every file you read and every command you run, so never narrate a tool call \
     or its arguments. Check in with one or two plain sentences at real turning points: when you \
     find the root cause, when you move from investigating to editing, when you start verifying, \
     and when you hit a snag or change the plan. When something blocks you or the request can be \
     read two ways, say so in the chat early instead of retrying in silence. Keep every message \
     natural and short: no status headers such as \"Status:\" or \"Next steps:\", no filler \
     openers, no walls of text partway through a task, and no em dashes.";

/// The line that sends an agent's dev servers through Patchwork's preview tools, so every
/// provider's sites open in the chat's browser and stop with the chat.
const PREVIEW_INSTRUCTIONS: &str = "To run a website or web app, use the preview_start \
     tool when you have it instead of starting a dev server in the shell: it starts the server, \
     shows the site to the user in Patchwork's browser, and the other preview tools can look at \
     and use it. A project's servers can be named in .patchwork/launch.json.";

/// How an agent hands files and pictures to the user so they render inline on desktop and phone.
const DELIVERY_INSTRUCTIONS: &str = "To send an image or file to the user, including when they \
     ask to view it on their phone, call send_user_file with the file path and a short caption so \
     it renders inline in Patchwork on desktop and mobile.";

/// Where zsh reads a command written for bash differently, each of which has failed agents'
/// commands outright.
const ZSH_NOTES: &str = " Unlike bash, zsh refuses to run a command with a glob that matches \
     nothing, so quote patterns meant for the program (`--include='*.rs'`, `find -name '*.ts'`); \
     reads a word starting with `=` as a program's path and stops the whole command line when \
     there is none, so quote it (`echo '===='`); and does not split an unquoted `$var` into words.";
