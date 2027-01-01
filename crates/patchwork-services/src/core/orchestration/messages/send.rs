//! Sending messages and running turns: naming the chat, approvals, stopping.

use crate::core::chats::{MessageExt};
use crate::core::Error;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::core::orchestration::turn::start::Starting;
use crate::core::orchestration::{ApprovalDecision, Delivery, FollowUpInput, TurnRequest};

use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::logging::{Data, Source, CHAT_LOG};
use crate::core::provider::AgentKind;
use crate::core::settings::LogLevel;
use crate::core::chats::{
    Role, MessageStatus, StepStatus, Attachment, Message, GoalStatus, BackgroundTask, Chat,
    Approval, ApprovalStatus, Goal,
};
use crate::core::extensions::skills;
use crate::core::{orchestration, provider};
use crate::core::chats::title;
use crate::core::chats::{answer_with_attachments, title_from, without_leading_attachments};
use crate::core::Core;
use crate::core::gateway::Platform;

/// Why a message was refused on a computer with no route to the internet.
const NO_NETWORK: &str =
    "No network connection. Connect to a network so the agent can reach its API, then send again";

/// A message the user sent, complete from the start.
fn user_message(text: &str, attachments: Vec<Attachment>) -> Message {
    Message {
        attachments,
        ..Message::new(Role::User, text.into(), MessageStatus::Complete)
    }
}

/// Closes the questions in `chat` the agent ended its reply on, which the message being sent
/// answers instead. Returns each one's message id and approval id.
fn answer_open_questions(chat: &mut Chat, skip_approval_id: Option<&str>) -> Vec<(String, String)> {
    let mut answered = Vec::new();
    for message in &mut chat.messages {
        let open = |a: &Approval| {
            a.by_message
                && a.status == ApprovalStatus::Pending
                && skip_approval_id != Some(a.id.as_str())
        };
        if !message.approvals.iter().any(open) {
            continue;
        }
        let message = Arc::make_mut(message);
        for approval in message.approvals.iter_mut().filter(|a| open(a)) {
            approval.status = ApprovalStatus::Denied;
            answered.push((message.id.clone(), approval.id.clone()));
        }
    }
    answered
}

fn answer_questions_and_resume(
    chat: &mut Chat,
    question_goal: Option<&Goal>,
    skip_approval_id: Option<&str>,
) -> (Vec<(String, String)>, Option<Goal>) {
    let answered = answer_open_questions(chat, skip_approval_id);
    let resumed = question_goal
        .filter(|goal| {
            (skip_approval_id.is_some() || !answered.is_empty())
                && chat.goal.as_ref() == Some(*goal)
        })
        .map(|goal| {
            goal.clone()
                .with_status(GoalStatus::Active, crate::core::system::now_ms())
        });
    if let Some(goal) = &resumed {
        chat.goal = Some(goal.clone());
    }
    (answered, resumed)
}

/// What a queued `/goal` message did when it came up to be sent.
pub(in crate::core::orchestration) enum QueuedGoal {
    /// Not a command that creates or resumes a goal.
    None,
    /// The goal was created or resumed. `taken` when an agent that keeps its own goal took it, so
    /// nothing more is sent; otherwise the message goes on as the goal's brief. `reply` is the
    /// text the command answers with, on chats whose `/goal` answers directly.
    Changed { taken: bool, reply: Option<String> },
    /// The command was refused. `reply` says why, and nothing is sent to the agent.
    Refused(String),
}

impl Core {
    /// The chat's goal, or None when it has none.
    fn goal_of(&self, chat_id: &str) -> Option<Goal> {
        self.store
            .with_chat_as_held(chat_id, |chat| chat.goal.clone())
            .flatten()
    }

    /// Whether the chat runs a DeepSeek model on DeepSeek's own API. Only there does `/goal`
    /// follow the DeepSeek harness goal command: `edit`, direct replies, and the goal state rules.
    fn deepseek_goal(&self, chat_id: &str) -> bool {
        self.store
            .with_chat_as_held(chat_id, |chat| {
                chat.agent == AgentKind::Api
                    && chat
                        .model
                        .clone()
                        .or_else(provider::api::default_model)
                        .is_some_and(|model| provider::api::is_deepseek(&model))
            })
            .unwrap_or(false)
    }

    /// Sets or resumes the chat's goal from a queued `/goal` message, as `deliver` does for one
    /// sent now.
    pub(in crate::core::orchestration) fn activate_queued_goal(
        &self,
        chat_id: &str,
        text: &str,
    ) -> Result<QueuedGoal, Error> {
        if self.deepseek_goal(chat_id) {
            return self.deepseek_queued_goal(chat_id, text);
        }
        let Some(command @ (provider::GoalCommand::Set(_) | provider::GoalCommand::Resume)) =
            provider::goal_command(text)
        else {
            return Ok(QueuedGoal::None);
        };
        let taken = self.activate_goal(chat_id, &command)?;
        Ok(QueuedGoal::Changed { taken, reply: None })
    }

    /// Sets or resumes the chat's goal from `command`, and says whether the agent took it itself.
    fn activate_goal(
        &self,
        chat_id: &str,
        command: &provider::GoalCommand<'_>,
    ) -> Result<bool, Error> {
        orchestration::goal::clear_question_pause(&self.store, chat_id)?;
        orchestration::goal::reset_stall(&self.store, chat_id)?;
        let current = self.goal_of(chat_id);
        let goal = if let provider::GoalCommand::Set(objective) = command {
            orchestration::goal::new_goal(current.as_ref(), objective)
        } else {
            current
                .ok_or("There is no goal to resume")?
                .with_status(GoalStatus::Active, crate::core::system::now_ms())
        };
        // Only an explicit new goal or resume reopens a dismissed goal.
        orchestration::goal::clear_dismissal(&self.store, chat_id)?;
        let accepted =
            match self.send_goal(chat_id, provider::GoalRequest::Activate(&goal.objective)) {
                Some(false) => {
                    return Err("The agent did not take the goal, so it was not set".into());
                }
                Some(true) => true,
                None => false,
            };
        orchestration::publish(self, chat_id, ChatEvent::GoalUpdated { goal: Some(goal) });
        Ok(accepted)
    }

