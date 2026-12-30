//! The reply's own events: its text, and the calls it starts and finishes.

use std::sync::Arc;

use super::read::Reading;
use crate::core::chats::{BackgroundTask, TaskStatus, ToolCall};
use crate::core::events::ChatEvent;
use crate::core::orchestration::tasks::background::CallReturn;
use crate::core::orchestration::tasks::delegate::mark_call;
use crate::core::orchestration::tasks::subagents::{finish_child, follow_agy_children, open_child};
use crate::core::orchestration::turn::process::terminate;
use crate::core::orchestration::turn::stuck::LOOP_LIMIT;
use crate::core::provider::{AgentKind, ProviderKind, antigravity::SWARM_TASK_PREFIX};

impl Reading {
    /// Shows one event of the reply.
    pub(super) fn event(&mut self, mut event: ChatEvent) {
        self.steer_reply_empty = false;
        self.unprompted.track(&event);
        if let ChatEvent::Thinking { .. } = &event {
            self.turn.stream_thinking(event, &mut self.unsaved);
            return;
        }
        match &mut event {
            // Separate successive text blocks so they do not run together. An agent that
            // streams a block as chunks keeps the chunks after the first together.
            ChatEvent::TextDelta { text, .. } => {
                let continues = self.caps.streams_text && self.last_was_text;
                if self.has_text && !continues {
                    text.insert_str(0, "\n\n");
                }
                self.has_text = true;
            }
            ChatEvent::ToolStarted { tool, message_id } => {
                if !self.tool_started(tool, message_id) {
                    return;
                }
            }
            ChatEvent::ToolFinished {
                tool_id,
                message_id,
                is_error,
                output,
            } => {
                if !self.tool_finished(tool_id, message_id, *is_error, output.as_deref()) {
                    return;
                }
            }
            ChatEvent::FileTouched { .. } => self.repeats.changed_file(),
            _ => {}
        }
        self.last_was_text = matches!(event, ChatEvent::TextDelta { .. });
        if self.last_was_text {
            self.turn.stream_text(event, &mut self.unsaved);
            return;
        }
        let started_id = match &event {
            ChatEvent::ToolStarted {
                tool, message_id, ..
            } => Some((tool.id.clone(), message_id.clone())),
            _ => None,
        };
        let finished = match &event {
            ChatEvent::ToolFinished {
                tool_id, is_error, ..
            } if self.caps.lists_open_calls => Some((tool_id.clone(), *is_error)),
            _ => None,
        };
        self.publish_event(event);
        if let Some((tool_id, message_id)) = started_id
            && let Some((is_error, output)) = self.early_finished.remove(&tool_id)
        {
            self.event(ChatEvent::ToolFinished {
                message_id,
                tool_id,
                is_error,
                output,
            });
            return;
        }
        if let Some((tool_id, failed)) = finished {
            for event in self.background.finish_unreported(&tool_id, failed) {
                self.publish_event(event);
            }
        }
    }

    /// Notes a call the agent started; false when it is shown already.
    ///
    /// Some agents report a call when it starts and again when it completes; only the first
    /// start for an id is kept. An agent that restates its calls can name or describe one better
    /// than its start, so one that does is shown again in place; a subagent's call keeps its chat.
    fn tool_started(&mut self, tool: &mut ToolCall, message_id: &mut String) -> bool {
        self.repeats.started(tool);
        // A swarm worker's call reads finished while its worker is parked and running again
        // once it is woken, so every start of it is shown, as a worker that came back to work
        // is working again.
        let worker = tool.id.starts_with(SWARM_TASK_PREFIX);
        let shown = (self.caps.restates_calls && tool.subagent.is_none())
            .then(|| (tool.name.clone(), tool.summary.clone(), tool.lines));
        if let Some(owner) = self.tool_owner.get(&tool.id) {
            let shown = shown.filter(|shown| self.tool_shown.get(&tool.id) != Some(shown));
            if !worker && shown.is_none() {
                return false;
            }
            message_id.clone_from(owner);
            if let Some(shown) = shown {
                self.tool_shown.insert(tool.id.clone(), shown);
            }
            if worker {
                self.open_calls.insert(tool.id.clone());
            }
            return true;
        }
        if let Some(shown) = shown {
            self.tool_shown.insert(tool.id.clone(), shown);
        }
        self.tool_owner.insert(tool.id.clone(), message_id.clone());
        if tool.parent.is_none() {
            self.open_calls.insert(tool.id.clone());
        }
        if let Some(task) = self.turn.agent.provider().background_task(tool) {
            self.background.start_unreported(task);
        }
        if self.caps.subagent_chats
            && tool.parent.is_none()
            && let Some(child) = open_child(&self.turn, tool)
        {
            tool.child_chat_id = Some(child.chat_id.clone());
            if let Some(transcript) = self.reader.transcript(&tool.id) {
                follow_agy_children(&self.turn, child, vec![transcript], None, None);
            } else {
                self.children.insert(tool.id.clone(), child);
            }
        }
        mark_call(&self.turn, message_id, tool);
        true
    }

