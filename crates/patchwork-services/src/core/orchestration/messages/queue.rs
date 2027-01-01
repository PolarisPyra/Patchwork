//! Messages sent while a turn runs: steered into it, or queued for the next turn, and taking a
//! queued one back, editing it, or sending it later or as a steer.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;

use crate::core::system::Locked;
use crate::core::{provider, Error, orchestration, Core};
use crate::core::provider::ProviderKind;
use crate::core::chats::{Attachment, Message, NOT_FOUND, StepStatus};
use crate::core::orchestration::output::stream::mark_queued;
use crate::core::orchestration::turn::process::write_to;
use crate::core::orchestration::turn::runner::watch_steer;
use crate::core::orchestration::turn::start::RunningTurn;
use crate::core::orchestration::{Runner, Delivery, TurnRequest};
use super::send::QueuedGoal;
use crate::core::events::{ChatEvent, ChatEventEnvelope};

/// A message sent during a turn, kept until the agent answers it or the turn ends.
pub(in crate::core::orchestration) struct FollowUp {
    /// The user message this is, so the chat can show it as queued or drop it.
    pub(in crate::core::orchestration) message_id: String,
    pub(in crate::core::orchestration) text: String,
    pub(in crate::core::orchestration) attachments: Vec<Attachment>,
    pub(in crate::core::orchestration) images: Vec<provider::Image>,
    /// The other user messages whose text this carries, when queued messages went as one.
    pub(in crate::core::orchestration) merged: Vec<String>,
    /// Sent as a steer before the agent named its turn, so it steers the turn once it starts
    /// instead of waiting for it to end.
    pub(in crate::core::orchestration) steer_on_start: bool,
}

impl FollowUp {
    /// The user messages this carries: its own, then the ones merged into it.
    pub(in crate::core::orchestration) fn ids(&self) -> impl Iterator<Item = String> {
        std::iter::once(&self.message_id)
            .chain(&self.merged)
            .cloned()
    }
}

/// A message to hold for a running turn, borrowed from the caller.
#[derive(Debug, Clone, Copy)]
pub struct FollowUpInput<'a> {
    pub message_id: &'a str,
    pub text: &'a str,
    pub attachments: &'a [Attachment],
    pub images: &'a [provider::Image],
    /// The other user messages whose text this carries.
    pub merged: &'a [String],
}

/// Steering messages written to the agent that it has not yet answered, oldest first.
pub(in crate::core::orchestration) type Steers = Arc<Mutex<VecDeque<FollowUp>>>;

/// Messages the agent could not take mid-turn; they start the next turn.
pub(in crate::core::orchestration) type Queue = Arc<Mutex<Vec<FollowUp>>>;

impl Runner {
    /// Holds a message for the next turn of the one running in `chat_id`, even when the agent
    /// could take it now. False when no turn is running there.
    pub(crate) fn enqueue(&self, chat_id: &str, input: FollowUpInput<'_>) -> bool {
        self.with_run(chat_id, |run| {
            // An idle agent is not replying, so there is nothing to wait for — unless Antigravity
            // is still working on an unprompted reply of its own.
            let Some(turn) = run
                .turn
                .as_ref()
                .filter(|t| !t.idle.load(Ordering::SeqCst) || t.alone.load(Ordering::SeqCst))
            else {
                return false;
            };
            let mut queue = turn.queue.locked();
            run.handed_over.insert(input.message_id.into());
            queue.push(FollowUp {
                message_id: input.message_id.into(),
                text: input.text.into(),
                attachments: input.attachments.to_vec(),
                images: input.images.to_vec(),
                merged: input.merged.to_vec(),
                steer_on_start: false,
            });
            true
        })
    }

    /// Replaces the payload of a queued message in the active turn. False if it has already
    /// been promoted, withdrawn, or the turn ended.
    pub fn edit_queued(&self, chat_id: &str, input: FollowUpInput<'_>) -> bool {
        self.with_turn(chat_id, |turn| {
            let mut queue = turn.queue.locked();
            let Some(follow_up) = queue.iter_mut().find(|f| f.message_id == input.message_id)
            else {
                return false;
            };
            follow_up.text = input.text.into();
            follow_up.attachments = input.attachments.to_vec();
            follow_up.images = input.images.to_vec();
            true
        })
        .unwrap_or(false)
    }