    /// DeepSeek's `/goal` on a goal that is created or resumed: sets `goal`, hands it to an agent
    /// that keeps its own, and returns whether that agent took the goal with the reply reporting
    /// `goal` under `title`.
    fn activate_deepseek_goal(
        &self,
        chat_id: &str,
        goal: Goal,
        title: &str,
    ) -> Result<(bool, String), Error> {
        orchestration::goal::clear_question_pause(&self.store, chat_id)?;
        orchestration::goal::reset_stall(&self.store, chat_id)?;
        // Only an explicit new goal or resume reopens a dismissed goal.
        orchestration::goal::clear_dismissal(&self.store, chat_id)?;
        let accepted =
            match self.send_goal(chat_id, provider::GoalRequest::Activate(&goal.objective)) {
                Some(false) => {
                    return Err("The agent did not take the goal, so it was not set".into());
                }
                Some(true) => true,
                None => false,
            };
        let reply = orchestration::goal::report(title, &goal);
        orchestration::publish(self, chat_id, ChatEvent::GoalUpdated { goal: Some(goal) });
        Ok((accepted, reply))
    }

    /// DeepSeek's `/goal` create or resume, from a queued message. A state that does not allow the
    /// command answers with a refusal, as `deliver` does for a message sent now.
    fn deepseek_queued_goal(&self, chat_id: &str, text: &str) -> Result<QueuedGoal, Error> {
        let (goal, title) = match provider::deepseek_goal_command(text) {
            Some(provider::DeepSeekGoalCommand::Set(objective)) => {
                if let Some(goal) = self
                    .goal_of(chat_id)
                    .filter(|goal| goal.status != GoalStatus::Complete)
                {
                    return Ok(QueuedGoal::Refused(orchestration::goal::already_set_text(
                        &goal,
                    )));
                }
                (orchestration::goal::fresh_goal(objective), "Goal created")
            }
            Some(provider::DeepSeekGoalCommand::Resume) => {
                let Some(goal) = self.goal_of(chat_id) else {
                    return Ok(QueuedGoal::Refused(orchestration::goal::missing_goal_text(
                        "resume",
                    )));
                };
                if !matches!(
                    goal.status,
                    GoalStatus::Paused | GoalStatus::Stalled | GoalStatus::Blocked
                ) {
                    return Ok(QueuedGoal::Refused(
                        orchestration::goal::INVALID_STATE.into(),
                    ));
                }
                (
                    goal.with_status(GoalStatus::Active, crate::core::system::now_ms()),
                    "Goal resumed",
                )
            }
            _ => return Ok(QueuedGoal::None),
        };
        let (taken, reply) = self.activate_deepseek_goal(chat_id, goal, title)?;
        Ok(QueuedGoal::Changed {
            taken,
            reply: Some(reply),
        })
    }

    fn record_goal_message(
        &self,
        chat_id: &str,
        text: &str,
        attachments: Vec<Attachment>,
    ) -> Result<Message, Error> {
        let msg = user_message(text, attachments);
        let m = msg.clone();
        self.store
            .update_chat(chat_id, |t| t.messages.push(Arc::new(m)))?;
        self.emit(ChatEventEnvelope {
            chat_id: chat_id.into(),
            event: ChatEvent::MessageStarted {
                message: msg.clone(),
            },
        });
        Ok(msg)
    }

    fn record_goal_status(&self, chat_id: &str) -> Result<(), Error> {
        let goal = self
            .store
            .with_chat_as_held(chat_id, |chat| chat.goal.clone())
            .ok_or("Chat not found")?;
        let text = orchestration::goal::status_text(goal.as_ref());
        let message = Message::new(Role::Assistant, text, MessageStatus::Complete);
        self.store.update_chat(chat_id, |chat| {
            chat.messages.push(Arc::new(message.clone()));
        })?;
        self.emit(ChatEventEnvelope {
            chat_id: chat_id.into(),
            event: ChatEvent::MessageStarted { message },
        });
        Ok(())
    }

    /// Records the `/goal` command the person sent and Patchwork's `reply` right after it, on
    /// chats whose `/goal` answers directly.
    fn answer_goal(
        &self,
        chat_id: &str,
        text: &str,
        attachments: Vec<Attachment>,
        reply: &str,
    ) -> Result<Message, Error> {
        let message = self.record_goal_message(chat_id, text, attachments)?;
        self.record_goal_reply(chat_id, reply)?;
        Ok(message)
    }

    /// Records the text Patchwork answers a `/goal` command with, as a reply in the chat.
    pub(super) fn record_goal_reply(&self, chat_id: &str, text: &str) -> Result<(), Error> {
        let message = Message::new(Role::Assistant, text.to_string(), MessageStatus::Complete);
        self.store.update_chat(chat_id, |chat| {
            chat.messages.push(Arc::new(message.clone()));
        })?;
        self.emit(ChatEventEnvelope {
            chat_id: chat_id.into(),
            event: ChatEvent::MessageStarted { message },
        });
        Ok(())
    }
}

impl Core {
    /// How many chats have an agent replying now.
    pub fn running_turns(&self) -> usize {
        self.runner.running().len()
    }

