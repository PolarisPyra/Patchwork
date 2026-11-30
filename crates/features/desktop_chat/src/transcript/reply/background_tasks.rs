//! Tasks the agent started that are still running after its reply ended: what they are called,
//! and stopping, dismissing and running them again.
//!
//! The composer's footer lists them in its tasks chip. Tasks that Patchwork closing ended stay
//! listed until the user runs them again, dismisses them or sends the next message.

// Rust guideline compliant 2026-11-28

use crate::prelude::*;
use gpui::Context;
use patchwork_client::local::core::chats::BackgroundTask;

/// What each kind of task the agents report is called here. Any other kind is shown as it comes.
pub(crate) fn kind_label(kind: &str) -> &str {
    match kind {
        "command" | "local_bash" => "Command",
        "agent" | "local_agent" => "Agent",
        "local_workflow" => "Workflow",
        "mcp_task" => "MCP",
        "local_memory_import" => "Memory",
        other => other,
    }
}

/// Elapsed time as m:ss, or h:mm:ss from an hour on.
pub(crate) fn elapsed(ms: u64) -> String {
    let total = ms / 1000;
    let (hours, minutes, seconds) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The window's background tasks methods, for any [`ChatWindow`].
pub trait BackgroundTasksExt: ChatWindow {
    /// Drops task `tool_id` from the tasks that Patchwork closing ended.
    fn dismiss_cut_off(&mut self, tool_id: String, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        self.change(
            "dismiss a stopped background task",
            move |core| core.dismiss_cut_off_task(&chat, &tool_id),
            cx,
        );
    }

    /// Asks the agent to stop its background task `task_id`. The agent reports the task ended,
    /// which takes its row away.
    fn stop_background_task(&mut self, task_id: String, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        self.change(
            "stop a background task",
            move |core| core.stop_background_task(&chat, &task_id),
            cx,
        );
    }

    /// Asks the agent to start `task` again, which Patchwork closing ended.
    fn run_cut_off_again(&mut self, task: &BackgroundTask, cx: &mut Context<Self>) {
        let kind = kind_label(&task.kind).to_lowercase();
        self.send(
            format!(
                "Start this background {kind} again; it stopped when Patchwork closed: {}",
                task.description
            ),
            Vec::new(),
            None,
            None,
            cx,
        );
        self.dismiss_cut_off(task.tool_id.clone(), cx);
    }

    /// Asks the agent to start the task with tool call id `tool_id` again, which Patchwork
    /// closing ended.
    fn run_cut_off_again_by_id(&mut self, tool_id: &str, cx: &mut Context<Self>) {
        if let Some(task) = self
            .cut_off_tasks()
            .into_iter()
            .find(|t| t.tool_id == tool_id)
        {
            self.run_cut_off_again(&task, cx);
        }
    }

    /// Dismisses every task that Patchwork closing ended.
    fn dismiss_all_cut_off(&mut self, cx: &mut Context<Self>) {
        for task in self.cut_off_tasks() {
            self.dismiss_cut_off(task.tool_id, cx);
        }
    }

    /// The open chat's tasks that Patchwork closing ended.
    fn cut_off_tasks(&self) -> Vec<BackgroundTask> {
        self.chat
            .as_ref()
            .map(|chat| {
                chat.messages
                    .iter()
                    .flat_map(|m| &m.background)
                    .filter(|task| task.cut_off)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl<W: ChatWindow> BackgroundTasksExt for W {}

#[cfg(test)]
mod tests {
    use super::{elapsed, kind_label};

    #[test]
    fn elapsed_time_shows_hours_only_from_an_hour_on() {
        assert_eq!(elapsed(65_000), "1:05");
        assert_eq!(elapsed(3_725_000), "1:02:05");
    }

    #[test]
    fn known_kinds_get_a_name_and_others_show_as_they_come() {
        assert_eq!(kind_label("local_bash"), "Command");
        assert_eq!(kind_label("custom"), "custom");
    }
}
