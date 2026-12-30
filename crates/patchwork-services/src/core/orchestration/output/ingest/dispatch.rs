//! What each event the provider parsed from a line does to the turn.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde_json::Value;

use super::approvals;
use super::compaction::After;
use super::idle::{can_idle, stays_up};
use super::read::{Commands, Reading, close_steered_segment};
use super::unprompted::Unprompted;
use crate::core::chats::{Attachment, MessageStatus, TokenUsage};
use crate::core::events::ChatEvent;
use crate::core::orchestration::messages::queue::FollowUp;
use crate::core::orchestration::output::usage::{
    TURN_OUTPUT, clear_context, message_usage, record_request,
};
use crate::core::orchestration::turn::chat_run::HookDecision;
use crate::core::orchestration::turn::end::record_turn;
use crate::core::orchestration::turn::process::{terminate, with_remedy, write_line, write_to};
use crate::core::orchestration::turn::start::Turn;
use crate::core::provider::{self, Parsed, Steer, TaskEvent};
use crate::core::system::Locked;

/// Writes `item`, a `Send` or `SendAfterCommands`, to the agent, or keeps it until the agent
/// has listed its slash commands.
fn send(turn: &Turn, commands: &mut Commands, item: Parsed) {
    match (item, commands) {
        (Parsed::Send(line), _) | (Parsed::SendAfterCommands(line), Commands::Listed) => {
            write_line(&turn.stdin, &line);
        }
        (Parsed::SendAfterCommands(line), Commands::Unlisted(waiting)) => *waiting = Some(line),
        _ => {}
    }
}

fn matches_request_id(reply: &Value, request_id: &Value) -> bool {
    reply.get("id") == Some(request_id) || reply.get("request_id") == Some(request_id)
}