    /// Whether the message is waiting in the queue of the turn running in `chat_id`.
    pub fn is_queued(&self, chat_id: &str, message_id: &str) -> bool {
        self.with_turn(chat_id, |turn| {
            turn.queue
                .locked()
                .iter()
                .any(|f| f.message_id == message_id)
        })
        .unwrap_or(false)
    }

    /// Takes a queued message back so it is not sent. False if the agent has already been handed
    /// it. A message this process never handed over was queued before a restart, so nothing
    /// holds it and it counts as taken back.
    pub fn withdraw(&self, chat_id: &str, message_id: &str) -> bool {
        self.with_run(chat_id, |run| {
            if let Some(turn) = &run.turn {
                let mut queue = turn.queue.locked();
                if let Some(index) = queue.iter().position(|f| f.message_id == message_id) {
                    queue.remove(index);
                    drop(queue);
                    run.handed_over.remove(message_id);
                    return true;
                }
            }
            !run.handed_over.contains(message_id)
        })
    }

    /// Whether a running turn was given the message and has not handed it back: it waits in the
    /// turn's queue, or the agent has it.
    pub fn is_handed_over(&self, chat_id: &str, message_id: &str) -> bool {
        self.with_run(chat_id, |run| run.handed_over.contains(message_id))
    }

    /// Promotes an existing queued message into the active turn without removing and recreating
    /// it. Returns false if the message is no longer queued or cannot be written to the agent.
    pub fn promote_queued(
        &self,
        chat_id: &str,
        message_id: &str,
        text: &str,
        session_id: Option<&str>,
        subagents: &[String],
    ) -> bool {
        self.background_subagents(chat_id, subagents);
        let outcome = self
            .with_turn(chat_id, |turn| promote(turn, message_id, text, session_id))
            .unwrap_or_default();
        if let Some(core) = outcome.expired_core {
            for (approval_id, message_id) in outcome.expired_approvals {
                crate::core::orchestration::publish(
                    &core,
                    chat_id,
                    ChatEvent::ApprovalResolved {
                        message_id,
                        approval_id,
                        allowed: false,
                        answers: std::collections::HashMap::new(),
                        rule: None,
                        auto: true,
                        expired: true,
                    },
                );
            }
        }
        if outcome.resumed {
            self.notify_reply_started();
        }
        outcome.promoted
    }
}

#[derive(Default)]
struct PromoteOutcome {
    promoted: bool,
    resumed: bool,
    expired_core: Option<Arc<Core>>,
    expired_approvals: Vec<(String, String)>,
}

fn promote(
    turn: &RunningTurn,
    message_id: &str,
    text: &str,
    session_id: Option<&str>,
) -> PromoteOutcome {
    let mut queue = turn.queue.locked();
    let Some(index) = queue.iter().position(|f| f.message_id == message_id) else {
        return PromoteOutcome::default();
    };
    if turn.cancelled.load(Ordering::SeqCst) {
        return PromoteOutcome::default();
    }
    let mut follow_up = queue.remove(index);
    if follow_up.text != text {
        follow_up.text = text.to_string();
    }
    let turn_id = turn.native.locked().clone();
    let live_session = turn.resolved_session_id(session_id);
    let prompt = provider::Prompt {
        text: &follow_up.text,
        attachments: &follow_up.attachments,
        images: &follow_up.images,
    };
    let mut stdin = turn.stdin.locked();
    if turn.idle.load(Ordering::SeqCst) {
        match turn.resume_idle(
            follow_up,
            live_session.as_deref(),
            turn_id.as_deref(),
            &mut stdin,
        ) {
            Ok(()) => {
                return PromoteOutcome {
                    promoted: true,
                    resumed: true,
                    ..PromoteOutcome::default()
                };
            }
            Err(back) => {
                queue.insert(index, *back);
                return PromoteOutcome::default();
            }
        }
    }
    let line = provider::steer_input(
        turn.agent,
        prompt,
        live_session.as_deref(),
        turn_id.as_deref(),
    );
    let already_cancelling = turn.agent.capabilities().steer == provider::Steer::StopsReply
        && turn.cancelling.load(Ordering::SeqCst);
    let waits = turn.compacting.load(Ordering::SeqCst) || already_cancelling;
    if waits {
        let expired_approvals = if already_cancelling {
            turn.cancel_acp_pending(&mut stdin)
        } else {
            Vec::new()
        };
        turn.steers.locked().push_back(follow_up);
        PromoteOutcome {
            promoted: true,
            resumed: false,
            expired_core: turn.core.upgrade(),
            expired_approvals,
        }
    } else if let Some(line) = line.filter(|line| write_to(&mut stdin, line)) {
        let expired_approvals = if turn.agent.capabilities().steer == provider::Steer::StopsReply {
            turn.cancel_acp_pending(&mut stdin)
        } else {
            Vec::new()
        };
        let id = follow_up.message_id.clone();
        turn.steers.locked().push_back(follow_up);
        watch_steer(turn, &id, line);
        PromoteOutcome {
            promoted: true,
            resumed: false,
            expired_core: turn.core.upgrade(),
            expired_approvals,
        }
    } else {
        queue.insert(index, follow_up);
        PromoteOutcome::default()
    }
}

