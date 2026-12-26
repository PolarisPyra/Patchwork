//! Sharing a chat, swapping its speaker, and handing a reply over to another member.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Known, MAX_HANDOVERS, Room};
use crate::core::accounts::OWN_FOLDER_NAME;
use crate::core::chats::{Chat, Message, MessageExt, MessageStatus, Role};
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::orchestration::{TurnRequest, publish};
use crate::core::provider::AgentKind;
use crate::core::{Core, Error};

/// How long a handover waits for the reply it follows to end.
const END_WAIT: Duration = Duration::from_secs(10);

const END_POLL: Duration = Duration::from_millis(100);

const PREFIX: &str = "room:";

fn key(chat_id: &str) -> String {
    format!("{PREFIX}{chat_id}")
}

/// What posting to a shared chat came to, with the name of the member the post addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Posted {
    /// It addresses none.
    Only,
    /// That member is replying to it.
    Asked(String),
    /// Members handed over as often as they may.
    Waits(String),
}

impl Core {
    /// Who shares chat `chat_id`, when it is shared.
    #[must_use]
    pub fn room(&self, chat_id: &str) -> Option<Arc<Room>> {
        match self.rooms.get(chat_id) {
            Some(Known::Shared(room)) => return Some(room),
            Some(Known::NotShared) => return None,
            None => {}
        }
        let room = self.store.state(&key(chat_id)).and_then(|saved| {
            serde_json::from_str(&saved)
                .inspect_err(|e| log::warn!(error:% = e; "a shared chat can't be read: {{error}}"))
                .ok()
                .map(Arc::new)
        });
        let known = room.clone().map_or(Known::NotShared, Known::Shared);
        self.rooms.put(chat_id, known);
        room
    }

    fn save_room(&self, chat_id: &str, room: Room) -> Result<(), Error> {
        let saved = serde_json::to_string(&room).map_err(|e| e.to_string())?;
        self.store.set_state(&key(chat_id), &saved)?;
        self.rooms.put(chat_id, Known::Shared(Arc::new(room)));
        Ok(())
    }

    /// The name of the member of a shared chat that wrote reply `message_id`.
    #[must_use]
    pub fn room_author(&self, chat: &Chat, message_id: &str) -> Option<String> {
        let room = self.room(&chat.id)?;
        room.author(&chat.messages, message_id).map(str::to_owned)
    }

    /// The name of the account `id` in a shared chat.
    fn member_name(&self, id: Option<&str>) -> Result<String, Error> {
        let Some(id) = id else {
            return Ok(OWN_FOLDER_NAME.to_owned());
        };
        if let Some(window) = crate::core::desktop::window_name(id) {
            return Ok(window.to_owned());
        }
        self.store
            .settings()
            .claude_accounts
            .into_iter()
            .find(|a| a.id == id)
            .map(|a| a.name)
            .ok_or_else(|| "That Claude account is no longer in Settings".into())
    }

    /// Shares chat `chat_id` with the account `account`, None for Claude Code's own.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is not a Claude chat a person started, is replying, has the
    /// account already, or the change cannot be saved.
    pub fn invite_account(&self, chat_id: &str, account: Option<&str>) -> Result<(), Error> {
        let (agent, has_parent) = self
            .store
            .with_chat_as_held(chat_id, |chat| (chat.agent, chat.parent.is_some()))
            .ok_or(crate::core::chats::NOT_FOUND)?;
        if agent != AgentKind::Claude {
            return Err("Only Claude chats can be shared between accounts".into());
        }
        // A chat without a project is an agent's run, so that alone refuses nothing.
        if has_parent || self.is_dispatcher(chat_id) {
            return Err("This chat can't be shared".into());
        }
        if self.turn_live(chat_id) {
            return Err("Wait for the reply to finish, or stop it, first.".into());
        }
        let name = self.member_name(account)?;
        let mut room = if let Some(room) = self.room(chat_id) {
            Room::clone(&room)
        } else {
            let own = self.chat_account_id(chat_id);
            Room::new(&self.member_name(own.as_deref())?, own)
        };
        if room.has(account) {
            return Err(format!("{name} is in this chat already").into());
        }
        room.add(&name, account.map(str::to_owned));
        // Everyone is told again who shares the chat, the one now idle as it starts its next turn.
        for member in &mut room.members {
            member.told = false;
        }
        self.runner.retire_idle(chat_id);
        self.save_room(chat_id, room)
    }