/// Sends the steering messages an agent stopped its reply for, as one prompt that starts its
/// next reply. False when there were none or the agent can no longer take them, in which case
/// they wait as queued messages for the turn's end to send.
fn send_steers(turn: &Turn) -> bool {
    // Under the stdin lock, as `steer` writes its stop, so a steer either goes in this prompt or
    // stops the reply to it and goes in the next.
    let mut stdin = turn.stdin.locked();
    let steers: Vec<FollowUp> = turn.steers.locked().drain(..).collect();
    turn.cancelling.store(false, Ordering::SeqCst);
    if steers.is_empty() {
        return false;
    }
    if turn.stale.load(Ordering::SeqCst) {
        drop(stdin);
        turn.queue.locked().extend(steers);
        return false;
    }
    let text = steers
        .iter()
        .map(|f| f.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let attachments: Vec<Attachment> = steers
        .iter()
        .flat_map(|f| f.attachments.iter().cloned())
        .collect();
    let images: Vec<provider::Image> = steers
        .iter()
        .flat_map(|f| f.images.iter().cloned())
        .collect();
    let prompt = provider::Prompt {
        text: &text,
        attachments: &attachments,
        images: &images,
    };
    let session_id = turn.session_id.as_deref();
    let line = provider::resume_input(turn.agent, prompt, session_id, None).map(|line| {
        let line = if turn.agent.speaks_acp()
            && let Some(at) = crate::core::system::ssh::split(&turn.root)
        {
            match crate::core::system::ssh::mirrored(at.host, &line) {
                Ok(mirrored) => mirrored,
                Err(error) => {
                    log::warn!(error:% = error; "failed to mirror SSH attachments for ACP steer: {{error}}");
                    line
                }
            }
        } else {
            line
        };
        let mode = *turn.mode.locked();
        turn.settings
            .locked()
            .first_line(turn.agent, mode, session_id, line)
    });
    if line.is_some_and(|line| write_to(&mut stdin, &line)) {
        return true;
    }
    drop(stdin);
    turn.queue.locked().extend(steers);
    false
}

/// Steers the turn that just started with the messages sent as steers before the agent named it.
/// On a thread of its own, as steering a queued message takes the runner and the chat.
fn steer_on_start(turn: &Turn) {
    let ids: Vec<String> = turn
        .queue
        .locked()
        .iter()
        .filter(|f| f.steer_on_start)
        .map(|f| f.message_id.clone())
        .collect();
    if ids.is_empty() {
        return;
    }
    let (core, chat_id) = (Arc::clone(&turn.core), turn.chat_id.clone());
    std::thread::spawn(move || {
        for id in ids {
            if let Err(e) = core.steer_queued(&chat_id, &id) {
                log::warn!(error:% = e; "failed to steer the turn once it started: {{error}}");
            }
        }
    });
}

impl Reading {
    /// Hands one parsed event to what handles it. `value` is the line it came from.
    pub(super) fn dispatch(&mut self, item: Parsed, value: &Value) {
        let Some(item) = approvals::screen(&self.turn, &mut self.unsaved, item) else {
            return;
        };
        match item {
            item @ (Parsed::Send(_) | Parsed::SendAfterCommands(_)) => {
                send(&self.turn, &mut self.commands, item);
            }
            Parsed::SendInOrder(lines) => {
                let mut settings = self.turn.settings.locked();
                for item in &lines {
                    if let Parsed::Send(line) | Parsed::SendAfterCommands(line) = item {
                        settings.record_config_line(line);
                    }
                }
                let mut lines = VecDeque::from(lines);
                let first = lines.pop_front();
                settings.chain = lines;
                drop(settings);
                if let Some(first) = first {
                    send(&self.turn, &mut self.commands, first);
                }
            }
            Parsed::SendNext => {
                if !self.turn.cancelled.load(Ordering::SeqCst)
                    && let Some(next) = self.turn.settings.locked().chain.pop_front()
                {
                    send(&self.turn, &mut self.commands, next);
                }
            }
            Parsed::ConfigApplied(req_id) => {
                if self.turn.settings.locked().apply_pending_set(req_id) {
                    self.fallback_model = None;
                }
            }
            Parsed::AgentConfig(config) => {
                self.turn.settings.locked().apply_config_update(config);
                self.fallback_model = None;
            }
            Parsed::AgentMode(mode) => {
                let mut settings = self.turn.settings.locked();
                let option = settings.reported.as_array_mut().and_then(|options| {
                    options.iter_mut().find(|opt| {
                        opt["id"].as_str() == Some("mode")
                            || opt["category"].as_str() == Some("mode")
                    })
                });
                if let Some(option) = option {
                    option["currentValue"] = Value::String(mode);
                }
            }
            Parsed::McpCall {
                id,
                server,
                tool,
                arguments,
            } => approvals::call_tool(&self.turn, id, server, tool, arguments),
            Parsed::Approval {
                title,
                detail,
                reply,
                questions,
                target,
            } => {
                if reply.get(provider::antigravity::BY_MESSAGE).is_some()
                    && let Some(call_id) = reply["call_id"].as_str()
                    && !self.asked_questions.insert(call_id.to_owned())
                {
                    return;
                }
                approvals::request_approval(
                    &self.turn,
                    &mut self.unsaved,
                    title,
                    detail,
                    reply,
                    questions,
                    target,
                );
            }
            // Answered above.
            Parsed::Check { .. } => {}
            Parsed::Retire => self.retire_hung(),
            Parsed::Finished => self.reply_finished(value),
            Parsed::ControlResponse(id) => {
                let waiting = self.turn.controls.locked().remove(&id);
                if let Some(waiting) = waiting {
                    let _ = waiting.send(());
                }
            }
            Parsed::Steered => self.steered(),
            Parsed::SteerRejected(message) => self.steer_rejected(&message),
            Parsed::SubagentsKilled(which) => {
                self.agy_parent_transcript
                    .locked()
                    .note_killed(which.as_deref());
                match which {
                    Some(ids) => {
                        for id in ids {
                            if let Some(flag) = self.agy_subagent_kills.remove(&id) {
                                flag.store(true, Ordering::SeqCst);
                            }
                        }
                    }
                    None => {
                        for (_, flag) in self.agy_subagent_kills.drain() {
                            flag.store(true, Ordering::SeqCst);
                        }
                    }
                }
            }
            Parsed::SessionId(id) => self.session_started(id),
            Parsed::GoalReviewRequested(id) => {
                let (goal, pending_question, last_user, has_queued) = self
                    .turn
                    .core
                    .store
                    .with_chat_as_held(&self.turn.chat_id, |chat| {
                        (
                            chat.goal.clone(),
                            super::super::super::goal::has_pending_question(chat),
                            super::super::super::goal::last_user_message(chat),
                            chat.messages.iter().any(|message| message.queued),
                        )
                    })
                    .unwrap_or((None, false, None, false));
                let mut goal = goal.filter(|goal| {
                    goal.status == crate::core::chats::GoalStatus::Active
                        && !self.turn.cancelled.load(Ordering::SeqCst)
                        && self.stream_error.is_none()
                        && !pending_question
                });
                self.goal_review = None;
                if !self.children.is_empty() {
                    self.goal_review = goal.take().map(|goal| {
                        (
                            goal,
                            last_user.clone(),
                            crate::core::chats::GoalStatus::Paused,
                            Some(
                                "The goal review was deferred while subagents were still running."
                                    .into(),
                            ),
                        )
                    });
                }
                if self.goal_review.is_none() && has_queued {
                    self.goal_review = goal.take().map(|goal| {
                        (
                            goal,
                            last_user.clone(),
                            crate::core::chats::GoalStatus::Active,
                            None,
                        )
                    });
                }
                self.goal_review_pending = goal.clone().map(|goal| (goal, last_user));
                let line = serde_json::json!({
                    "type": "goal_review",
                    "id": id,
                    "objective": goal.as_ref().map(|goal| goal.objective.as_str()),
                })
                .to_string();
                write_line(&self.turn.stdin, &line);
            }
            Parsed::GoalReview(result) => {
                if let Some((goal, last_user)) = self.goal_review_pending.take() {
                    if result["verdict"] == "unsupported" {
                        return;
                    }
                    let status = match result["verdict"].as_str() {
                        Some("done") => crate::core::chats::GoalStatus::Complete,
                        Some("continue") => crate::core::chats::GoalStatus::Active,
                        Some("blocked") => crate::core::chats::GoalStatus::Blocked,
                        _ => crate::core::chats::GoalStatus::Paused,
                    };
                    let reason = result["reason"]
                        .as_str()
                        .map(str::trim)
                        .filter(|reason| !reason.is_empty())
                        .map(String::from)
                        .or_else(|| {
                            result
                                .is_null()
                                .then(|| "The goal review could not be completed.".into())
                        });
                    self.goal_review = Some((goal, last_user, status, reason));
                }
            }
            Parsed::GoalControlAcknowledged => {
                if self.awaiting_goal_pause {
                    self.awaiting_goal_pause = false;
                    if !self.background.keeps_stdin_open() {
                        self.turn.close_unless_steered();
                    }
                }
            }
            Parsed::TemporaryGoalPause(objective) => self.temporary_goal_pause = Some(objective),
            Parsed::ResumeTemporaryGoal => {
                if let Some(objective) = self.temporary_goal_pause.take() {
                    let current = self
                        .turn
                        .core
                        .store
                        .with_chat_as_held(&self.turn.chat_id, |chat| chat.goal.clone())
                        .flatten();
                    let wrote = if super::super::super::goal::native_keeps_up(&self.turn)
                        && current.as_ref().is_some_and(|goal| {
                            goal.objective == objective
                                || provider::codex::native_objective(&goal.objective) == objective
                        })
                        && let Some(session) = self.turn.session_id.as_deref()
                        && let Some(line) = provider::goal_line(
                            self.turn.agent,
                            session,
                            provider::GoalRequest::Activate(&objective),
                        ) {
                        write_line(&self.turn.stdin, &line)
                    } else {
                        false
                    };
                    if wrote
                        && let Err(error) = super::super::super::goal::clear_question_pause(
                            &self.turn.core.store,
                            &self.turn.chat_id,
                        )
                    {
                        log::warn!(error:% = error; "failed to clear goal question pause: {{error}}");
                    }
                }
            }
            Parsed::NativeGoal {
                thread_id,
                objective,
                status,
            } => {
                if self.turn.session_id.as_deref() == Some(&thread_id)
                    && !(status == "paused"
                        && self.temporary_goal_pause.as_deref() == Some(objective.as_str()))
                {
                    super::super::super::goal::native_update(&self.turn, &objective, &status);
                }
            }
            Parsed::ResolvedQuestion {
                thread_id,
                request_id,
            } => {
                if self.turn.session_id.as_deref() == Some(&thread_id) {
                    self.expire_request(&request_id);
                }
            }
            Parsed::CancelRequest(request_id) => {
                self.expire_request(&request_id);
            }
            Parsed::SlashCommands(listed) => {
                self.turn
                    .publish(ChatEvent::SlashCommandsUpdated { commands: listed });
                if let Commands::Unlisted(Some(line)) =
                    std::mem::replace(&mut self.commands, Commands::Listed)
                {
                    write_line(&self.turn.stdin, &line);
                }
            }
            Parsed::Task(event) => self.task(event),
            Parsed::Usage(windows) => {
                let turn = &self.turn;
                turn.core.record_usage(&turn.chat_id, turn.agent, windows);
            }
            Parsed::RequestUsage {
                request_id,
                usage,
                top_level,
                model,
            } => {
                self.repeats.requested(&request_id);
                self.request_usage(request_id, usage, top_level, model);
            }
            Parsed::Decided(id) => self.repeats.requested(&id),
            Parsed::TurnOutput(total) => self.turn_output(total),
            Parsed::TurnStarted(id) => {
                self.ended = false;
                *self.turn.native.locked() = Some(id);
                steer_on_start(&self.turn);
            }
            // Patchwork shows its own compaction of the reply already.
            Parsed::Compacting | Parsed::Compacted(_)
                if self.caps.patchwork_compacts && self.compaction.is_compacting() => {}
            Parsed::Compacting => {
                self.turn.compacting.store(true, Ordering::SeqCst);
                self.turn.publish_after_text(
                    &mut self.unsaved,
                    ChatEvent::Compacting {
                        message_id: self.turn.message_id.clone(),
                    },
                );
            }
            Parsed::Compacted(summary) => {
                self.turn.compacting.store(false, Ordering::SeqCst);
                self.turn.publish(ChatEvent::Compacted {
                    message_id: self.turn.message_id.clone(),
                    summary,
                });
            }
            Parsed::Retrying {
                reason,
                attempt,
                max_attempts,
            } => {
                self.turn.emit(ChatEvent::Retrying {
                    message_id: self.turn.message_id.clone(),
                    reason,
                    attempt,
                    max_attempts,
                });
            }
            Parsed::Error(message) => {
                self.stream_error.get_or_insert(message);
            }
            Parsed::SessionLost => self.session_lost = true,
            Parsed::Replaying(on) => {
                self.replaying = on;
                if !on
                    && self.turn.agent == provider::AgentKind::Antigravity
                    && crate::core::system::ssh::split(&self.turn.root).is_none()
                {
                    self.agy_parent_transcript.locked().sync_to_end_if_unread();
                }
            }
            // A reply Stop interrupted ends as stopped, not as cut short by a steering message.
            Parsed::Event(ChatEvent::MessageCutOff { .. })
                if self.turn.cancelled.load(Ordering::SeqCst) => {}
            Parsed::Event(event) => self.event(event),
        }
    }

    /// Luna can send a final answer before updating the last plan step.
    /// Check once before `TurnCompleted` resets running steps to pending.
    fn check_unfinished_plan(&mut self, value: &Value) -> bool {
        if self.checked_plan
            || self.turn.agent != provider::AgentKind::Codex
            || self.turn.model.as_deref() != Some("gpt-6-luna")
            || value["params"]["turn"]["status"] != "completed"
            || self.stream_error.is_some()
            || self.turn.cancelled.load(Ordering::SeqCst)
            || !self.turn.queue.locked().is_empty()
            || self.background.keeps_stdin_open()
            || !self.turn.pending.locked().is_empty()
            || !self.children.is_empty()
        {
            return false;
        }
        let Some(id) = self.turn.session_id.as_deref() else {
            return false;
        };
        let unfinished = self
            .turn
            .core
            .store
            .with_chat_as_held(&self.turn.chat_id, |chat| {
                chat.goal.is_none()
                    && chat.messages.last().is_some_and(|m| {
                        m.id == self.turn.message_id
                            && m.approvals.is_empty()
                            && m.refusal.is_none()
                            && !m.text.contains('?')
                            && !m.cut_off
                            && m.plan.iter().any(|step| {
                                matches!(
                                    step.status,
                                    crate::core::chats::StepStatus::Pending
                                        | crate::core::chats::StepStatus::Running
                                )
                            })
                    })
            });
        if unfinished != Some(true) {
            return false;
        }
        let request = provider::codex::turn_start(
            &provider::TurnSpec {
                attachments: &[],
                skills_dir: None,
                ..self.turn.spec()
            },
            id,
            "Reconcile the checklist with the original request and the work already verified. \
             Use update_plan to mark verified steps complete. Do not repeat completed actions. \
             Continue only remaining authorized work. Honor stops, blockers and requests for input. \
             Leave any unverified steps open and explain what prevents completion.",
            None,
        );
        self.checked_plan = true;
        if write_line(&self.turn.stdin, &request) {
            self.reader.on_woken();
            true
        } else {
            false
        }
    }

    /// Retires an agent process whose setup or turn-start request timed out without a reply.
    fn retire_hung(&mut self) {
        self.ended = true;
        self.turn.settings.locked().chain.clear();
        self.open_calls.clear();
        // If the agent had already idled after an earlier reply, open a reply segment so `finish`
        // attaches the timeout error to it while `hold_unanswered` keeps any pending follow-up
        // from being resent automatically.
        if self.completed == self.segments.len() {
            self.start_segment();
        }
        self.turn.stdin.locked().take();
        terminate(self.pid, Arc::clone(&self.turn.exited));
    }

    /// The agent ended its reply: the turn goes idle, answers steers, compacts or ends.
    fn reply_finished(&mut self, value: &Value) {
        self.ended = true;
        // A refused setting ends the reply before its prompt is sent.
        self.turn.settings.locked().chain.clear();
        // A call the finished reply left open runs in the background, if at all.
        self.open_calls.clear();
        self.unprompted.set(Unprompted::No, &self.turn.alone);
        if self.turn.cancelled.load(Ordering::SeqCst) && self.turn.interrupts.waiting() {
            self.turn.compacting.store(false, Ordering::SeqCst);
            self.stopped();
            return;
        }
        if self.session_lost {
            self.turn.close_unless_steered();
            return;
        }
        let was_compacting = self.compaction.is_compacting();
        let after_compaction = self.compaction.finished(
            &self.turn,
            value,
            self.stream_error.is_some(),
            &mut self.unsaved,
        );
        if was_compacting
            && !self.compaction.is_compacting()
            && self.stream_error.is_none()
            && !self.turn.cancelled.load(Ordering::SeqCst)
        {
            // Drop the pre-compaction context size so the UI clears any over-window
            // warning immediately while waiting for the next post-compaction update.
            clear_context(&mut self.requests, &self.turn.message_id);
            self.turn.publish(ChatEvent::Usage {
                usage: message_usage(&self.requests, &self.turn.message_id),
                message_id: self.turn.message_id.clone(),
            });
        }
        match after_compaction {
            After::Compact(line) => {
                match &mut self.commands {
                    Commands::Listed => {
                        write_line(&self.turn.stdin, &line);
                    }
                    Commands::Unlisted(waiting) => *waiting = Some(line),
                }
                self.ended = false;
                return;
            }
            After::GoesOn => {
                self.ended = false;
                return;
            }
            After::Ends => {
                self.turn.compacting.store(false, Ordering::SeqCst);
            }
        }
        if !self.turn.cancelled.load(Ordering::SeqCst) && self.answers_steers() {
            // An error from the cancelled prompt does not carry over to the steer.
            self.stream_error = None;
            let cut_off = self.caps.steer == Steer::StopsReply
                && (value["result"]["stopReason"].as_str() != Some("end_turn") || !self.has_text);
            if cut_off {
                for id in &self.segments[self.completed..] {
                    self.turn.publish(ChatEvent::MessageCutOff {
                        message_id: id.clone(),
                    });
                }
            }
            close_steered_segment(&self.turn, &self.segments, &mut self.completed);
            self.start_segment();
            // Its answer ends with another result; stdin stays open for more.
            self.ended = false;
            return;
        }
        // The finished turn can no longer be steered; until Codex starts the
        // next one, messages wait for the run to end.
        *self.turn.native.locked() = None;
        if self.check_unfinished_plan(value) {
            self.ended = false;
            return;
        }
        // The calls still open are what the turn left running, or commands the agent moved to
        // the background, so they are listed under the background now.
        if self.caps.lists_open_calls {
            for event in self.background.list_unreported(&self.turn.message_id) {
                self.publish_event(event);
            }
        }
        // An agent that stays up idles for the next message, so its session and connectors are
        // not set up again for each one. It takes messages meanwhile, including while a task it
        // started keeps running.
        if super::super::super::goal::pause_native_for_question(&self.turn) {
            self.awaiting_goal_pause = true;
            return;
        }
        if can_idle(&self.turn, self.goal.as_ref(), self.stream_error.as_ref()) {
            self.idle(false, None);
        } else if !self.background.keeps_stdin_open() {
            self.turn.close_unless_steered();
        } else if can_idle(&self.turn, self.goal.as_ref(), None) {
            // A reply that failed while a command it started runs on ends now, with its
            // error. The agent stays up with the command, as after a reply that did not fail,
            // since the command would otherwise hold the reply open until it ends.
            let error = self
                .stream_error
                .take()
                .map(|e| with_remedy(self.turn.agent, e));
            self.idle(false, error.as_deref());
        }
    }

    /// Stop interrupted the agent and it ended its reply.
    ///
    /// An agent that stays up does so for the next message, as after any reply; one that exits
    /// once its stdin closes has it closed. Until the agent is idle or has exited, Stop still
    /// sends SIGTERM if it hangs. Work held open out of the stream stops with its agent, so one
    /// Stop ends both.
    fn stopped(&mut self) {
        super::super::super::goal::pause_native(&self.turn, provider::GoalRequest::Pause);
        if stays_up(&self.turn, self.goal.as_ref()) && !self.reader.is_holding() {
            self.turn.interrupts.answer();
            // An error in the stopped reply does not carry over to the next one.
            self.stream_error = None;
            self.idle(true, None);
        } else if self.caps.exits_on_stdin_close {
            self.end_stopped_replies();
            self.turn.stdin.locked().take();
        } else {
            self.end_stopped_replies();
            // What it left running toward a goal or in the background stops too.
            terminate(self.pid, Arc::clone(&self.turn.exited));
        }
        self.compaction.stopped(&self.turn);
    }

    fn end_stopped_replies(&mut self) {
        self.turn.defer_text(&mut self.unsaved);
        let replies = &self.segments[self.completed..];
        record_turn(&self.turn, replies);
        if let Some((last, earlier)) = replies.split_last() {
            for id in earlier {
                self.turn.publish(ChatEvent::TurnCompleted {
                    message_id: id.clone(),
                    status: MessageStatus::Complete,
                    error: None,
                });
            }
            self.turn.publish(ChatEvent::TurnCompleted {
                message_id: last.clone(),
                status: self.turn.core.runner.stopped_status(),
                error: None,
            });
        }
        self.completed = self.segments.len();
    }

    /// Whether the finished reply makes way for the steering messages sent during it.
    ///
    /// An agent that ends its reply to take them answers them next. One whose reply was stopped
    /// for them is sent them as its next prompt.
    fn answers_steers(&self) -> bool {
        let steered = !self.turn.steers.locked().is_empty();
        steered
            && match self.caps.steer {
                Steer::EndsReply => {
                    self.turn.steers.locked().clear();
                    true
                }
                Steer::StopsReply => send_steers(&self.turn),
                Steer::Inline => false,
            }
    }

    /// The agent took a steering message into its reply.
    fn steered(&mut self) {
        self.turn.steers.locked().pop_front();
        if !self.steer_reply_empty {
            // The reply the steer arrived during is over; the turn goes on below it.
            close_steered_segment(&self.turn, &self.segments, &mut self.completed);
            self.start_segment();
            self.steer_reply_empty = true;
        }
        if self.ended {
            self.turn.close_unless_steered();
        }
    }

    /// The agent refused a steering message, which waits for the turn's end instead.
    fn steer_rejected(&mut self, message: &str) {
        log::warn!(
            message:%;
            "the agent did not take the steering message: {{message}}"
        );
        let refused = self.turn.steers.locked().pop_front();
        if let Some(refused) = refused {
            // Waits as a queued message, so the turn's end sends it on.
            self.turn.publish(ChatEvent::MessageQueued {
                message_id: refused.message_id.clone(),
                queued: true,
            });
            self.turn.queue.locked().push(refused);
        }
        if self.ended {
            self.turn.close_unless_steered();
        }
    }

    /// The agent named its session, which later turns resume.
    fn session_started(&mut self, id: String) {
        if self.turn.cancelled.load(Ordering::SeqCst) {
            return;
        }
        *self.turn.live_session_id.locked() = Some(id.clone());
        if self.turn.restoring {
            if self.turn.agent == provider::AgentKind::Antigravity
                && crate::core::system::ssh::split(&self.turn.root).is_none()
            {
                let mut tracker = self.agy_parent_transcript.locked();
                if !tracker.has_session() {
                    tracker.set_session(&id, self.replaying);
                }
            }
            self.turn.session_id = Some(id);
            return;
        }
        let store = &self.turn.core.store;
        if let Err(e) = store.try_update_chat_metadata(&self.turn.chat_id, |t| {
            if t.agent == self.turn.agent && !t.context_pending {
                t.session_id = Some(id.clone());
            }
        }) {
            log::warn!(error:% = e; "failed to save session id: {{error}}");
        }
        // The session has gone on from an undo's or a fork's point, and a later
        // turn resumes where it is now.
        if self.caps.resume_points
            && let Err(e) = self.turn.core.set_resume_point(&self.turn.chat_id, None)
        {
            log::warn!(error:% = e; "failed to forget a resume point: {{error}}");
        }
        if self.turn.agent == provider::AgentKind::Antigravity
            && crate::core::system::ssh::split(&self.turn.root).is_none()
        {
            let mut tracker = self.agy_parent_transcript.locked();
            if !tracker.has_session() {
                tracker.set_session(&id, self.replaying);
            }
        }
        self.turn.session_id = Some(id);
    }

    /// A background task started, changed or ended.
    fn task(&mut self, event: TaskEvent) {
        for event in self.background.apply(event, &self.turn.message_id) {
            self.publish_event(event);
        }
        // A reply that has ended goes idle, or closes stdin, once no task holds it open.
        if self.awaiting_goal_pause {
            return;
        }
        if self.ended && can_idle(&self.turn, self.goal.as_ref(), self.stream_error.as_ref()) {
            if self.completed < self.segments.len() {
                self.idle(false, None);
            }
        } else if self.ended && !self.background.keeps_stdin_open() {
            self.turn.close_unless_steered();
        }
    }

    /// The model a request ran on when the agent did not name it.
    fn fallback_model(&mut self) -> Option<String> {
        let turn = &self.turn;
        self.fallback_model
            .get_or_insert_with(|| {
                crate::core::costs::turn_model(turn.agent, turn.settings.locked().model.as_deref())
            })
            .clone()
    }

    /// One model request's usage, priced and added to its reply's.
    fn request_usage(
        &mut self,
        request_id: String,
        mut usage: TokenUsage,
        top_level: bool,
        model: Option<String>,
    ) {
        if self.reader.reports_context(&request_id) {
            // The agent emits the pre-compaction context size as `/compact` runs; ignore
            // it so the UI does not show stale over-window context after compaction.
            if self.compaction.is_compacting() {
                return;
            }
            self.compaction.usage(
                usage.context,
                self.turn.compact_window.load(Ordering::SeqCst),
            );
        }
        if usage.cost_micros.is_none() {
            let model = match model {
                Some(model) => Some(model),
                None => self.fallback_model(),
            };
            usage.cost_micros = crate::core::costs::priced(model.as_deref(), &usage);
        }
        let message_id = record_request(
            &mut self.requests,
            request_id,
            usage,
            top_level,
            &self.turn.message_id,
        );
        self.turn.publish_after_text(
            &mut self.unsaved,
            ChatEvent::Usage {
                usage: message_usage(&self.requests, &message_id),
                message_id,
            },
        );
    }

    /// The turn's total output, of which what its requests did not count is added.
    fn turn_output(&mut self, total: u64) {
        let counted: u64 = self.requests[self.turn_requests..]
            .iter()
            .filter(|r| r.top_level)
            .map(|r| r.usage.output)
            .sum();
        if total > counted {
            let mut usage = TokenUsage {
                output: total - counted,
                ..TokenUsage::default()
            };
            let model = self.fallback_model();
            usage.cost_micros = crate::core::costs::priced(model.as_deref(), &usage);
            let id = format!("{TURN_OUTPUT}{}", uuid::Uuid::new_v4());
            let message_id =
                record_request(&mut self.requests, id, usage, false, &self.turn.message_id);
            self.turn.publish(ChatEvent::Usage {
                usage: message_usage(&self.requests, &message_id),
                message_id,
            });
        }
        // The turns before this one are long settled: only this turn's requests are kept, for a
        // late repeat of one of them, so an agent that answers many turns holds only two turns'.
        self.requests.drain(..self.turn_requests);
        self.turn_requests = self.requests.len();
    }

    fn expire_request(&mut self, request_id: &Value) {
        let removed: Vec<(String, String)> = {
            let mut pending = self.turn.pending.locked();
            let keys: Vec<String> = pending
                .iter()
                .filter(|(_, p)| matches_request_id(&p.reply, request_id))
                .map(|(id, _)| id.clone())
                .collect();
            let mut out = Vec::new();
            for id in keys {
                if let Some(p) = pending.remove(&id) {
                    out.push((id, p.message_id));
                }
            }
            out
        };
        let waiters: Vec<_> = self.turn.core.runner.with_run(&self.turn.chat_id, |run| {
            removed
                .iter()
                .filter_map(|(id, _)| run.hooks.remove(id))
                .collect()
        });
        for waiter in waiters {
            let _ = waiter.send(HookDecision::Lapsed);
        }
        for (approval_id, message_id) in removed {
            crate::core::orchestration::approvals::diagnostics::note_lapsed_withdrawn();
            self.turn.publish(ChatEvent::ApprovalResolved {
                message_id,
                approval_id,
                allowed: false,
                answers: HashMap::new(),
                rule: None,
                auto: true,
                expired: true,
            });
        }
    }
}
