//! What Patchwork does with a message from a chat app: pairing a stranger, answering the
//! agent's request, or sending it on to the chat's chat.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::hub::Seen;
use super::outbound::savable;
use super::platform::Platform;
use super::types::Incoming;
use crate::core::permissions::{Effect, PermissionRule, PermissionScope, RuleRef};
use crate::platform::new_id;
use crate::core::chats::{Approval, ApprovalStatus, Question};
use crate::core::{Error, Core};
use crate::gateway::hub::HUB;

/// How many taken messages the gateway remembers, to know one that arrives again.
const REMEMBERED: usize = 512;

/// How long the same words from the same sender count as one message, on a platform that gives
/// its messages no id.
const SAME_WORDS: Duration = Duration::from_secs(3);

pub(super) const ALLOW: &[&str] = &["allow", "yes", "y", "ok", "approve"];

pub(super) const ALWAYS: &str = "always";

pub(super) const DENY: &[&str] = &["deny", "no", "n", "reject", "cancel"];

/// What a chat app answers to an approval: whether it was allowed, any answers to the
/// questions, and the rule saved with it.
struct Reply {
    allow: bool,
    answers: HashMap<String, Vec<String>>,
    rule: Option<RuleRef>,
}

impl Reply {
    fn of(allow: bool, answers: HashMap<String, Vec<String>>, rule: Option<RuleRef>) -> Self {
        Self {
            allow,
            answers,
            rule,
        }
    }
}

pub(super) fn is_approval_word(text: &str) -> bool {
    let word = text.trim().to_lowercase();
    word == ALWAYS || ALLOW.contains(&word.as_str()) || DENY.contains(&word.as_str())
}

pub(super) fn answers(
    questions: &[Question],
    text: &str,
) -> Result<HashMap<String, Vec<String>>, String> {
    let parts: Vec<&str> = if questions.len() == 1 {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![trimmed]
        }
    } else {
        text.split(['\n', ';'])
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect()
    };
    if parts.len() != questions.len() {
        return Err(if questions.len() == 1 {
            "Give your answer.".to_string()
        } else {
            format!(
                "Answer all {} questions, one line per question.",
                questions.len()
            )
        });
    }
    let mut out = HashMap::new();
    for (question, part) in questions.iter().zip(parts) {
        let picked: Option<Vec<String>> = part
            .split([',', ' '])
            .filter(|n| !n.is_empty())
            .map(|n| {
                n.parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|i| question.options.get(i))
                    .map(|o| o.label.clone())
            })
            .collect();
        let answer = match picked {
            Some(labels) if !labels.is_empty() => {
                if !question.multi_select && labels.len() > 1 {
                    return Err(format!(
                        "Choose only one option for \"{}\".",
                        question.question
                    ));
                }
                labels
            }
            _ => vec![part.to_string()],
        };
        out.insert(question.id.clone(), answer);
    }
    Ok(out)
}

impl Core {
    pub(super) fn gateway_incoming(self: &Arc<Self>, message: &Incoming) {
        if Self::repeated(message) {
            log::info!(
                platform:? = message.platform, id:? = message.id;
                "dropped a chat app message that arrived twice"
            );
            return;
        }
        if !self.is_paired(message.platform, &message.sender) {
            self.pair(message);
            return;
        }
        let (platform, conversation) = (message.platform, message.conversation.as_str());
        self.note_conversation(platform, &message.sender, conversation);
        // An archived chat lets go of the conversation, which then goes to the platform's agent's
        // chat, where it can be seen.
        let chat = self.bound_chat(platform, conversation).filter(|id| {
            self.store()
                .with_chat_as_held(id, |t| t.archived_at.is_none())
                .unwrap_or(false)
        });
        let text = message.text.trim();
        let command = text.starts_with('/');
        if !command && let Some(id) = &chat {
            let waiting = self.waiting_approvals(id);
            let extra_notices = HUB
                .lock()
                .notices
                .iter()
                .filter(|n| {
                    n.platform == platform
                        && n.conversation == conversation
                        && !waiting.iter().any(|w| w.id == n.approval_id)
                        && self.approval_waiting(&n.chat_id, &n.approval_id).is_some()
                })
                .count();
            match waiting.as_slice() {
                [only] if extra_notices == 0 => {
                    if only.secret.is_none()
                        && (!only.questions.is_empty() || is_approval_word(text))
                    {
                        self.answer(platform, conversation, id, only, text);
                        return;
                    }
                }
                [_, ..] => {
                    if is_approval_word(text) {
                        Self::say(
                            platform,
                            conversation,
                            "Several requests are waiting. Press a button on the request you want to answer.",
                        );
                        return;
                    }
                }
                [] => {}
            }
        }
        if !command && self.answer_notice(platform, conversation, text) {
            return;
        }
        if command && self.gateway_command(message, chat.as_deref()) {
            return;
        }
        self.pass_on(message, chat);
    }

