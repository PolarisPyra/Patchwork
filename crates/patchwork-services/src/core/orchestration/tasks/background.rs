//! The tasks an agent started and left running: what each one is, whether it holds the turn's stdin
//! open, and which of them are listed under the message they started in.
//!
//! Claude reports each task in the stream, and the CLI reports its end by itself, so a task it
//! reports holds stdin open until it ends. Claude also sends the full set of tasks still running
//! whenever it changes, which ends a task whose own end never reached us. Codex reports a command
//! or subagent only through the call that started it. One still open when its turn completes is
//! listed, but Codex never reports it ending, so it holds nothing and the turn ends with it.

use std::collections::{HashMap, HashSet};

use crate::core::provider::TaskEvent;
use crate::core::provider::claude::SHELL_TASK;
use crate::core::events::ChatEvent;
use crate::core::chats::{BackgroundTask, TaskStatus};

pub(in crate::core::orchestration) enum CallReturn {
    Pass,
    Hold(Option<ChatEvent>),
    FinishNow(ChatEvent),
}

#[derive(Debug)]
struct Entry {
    task: BackgroundTask,
    order: u64,
    top_level: bool,
    reported: bool,
    ended: bool,
    shown: Option<String>,
    call: Option<(String, bool)>,
    call_message: Option<String>,
}

#[derive(Debug, Default)]
pub(in crate::core::orchestration) struct Background {
    tasks: HashMap<String, Entry>,
    by_task: HashMap<String, String>,
    expected: HashSet<String>,
    deferred_calls: HashMap<String, (String, bool)>,
    next_order: u64,
}

impl Background {
    /// Applies one change the agent reports for a task, and returns what to publish.
    pub(in crate::core::orchestration) fn apply(
        &mut self,
        event: TaskEvent,
        message_id: &str,
    ) -> Vec<ChatEvent> {
        match event {
            TaskEvent::Started {
                task,
                task_id,
                top_level,
                backgrounded,
            } => self.started(task, task_id, top_level, backgrounded, message_id),
            TaskEvent::Updated {
                task_id,
                status,
                description,
                backgrounded,
            } => self.updated(&task_id, status, description, backgrounded, message_id),
            TaskEvent::Progress { task_id, summary } => self.progress(&task_id, summary),
            TaskEvent::Ended {
                task_id,
                status,
                summary,
                output,
            } => self.ended(&task_id, status, summary, output),
            TaskEvent::Level { live } => self.level(&live),
            TaskEvent::Expected { tool_id } | TaskEvent::AsyncReturned { tool_id } => {
                self.expected.insert(tool_id);
                Vec::new()
            }
        }
    }

    /// Whether `tool_id` belongs to a background task that is still active or awaiting a deferred
    /// return.
    pub(in crate::core::orchestration) fn has_live_tool(&self, tool_id: &str) -> bool {
        self.tasks.get(tool_id).is_some_and(|e| !e.ended)
            || self.expected.contains(tool_id)
            || self.deferred_calls.contains_key(tool_id)
    }

    /// Records a Codex command or subagent that the agent reports no end for. It is listed by
    /// `list_unreported` if its turn completes with it still open.
    pub(in crate::core::orchestration) fn start_unreported(&mut self, task: BackgroundTask) {
        self.insert(task, true, false);
    }

    /// Lists the open tasks the agent reports no end for, in the order they started. Codex's
    /// commands still running when its turn completes are listed this way.
    pub(in crate::core::orchestration) fn list_unreported(
        &mut self,
        message_id: &str,
    ) -> Vec<ChatEvent> {
        let mut open: Vec<(u64, String)> = self
            .tasks
            .iter()
            .filter(|(_, e)| !e.reported && !e.ended)
            .map(|(id, e)| (e.order, id.clone()))
            .collect();
        open.sort_unstable();
        open.iter()
            .filter_map(|(_, tool_id)| self.list(tool_id, message_id))
            .collect()
    }