pub(in crate::core::orchestration) enum HoldState {
    Editing,
    Waiting,
    Sending,
}

#[derive(Debug)]
pub struct QueueHold {
    core: Arc<Core>,
    key: (String, String),
}

impl Drop for QueueHold {
    fn drop(&mut self) {
        let state = self.core.runner.queue_holds.locked().remove(&self.key);
        if matches!(state, Some(HoldState::Waiting)) {
            self.core.send_queued_later(&self.key.0);
        }
    }
}

impl Core {
    pub fn begin_queue_edit(self: &Arc<Self>, chat_id: &str, id: &str) -> Option<QueueHold> {
        let key = (chat_id.to_owned(), id.to_owned());
        let mut holds = self.runner.queue_holds.locked();
        if holds.contains_key(&key)
            || !self.store.with_chat_as_held(chat_id, |t| {
                t.messages.iter().any(|m| m.id == id && m.queued)
            })?
        {
            return None;
        }
        holds.insert(key.clone(), HoldState::Editing);
        Some(QueueHold {
            core: Arc::clone(self),
            key,
        })
    }

    fn claim_queued(self: &Arc<Self>, chat_id: &str, id: &str, resume: bool) -> Option<QueueHold> {
        let key = (chat_id.to_owned(), id.to_owned());
        let mut holds = self.runner.queue_holds.locked();
        if let Some(state) = holds.get_mut(&key) {
            if resume && matches!(state, HoldState::Editing) {
                *state = HoldState::Waiting;
            }
            return None;
        }
        holds.insert(key.clone(), HoldState::Sending);
        Some(QueueHold {
            core: Arc::clone(self),
            key,
        })
    }

    /// Takes back a message sent mid-turn that has not started yet, so it can be edited.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown, when the message was already sent, or when the
    /// removal cannot be saved.
    pub fn remove_queued(&self, chat_id: &str, message_id: &str) -> Result<(), Error> {
        let held = self.store.with_chats(|chats| {
            chats.iter().find(|t| t.id == chat_id).map(|t| {
                let queued = t
                    .messages
                    .iter()
                    .find(|m| m.id == message_id)
                    .map(|m| m.queued);
                (queued, t.is_whole())
            })
        });
        let Some((queued, whole)) = held else {
            return Err(NOT_FOUND.into());
        };
        let queued = match queued {
            Some(queued) => Some(queued),
            None if whole => None,
            None => self
                .store
                .with_chat(chat_id, |t| {
                    t.messages
                        .iter()
                        .find(|m| m.id == message_id)
                        .map(|m| m.queued)
                })
                .ok_or(NOT_FOUND)?,
        };
        let Some(is_queued) = queued else {
            // Makes startup cleanup safe to retry if an app refresh overlaps another cleanup.
            return Ok(());
        };
        if !is_queued {
            return Err("That message has already been sent".into());
        }
        let running = self.runner.is_running(chat_id);
        let withdrawn = self.runner.withdraw(chat_id, message_id);
        if running && !withdrawn {
            return Err("That message has already been sent".into());
        }
        orchestration::publish(
            self,
            chat_id,
            ChatEvent::MessageRemoved {
                message_id: message_id.into(),
            },
        );
        Ok(())
    }