    /// Stops every running agent, and at the same time the commands Patchwork's own agent
    /// left running, its preview servers and its browsers; for quitting the app.
    pub fn stop_agents(&self) {
        self.empty_merge_queue();
        std::thread::scope(|s| {
            s.spawn(crate::core::agent_tools::stop_all);
            s.spawn(|| self.runner.jobs.stop_all(self));
            self.runner.stop_all();
        });
    }

    /// Replaces the `placeholder` title with one a model writes from `text`, in the background,
    /// unless the chat has been renamed meanwhile. With titles switched off in Settings, a
    /// slash command, or a message the model gives no title for, the first line names it. A
    /// message that is only attachments stays blank.
    fn name_chat(
        self: &Arc<Self>,
        chat_id: &str,
        text: &str,
        placeholder: String,
        agent: AgentKind,
        model: Option<String>,
    ) {
        let core = Arc::downgrade(self);
        let chat_id = chat_id.to_string();
        let text = text.to_string();
        let tokens = self.store.settings().tokens;
        // A chat whose account was removed is not named on another one.
        let account = self.chat_account(&chat_id);
        let enabled = tokens.generate_titles && account.is_ok();
        let writer = title::Writer {
            model: tokens.title_model.clone(),
            local_only: tokens.titles_local_only,
            account: account.ok().flatten(),
        };
        std::thread::spawn(move || {
            let first_line = title_from(&text);
            let Some(strong) = core.upgrade() else {
                return;
            };
            if !first_line.is_empty() {
                let saved = strong.store.try_update_chat_metadata(&chat_id, |t| {
                    if t.title == placeholder {
                        t.title.clone_from(&first_line);
                        true
                    } else {
                        false
                    }
                });
                if let Err(e) = &saved {
                    log::warn!(chat:% = chat_id, error:% = e; "could not save the title of {{chat}}: {{error}}");
                }
                if matches!(saved, Ok(Some(true))) {
                    strong.emit(ChatEventEnvelope {
                        chat_id: chat_id.clone(),
                        event: ChatEvent::TitleUpdated {
                            title: first_line.clone(),
                        },
                    });
                }
            }
            if !enabled || first_line.starts_with('/') || text.trim().is_empty() {
                return;
            }
            drop(strong);
            let Some(generated) = title::generate(&text, agent, model.as_deref(), &writer) else {
                return;
            };
            if generated == first_line {
                return;
            }
            let Some(core) = core.upgrade() else {
                return;
            };
            let saved = core.store.try_update_chat_metadata(&chat_id, |t| {
                if t.title == first_line {
                    t.title.clone_from(&generated);
                    true
                } else {
                    false
                }
            });
            if let Err(e) = &saved {
                log::warn!(chat:% = chat_id, error:% = e; "could not save the title of {{chat}}: {{error}}");
            }
            if matches!(saved, Ok(Some(true))) {
                core.emit(ChatEventEnvelope {
                    chat_id,
                    event: ChatEvent::TitleUpdated { title: generated },
                });
            }
        });
    }

    /// Whether the chat has no reply running and is set to resume its last one when its agent's
    /// usage limit resets.
    fn waits_to_resume(&self, chat_id: &str) -> bool {
        !self.runner.is_running(chat_id)
            && self.limit_resume_at(chat_id).is_some()
            && self
                .store
                .with_chat(chat_id, |t| t.resumable_reply().is_some())
                .unwrap_or(false)
    }

    /// Stores the message as a queued one, which goes to the agent once the reply the chat is
    /// waiting to resume has finished, or sooner when the user sends the queue.
    fn hold_for_resume(
        &self,
        chat_id: &str,
        text: &str,
        attachments: Vec<Attachment>,
        via: Option<Platform>,
    ) -> Result<Message, Error> {
        let mut msg = user_message(text, attachments);
        msg.via = via;
        msg.queued = true;
        let held = msg.clone();
        self.store
            .update_chat(chat_id, |t| t.messages.push(Arc::new(held)))?;
        let source = Source {
            chat: Some(chat_id.to_string()),
            message: Some(msg.id.clone()),
            ..Source::default()
        };
        let note = "queued until the reply waiting on a usage limit resumes";
        CHAT_LOG.write(
            LogLevel::Info,
            "message sent",
            &source,
            Data::Text(note.into()),
        );
        Ok(msg)
    }

    /// Appends the user message, then starts the agent turn in the background.
    /// Returns the stored user message; assistant output arrives via the event sink.
    ///
    /// # Errors
    ///
    /// Returns an error when an attachment image cannot be read or is over 50 MB, when the chat's
    /// turn is still starting, when a `/goal` command is not allowed for the chat's agent or the
    /// current turn, or when the message cannot be saved or the turn cannot be started.
    pub(crate) fn send_message(
        self: &Arc<Self>,
        chat_id: String,
        text: String,
        attachments: Vec<Attachment>,
        queue: bool,
    ) -> Result<Message, Error> {
        self.send_message_from(chat_id, text, attachments, queue, None)
    }

    /// Sends the message as `send_message` does, from the chat app conversation `from` when it
    /// came from one, and shows it in the other chat apps the chat is continued on.
    ///
    /// # Errors
    ///
    /// Returns an error when the message cannot be delivered, as `send_message` does.
    pub fn send_message_from(
        self: &Arc<Self>,
        chat_id: String,
        text: String,
        attachments: Vec<Attachment>,
        queue: bool,
        from: Option<(Platform, &str)>,
    ) -> Result<Message, Error> {
        log::debug!(
            chat_id = chat_id.as_str(),
            queue,
            attachments = attachments.len();
            "core.send_message"
        );
        self.back_before_sending(&chat_id);
        let msg = self.deliver(
            &chat_id,
            text,
            attachments,
            queue,
            from.map(|(platform, _)| platform),
            None,
        )?;
        self.mirror_to_chat_apps(chat_id, &msg, from);
        Ok(msg)
    }

