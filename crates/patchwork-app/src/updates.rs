//! The restart into an installed update, and the desktop notice of a newer agent CLI.

use patchwork_ui::logos::agent_label;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, PromptLevel, Window, prelude::*};
use patchwork_services::core::Core;
use patchwork_services::core::updates::RestartResult;
use patchwork_services::lifecycle::restart::restart_path;

use crate::window::Workspace;

/// The tag before a CLI update notice's agent, which a click on it recognizes.
pub(crate) const CLI_UPDATE_TAG: &str = "cli-update";
/// How long after launch agent CLIs are first checked, so the check never slows startup.
const CLI_FIRST_CHECK: Duration = Duration::from_secs(60);
/// How often agent CLIs are checked for newer releases.
const CLI_CHECK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Restarts into the installed update. Replies that are running resume after it; when Settings
/// says a launch never resumes them, the user confirms the restart first.
pub(crate) fn restart_to_update(core: &Arc<Core>, window: &mut Window, cx: &mut App) {
    match core.restart_to_update(false) {
        RestartResult::NothingReady => {}
        RestartResult::Restart => restart(cx),
        RestartResult::Busy { running } => {
            let tasks = if running == 1 {
                "1 task is".to_string()
            } else {
                format!("{running} tasks are")
            };
            let answer = window.prompt(
                // Not red: a restart deletes nothing; the detail says what it interrupts.
                PromptLevel::Info,
                "Restart to update",
                Some(&format!(
                    "{tasks} still running. Restarting interrupts them, and Settings is set not to resume them."
                )),
                &["Restart", "Cancel"],
                cx,
            );
            let core = Arc::clone(core);
            cx.spawn(async move |cx| {
                if answer.await == Ok(0) && core.restart_to_update(true) == RestartResult::Restart {
                    cx.update(restart);
                }
            })
            .detach();
        }
    }
}

/// Quits and starts the copy the update installed.
pub(crate) fn restart(cx: &mut App) {
    if let Some(path) = restart_path() {
        cx.set_restart_path(path);
    }
    cx.restart();
}

impl Workspace {
    /// Checks the connected agent CLIs a minute after launch and then hourly, and shows a desktop
    /// notice for each newer release not announced before. Stops with the window.
    pub(crate) fn watch_cli_updates(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let mut wait = CLI_FIRST_CHECK;
            loop {
                cx.background_executor().timer(wait).await;
                wait = CLI_CHECK_EVERY;
                let checking = Arc::clone(&core);
                let found = cx
                    .background_executor()
                    .spawn(async move { checking.unannounced_cli_updates() })
                    .await;
                let shown = this.update(cx, |_, cx| {
                    for (kind, update) in found {
                        let label = agent_label(kind);
                        cx.show_system_notification(gpui::SystemNotification {
                            tag: format!("{CLI_UPDATE_TAG}|{kind:?}").into(),
                            title: format!("{label} {} is available", update.latest).into(),
                            body: format!(
                                "You have {}. Update it in Settings → Providers.",
                                update.installed
                            )
                            .into(),
                            actions: Vec::new(),
                        });
                    }
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Redraws what shows where updating stands: the card here, and Settings while it is open.
    /// Once the update the user asked for is installed, restarts into it.
    pub fn on_update_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.core.take_update_restart() {
            restart_to_update(&self.core, window, cx);
        }
        if let Some(dialog) = self.settings_dialog(cx) {
            dialog.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }
}
