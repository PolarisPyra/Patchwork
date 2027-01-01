//! The few slash commands a chat app conversation can send, which Patchwork answers itself
//! instead of passing to the agent: the ones that act on the conversation itself, and the ones
//! the buttons under a notice send. Everything else is asked for in words and done through the
//! capabilities.

use std::fmt::Write as _;
use std::sync::Arc;

use super::hub::Place;
use super::platform::Platform;
use super::types::Incoming;
use crate::core::Core;
use crate::gateway::hub::HUB;

/// What `/help` answers.
const HELP: &str = "Say what you want in your own words: ask what is running, start or stop a chat, change a setting or the theme, open a project or a file on the computer, and the rest. Ask what Patchwork can do here for the whole list.

/new: start this conversation over with the next message
/new <project>: talk straight to a new chat in a project
/stop: stop the reply being written
/clear: delete the messages here and start this conversation over
/accounts: list each provider's accounts, their status and which new tasks start on

When the agent asks before acting, reply allow, always or deny, or press a button. When it asks a question, reply with the numbers of the answers, one line per question.";

impl Core {
    pub(super) fn gateway_command(
        self: &Arc<Self>,
        message: &Incoming,
        chat: Option<&str>,
    ) -> bool {
        let (platform, conversation) = (message.platform, message.conversation.as_str());
        let text = message.text.trim().trim_start_matches('/');
        let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        // Telegram names the bot in commands sent in groups: `/new@patchwork_bot`.
        let word = word.split('@').next().unwrap_or(word).to_lowercase();
        let rest = rest.trim();
        let settings = self.store().settings();
        let reply = match word.as_str() {
            "help" | "start" => HELP.to_string(),
            "new" => {
                let project = if rest.is_empty() {
                    None
                } else if rest.eq_ignore_ascii_case("chat") {
                    Some(Place::Conversation)
                } else {
                    let lower = rest.to_lowercase();
                    let found = settings
                        .projects
                        .iter()
                        .find(|p| p.name.to_lowercase() == lower)
                        .or_else(|| {
                            settings
                                .projects
                                .iter()
                                .find(|p| p.name.to_lowercase().contains(&lower))
                        });
                    let Some(p) = found else {
                        Self::say(
                            platform,
                            conversation,
                            &format!("No project is named {rest}. Ask which projects there are."),
                        );
                        return true;
                    };
                    Some(Place::Project(p.id.clone()))
                };
                let name = match &project {
                    Some(Place::Project(id)) => settings
                        .projects
                        .iter()
                        .find(|p| &p.id == id)
                        .map(|p| p.name.clone()),
                    Some(Place::Conversation) => None,
                    None => settings
                        .gateway
                        .project_id
                        .as_ref()
                        .and_then(|id| settings.projects.iter().find(|p| &p.id == id))
                        .map(|p| p.name.clone()),
                };
                self.bind_conversation(platform, conversation, None);
                HUB.lock()
                    .set_conversation_project((platform, conversation.to_string()), project);
                match name {
                    Some(name) => format!("Your next message starts a new chat in {name}."),
                    None => "Your next message starts a new chat.".to_string(),
                }
            }
            "stop" => match chat {
                Some(id) if self.compacting(id) => {
                    "Compacting context right now; wait for it to finish.".to_string()
                }
                Some(id) if self.turn_running(id) => {
                    self.cancel_turn(id);
                    "Stopped.".to_string()
                }
                _ => "Nothing is running.".to_string(),
            },
            "clear" => {
                if let Some(id) = chat
                    && self.turn_running(id)
                {
                    self.cancel_turn(id);
                }
                self.clear_conversation(platform, conversation);
                return true;
            }
            "accounts" => self.gateway_accounts(),
            "mute" => self.mute_notices(rest),
            "resume" => self.resume_at_reset(rest),
            "answer" => {
                let (id, reply) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                self.answer_by_id(platform, conversation, id, reply.trim());
                return true;
            }
            _ => return false,
        };
        Self::say(platform, conversation, &reply);
        true
    }

    /// Lists each provider's accounts without any credential: name, status, plan and default.
    fn gateway_accounts(&self) -> String {
        let summary = self.accounts_summary();
        let mut lines = Vec::new();
        for provider in summary["providers"].as_array().into_iter().flatten() {
            let title = provider["title"].as_str().unwrap_or("Provider");
            let mut items = Vec::new();
            for account in provider["accounts"].as_array().into_iter().flatten() {
                let name = account["name"].as_str().unwrap_or("Account");
                let status = account["status"].as_str().unwrap_or("Status unknown");
                let mut line = format!("{name} ({status}");
                if let Some(plan) = account["plan"].as_str().filter(|plan| !plan.is_empty()) {
                    let _ = write!(line, ", {plan}");
                }
                line.push(')');
                if account["default_for_new_tasks"].as_bool() == Some(true) {
                    line.push_str(" [default]");
                }
                items.push(line);
            }
            lines.push(format!("{title}: {}", items.join("; ")));
        }
        lines.push(
            "Pick an account for new tasks in Settings → Accounts. Patchwork never switches \
             accounts on its own."
                .to_string(),
        );
        lines.join("\n")
    }

    fn clear_conversation(self: &Arc<Self>, platform: Platform, conversation: &str) {
        let Some(connector) = HUB.connector(platform) else {
            return;
        };
        self.bind_conversation(platform, conversation, None);
        let (weak, conversation) = (Arc::downgrade(self), conversation.to_string());
        let spawned = std::thread::Builder::new()
            .name("gateway-clear".to_string())
            .spawn(move || {
                let reply = match connector.clear(&conversation) {
                    Ok(true) => "Cleared. Your next message starts a new chat.".to_string(),
                    Ok(false) => format!(
                        "Cleared Patchwork's messages. {} does not let it delete yours here. Your next message starts a new chat.",
                        platform.label()
                    ),
                    Err(error) => format!(
                        "Patchwork could not delete the messages here: {error}. Your next message starts a new chat."
                    ),
                };
                if weak.upgrade().is_some() {
                    Self::say(platform, &conversation, &reply);
                }
            });
        if let Err(error) = spawned {
            log::error!(error:% = error; "could not start clearing a conversation: {{error}}");
        }
    }
}