    pub(in crate::core::orchestration) fn send_question_answer(
        self: &Arc<Self>,
        chat_id: &str,
        text: String,
        approval_id: &str,
    ) -> Result<Message, Error> {
        self.back_before_sending(chat_id);
        let msg = self.deliver(chat_id, text, Vec::new(), false, None, Some(approval_id))?;
        self.mirror_to_chat_apps(chat_id.to_string(), &msg, None);
        Ok(msg)
    }

    /// Whether the chat's agent can only answer over the internet.
    ///
    /// OpenCode and API providers may run a model on this computer, so they are left to try.
    fn needs_network(&self, chat_id: &str) -> bool {
        let agent = self
            .store
            .with_chats(|chats| chats.iter().find(|t| t.id == chat_id).map(|t| t.agent));
        agent.is_some_and(|agent| !matches!(agent, AgentKind::OpenCode | AgentKind::Api))
    }

    /// Stores the user message and gives it to the agent; see `send_message`.
    fn deliver(
        self: &Arc<Self>,
        chat_id: &str,
        text: String,
        attachments: Vec<Attachment>,
        queue: bool,
        via: Option<Platform>,
        answering_approval_id: Option<&str>,
    ) -> Result<Message, Error> {
        let mut images = provider::load_images(&attachments)?;
        // The DeepSeek harness `/goal` command applies only on DeepSeek's own API models.
        let deepseek = self.deepseek_goal(chat_id);
        // On DeepSeek, `/goal edit <objective>` on a completed goal replaces it with a fresh goal,
        // as `/goal <objective>` does.
        let text = match provider::deepseek_goal_command(&text) {
            Some(provider::DeepSeekGoalCommand::Edit(objective))
                if deepseek
                    && self
                        .goal_of(chat_id)
                        .is_some_and(|goal| goal.status == GoalStatus::Complete) =>
            {
                format!("/goal {objective}")
            }
            _ => text,
        };
        let text = if deepseek {
            // Attachments accompany only an objective: they name their files in it, so the agent
            // reads them. Any other `/goal` command with attachments is refused.
            match provider::deepseek_goal_command(&text) {
                Some(
                    provider::DeepSeekGoalCommand::Set(_) | provider::DeepSeekGoalCommand::Edit(_),
                ) if !attachments.is_empty() => answer_with_attachments(&text, &attachments),
                Some(_) if !attachments.is_empty() => {
                    return self.answer_goal(
                        chat_id,
                        &text,
                        attachments,
                        orchestration::goal::ATTACHMENTS,
                    );
                }
                _ => text,
            }
        } else if !attachments.is_empty()
            && matches!(
                provider::goal_command(&text),
                Some(provider::GoalCommand::Show | provider::GoalCommand::Set(_))
            )
        {
            // A /goal sent with files sets a goal that names them, so the agent reads them; alone
            // it would only show the goal and drop them.
            answer_with_attachments(&text, &attachments)
        } else {
            text
        };
        // A goal the agent cannot be held to is refused before anything is stored.
        if matches!(
            provider::goal_command(&text),
            Some(provider::GoalCommand::Set(_) | provider::GoalCommand::Resume)
        ) && let Some(reason) = self
            .store
            .with_chat_as_held(chat_id, |chat| {
                patchwork_domain::goal::goal_unavailable(chat.agent)
            })
            .flatten()
        {
            return Err(reason.into());
        }
        // Refused before anything is stored: a turn still starting has no agent to write to.
        if self.runner.is_starting(chat_id) {
            return Err(crate::core::orchestration::turn::start::STILL_STARTING.into());
        }
        // Offline, a new turn would only wait out the agent's API timeout. Refused before
        // anything is stored, so the message is still in the composer to send again.
        if !self.runner.is_running(chat_id)
            && self.needs_network(chat_id)
            && crate::platform::machine::network::offline()
        {
            return Err(NO_NETWORK.into());
        }
        // In a shared chat, whoever the message addresses answers it.
        self.address_room(chat_id, &text)?;
        // A live goal RPC cannot carry the full text of an oversized goal.
        // Give it its own turn so the complete message precedes activation.
        let queue = queue
            || (provider::is_goal_command(&text)
                && self
                    .store
                    .with_chat_as_held(chat_id, |chat| {
                        chat.agent == provider::AgentKind::Codex
                            && match provider::goal_command(&text) {
                                Some(provider::GoalCommand::Set(goal)) => {
                                    provider::codex::oversized_goal(goal)
                                }
                                Some(provider::GoalCommand::Resume) => chat
                                    .goal
                                    .as_ref()
                                    .is_some_and(|g| provider::codex::oversized_goal(&g.objective)),
                                _ => false,
                            }
                    })
                    .unwrap_or(false));
        // A goal command that reaches the agent goes with the queued message. On DeepSeek's API it
        // also waits while the chat compacts, since a queued `/goal` is answered with a refusal
        // while a goal is already set.
        let defer_goal_command = (queue || (deepseek && self.compacting(chat_id)))
            && self.runner.is_running(chat_id)
            && matches!(
                provider::goal_command(&text),
                Some(provider::GoalCommand::Set(_) | provider::GoalCommand::Resume)
            );
        // A chat waiting for its usage limit to reset holds the message for after the reply it
        // is waiting to resume. Sent now it would start a turn of its own, the chat would move
        // past that reply, and the wait would be dropped.
        if !provider::is_goal_command(&text) && self.waits_to_resume(chat_id) {
            return self.hold_for_resume(chat_id, &text, attachments, via);
        }
        // Patchwork runs the goal commands itself, the same for every agent: a pause or a clear
        // is answered here, and a new goal or a resume is sent as the goal's brief. On DeepSeek's
        // API the whole command follows the DeepSeek harness `/goal`: the command and its direct
        // reply go in the chat and no turn runs, creating or resuming a goal goes on to the agent
        // as its brief, and a state that does not allow a command answers with a refusal.
        let mut goal_reply = None;
        if !defer_goal_command {
            if deepseek {
                match provider::deepseek_goal_command(&text) {
                    Some(provider::DeepSeekGoalCommand::Show) => {
                        let reply = orchestration::goal::deepseek_status_text(
                            self.goal_of(chat_id).as_ref(),
                        );
                        return self.answer_goal(chat_id, &text, attachments, &reply);
                    }
                    Some(provider::DeepSeekGoalCommand::InvalidEdit) => {
                        let reply = orchestration::goal::invalid_edit_text();
                        return self.answer_goal(chat_id, &text, attachments, &reply);
                    }
                    Some(provider::DeepSeekGoalCommand::Clear) => {
                        let reply = if self.goal_of(chat_id).is_some() {
                            self.stop_goal(chat_id)?;
                            self.send_goal(chat_id, provider::GoalRequest::Clear);
                            orchestration::goal::CLEARED
                        } else {
                            orchestration::goal::NOTHING_TO_CLEAR
                        };
                        orchestration::goal::clear_question_pause(&self.store, chat_id)?;
                        return self.answer_goal(chat_id, &text, attachments, reply);
                    }
                    Some(provider::DeepSeekGoalCommand::Pause) => {
                        let Some(goal) = self.goal_of(chat_id) else {
                            let reply = orchestration::goal::missing_goal_text("pause");
                            return self.answer_goal(chat_id, &text, attachments, &reply);
                        };
                        if goal.status != GoalStatus::Active {
                            return self.answer_goal(
                                chat_id,
                                &text,
                                attachments,
                                orchestration::goal::INVALID_STATE,
                            );
                        }
                        let paused = self.pause_goal(chat_id).unwrap_or(goal);
                        self.send_goal(chat_id, provider::GoalRequest::Pause);
                        orchestration::goal::clear_question_pause(&self.store, chat_id)?;
                        let reply = orchestration::goal::report("Goal paused", &paused);
                        return self.answer_goal(chat_id, &text, attachments, &reply);
                    }
                    Some(provider::DeepSeekGoalCommand::Edit(objective)) => {
                        let Some(goal) = self.goal_of(chat_id) else {
                            let reply = orchestration::goal::missing_goal_text("edit");
                            return self.answer_goal(chat_id, &text, attachments, &reply);
                        };
                        let edited = orchestration::goal::edited(&goal, objective);
                        orchestration::publish(
                            self,
                            chat_id,
                            ChatEvent::GoalUpdated {
                                goal: Some(edited.clone()),
                            },
                        );
                        // An agent that keeps a goal of its own is told the new objective while
                        // the goal is active; a paused goal goes on with the edited objective.
                        if goal.status == GoalStatus::Active {
                            self.send_goal(
                                chat_id,
                                provider::GoalRequest::Activate(&edited.objective),
                            );
                        }
                        let reply = orchestration::goal::report("Goal updated", &edited);
                        return self.answer_goal(chat_id, &text, attachments, &reply);
                    }
                    Some(provider::DeepSeekGoalCommand::Set(objective)) => {
                        if let Some(goal) = self
                            .goal_of(chat_id)
                            .filter(|goal| goal.status != GoalStatus::Complete)
                        {
                            let reply = orchestration::goal::already_set_text(&goal);
                            return self.answer_goal(chat_id, &text, attachments, &reply);
                        }
                        let (taken, reply) = self.activate_deepseek_goal(
                            chat_id,
                            orchestration::goal::fresh_goal(objective),
                            "Goal created",
                        )?;
                        if taken {
                            let message = self.record_goal_message(chat_id, &text, attachments)?;
                            self.record_goal_reply(chat_id, &reply)?;
                            return Ok(message);
                        }
                        goal_reply = Some(reply);
                    }
                    Some(provider::DeepSeekGoalCommand::Resume) => {
                        let Some(goal) = self.goal_of(chat_id) else {
                            let reply = orchestration::goal::missing_goal_text("resume");
                            return self.answer_goal(chat_id, &text, attachments, &reply);
                        };
                        if !matches!(
                            goal.status,
                            GoalStatus::Paused | GoalStatus::Stalled | GoalStatus::Blocked
                        ) {
                            return self.answer_goal(
                                chat_id,
                                &text,
                                attachments,
                                orchestration::goal::INVALID_STATE,
                            );
                        }
                        let next =
                            goal.with_status(GoalStatus::Active, crate::core::system::now_ms());
                        let (taken, reply) =
                            self.activate_deepseek_goal(chat_id, next, "Goal resumed")?;
                        if taken {
                            let message = self.record_goal_message(chat_id, &text, attachments)?;
                            self.record_goal_reply(chat_id, &reply)?;
                            return Ok(message);
                        }
                        goal_reply = Some(reply);
                    }
                    None => {}
                }
            } else if matches!(
                provider::goal_command(&text),
                Some(provider::GoalCommand::Show)
            ) {
                let message = self.record_goal_message(chat_id, &text, attachments)?;
                self.record_goal_status(chat_id)?;
                return Ok(message);
            } else {
                let goal_local = match provider::goal_command(&text) {
                    Some(provider::GoalCommand::Clear) => Some(self.stop_goal(chat_id).map(|()| {
                        self.send_goal(chat_id, provider::GoalRequest::Clear);
                    })),
                    Some(provider::GoalCommand::Pause) => {
                        self.pause_goal(chat_id);
                        self.send_goal(chat_id, provider::GoalRequest::Pause);
                        Some(Ok(()))
                    }
                    _ => None,
                };
                if let Some(done) = goal_local {
                    done?;
                    orchestration::goal::clear_question_pause(&self.store, chat_id)?;
                    return self.record_goal_message(chat_id, &text, attachments);
                }
                // A goal set or resumed while a turn runs is pursued from now: its brief steers
                // the turn, or waits in the queue, and the turn's end carries it on.
                if let Some(
                    command @ (provider::GoalCommand::Set(_) | provider::GoalCommand::Resume),
                ) = provider::goal_command(&text)
                    && self.activate_goal(chat_id, &command)?
                {
                    return self.record_goal_message(chat_id, &text, attachments);
                }
            }
        }
        if !orchestration::is_goal_continuation(&text)
            && self
                .store
                .with_chat_as_held(chat_id, |chat| chat.goal.is_some())
                .unwrap_or(false)
        {
            orchestration::goal::reset_stall(&self.store, chat_id)?;
        }
        // Antigravity has no setting for when it compacts, so a chat over its compact window
        // compacts first, and the message waits for it in the queue. A message sent while it
        // compacts waits too: steering would stop the compaction.
        let queue = if self.compacts_first(chat_id, &text) {
            self.deliver(chat_id, "/compact".into(), Vec::new(), false, None, None)?;
            true
        } else {
            queue || self.compacting(chat_id)
        };
        // Checked before the message is stored, so a refused message leaves no trace.
        let mut msg = user_message(&text, attachments.clone());
        msg.via = via;
        // Stored before the agent sees it, so its answer is stored after it.
        let m = msg.clone();
        let mut session_id = None;
        let mut subagents = Vec::new();
        let mut first_title = None;
        let mut has_open_questions = false;
        let question_key = orchestration::goal::question_pause_key(chat_id);
        let msg_id = msg.id.clone();
        self.store.update_message_with_state(
            chat_id,
            &msg_id,
            crate::core::persistence::UnreadChange::Clear,
            crate::core::persistence::StateChange::None,
            |t| {
                has_open_questions = t.messages.iter().any(|message| {
                    message.approvals.iter().any(|a| {
                        a.by_message
                            && a.status == ApprovalStatus::Pending
                            && answering_approval_id != Some(a.id.as_str())
                    })
                });
                if t.messages.is_empty() && t.parent.is_none() {
                    first_title = Some((
                        t.title.clone(),
                        t.agent,
                        t.model.clone(),
                        t.project_id.clone(),
                    ));
                }
                subagents = t
                    .messages
                    .iter()
                    .flat_map(|m| &m.tools)
                    .filter(|c| {
                        c.subagent.is_some()
                            && c.parent.is_none()
                            && c.status == StepStatus::Running
                    })
                    .map(|c| c.id.clone())
                    .collect();
                t.messages.push(Arc::new(m));
                session_id.clone_from(&t.session_id);
            },
        )?;
        // The reply reporting a goal created or resumed follows the command in the chat.
        if let Some(reply) = goal_reply {
            self.record_goal_reply(chat_id, &reply)?;
        }
        if has_open_questions {
            images.clear();
        }
        if let Some((placeholder, agent, model, project_id)) = first_title {
            let root = project_id.and_then(|id| {
                self.store
                    .settings()
                    .projects
                    .into_iter()
                    .find(|p| p.id == id)
                    .map(|p| PathBuf::from(p.path))
            });
            // Files the message opens with, by attachment or by a name in the project, name nothing.
            let subject = without_leading_attachments(&text, |word| {
                attachments.iter().any(|a| a.name == word)
                    || root.as_ref().is_some_and(|root| root.join(word).is_file())
            });
            self.name_chat(chat_id, subject, placeholder, agent, model);
        }
        if !provider::is_goal_command(&text)
            && let Some(goal) = self
                .store
                .with_chat_as_held(chat_id, |t| t.goal.clone())
                .flatten()
            && goal.status == GoalStatus::Complete
        {
            self.store
                .dismiss_goal(chat_id, &orchestration::goal::signature(&goal))?;
            orchestration::publish(self, chat_id, ChatEvent::GoalUpdated { goal: None });
        }
        self.switch_to_agent_model(chat_id, &text);
        // A /goal runs as a turn of its own, not in an idle agent's process.
        if provider::is_goal_command(&text) {
            self.runner.retire_idle(chat_id);
        }
        // A message that names a skill as "$name" or summons an agent as "&name" anywhere reaches
        // the agent in the form it runs, as `start_turn` sends it too. Only a steer sends it
        // from here, since summoning can change the chat's agent.
        let mut switched = None;
        let mut steer_text = || {
            let root = self.chat_root(chat_id).ok().map(PathBuf::from);
            let skills = skills::enabled_in_project(&self.store.settings(), root.as_deref());
            let agent = self
                .store
                .with_chats(|chats| chats.iter().find(|t| t.id == chat_id).map(|t| t.agent));
            let text = orchestration::goal::agent_text(&self.store, chat_id, text.clone());
            let text = match (agent, skills::invoked(&text, &skills)) {
                (Some(agent), Some((skill, rest))) => skills::invocation(agent, &skill, rest),
                _ => text,
            };
            let (text, role) = self.summon_agents(chat_id, text, false);
            switched = Some(role);
            self.chat_app_context(chat_id, text)
        };
        // An idle agent this message resumes counts the files its reply changes from now.
        self.runner.rebase_idle(chat_id);
        // While a turn runs, the message steers it, or waits for it to end when the
        // agent cannot take it now.
        let delivery = if queue
            && self.runner.enqueue(
                chat_id,
                FollowUpInput {
                    message_id: &msg.id,
                    text: &text,
                    attachments: &attachments,
                    images: &images,
                    merged: &[],
                },
            ) {
            Delivery::Queued
        } else if !self.runner.has_agent(chat_id) {
            Delivery::NotRunning
        } else {
            self.runner.steer(
                chat_id,
                FollowUpInput {
                    message_id: &msg.id,
                    text: &steer_text(),
                    attachments: &attachments,
                    images: &images,
                    merged: &[],
                },
                session_id.as_deref(),
                &subagents,
            )
        };
        // A message that did not reach the running turn starts one, which summons again.
        if !matches!(delivery, Delivery::NotRunning)
            && let Some(switched) = switched
        {
            self.told_role(chat_id, switched);
        }
        let delivered = match delivery {
            Delivery::Steered => "steered into the running reply",
            Delivery::Queued => "queued behind the running reply",
            Delivery::Resumed => "sent to the idle agent",
            Delivery::NotRunning => "starting a reply",
        };
        let source = Source {
            chat: Some(chat_id.to_string()),
            message: Some(msg.id.clone()),
            ..Source::default()
        };
        let note = format!("{delivered}, {} attachments", attachments.len());
        CHAT_LOG.write(LogLevel::Info, "message sent", &source, Data::Text(note));
        match delivery {
            Delivery::Steered => {
                msg.steer = true;
                self.store.update_message(chat_id, &msg.id, |t| {
                    if let Some(m) = t
                        .messages
                        .iter_mut()
                        .find(|m| m.id == msg.id)
                        .map(Arc::make_mut)
                    {
                        m.steer = true;
                    }
                })?;
            }
            Delivery::Queued => {
                let is_queued = self.runner.is_queued(chat_id, &msg.id);
                self.store.update_message(chat_id, &msg.id, |t| {
                    if let Some(m) = t.messages.iter_mut().find(|m| m.id == msg.id) {
                        if is_queued && !m.queued {
                            Arc::make_mut(m).queued = true;
                        }
                        msg.queued = m.queued;
                    }
                })?;
            }
            Delivery::Resumed => self.capture_checkpoint(chat_id, &msg.id),
            Delivery::NotRunning => {
                let restore = |core: &Core| {
                    let _ = core.store.update_chat(chat_id, |t| {
                        t.messages.retain(|m| m.id != msg.id);
                    });
                };
                let starting = match Starting::claim(&self.runner, chat_id) {
                    Ok(starting) => starting,
                    Err(e) => {
                        restore(self);
                        return Err(e);
                    }
                };
                self.emit(ChatEventEnvelope {
                    chat_id: chat_id.to_string(),
                    event: ChatEvent::MessageStarted {
                        message: msg.clone(),
                    },
                });
                if let Err(e) = self.runner.start_claimed(
                    self,
                    TurnRequest {
                        chat_id: chat_id.to_string(),
                        text,
                        attachments,
                        images,
                        resumes: false,
                    },
                    starting,
                ) {
                    restore(self);
                    self.emit(ChatEventEnvelope {
                        chat_id: chat_id.to_string(),
                        event: ChatEvent::MessageRemoved {
                            message_id: msg.id.clone(),
                        },
                    });
                    return Err(e);
                }
            }
        }
        let mut answered = Vec::new();
        let mut resumed_goal = None;
        let needs_question_cleanup = self.store.state(&question_key).is_some()
            || self
                .store
                .with_chat_as_held(chat_id, |t| {
                    t.messages.iter().any(|message| {
                        message.approvals.iter().any(|a| {
                            a.by_message
                                && a.status == ApprovalStatus::Pending
                                && answering_approval_id != Some(a.id.as_str())
                        })
                    })
                })
                .unwrap_or(false);
        if needs_question_cleanup
            && let Err(e) =
                self.store
                    .update_chat_with_state(chat_id, Some(&question_key), |t, marker| {
                        let question_goal = t
                            .goal
                            .as_ref()
                            .filter(|goal| {
                                goal.status == GoalStatus::Paused
                                    && marker.as_deref()
                                        == Some(orchestration::goal::signature(goal).as_str())
                            })
                            .cloned();
                        (answered, resumed_goal) = answer_questions_and_resume(
                            t,
                            question_goal.as_ref(),
                            answering_approval_id,
                        );
                    })
        {
            log::warn!(chat = chat_id, error:% = e; "failed to close open questions after delivery: {{error}}");
        }
        if let Some(goal) = resumed_goal {
            self.emit(ChatEventEnvelope {
                chat_id: chat_id.to_string(),
                event: ChatEvent::GoalUpdated { goal: Some(goal) },
            });
        }
        if !answered.is_empty() {
            self.bump_approvals_version();
        }
        for (message_id, approval_id) in answered {
            self.emit(ChatEventEnvelope {
                chat_id: chat_id.to_string(),
                event: ChatEvent::ApprovalResolved {
                    message_id,
                    approval_id,
                    allowed: false,
                    answers: HashMap::new(),
                    rule: None,
                    auto: false,
                    expired: false,
                },
            });
        }
        Ok(msg)
    }