    /// Updates a queued message without changing its position or id.
    ///
    /// # Errors
    ///
    /// Returns an error when an attachment image cannot be read or is over 50 MB, when the chat is
    /// unknown, when the message is no longer queued, or when the edit cannot be saved.
    pub fn edit_queued(
        &self,
        chat_id: &str,
        message_id: &str,
        text: String,
        attachments: Vec<Attachment>,
    ) -> Result<(), Error> {
        let images = provider::load_images(&attachments)?;
        let mut edited = self
            .store
            .with_chat_as_held(chat_id, |t| {
                t.messages
                    .iter()
                    .find(|m| m.id == message_id && m.queued)
                    .map(|m| m.as_ref().clone())
            })
            .ok_or(NOT_FOUND)?
            .ok_or("That message is no longer queued")?;
        // A message the running turn does not hold was queued before it started: after a Stop,
        // or before a restart. It waits in the chat alone, so the edit below is all of it.
        if self.runner.is_running(chat_id)
            && !self.runner.edit_queued(
                chat_id,
                FollowUpInput {
                    message_id,
                    text: &text,
                    attachments: &attachments,
                    images: &images,
                    merged: &[],
                },
            )
            && self.runner.is_handed_over(chat_id, message_id)
        {
            return Err("That message has already been sent".into());
        }
        edited.text = text;
        edited.attachments = attachments;
        let mut updated = false;
        self.store.update_message(chat_id, message_id, |t| {
            if let Some(m) = t
                .messages
                .iter_mut()
                .find(|m| m.id == message_id && m.queued)
                .map(Arc::make_mut)
            {
                m.text.clone_from(&edited.text);
                m.attachments.clone_from(&edited.attachments);
                updated = true;
            }
        })?;
        if !updated {
            return Err("That message is no longer queued".into());
        }
        self.emit(ChatEventEnvelope {
            chat_id: chat_id.to_string(),
            event: ChatEvent::MessageEdited { message: edited },
        });
        Ok(())
    }

    /// Sends the chat's next queued message once its turn has ended, in the background.
    ///
    /// Antigravity may already be at work by itself again. The message then waits for that work,
    /// whose end sends it.
    pub(crate) fn send_queued_later(self: &Arc<Self>, chat_id: &str) {
        if self.runner.is_alone(chat_id)
            || !self
                .store
                .with_chat_as_held(chat_id, |t| t.messages.iter().any(|m| m.queued))
                .unwrap_or(false)
        {
            return;
        }
        let core = Arc::clone(self);
        let chat_id = chat_id.to_string();
        std::thread::spawn(move || {
            if core.runner.is_alone(&chat_id) {
                return;
            }
            let queued = core
                .store
                .with_chat_as_held(&chat_id, |t| t.messages.iter().any(|m| m.queued))
                .unwrap_or(false);
            if queued && let Err(e) = core.resume_queued(&chat_id) {
                log::warn!(error:% = e; "failed to send queued messages: {{error}}");
            }
        });
    }