    fn repeated(message: &Incoming) -> bool {
        if message.id.is_none() {
            let trimmed = message.text.trim();
            if is_approval_word(trimmed) || trimmed.starts_with("/answer") {
                return false;
            }
        }
        let now = Instant::now();
        let (key, by_id) = match &message.id {
            Some(id) => (id.clone(), true),
            None => (format!("{}\n{}", message.sender, message.text), false),
        };
        let mut state = HUB.lock();
        let again = state.seen.iter().any(|seen| {
            seen.platform == message.platform
                && seen.conversation == message.conversation
                && seen.by_id == by_id
                && seen.key == key
                && (by_id || now.duration_since(seen.at) < SAME_WORDS)
        });
        if !again {
            if state.seen.len() >= REMEMBERED {
                state.seen.pop_front();
            }
            state.seen.push_back(Seen {
                platform: message.platform,
                conversation: message.conversation.clone(),
                key,
                by_id,
                at: now,
            });
        }
        again
    }

    fn pair(&self, message: &Incoming) {
        let (platform, conversation) = (message.platform, message.conversation.as_str());
        if Self::take_gateway_code(&message.text) {
            match self.add_pairing(platform, &message.sender, &message.name, conversation) {
                Ok(()) => Self::say(
                    platform,
                    conversation,
                    "Paired. Send a message to start a chat in Patchwork, or /help for what else you can do.",
                ),
                Err(error) => {
                    log::warn!(error:% = error; "could not save a pairing: {{error}}");
                }
            }
            return;
        }
        let first = HUB.lock().told.insert((platform, message.sender.clone()));
        if first {
            Self::say(
                platform,
                conversation,
                "To use Patchwork here, make a pairing code in Settings → Gateway on your computer and send it here.",
            );
        }
    }