    /// Whether `text` should wait for an Antigravity chat to compact first: no turn is running,
    /// and the context its last reply reported, with no /compact since, reached the window.
    fn compacts_first(&self, chat_id: &str, text: &str) -> bool {
        if orchestration::is_upkeep(text)
            || provider::is_goal_command(text)
            || self.runner.is_running(chat_id)
        {
            return false;
        }
        let Some((agent, compact_window)) = self
            .store
            .with_chat_as_held(chat_id, |chat| (chat.agent, chat.compact_window))
        else {
            return false;
        };
        if agent != AgentKind::Antigravity {
            return false;
        }
        let window = compact_window
            .unwrap_or_else(|| self.store.with_settings(|s| s.tokens.compact_window(agent)));
        if window == 0 {
            return false;
        }
        self.store
            .with_chat(chat_id, |chat| {
                !compact_failed(chat) && chat.current_context().is_some_and(|c| c >= window)
            })
            .unwrap_or(false)
    }

    /// Whether the reply under way is compacting (a `/compact` turn, provider mid-turn
    /// compaction, or Patchwork's mid-turn compaction). Neither steers nor stop should interrupt
    /// it until compaction finishes.
    #[must_use]
    pub fn compacting(&self, chat_id: &str) -> bool {
        if self.runner.is_compacting(chat_id) {
            return true;
        }
        let running = self.runner.is_running(chat_id);
        self.store
            .with_chat_as_held(chat_id, |chat| {
                chat.is_compacting()
                    || (running
                        && chat
                            .messages
                            .iter()
                            .rev()
                            .find(|m| m.role == Role::User && !m.queued)
                            .is_some_and(|m| {
                                orchestration::upkeep(&m.text)
                                    == Some(orchestration::Upkeep::Compact)
                            }))
            })
            .unwrap_or(false)
    }