    /// Sends the oldest queued message: to the idle agent when one is up, as a normal message
    /// would go, otherwise in a new turn. The rest wait, and each turn's end sends the next.
    ///
    /// # Errors
    ///
    /// Returns an error when a turn is already running, when the chat is unknown or has no queued
    /// messages, when an attachment image cannot be read, or when the queue cannot be saved or the
    /// turn cannot be started.
    pub fn resume_queued(self: &Arc<Self>, chat_id: &str) -> Result<(), Error> {
        if self.runner.is_running(chat_id) {
            return Err("This turn is already running".into());
        }
        let next_id = self
            .store
            .with_chat_as_held(chat_id, |t| {
                t.messages.iter().find(|m| m.queued).map(|m| m.id.clone())
            })
            .ok_or(NOT_FOUND)?
            .ok_or("There are no queued messages to resume")?;
        let Some(_hold) = self.claim_queued(chat_id, &next_id, true) else {
            return Ok(());
        };
        let (current, session_id) = self
            .store
            .with_chat_as_held(chat_id, |t| {
                (
                    t.messages.iter().find(|m| m.queued).cloned(),
                    t.session_id.clone(),
                )
            })
            .ok_or(NOT_FOUND)?;
        let Some(current) = current else {
            return Ok(());
        };
        if current.id != next_id || self.runner.is_running(chat_id) {
            return Ok(());
        }
        let queued = [current];
        let next = &queued[0];
        let goal = self.activate_queued_goal(chat_id, &next.text)?;
        // A queued `/goal` reaches the agent as the goal's brief.
        let text = orchestration::goal::agent_text(&self.store, chat_id, next.text.clone());
        let text = self.chat_app_context(chat_id, text);
        let attachments = next.attachments.clone();
        let images = provider::load_images(&attachments)?;
        self.set_queued(chat_id, &queued, false)?;
        match &goal {
            QueuedGoal::None => {}
            QueuedGoal::Changed { taken, reply } => {
                if let Some(reply) = reply {
                    self.record_goal_reply(chat_id, reply)?;
                }
                if *taken {
                    return Ok(());
                }
            }
            QueuedGoal::Refused(reply) => {
                self.record_goal_reply(chat_id, reply)?;
                return Ok(());
            }
        }
        let input = FollowUpInput {
            message_id: &next.id,
            text: &text,
            attachments: &attachments,
            images: &images,
            merged: &[],
        };
        if !matches!(
            self.runner
                .steer(chat_id, input, session_id.as_deref(), &[]),
            Delivery::NotRunning
        ) {
            self.capture_checkpoint(chat_id, &next.id);
            return Ok(());
        }
        if let Err(error) = self.runner.start_turn(
            self,
            TurnRequest {
                chat_id: chat_id.into(),
                text,
                attachments,
                images,
                resumes: false,
            },
        ) {
            self.set_queued(chat_id, &queued, true)?;
            return Err(error);
        }
        Ok(())
    }