    pub(super) fn waiting_approvals(&self, chat_id: &str) -> Vec<Approval> {
        let running = self.turn_running(chat_id);
        self.store()
            .with_chat_as_held(chat_id, |chat| {
                chat.messages
                    .iter()
                    .rev()
                    .flat_map(|m| m.approvals.iter())
                    .filter(|a| {
                        a.status == ApprovalStatus::Pending && !a.auto && (running || a.by_message)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn answer(
        self: &Arc<Self>,
        platform: Platform,
        conversation: &str,
        chat_id: &str,
        approval: &Approval,
        text: &str,
    ) {
        if approval.secret.is_some() {
            Self::say(
                platform,
                conversation,
                "Enter the secret in Patchwork on your computer. Chat apps never carry it.",
            );
            return;
        }
        let word = text.to_lowercase();
        if !approval.questions.is_empty() {
            if word == "cancel" {
                self.send_answer(
                    platform,
                    conversation,
                    chat_id,
                    &approval.id,
                    Reply::of(false, HashMap::new(), None),
                );
                return;
            }
            let parsed = match answers(&approval.questions, text) {
                Ok(parsed) => parsed,
                Err(reason) => {
                    Self::say(platform, conversation, &reason);
                    return;
                }
            };
            self.send_answer(
                platform,
                conversation,
                chat_id,
                &approval.id,
                Reply::of(true, parsed, None),
            );
            return;
        }
        if word == ALWAYS && savable(approval) {
            self.allow_always(platform, conversation, chat_id, approval);
            return;
        }
        let decision = if DENY.contains(&word.as_str()) {
            Some(false)
        } else if ALLOW.contains(&word.as_str()) {
            Some(true)
        } else {
            None
        };
        let Some(allow) = decision else {
            Self::say(platform, conversation, "Reply allow or deny.");
            return;
        };
        self.send_answer(
            platform,
            conversation,
            chat_id,
            &approval.id,
            Reply::of(allow, HashMap::new(), None),
        );
    }

    /// Records that `approval` is answered here, sends its answer, and tells the chat app when
    /// Patchwork could not take it.
    fn send_answer(
        self: &Arc<Self>,
        platform: Platform,
        conversation: &str,
        chat_id: &str,
        approval: &str,
        reply: Reply,
    ) -> bool {
        HUB.record_answered(approval.to_string(), platform, conversation.to_string());
        match self.respond_approval(chat_id, approval, reply.allow, reply.answers, reply.rule) {
            Ok(()) => true,
            Err(error) => {
                HUB.clear_answered_if(approval, platform, conversation);
                Self::say(
                    platform,
                    conversation,
                    &format!("Patchwork could not answer: {error}"),
                );
                false
            }
        }
    }

    fn allow_always(
        self: &Arc<Self>,
        platform: Platform,
        conversation: &str,
        chat_id: &str,
        approval: &Approval,
    ) {
        let project = self
            .store()
            .with_chat_as_held(chat_id, |t| t.project_id.clone())
            .flatten();
        let name = project.as_ref().map_or_else(
            || "Chats".to_string(),
            |id| {
                self.store()
                    .settings()
                    .projects
                    .into_iter()
                    .find(|p| &p.id == id)
                    .map_or_else(|| "this project".to_string(), |p| p.name)
            },
        );
        let scope = project.map_or(PermissionScope::Chats, PermissionScope::Project);
        let rules: Vec<PermissionRule> = approval
            .kind
            .iter()
            .flat_map(|kind| {
                approval.suggestions.iter().map(|pattern| PermissionRule {
                    id: new_id(),
                    kind: *kind,
                    pattern: pattern.clone(),
                    effect: Effect::Allow,
                })
            })
            .collect();
        let rule = rules.first().map(|r| RuleRef {
            scope: scope.clone(),
            rule_id: Some(r.id.clone()),
        });
        if !self.send_answer(
            platform,
            conversation,
            chat_id,
            &approval.id,
            Reply::of(true, HashMap::new(), rule),
        ) {
            return;
        }
        // Saved after the answer, so the rules answer the other requests waiting, not this one.
        let saved = match self.save_permission_rules(&scope, rules) {
            Ok(()) => format!("Patchwork will allow this in {name} from now on."),
            Err(error) => format!("Allowed this once. Patchwork could not save the rule: {error}"),
        };
        Self::say(platform, conversation, &saved);
    }

    fn pass_on(self: &Arc<Self>, message: &Incoming, chat: Option<String>) {
        let (platform, conversation) = (message.platform, message.conversation.as_str());
        let attachments: Vec<_> = message
            .files
            .iter()
            .filter_map(|bytes| self.attach_image(bytes).ok())
            .collect();
        let text = message.text.trim().to_string();
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        let (id, new) = match chat {
            Some(id) => (id, false),
            None => match self.open_gateway_chat(platform, conversation) {
                Ok(opened) => opened,
                Err(error) => {
                    Self::say(
                        platform,
                        conversation,
                        &format!("Patchwork could not start a chat: {error}"),
                    );
                    return;
                }
            },
        };
        // A dispatcher's access is the one in Settings, so changing it there or from a chat
        // app reaches the conversations that already have one.
        let access = self.store().settings().gateway.access;
        if !new
            && self.is_dispatcher(&id)
            && self
                .store()
                .with_chat_as_held(&id, |t| t.access_mode != access)
                .unwrap_or(false)
            && let Err(error) = self.chats().set_access_mode(&id, access)
        {
            log::warn!(error:% = error; "could not set a chat's access: {{error}}");
        }
        // A dispatcher takes words, not commands: its agent would answer a leading slash itself,
        // as a command it does not have.
        let words = text.trim_start_matches('/');
        let text = if self.is_dispatcher(&id) && !words.is_empty() {
            words.to_string()
        } else {
            text
        };
        let queue = self.turn_running(&id) && !self.store().settings().steer_while_working;
        match self.send_message_from(
            id.clone(),
            text,
            attachments,
            queue,
            Some((platform, conversation)),
        ) {
            Ok(_) => {
                if let Some(connector) = HUB.connector(platform) {
                    connector.typing(conversation);
                }
            }
            Err(error) => {
                // A chat that could not take its first message leaves nothing behind.
                if new {
                    self.unbind_chat(&id);
                    self.chats().discard(&id);
                }
                Self::say(
                    platform,
                    conversation,
                    &format!("Patchwork could not send that: {error}"),
                );
            }
        }
    }

    fn open_gateway_chat(
        self: &Arc<Self>,
        platform: Platform,
        conversation: &str,
    ) -> Result<(String, bool), Error> {
        let chosen = HUB
            .lock()
            .conversations
            .get_mut(&(platform, conversation.to_string()))
            .and_then(|c| c.project.take());
        if chosen.is_none()
            && let Some(id) = self.chat_app_chat(platform)
        {
            self.bind_conversation(platform, conversation, Some(&id));
            return Ok((id, false));
        }
        let main = chosen.is_none();
        let id = self.open_chat_app_run(platform, chosen, main)?.id;
        self.bind_conversation(platform, conversation, Some(&id));
        Ok((id, true))
    }
}
