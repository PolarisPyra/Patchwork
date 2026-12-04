//! The update notification, the restart into an installed update, and the
//! desktop notice of a newer agent CLI.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonVariants as _;
use patchwork_design_theme::logos::agent_label;
use std::sync::Arc;
use std::time::Duration;

use gpui::component::notification::Notification;
use gpui::component::WindowExt as _;
use gpui::{App, PromptLevel, Window, prelude::*, px};
use patchwork_design_theme::fs_md;
use patchwork_services::core::Core;
use patchwork_services::core::updates::{RELEASES_URL, RestartResult, UpdateState};
use patchwork_services::lifecycle::restart::restart_path;

use patchwork_design_theme::icons::IconName;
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
    pub fn on_update_change(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.settings_dialog(cx) {
            dialog.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Asks for the update notification to be brought in line with where updating stands, once
    /// this frame is drawn, when it no longer matches.
    pub(crate) fn queue_update_notice(&self, window: &mut Window, cx: &mut Context<Self>) {
        let notice = update_notice(
            self.core.update_status().state,
            self.update_dismissed.as_deref(),
        );
        if notice != self.shown_update {
            cx.defer_in(window, Self::sync_update);
        }
    }

    /// Shows a notification once a new version is installed (restart to use it) or, for a copy
    /// that cannot install updates itself, out (download it). Each version's notification shows
    /// until it is closed.
    fn sync_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let notice = update_notice(
            self.core.update_status().state,
            self.update_dismissed.as_deref(),
        );
        if notice == self.shown_update {
            return;
        }
        self.shown_update.clone_from(&notice);
        let Some(notice) = notice else {
            window.remove_notification::<UpdateToast>(cx);
            return;
        };
        let workspace = cx.entity().downgrade();
        let acting = workspace.clone();
        let closed = notice.clone();
        let ready = notice.ready;
        let note = Notification::new()
            .id::<UpdateToast>()
            .icon(IconName::ArrowCircleUp)
            .message(notice.title())
            .autohide(false)
            // gpui-kit pins the icon 18px down, the middle of a toast with its small button. The
            // larger Restart adds 8px, so the toast's padding gives them back to keep the icon on
            // the line of the words.
            .py_2p5()
            .action(move |_, _, _| {
                let acting = acting.clone();
                // gpui-kit makes a notification's action small; this one is the point of the
                // notice, so it is drawn larger, over the kit's sizing.
                patchwork_design_theme::button("update-action")
                    .primary()
                    .h_8()
                    .px_4()
                    .text_size(px(fs_md()))
                    .label(UpdateNotice::action(ready))
                    .on_click(move |_, window, cx| {
                        if ready {
                            let core = acting.upgrade().map(|w| Arc::clone(&w.read(cx).core));
                            if let Some(core) = core {
                                restart_to_update(&core, window, cx);
                            }
                        } else {
                            cx.open_url(RELEASES_URL);
                        }
                    })
            })
            // A newer notice may have replaced this one; closing the old one keeps it.
            .on_close(move |_, cx| {
                let _ = workspace.update(cx, |this, _| {
                    if this.shown_update.as_ref() != Some(&closed) {
                        return;
                    }
                    if let Err(e) = this.core.dismiss_update(&closed.version) {
                        log::warn!(error:% = e; "could not save the closed update notice: {{error}}");
                    }
                    this.update_dismissed = Some(closed.version.clone());
                });
            });
        window.push_notification(note, cx);
    }
}

/// The id the update notification goes by, so a newer version replaces it.
struct UpdateToast;

/// What the update notification tells: a version, and whether it is installed or only out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateNotice {
    version: String,
    ready: bool,
}

impl UpdateNotice {
    /// The notification's line.
    fn title(&self) -> String {
        let state = if self.ready { "is ready" } else { "is out" };
        format!("Patchwork {} {state}", self.version)
    }

    /// The notification's button: restart into an installed update, or download one.
    fn action(ready: bool) -> &'static str {
        if ready { "Restart" } else { "Download" }
    }
}

/// The notice `state` calls for, unless its version's notice was closed before.
fn update_notice(state: UpdateState, dismissed: Option<&str>) -> Option<UpdateNotice> {
    let (version, ready) = match state {
        UpdateState::Ready { version } => (version, true),
        UpdateState::Available { version } => (version, false),
        UpdateState::Idle
        | UpdateState::Checking
        | UpdateState::UpToDate
        | UpdateState::Downloading { .. }
        | UpdateState::Failed { .. } => return None,
    };
    (dismissed != Some(version.as_str())).then_some(UpdateNotice { version, ready })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_update_asks_for_a_restart() {
        let notice = update_notice(
            UpdateState::Ready {
                version: "26.11.170".into(),
            },
            None,
        )
        .expect("an installed update is announced");
        assert_eq!(notice.title(), "Patchwork 26.11.170 is ready");
        assert_eq!(UpdateNotice::action(notice.ready), "Restart");
    }

    #[test]
    fn an_update_out_elsewhere_offers_the_download() {
        let notice = update_notice(
            UpdateState::Available {
                version: "26.11.170".into(),
            },
            None,
        )
        .expect("a released update is announced");
        assert_eq!(notice.title(), "Patchwork 26.11.170 is out");
        assert_eq!(UpdateNotice::action(notice.ready), "Download");
    }

    #[test]
    fn a_closed_version_is_not_announced_again() {
        let state = UpdateState::Ready {
            version: "26.11.170".into(),
        };
        assert_eq!(update_notice(state, Some("26.11.170")), None);
    }

    #[test]
    fn a_newer_version_is_announced_after_an_older_one_was_closed() {
        let state = UpdateState::Ready {
            version: "26.11.171".into(),
        };
        assert!(update_notice(state, Some("26.11.170")).is_some());
    }

    #[test]
    fn nothing_is_announced_while_up_to_date() {
        assert_eq!(update_notice(UpdateState::UpToDate, None), None);
    }
}