    /// Ends an unreported task whose call finished, with the call's outcome.
    pub(in crate::core::orchestration) fn finish_unreported(
        &mut self,
        tool_id: &str,
        failed: bool,
    ) -> Vec<ChatEvent> {
        let Some(entry) = self.tasks.get_mut(tool_id) else {
            return Vec::new();
        };
        if entry.reported || entry.ended {
            return Vec::new();
        }
        entry.ended = true;
        entry.task.status = if failed {
            TaskStatus::Failed
        } else {
            TaskStatus::Done
        };
        entry
            .shown
            .clone()
            .map(|message_id| ChatEvent::BackgroundTaskEnded {
                message_id,
                task: entry.task.clone(),
            })
            .into_iter()
            .collect()
    }

    pub(in crate::core::orchestration) fn call_returned(
        &mut self,
        tool_id: &str,
        message_id: &str,
        is_error: bool,
    ) -> CallReturn {
        let was_expected = self.expected.remove(tool_id);
        if is_error {
            self.deferred_calls.remove(tool_id);
            return CallReturn::Pass;
        }
        if let Some(entry) = self.tasks.get_mut(tool_id) {
            if entry.ended {
                if !entry.reported || entry.task.kind == SHELL_TASK {
                    return CallReturn::Pass;
                }
                if entry.call_message.is_some() {
                    return CallReturn::Hold(None);
                }
                if was_expected {
                    let failed = entry.task.status != TaskStatus::Done;
                    let summary = entry.task.summary.clone();
                    entry.call_message = Some(message_id.into());
                    return CallReturn::FinishNow(finished_call(
                        message_id.into(),
                        tool_id.into(),
                        failed,
                        summary,
                    ));
                }
                return CallReturn::Pass;
            }
            if !entry.reported || entry.task.kind == SHELL_TASK {
                return CallReturn::Pass;
            }
            entry.call = Some((message_id.into(), is_error));
            let listed = self.list(tool_id, message_id);
            return CallReturn::Hold(listed);
        }
        if was_expected {
            self.deferred_calls
                .insert(tool_id.into(), (message_id.into(), is_error));
            return CallReturn::Hold(None);
        }
        CallReturn::Pass
    }

    pub(in crate::core::orchestration) fn keeps_stdin_open(&self) -> bool {
        self.tasks.values().any(|e| e.reported && !e.ended) || !self.deferred_calls.is_empty()
    }

    /// Whether a task listed under the background is still running.
    pub(in crate::core::orchestration) fn any_listed_live(&self) -> bool {
        self.tasks.values().any(|e| e.shown.is_some() && !e.ended)
    }

    pub(in crate::core::orchestration) fn stop_all(&mut self) -> Vec<ChatEvent> {
        let mut open: Vec<(u64, String)> = self
            .tasks
            .iter()
            .filter(|(_, e)| !e.ended)
            .map(|(id, e)| (e.order, id.clone()))
            .collect();
        open.sort_unstable();
        let mut events: Vec<ChatEvent> = open
            .iter()
            .flat_map(|(_, tool_id)| self.finish(tool_id, TaskStatus::Stopped))
            .collect();
        self.expected.clear();
        for (tool_id, (message_id, _)) in self.deferred_calls.drain() {
            events.push(finished_call(message_id, tool_id, true, None));
        }
        events
    }

    /// Ends every task the agent's level leaves out. The agent sends the full set of live tasks
    /// whenever it changes, so a task it no longer names has ended, whether or not its own end
    /// was reported; without this, a lost end leaves the task listed as running for good. A task
    /// the level names before the agent has reported it starting is left for that report, which
    /// is what lists it.
    fn level(&mut self, live: &[String]) -> Vec<ChatEvent> {
        let gone: Vec<String> = self
            .tasks
            .iter()
            .filter(|(_, e)| !e.ended)
            .filter(|(_, e)| e.task.task_id.as_ref().is_some_and(|id| !live.contains(id)))
            .map(|(tool_id, _)| tool_id.clone())
            .collect();
        gone.iter()
            .flat_map(|tool_id| self.finish(tool_id, TaskStatus::Stopped))
            .collect()
    }