    /// Promotes an existing queued message into the running turn.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat or the message is unknown, or when the message is no longer
    /// queued or could not be sent to the running turn, or while Antigravity compacts the chat.
    pub(crate) fn steer_queued(
        self: &Arc<Self>,
        chat_id: &str,
        message_id: &str,
    ) -> Result<(), Error> {
        let _hold = self
            .claim_queued(chat_id, message_id, false)
            .ok_or("Finish editing the queued message first")?;
        // A steer would stop the compaction, and the message is sent once it ends anyway.
        if self.compacting(chat_id) {
            return Err("This chat is compacting; the message goes once it ends".into());
        }
        let (message, session_id, subagents) = self
            .store
            .with_chat(chat_id, |chat| {
                let message = chat
                    .messages
                    .iter()
                    .find(|m| m.id == message_id)
                    .map(Arc::clone)?;
                let subagents = chat
                    .messages
                    .iter()
                    .flat_map(|m| &m.tools)
                    .filter(|c| {
                        c.subagent.is_some()
                            && c.parent.is_none()
                            && c.status == StepStatus::Running
                    })
                    .map(|c| c.id.clone())
                    .collect::<Vec<_>>();
                Some((message, chat.session_id.clone(), subagents))
            })
            .ok_or(NOT_FOUND)?
            .ok_or("Message not found")?;
        let goal = if message.queued {
            self.activate_queued_goal(chat_id, &message.text)?
        } else {
            QueuedGoal::None
        };
        match &goal {
            QueuedGoal::Changed { taken: true, reply } => {
                self.store.update_chat(chat_id, |t| {
                    mark_queued(t, message_id, false);
                    if let Some(m) = t.messages.iter_mut().find(|m| m.id == message_id) {
                        Arc::make_mut(m).steer = true;
                    }
                })?;
                self.emit(ChatEventEnvelope {
                    chat_id: chat_id.to_string(),
                    event: ChatEvent::MessageQueued {
                        message_id: message_id.into(),
                        queued: false,
                    },
                });
                if let Some(reply) = reply {
                    self.record_goal_reply(chat_id, reply)?;
                }
                self.emit(ChatEventEnvelope {
                    chat_id: chat_id.to_string(),
                    event: ChatEvent::MessageSteered {
                        message_id: message_id.into(),
                    },
                });
                return Ok(());
            }
            QueuedGoal::Refused(reply) => {
                self.store.update_chat(chat_id, |t| {
                    mark_queued(t, message_id, false);
                })?;
                self.emit(ChatEventEnvelope {
                    chat_id: chat_id.to_string(),
                    event: ChatEvent::MessageQueued {
                        message_id: message_id.into(),
                        queued: false,
                    },
                });
                self.record_goal_reply(chat_id, reply)?;
                return Ok(());
            }
            _ => {}
        }
        // Moved below the replies so far before the agent has it, as its answer may start at once.
        if message.queued {
            self.set_queued(chat_id, std::slice::from_ref(&message), false)?;
        }
        let reply = match &goal {
            QueuedGoal::Changed {
                reply: Some(reply), ..
            } => Some(reply.as_str()),
            _ => None,
        };
        let steered = self.hand_over_queued(chat_id, session_id.as_deref(), &subagents, &message);
        if message.queued && !matches!(steered, Ok(true)) {
            self.set_queued(chat_id, std::slice::from_ref(&message), true)?;
        } else if let Some(reply) = reply {
            self.record_goal_reply(chat_id, reply)?;
        }
        if !steered? {
            return Err("That message is no longer queued or could not be sent".into());
        }
        let mut marked_steered = false;
        self.store.update_message(chat_id, message_id, |t| {
            if let Some(m) = t
                .messages
                .iter_mut()
                .find(|m| m.id == message_id && !m.queued)
            {
                if !m.steer {
                    Arc::make_mut(m).steer = true;
                }
                marked_steered = true;
            }
        })?;
        if marked_steered {
            self.emit(ChatEventEnvelope {
                chat_id: chat_id.to_string(),
                event: ChatEvent::MessageSteered {
                    message_id: message_id.into(),
                },
            });
        }
        Ok(())
    }

    /// Gives `chat_id`'s running agent the queued `message` as a steer. False when it cannot take it.
    fn hand_over_queued(
        &self,
        chat_id: &str,
        session_id: Option<&str>,
        subagents: &[String],
        message: &Message,
    ) -> Result<bool, Error> {
        let message_id = message.id.as_str();
        let text = orchestration::goal::agent_text(&self.store, chat_id, message.text.clone());
        let text = self.chat_app_context(chat_id, text);
        let promoted = self
            .runner
            .promote_queued(chat_id, message_id, &text, session_id, subagents);
        // A message queued before the running turn started is not in its queue, so it goes to
        // the agent as a new steer would.
        if promoted {
            return Ok(true);
        }
        if !message.queued || self.runner.is_handed_over(chat_id, message_id) {
            return Ok(false);
        }
        let images = provider::load_images(&message.attachments)?;
        let input = FollowUpInput {
            message_id,
            text: &text,
            attachments: &message.attachments,
            images: &images,
            merged: &[],
        };
        Ok(matches!(
            self.runner.steer(chat_id, input, session_id, subagents),
            Delivery::Steered | Delivery::Resumed
        ))
    }

    /// Marks the messages `queued` as waiting in the queue or not, and tells the window.
    fn set_queued(&self, chat_id: &str, queued: &[Arc<Message>], value: bool) -> Result<(), Error> {
        self.store.update_chat(chat_id, |t| {
            for m in queued {
                mark_queued(t, &m.id, value);
            }
            if value {
                t.messages
                    .iter_mut()
                    .filter(|m| m.steer && queued.iter().any(|q| q.id == m.id))
                    .for_each(|m| Arc::make_mut(m).steer = false);
            }
        })?;
        for m in queued {
            self.emit(ChatEventEnvelope {
                chat_id: chat_id.to_string(),
                event: ChatEvent::MessageQueued {
                    message_id: m.id.clone(),
                    queued: value,
                },
            });
        }
        Ok(())
    }
}