    /// The chats that are shared, by id.
    pub(crate) fn shared_chats(&self) -> Vec<String> {
        let keys = self.store.state_keys(PREFIX);
        keys.iter()
            .filter_map(|key| key.strip_prefix(PREFIX))
            .map(str::to_owned)
            .collect()
    }

    /// Adds `text` to shared chat `chat_id` as the member on `account`, and has the member it
    /// addresses at a line's start reply to it.
    ///
    /// # Errors
    ///
    /// Returns an error when the account is not a member, a member is replying, or the change
    /// cannot be saved.
    pub(crate) fn post_to_room(
        self: &Arc<Self>,
        chat_id: &str,
        account: &str,
        text: &str,
    ) -> Result<Posted, Error> {
        let (message_id, called) = self.runner.between_turns(chat_id, || {
            let room = self.room(chat_id).ok_or("That chat isn't shared")?;
            let mut room = Room::clone(&room);
            let member = room
                .at(Some(account))
                .ok_or("That member isn't in this chat")?;
            // An idle Claude would not be told of it.
            self.runner.retire_idle(chat_id);
            let mut message =
                Message::new(Role::Assistant, text.to_owned(), MessageStatus::Complete);
            message.finished_at = Some(message.created_at);
            let last = self.chat(chat_id)?.messages.last().map(|m| m.id.clone());
            room.post(member, last, &message.id);
            let called = room
                .called(text, true)
                .map(|at| room.members[at].name.clone());
            self.save_room(chat_id, room)?;
            let id = message.id.clone();
            publish(self, chat_id, ChatEvent::MessageStarted { message });
            Ok((id, called))
        })?;
        let Some(name) = called else {
            return Ok(Posted::Only);
        };
        Ok(if self.hand_over(chat_id, &message_id)? {
            Posted::Asked(name)
        } else {
            Posted::Waits(name)
        })
    }

    /// Makes the member on `account` the one the shared chat's next message goes to.
    ///
    /// # Errors
    ///
    /// Returns an error when the account is not a member, the chat is replying, or the change
    /// cannot be saved.
    pub(crate) fn speak_next(
        &self,
        chat_id: &str,
        room: &Room,
        account: Option<&str>,
    ) -> Result<(), Error> {
        let member = room
            .at(account)
            .ok_or("Invite that account to this chat first")?;
        self.hand_room_to(chat_id, Room::clone(room), member)
    }

    /// Swaps the chat's session and account for `member`'s, when it isn't the speaker.
    fn hand_room_to(&self, chat_id: &str, mut room: Room, member: usize) -> Result<(), Error> {
        if room.speaker == member {
            return self.save_room(chat_id, room);
        }
        if self.turn_live(chat_id) {
            return Err("Wait for the reply to finish, or stop it, first.".into());
        }
        // The idle Claude is the one before's.
        self.runner.retire_idle(chat_id);
        let (current_session, last_id) = self
            .store
            .with_chat(chat_id, |chat| {
                let last_id = chat
                    .messages
                    .iter()
                    .rfind(|m| !m.queued)
                    .map(|m| m.id.clone());
                (chat.session_id.clone(), last_id)
            })
            .ok_or(crate::core::chats::NOT_FOUND)?;
        let session = room.hand_to(member, current_session, last_id);
        let account = room.members[member].account.clone();
        self.set_resume_point(chat_id, None)?;
        self.put_account(chat_id, account.as_deref())?;
        self.store.try_update_chat_metadata(chat_id, |t| {
            t.session_id = session;
            t.context_pending = false;
        })?;
        self.save_room(chat_id, room)
    }

    /// Makes the member a message of the person's addresses the speaker, before it is sent.
    ///
    /// # Errors
    ///
    /// Returns an error when another member is replying, or the change cannot be saved.
    pub(crate) fn address_room(&self, chat_id: &str, text: &str) -> Result<(), Error> {
        let Some(room) = self.room(chat_id) else {
            return Ok(());
        };
        let mut room = Room::clone(&room);
        let member = room.called(text, false).unwrap_or(room.speaker);
        if member == room.speaker && room.handovers == 0 {
            return Ok(());
        }
        room.handovers = 0;
        self.hand_room_to(chat_id, room, member)
    }

