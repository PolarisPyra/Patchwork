//! What goes back out to chat apps: a chat's reply as it is written, the agent's requests, and
//! the whole reply when the turn ends.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use super::hub::Out;
use super::files::MESSAGES;
use super::net::chunks;
use super::platform::Platform;
use super::types::{Binding, Button};
use crate::core::Core;
use crate::core::provider::clip;
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::chats::{Approval, ApprovalStatus, Message, MessageStatus, Role};
use crate::gateway::hub::HUB;

/// How often the reply a chat app shows being written changes at most.
const REPLY_EVERY: Duration = Duration::from_millis(1500);

/// How often a working chat shows typing at most.
const TYPING_EVERY: Duration = Duration::from_secs(5);

/// How often `forward` re-checks whether the user went away during a burst of streaming deltas.
const AWAY_CHECK_EVERY: Duration = Duration::from_secs(1);

/// The most characters of a tool's summary or a request's detail a chat app is shown.
const DETAIL_LIMIT: usize = 1500;

/// The most files a reply lists as changed.
const FILES_LISTED: usize = 10;

/// What a chat app was shown of a turn that is working.
#[derive(Default)]
pub(crate) struct Progress {
    /// The reply written so far.
    text: String,
    shown: Option<Instant>,
    typed: Option<Instant>,
    /// Whether the turn was asked for on the computer, so its conversations hear none of it.
    local: bool,
    /// Tool call ids whose images were already forwarded during this turn.
    sent_images: HashSet<String>,
    /// The message holding the reply in each chat, by platform and chat; empty where it cannot
    /// be edited.
    notes: HashMap<(Platform, String), String>,
}