    /// Stops the running turn by interrupting the agent, so its session records the stop and an
    /// agent that can stays up for the next message. Ignored while the chat is compacting so
    /// compaction is not corrupted mid-flight.
    pub fn cancel_turn(&self, chat_id: &str) {
        if self.compacting(chat_id) {
            CHAT_LOG.text(
                LogLevel::Info,
                chat_id,
                "chat",
                "stop ignored while compacting context".into(),
            );
            return;
        }
        CHAT_LOG.text(
            LogLevel::Info,
            chat_id,
            "chat",
            "stopped by the person".into(),
        );
        self.stop_turn(chat_id, true);
    }

    /// Stops the running turn as `cancel_turn` does; without `interrupt`, the agent process ends
    /// with it. The commands Patchwork runs for the chat's agent, which outlive its process as
    /// background jobs, stop with it.
    pub(crate) fn stop_turn(&self, chat_id: &str, interrupt: bool) {
        if interrupt {
            let session_id = self
                .store
                .with_chat_as_held(chat_id, |t| t.session_id.clone())
                .flatten();
            self.runner.interrupt(chat_id, session_id.as_deref());
        } else {
            self.runner.cancel(chat_id);
        }
        // After the turn is marked stopped, so a command it starts meanwhile stops itself.
        self.runner.stop_jobs(chat_id);
    }