    fn tool_finished(
        &mut self,
        tool_id: &str,
        message_id: &mut String,
        is_error: bool,
        output: Option<&str>,
    ) -> bool {
        if !tool_id.starts_with(SWARM_TASK_PREFIX) && !self.tool_owner.contains_key(tool_id) {
            self.early_finished
                .insert(tool_id.to_owned(), (is_error, output.map(str::to_owned)));
            return false;
        }
        self.call_ended |= self.open_calls.remove(tool_id);
        if !tool_id.starts_with(SWARM_TASK_PREFIX)
            && let Some(name) = self.repeats.finished(tool_id, is_error, output)
            && self.stream_error.is_none()
        {
            self.stream_error = Some(format!(
                "Stopped: the agent called {name} {LOOP_LIMIT} times in a row without getting anywhere."
            ));
            terminate(self.pid, Arc::clone(&self.turn.exited));
        }
        if let Some(owner) = self.tool_owner.get(tool_id) {
            message_id.clone_from(owner);
        }
        if self
            .turn
            .core
            .runner
            .take_background_delegated(&self.turn.chat_id, tool_id)
            && !is_error
        {
            return false;
        }
        match self.background.call_returned(tool_id, message_id, is_error) {
            CallReturn::Pass => true,
            CallReturn::Hold(listed) => {
                if let Some(event) = listed {
                    self.publish_event(event);
                }
                false
            }
            CallReturn::FinishNow(event) => {
                self.publish_event(event);
                false
            }
        }
    }

    pub(super) fn publish_event(&mut self, event: ChatEvent) {
        let turn = &self.turn;
        let finished = match &event {
            ChatEvent::ToolFinished {
                message_id,
                tool_id,
                is_error,
                ..
            } => Some((message_id.clone(), tool_id.clone(), *is_error)),
            _ => None,
        };
        let local = crate::core::system::ssh::split(&turn.root).is_none();
        let is_agy_subagent = matches!(
            &event,
            ChatEvent::ToolFinished {
                tool_id,
                is_error: false,
                ..
            } if self.children.contains_key(tool_id)
                && local
                && turn.agent == AgentKind::Antigravity
        );
        let transcripts = match &event {
            ChatEvent::ToolFinished {
                tool_id,
                is_error: false,
                output: Some(output),
                ..
            } if self.children.contains_key(tool_id) && local => {
                turn.agent.provider().child_transcripts(output)
            }
            _ => Vec::new(),
        };
        if let Some((parent_message_id, tool_id, _)) = &finished
            && (!transcripts.is_empty() || is_agy_subagent)
            && let Some(child) = self.children.remove(tool_id)
        {
            let task = BackgroundTask {
                tool_id: tool_id.clone(),
                task_id: transcripts.first().map(|t| t.id().to_owned()),
                run_id: None,
                kind: "agent".into(),
                description: child.description.clone(),
                status: TaskStatus::Running,
                started_at: child.started_at,
                summary: None,
                output: None,
                cut_off: false,
            };
            for transcript in &transcripts {
                self.agy_subagent_kills
                    .insert(transcript.id().to_owned(), transcript.kill_flag());
            }
            turn.publish_after_text(
                &mut self.unsaved,
                ChatEvent::BackgroundTaskStarted {
                    message_id: parent_message_id.clone(),
                    task: task.clone(),
                },
            );
            follow_agy_children(
                turn,
                child,
                transcripts,
                Some((parent_message_id.clone(), tool_id.clone(), task)),
                (turn.agent == AgentKind::Antigravity)
                    .then(|| Arc::clone(&self.agy_parent_transcript)),
            );
            return;
        }
        turn.publish_after_text(&mut self.unsaved, event);
        if let Some((_, tool_id, failed)) = finished {
            finish_child(turn, &mut self.children, &tool_id, failed);
        }
    }
}