    /// `text` for the speaker of a shared chat, after what it has to be told first.
    pub(crate) fn room_brief(
        &self,
        chat_id: &str,
        text: String,
        fresh: bool,
        resumes: bool,
    ) -> String {
        let (Some(room), Some(chat)) = (self.room(chat_id), self.store.chat(chat_id)) else {
            return text;
        };
        let end = if resumes {
            chat.messages.len()
        } else {
            chat.messages
                .iter()
                .rposition(|m| m.role == Role::User)
                .unwrap_or(chat.messages.len())
        };
        let told = room.missed(&chat.messages, end, fresh);
        let mut room = Room::clone(&room);
        let speaker = room.speaker;
        room.members[speaker].seen = chat.messages.last().map(|m| m.id.clone());
        room.members[speaker].told = true;
        if let Err(e) = self.save_room(chat_id, room) {
            log::warn!(error:% = e; "could not note what a shared chat's member was told: {{error}}");
        }
        format!("{told}{text}")
    }

    /// Has the members of a shared chat start over from its messages, as their sessions still hold
    /// the ones that were undone.
    pub(crate) fn forget_room_sessions(&self, chat_id: &str) {
        let Some(room) = self.room(chat_id) else {
            return;
        };
        let mut room = Room::clone(&room);
        for member in &mut room.members {
            member.session = None;
            member.seen = None;
        }
        if let Err(e) = self.save_room(chat_id, room) {
            log::warn!(error:% = e; "could not start a shared chat's members over: {{error}}");
        }
    }

    /// Forgets who shares a chat that is being deleted.
    pub(crate) fn forget_room(&self, chat_id: &str) {
        self.rooms.put(chat_id, Known::NotShared);
        if let Err(e) = self.store.clear_state(&key(chat_id)) {
            log::warn!(error:% = e; "could not forget a shared chat's members: {{error}}");
        }
    }

    /// Hands a shared chat over when the reply `event` completed addresses another member.
    pub(crate) fn room_heard(&self, event: &ChatEventEnvelope) {
        let ChatEvent::TurnCompleted {
            message_id,
            status: MessageStatus::Complete,
            ..
        } = &event.event
        else {
            return;
        };
        if self.room(&event.chat_id).is_none() {
            return;
        }
        let Some(core) = self.me.upgrade() else {
            return;
        };
        let (chat_id, message_id) = (event.chat_id.clone(), message_id.clone());
        // The reply is still ending on the thread that tells of it.
        std::thread::spawn(move || {
            if let Err(e) = core.hand_over(&chat_id, &message_id) {
                log::warn!(error:% = e; "could not hand a shared chat over: {{error}}");
            }
        });
    }

    /// Hands shared chat `chat_id` over to the member its last message, `message_id`, addresses, and
    /// returns whether it did.
    fn hand_over(self: &Arc<Self>, chat_id: &str, message_id: &str) -> Result<bool, Error> {
        let until = Instant::now() + END_WAIT;
        while self.turn_live(chat_id) {
            if Instant::now() >= until {
                return Ok(false);
            }
            std::thread::sleep(END_POLL);
        }
        let (Some(room), chat) = (self.room(chat_id), self.chat(chat_id)?) else {
            return Ok(false);
        };
        // Whatever the person sent meanwhile goes first.
        let Some(reply) = chat.messages.last().filter(|m| m.id == message_id) else {
            return Ok(false);
        };
        let from = room.with(&chat.messages, chat.messages.len() - 1);
        let Some(member) = room
            .called(&reply.text, true)
            .filter(|member| *member != from)
        else {
            return Ok(false);
        };
        let from = room.members[from].name.clone();
        if room.handovers >= MAX_HANDOVERS {
            log::info!(chat:% = chat_id; "{{chat}} waits for the person after its handovers");
            return Ok(false);
        }
        let mut room = Room::clone(&room);
        room.handovers += 1;
        self.hand_room_to(chat_id, room, member)?;
        let text = format!(
            "{from} handed over to you. This message is from Patchwork, not from the user. Answer \
             {from}, within what the user asked for."
        );
        self.runner.start_turn(
            self,
            TurnRequest {
                chat_id: chat_id.to_owned(),
                text,
                attachments: Vec::new(),
                images: Vec::new(),
                resumes: true,
            },
        )?;
        Ok(true)
    }
}