    /// Ends one open task as `status`, giving up the call it held. Returns what to publish: the
    /// end of its listing, then its held call shown finished.
    fn finish(&mut self, tool_id: &str, status: TaskStatus) -> Vec<ChatEvent> {
        let Some(entry) = self.tasks.get_mut(tool_id) else {
            return Vec::new();
        };
        if entry.ended {
            return Vec::new();
        }
        entry.ended = true;
        entry.task.status = status;
        let call = entry.call.take();
        let mut events = Vec::new();
        if let Some(message_id) = entry.shown.clone() {
            events.push(ChatEvent::BackgroundTaskEnded {
                message_id,
                task: entry.task.clone(),
            });
        }
        if let Some((message_id, call_failed)) = call {
            let failed = status != TaskStatus::Done || call_failed;
            entry.call_message = Some(message_id.clone());
            events.push(finished_call(
                message_id,
                tool_id.into(),
                failed,
                entry.task.summary.clone(),
            ));
        }
        events
    }

    fn started(
        &mut self,
        task: BackgroundTask,
        task_id: String,
        top_level: bool,
        backgrounded: bool,
        message_id: &str,
    ) -> Vec<ChatEvent> {
        let tool_id = task.tool_id.clone();
        let was_expected = self.expected.remove(&tool_id);
        let deferred = self.deferred_calls.remove(&tool_id);
        self.by_task.insert(task_id, tool_id.clone());
        let already_live = self
            .tasks
            .get(&tool_id)
            .is_some_and(|e| e.reported && !e.ended);
        if !already_live {
            self.insert(task, top_level, true);
        }
        let mut hold_list_message: Option<String> = None;
        if let Some(call) = deferred
            && let Some(entry) = self.tasks.get_mut(&tool_id)
            && entry.task.kind != SHELL_TASK
        {
            hold_list_message = Some(call.0.clone());
            entry.call = Some(call);
        }
        if backgrounded || was_expected || hold_list_message.is_some() {
            let list_msg = hold_list_message.as_deref().unwrap_or(message_id);
            self.list(&tool_id, list_msg).into_iter().collect()
        } else {
            Vec::new()
        }
    }

    fn updated(
        &mut self,
        task_id: &str,
        status: Option<TaskStatus>,
        description: Option<String>,
        backgrounded: bool,
        message_id: &str,
    ) -> Vec<ChatEvent> {
        let Some(tool_id) = self.tool_of(task_id) else {
            return Vec::new();
        };
        let Some(entry) = self.tasks.get_mut(&tool_id) else {
            return Vec::new();
        };
        if entry.ended {
            return Vec::new();
        }
        if let Some(status) = status {
            entry.task.status = status;
        }
        if let Some(description) = description {
            entry.task.description = description;
        }
        let listed = if backgrounded {
            self.list(&tool_id, message_id)
        } else {
            None
        };
        listed
            .or_else(|| self.refresh(&tool_id))
            .into_iter()
            .collect()
    }

    fn progress(&mut self, task_id: &str, summary: String) -> Vec<ChatEvent> {
        let Some(tool_id) = self.tool_of(task_id) else {
            return Vec::new();
        };
        let Some(entry) = self.tasks.get_mut(&tool_id) else {
            return Vec::new();
        };
        if entry.ended {
            return Vec::new();
        }
        entry.task.summary = Some(summary);
        self.refresh(&tool_id).into_iter().collect()
    }