    /// Stops chat `chat_id`'s background task `task_id`, such as a command the agent left
    /// running, and leaves the rest of the turn as it is.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat's agent is no longer running or cannot stop one task.
    pub fn stop_background_task(&self, chat_id: &str, task_id: &str) -> Result<(), Error> {
        CHAT_LOG.text(
            LogLevel::Info,
            chat_id,
            "chat",
            format!("background task {task_id} stopped by the person"),
        );
        if self.runner.stop_task(chat_id, task_id) {
            Ok(())
        } else {
            Err(Error::from("This task can no longer be stopped from here."))
        }
    }

    /// Drops the note on chat `chat_id`'s background task `tool_id` that Patchwork closing ended
    /// it, once the user has dismissed it or asked for it again.
    ///
    /// # Errors
    ///
    /// Returns an error when the change cannot be saved.
    pub fn dismiss_cut_off_task(&self, chat_id: &str, tool_id: &str) -> Result<(), Error> {
        let cut_off = |task: &BackgroundTask| task.cut_off && task.tool_id == tool_id;
        self.store.update_chat(chat_id, |t| {
            for message in &mut t.messages {
                if message.background.iter().any(cut_off) {
                    for task in &mut Arc::make_mut(message).background {
                        if cut_off(task) {
                            task.cut_off = false;
                        }
                    }
                }
            }
        })
    }