pub(super) fn forward(core: &Weak<Core>, events: &Receiver<Out>) {
    let mut working: HashMap<String, Progress> = HashMap::new();
    let mut was_away = false;
    let mut last_away_check: Option<Instant> = None;
    let check_away = |core: &Arc<Core>, was_away: &mut bool, last_check: &mut Option<Instant>| {
        let away_now = core.away();
        if away_now && !*was_away {
            core.flush_pending_approvals(None);
        }
        *was_away = away_now;
        *last_check = Some(Instant::now());
    };
    loop {
        match events.recv_timeout(Duration::from_secs(15)) {
            Ok(out) => {
                let Some(core) = core.upgrade() else {
                    return;
                };
                let streaming_delta = matches!(
                    &out,
                    Out::Event(ChatEventEnvelope {
                        event: ChatEvent::TextDelta { .. } | ChatEvent::Thinking { .. },
                        ..
                    })
                );
                match out {
                    Out::Event(event) => core.send_out(event, &mut working),
                    Out::Sent {
                        chat_id,
                        message,
                        from,
                    } => {
                        if let (Some(_), Some(progress)) = (&from, working.get_mut(&chat_id)) {
                            progress.local = false;
                        }
                        core.show_sent(&chat_id, &message, from.as_ref());
                    }
                }
                if !streaming_delta
                    || last_away_check.is_none_or(|at| at.elapsed() >= AWAY_CHECK_EVERY)
                {
                    check_away(&core, &mut was_away, &mut last_away_check);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(core) = core.upgrade() else {
                    return;
                };
                check_away(&core, &mut was_away, &mut last_away_check);
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// What a chat app is shown of the agent's request, and the buttons that answer it.
pub(super) fn request(approval: &Approval) -> (String, Vec<Button>) {
    if approval.secret.is_some() {
        let text = format!(
            "The agent asks for a secret: {}. Enter it in Patchwork on your computer.",
            approval.title
        );
        return (text, Vec::new());
    }
    if approval.questions.is_empty() {
        let mut text = approval.title.clone();
        if !approval.detail.trim().is_empty() {
            text.push_str("\n\n");
            text.push_str(&clip(&approval.detail, DETAIL_LIMIT));
        }
        let mut answers = vec![("Allow", "allow"), ("Deny", "deny")];
        if savable(approval) {
            text.push_str("\n\nReply allow, always or deny.");
            answers.insert(1, ("Always allow", "always"));
        } else {
            text.push_str("\n\nReply allow or deny.");
        }
        let buttons = answers
            .into_iter()
            .map(|(label, reply)| Button {
                label: label.to_string(),
                reply: reply.to_string(),
            })
            .collect();
        return (text, buttons);
    }
    let mut blocks = Vec::new();
    for q in &approval.questions {
        let mut block = if q.header.trim().is_empty() {
            q.question.clone()
        } else {
            format!("{}: {}", q.header, q.question)
        };
        for (i, option) in q.options.iter().enumerate() {
            let _ = write!(block, "\n{}. {}", i + 1, option.label);
            if !option.description.trim().is_empty() {
                let _ = write!(block, ": {}", option.description);
            }
        }
        blocks.push(block);
    }
    let how = if approval.questions.len() > 1 {
        "Reply with one line per question: the numbers of your answers, or your answer in words."
    } else if approval.questions.iter().any(|q| q.multi_select) {
        "Reply with the numbers of your answers, separated by commas, or your answer in words."
    } else {
        "Reply with the number of your answer, or your answer in words."
    };
    blocks.push(how.to_string());
    let buttons = match approval.questions.as_slice() {
        [q] if !q.multi_select => q
            .options
            .iter()
            .enumerate()
            .map(|(i, o)| Button {
                label: o.label.clone(),
                reply: (i + 1).to_string(),
            })
            .collect(),
        _ => Vec::new(),
    };
    (blocks.join("\n\n"), buttons)
}

/// Whether "Always allow" can save rules that answer requests like `approval` from now on.
pub(super) fn savable(approval: &Approval) -> bool {
    approval.questions.is_empty() && approval.kind.is_some() && !approval.suggestions.is_empty()
}

#[derive(Clone, Copy)]
pub(super) enum Resolution {
    Expired,
    Answered,
    Allowed { auto: bool },
    Denied { auto: bool },
}

impl Resolution {
    pub(super) fn from_event(event: &ChatEvent) -> Option<Self> {
        let ChatEvent::ApprovalResolved {
            allowed,
            answers,
            auto,
            expired,
            ..
        } = event
        else {
            return None;
        };
        Some(if *expired {
            Self::Expired
        } else if !answers.is_empty() {
            Self::Answered
        } else if *allowed {
            Self::Allowed { auto: *auto }
        } else {
            Self::Denied { auto: *auto }
        })
    }
}

pub(super) fn outcome(
    resolution: Resolution,
    from: Option<&(Platform, String)>,
    platform: Platform,
    conversation: &str,
) -> String {
    let what = match resolution {
        Resolution::Expired => return "Expired.".to_string(),
        Resolution::Allowed { auto: true } if from.is_none() => {
            return "Allowed by rule.".to_string();
        }
        Resolution::Denied { auto: true } if from.is_none() => {
            return "Denied by rule.".to_string();
        }
        Resolution::Answered => "Answered",
        Resolution::Allowed { .. } => "Allowed",
        Resolution::Denied { .. } => "Denied",
    };
    match from {
        Some((p, c)) if *p == platform && c == conversation => format!("{what}."),
        Some((p, _)) => format!("{what} on {}.", p.label()),
        None => format!("{what} on your computer."),
    }
}

/// What the chats that continue a chat are shown of a message the person sent it: where it was
/// sent from, whether it steers or waits for the running reply, and the files it carries.
fn sent(message: &Message) -> String {
    let place = message.via.map_or("your computer", Platform::label);
    let how = if message.steer {
        ", steering"
    } else if message.queued {
        ", queued"
    } else {
        ""
    };
    let mut text = format!("You, on {place}{how}:");
    let said = message.text.trim();
    if !said.is_empty() {
        text.push('\n');
        text.push_str(said);
    }
    if !message.attachments.is_empty() {
        let names: Vec<&str> = message
            .attachments
            .iter()
            .map(|a| a.name.as_str())
            .collect();
        let _ = write!(text, "\nAttached: {}", names.join(", "));
    }
    text
}

/// The last `limit` characters of `text`, for a reply longer than a message holds.
fn latest(text: &str, limit: usize) -> String {
    let text = text.trim();
    let over = text.chars().count().saturating_sub(limit.saturating_sub(1));
    match text.char_indices().nth(over) {
        Some((at, _)) if over > 0 => format!("\u{2026}{}", &text[at..]),
        _ => text.to_string(),
    }
}

impl Core {
    pub(super) fn say(platform: Platform, conversation: &str, text: &str) {
        let _ = Self::try_say_with(platform, conversation, text, &[]);
    }

    pub(super) fn say_with(
        platform: Platform,
        conversation: &str,
        text: &str,
        buttons: &[Button],
    ) -> Option<String> {
        Self::try_say_with(platform, conversation, text, buttons)
            .ok()
            .flatten()
    }

    pub(super) fn try_say_with(
        platform: Platform,
        conversation: &str,
        text: &str,
        buttons: &[Button],
    ) -> Result<Option<String>, ()> {
        let Some(connector) = HUB.connector(platform) else {
            return Err(());
        };
        let pieces = chunks(text, platform.limit());
        let last = pieces.len().saturating_sub(1);
        let mut id = None;
        for (i, piece) in pieces.iter().enumerate() {
            let buttons = if i == last { buttons } else { &[] };
            match connector.send(conversation, piece, buttons) {
                Ok(sent) => id = sent,
                Err(error) => {
                    log::warn!(platform = platform.id(), error:% = error; "could not send to {{platform}}: {{error}}");
                    return Err(());
                }
            }
        }
        Ok(id)
    }

    fn send_out(
        self: &Arc<Self>,
        envelope: ChatEventEnvelope,
        working: &mut HashMap<String, Progress>,
    ) {
        let chat_id = envelope.chat_id;
        if matches!(&envelope.event, ChatEvent::MessageStarted { message } if message.role == Role::Assistant)
            || matches!(envelope.event, ChatEvent::ChatDeleted)
        {
            self.drop_reset_notices(&chat_id);
        }
        if matches!(envelope.event, ChatEvent::ChatDeleted) {
            working.remove(&chat_id);
            self.unbind_chat(&chat_id);
            return;
        }
        let mut writing = None;
        if let ChatEvent::TextDelta { text, .. } = &envelope.event {
            let Some(progress) = working.get_mut(&chat_id).filter(|p| !p.local) else {
                return;
            };
            progress.text.push_str(text);
            if progress.shown.is_some_and(|at| at.elapsed() < REPLY_EVERY)
                || progress.text.trim().is_empty()
            {
                return;
            }
            progress.shown = Some(Instant::now());
            writing = Some(progress.text.clone());
        }
        let mut conversations = self.bound_conversations(&chat_id);
        if let ChatEvent::MessageStarted { message } = &envelope.event
            && message.role == Role::Assistant
            && !conversations.is_empty()
        {
            let local = !self.asked_on_chat_app(&chat_id, &message.id);
            if !local {
                self.chat_app_used(&chat_id);
            }
            let progress = Progress {
                local,
                ..Progress::default()
            };
            working.insert(chat_id.clone(), progress);
        }
        if working.get(&chat_id).is_some_and(|p| p.local) {
            if matches!(envelope.event, ChatEvent::TurnCompleted { .. }) {
                working.remove(&chat_id);
                self.chat_app_returns(&chat_id);
            }
            conversations.clear();
        }
        if conversations.is_empty() {
            if matches!(
                envelope.event,
                ChatEvent::ApprovalRequested { .. } | ChatEvent::ApprovalResolved { .. }
            ) && let Some(parent_id) = self
                .store()
                .with_chat_as_held(&chat_id, |c| c.parent.as_ref().map(|p| p.chat_id.clone()))
                .flatten()
            {
                let parent_bound = self.bound_conversations(&parent_id);
                let parent_local = working.get(&parent_id).is_some_and(|p| p.local);
                if !parent_bound.is_empty() && !parent_local {
                    match &envelope.event {
                        ChatEvent::ApprovalRequested { approval, .. }
                            if !approval.auto && approval.status == ApprovalStatus::Pending =>
                        {
                            if let Some((chat, _)) = self.store().chat_as_held(&chat_id) {
                                for b in parent_bound {
                                    let core = Arc::clone(self);
                                    let chat = chat.clone();
                                    let approval = approval.clone();
                                    let platform = b.platform;
                                    let conversation = b.conversation;
                                    HUB.enqueue(platform, move || {
                                        core.show_request(
                                            &chat,
                                            &approval,
                                            platform,
                                            &conversation,
                                        );
                                    });
                                }
                            }
                        }
                        ChatEvent::ApprovalResolved { approval_id, .. } => {
                            if let Some(resolution) = Resolution::from_event(&envelope.event) {
                                Self::close_notices(approval_id, resolution);
                            }
                        }
                        _ => {}
                    }
                    return;
                }
            }
            if !self.tell_watchers(&chat_id, &envelope.event) {
                self.notify(&chat_id, &envelope.event);
            }
            return;
        }
        match envelope.event {
            ChatEvent::MessageStarted { message } if message.role == Role::Assistant => {
                for b in conversations {
                    let platform = b.platform;
                    let conversation = b.conversation;
                    HUB.enqueue(platform, move || {
                        if let Some(connector) = HUB.connector(platform) {
                            connector.typing(&conversation);
                        }
                    });
                }
            }
            ChatEvent::TextDelta { .. } => {
                if let (Some(text), Some(progress)) = (writing, working.get_mut(&chat_id)) {
                    for b in &conversations {
                        Self::show_writing(b, progress, &text);
                    }
                }
            }
            ChatEvent::ToolStarted { .. } => {
                let progress = working.entry(chat_id).or_default();
                if progress.typed.is_some_and(|at| at.elapsed() < TYPING_EVERY) {
                    return;
                }
                progress.typed = Some(Instant::now());
                for b in conversations {
                    let platform = b.platform;
                    let conversation = b.conversation;
                    HUB.enqueue(platform, move || {
                        if let Some(connector) = HUB.connector(platform) {
                            connector.typing(&conversation);
                        }
                    });
                }
            }
            ChatEvent::ToolFinished {
                tool_id,
                is_error: false,
                output: Some(output),
                ..
            } => {
                let Some(card) = patchwork_domain::chats::ToolCard::parse(&output) else {
                    return;
                };
                let Some(path) = card.image else {
                    return;
                };
                if !working
                    .entry(chat_id)
                    .or_default()
                    .sent_images
                    .insert(tool_id)
                {
                    return;
                }
                let file_name = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                let caption = if card.body.trim().is_empty() {
                    let title = card.title.trim();
                    if title.eq_ignore_ascii_case(file_name) {
                        String::new()
                    } else {
                        title.to_owned()
                    }
                } else {
                    card.body.trim().to_owned()
                };
                for b in conversations {
                    let platform = b.platform;
                    let conversation = b.conversation;
                    let path = path.clone();
                    let caption = caption.clone();
                    HUB.enqueue(platform, move || {
                        Self::say_picture_file(platform, &conversation, &path, &caption);
                    });
                }
            }
            ChatEvent::ApprovalRequested { approval, .. }
                if !approval.auto && approval.status == ApprovalStatus::Pending =>
            {
                let (text, raw_buttons) = request(&approval);
                let buttons: Vec<Button> = raw_buttons
                    .into_iter()
                    .map(|b| Button {
                        label: b.label,
                        reply: format!("/answer {} {}", approval.id, b.reply),
                    })
                    .collect();
                for b in conversations {
                    let text = text.clone();
                    let buttons = buttons.clone();
                    let platform = b.platform;
                    let conversation = b.conversation;
                    HUB.enqueue(platform, move || {
                        let _ = Self::try_say_with(platform, &conversation, &text, &buttons);
                    });
                }
            }
            ChatEvent::ApprovalResolved {
                ref approval_id, ..
            } => {
                let Some(resolution) = Resolution::from_event(&envelope.event) else {
                    return;
                };
                let (from, extra_notices) = {
                    let mut state = HUB.lock();
                    let from = state
                        .answered
                        .remove(approval_id)
                        .map(|(platform, conversation, _)| (platform, conversation));
                    let (closed, kept) = std::mem::take(&mut state.notices)
                        .into_iter()
                        .partition::<Vec<_>, _>(|n| &n.approval_id == approval_id);
                    state.notices = kept;
                    (from, closed)
                };
                let notified: Vec<(Platform, String)> = conversations
                    .iter()
                    .map(|b| (b.platform, b.conversation.clone()))
                    .collect();
                for b in conversations {
                    let text = outcome(resolution, from.as_ref(), b.platform, &b.conversation);
                    let platform = b.platform;
                    let conversation = b.conversation;
                    HUB.enqueue(platform, move || {
                        Self::say(platform, &conversation, &text);
                    });
                }
                for n in extra_notices {
                    if notified
                        .iter()
                        .any(|(p, c)| *p == n.platform && c == &n.conversation)
                    {
                        continue;
                    }
                    let text = outcome(resolution, from.as_ref(), n.platform, &n.conversation);
                    let platform = n.platform;
                    let conversation = n.conversation;
                    HUB.enqueue(platform, move || {
                        Self::say(platform, &conversation, &text);
                    });
                }
            }
            ChatEvent::TurnCompleted {
                message_id,
                status,
                error,
            } => {
                self.unwatch(&chat_id);
                self.chat_app_returns(&chat_id);
                let notes = working
                    .remove(&chat_id)
                    .map(|progress| progress.notes)
                    .unwrap_or_default();
                let Some(reply) = self.reply(&chat_id, &message_id, status, error) else {
                    return;
                };
                self.chat_app_used(&chat_id);
                for b in conversations {
                    let note = notes
                        .get(&(b.platform, b.conversation.clone()))
                        .filter(|id| !id.is_empty())
                        .cloned();
                    let reply = reply.clone();
                    let platform = b.platform;
                    HUB.enqueue(platform, move || {
                        if !note
                            .as_deref()
                            .is_some_and(|id| Self::finish_writing(&b, id, &reply))
                        {
                            Self::say_long(b.platform, &b.conversation, &reply);
                        }
                    });
                }
            }
            _ => {}
        }
    }

    fn show_sent(
        self: &Arc<Self>,
        chat_id: &str,
        message: &Message,
        from: Option<&(Platform, String)>,
    ) {
        if from.is_none() {
            return;
        }
        let text = sent(message);
        for b in self.bound_conversations(chat_id) {
            if from.is_some_and(|(platform, conversation)| {
                *platform == b.platform && *conversation == b.conversation
            }) {
                continue;
            }
            let text = text.clone();
            let platform = b.platform;
            let conversation = b.conversation;
            HUB.enqueue(platform, move || {
                Self::say(platform, &conversation, &text);
            });
        }
    }

    fn show_writing(conversation: &Binding, progress: &mut Progress, text: &str) {
        let Some(connector) = HUB.connector(conversation.platform) else {
            return;
        };
        let text = latest(text, conversation.platform.limit());
        let key = (conversation.platform, conversation.conversation.clone());
        match progress.notes.get(&key) {
            Some(id) if id.is_empty() => connector.typing(&conversation.conversation),
            Some(id) => {
                if let Err(error) = connector.edit(&conversation.conversation, id, &text) {
                    log::debug!(error:% = error; "could not update a reply in a chat app: {{error}}");
                }
            }
            None => {
                let id = connector
                    .send(&conversation.conversation, &text, &[])
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                progress.notes.insert(key, id);
            }
        }
    }

    fn finish_writing(conversation: &Binding, id: &str, reply: &str) -> bool {
        let Some(connector) = HUB.connector(conversation.platform) else {
            return false;
        };
        let pieces = chunks(reply, conversation.platform.limit());
        let Some((first, rest)) = pieces.split_first() else {
            return false;
        };
        // A reply long enough to go as a file is sent whole, as one.
        if pieces.len() > MESSAGES
            || connector
                .edit(&conversation.conversation, id, first)
                .is_err()
        {
            return false;
        }
        for piece in rest {
            Self::say(conversation.platform, &conversation.conversation, piece);
        }
        true
    }

    pub(super) fn asked_on_chat_app(&self, chat_id: &str, reply: &str) -> bool {
        self.store()
            .with_chat(chat_id, |chat| {
                let before = match chat.messages.iter().position(|m| m.id == reply) {
                    Some(at) => chat.messages[..at].last(),
                    None => chat.messages.last(),
                };
                before.is_some_and(|m| m.role == Role::User && m.via.is_some())
            })
            .unwrap_or(false)
    }

    pub(super) fn reply(
        &self,
        chat_id: &str,
        message_id: &str,
        status: MessageStatus,
        error: Option<String>,
    ) -> Option<String> {
        self.store()
            .with_chat_as_held(chat_id, |chat| {
                let message = chat.messages.iter().find(|m| m.id == message_id)?;
                let mut parts = Vec::new();
                let text = message.text.trim();
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
                match status {
                    MessageStatus::Streaming => return None,
                    MessageStatus::Complete => {}
                    MessageStatus::Error => parts.push(format!(
                        "Error: {}",
                        error.or_else(|| message.error.clone()).unwrap_or_default()
                    )),
                    MessageStatus::Cancelled => parts.push("Stopped.".to_string()),
                    MessageStatus::Interrupted => parts.push("Interrupted.".to_string()),
                }
                if !message.files.is_empty() {
                    let mut files: Vec<_> =
                        message.files.iter().take(FILES_LISTED).cloned().collect();
                    if message.files.len() > FILES_LISTED {
                        files.push(format!("and {} more", message.files.len() - FILES_LISTED));
                    }
                    parts.push(format!("Changed: {}", files.join(", ")));
                }
                if parts.is_empty() {
                    parts.push("Done.".to_string());
                }
                Some(parts.join("\n\n"))
            })
            .flatten()
    }
}