    /// The first report of an end ends the task, and frees the call it held. Each later report
    /// (the status, or the notification with the output, whichever comes second) only fills in
    /// what it has, and republishes the task.
    fn ended(
        &mut self,
        task_id: &str,
        status: TaskStatus,
        summary: Option<String>,
        output: Option<String>,
    ) -> Vec<ChatEvent> {
        let Some(tool_id) = self.tool_of(task_id) else {
            return Vec::new();
        };
        let Some(entry) = self.tasks.get_mut(&tool_id) else {
            return Vec::new();
        };
        let first = !entry.ended;
        entry.ended = true;
        entry.task.status = status;
        let had_summary = entry.task.summary.is_some();
        if summary.is_some() {
            entry.task.summary = summary;
        }
        if output.is_some() {
            entry.task.output = output;
        }
        let call = entry.call.take();
        let summary_update = (!first && !had_summary)
            .then(|| entry.call_message.clone().zip(entry.task.summary.clone()))
            .flatten();
        let shown = entry.shown.clone();
        let task = entry.task.clone();

        let mut events = Vec::new();
        if let Some(message_id) = shown {
            events.push(if first {
                ChatEvent::BackgroundTaskEnded {
                    message_id,
                    task: task.clone(),
                }
            } else {
                ChatEvent::BackgroundTaskUpdated {
                    message_id,
                    task: task.clone(),
                }
            });
        }
        if let Some((message_id, call_failed)) = call {
            let failed = status != TaskStatus::Done || call_failed;
            entry.call_message = Some(message_id.clone());
            events.push(finished_call(
                message_id,
                tool_id,
                failed,
                task.summary.clone(),
            ));
        } else if let Some((message_id, text)) = summary_update {
            events.push(finished_call(
                message_id,
                tool_id,
                task.status != TaskStatus::Done,
                Some(text),
            ));
        }
        events
    }

    fn insert(&mut self, task: BackgroundTask, top_level: bool, reported: bool) {
        self.next_order += 1;
        let entry = Entry {
            task,
            order: self.next_order,
            top_level,
            reported,
            ended: false,
            shown: None,
            call: None,
            call_message: None,
        };
        self.tasks.insert(entry.task.tool_id.clone(), entry);
    }

    fn tool_of(&self, task_id: &str) -> Option<String> {
        self.by_task.get(task_id).cloned()
    }

    /// Lists an open task that is top-level under `message_id`. The listing is shown once.
    fn list(&mut self, tool_id: &str, message_id: &str) -> Option<ChatEvent> {
        let entry = self.tasks.get_mut(tool_id)?;
        if !entry.top_level || entry.ended || entry.shown.is_some() {
            return None;
        }
        entry.shown = Some(message_id.into());
        Some(ChatEvent::BackgroundTaskStarted {
            message_id: message_id.into(),
            task: entry.task.clone(),
        })
    }

    /// The latest record of a listed task, for the message it is shown in.
    fn refresh(&self, tool_id: &str) -> Option<ChatEvent> {
        let entry = self.tasks.get(tool_id)?;
        let message_id = entry.shown.clone()?;
        Some(ChatEvent::BackgroundTaskUpdated {
            message_id,
            task: entry.task.clone(),
        })
    }
}

fn finished_call(
    message_id: String,
    tool_id: String,
    is_error: bool,
    output: Option<String>,
) -> ChatEvent {
    ChatEvent::ToolFinished {
        message_id,
        tool_id,
        is_error,
        output,
    }
}

impl crate::core::orchestration::Runner {
    /// Asks the agent running chat `chat_id` to stop its background task `task_id`. The agent
    /// reports the task ended, which takes it off the list. False when no Claude turn is running
    /// to take the request, the only agent that can stop one task on its own.
    pub(in crate::core::orchestration) fn stop_task(&self, chat_id: &str, task_id: &str) -> bool {
        self.with_turn(chat_id, |turn| {
            turn.agent == crate::core::provider::AgentKind::Claude
                && crate::core::orchestration::turn::process::write_line(
                    &turn.stdin,
                    &crate::core::provider::claude::stop_task(task_id),
                )
        })
        .unwrap_or(false)
    }
}