    /// Answers a pending approval in the chat's running turn.
    ///
    /// # Errors
    ///
    /// Returns an error when no turn is waiting for the approval and the request was already
    /// answered, or when sending the answer in a new turn fails.
    pub fn respond_approval(
        self: &Arc<Self>,
        chat_id: &str,
        approval_id: &str,
        allow: bool,
        answers: std::collections::HashMap<String, Vec<String>>,
        rule: Option<crate::core::permissions::RuleRef>,
    ) -> Result<(), Error> {
        self.runner.respond(
            self,
            chat_id,
            ApprovalDecision {
                approval_id,
                allow,
                answers,
                rule,
            },
        )
    }
}

/// Whether the chat's last `/compact` failed and no reply has reported the context since. Asking
/// again would fail the same way before every message, so the next one goes without it.
fn compact_failed(chat: &Chat) -> bool {
    let Some(at) = chat
        .messages
        .iter()
        .rposition(|m| m.role == Role::User && !m.queued && provider::is_compact_command(&m.text))
    else {
        return false;
    };
    let mut replies = chat.messages[at + 1..]
        .iter()
        .filter(|m| m.role == Role::Assistant);
    let failed = replies
        .next()
        .is_some_and(|m| matches!(m.status, MessageStatus::Error | MessageStatus::Interrupted));
    failed && !replies.any(|m| m.usage.as_ref().is_some_and(|u| u.context > 0))
}
