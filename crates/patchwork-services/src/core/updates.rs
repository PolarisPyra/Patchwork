//! Wires [`crate::lifecycle::updates`] and [`crate::lifecycle::restart`] into [`Core`].

use std::sync::Arc;
use std::time::{Duration, Instant};

pub use crate::lifecycle::updates::{
    ChannelNotes, RELEASES_URL, ReleaseNotes, RestartResult, UpdateChannel, UpdateSettings,
    UpdateState, UpdateStatus, Updates, notes, release_helper, restart_path,
};

use crate::core::events::WindowCommand;
use crate::core::settings::ResumeAtLaunch;
use crate::core::{Core, Error};

/// The saved version whose update card the user closed.
const DISMISSED_KEY: &str = "update-dismissed";

/// How long a paired device's update waits for a check or download someone else started.
const INSTALL_WAIT: Duration = Duration::from_secs(30 * 60);

/// How long the restart waits so the device that asked hears the answer first.
const ANSWER_SENT: Duration = Duration::from_secs(2);

impl Core {
    /// Manual download page for the selected channel.
    pub fn update_download_url(&self) -> &'static str {
        match self.update_channel() {
            UpdateChannel::Stable => RELEASES_URL,
            UpdateChannel::Preview => {
                "https://github.com/PolarisPyra/Patchwork/releases/tag/preview"
            }
            UpdateChannel::Nightly => {
                "https://github.com/PolarisPyra/Patchwork/releases/tag/nightly"
            }
        }
    }

    /// The channel the updater follows.
    pub fn update_channel(&self) -> UpdateChannel {
        self.updates.channel()
    }

    /// Persist the channel and look for its newest release, without downloading it.
    ///
    /// # Errors
    /// Returns an error if an update is in progress or the choice cannot be saved.
    pub fn select_update_channel(&self, channel: UpdateChannel) -> Result<(), String> {
        self.updates.select_channel(channel)?;
        self.updates.spawn_lookup();
        Ok(())
    }

    /// Where updating stands.
    pub fn update_status(&self) -> UpdateStatus {
        self.updates.status()
    }

    /// Looks for an update on a thread of its own and shows it as available, without downloading
    /// it. Only a button the user presses downloads, through [`Core::download_update`].
    pub fn check_for_updates(self: &Arc<Self>) {
        self.updates.spawn_lookup();
    }

    /// Checks for an update because the user clicked Download or Check for updates, and downloads
    /// and installs what it finds, on a thread of its own; once it is installed, [`Core::take_update_restart`] tells the window to restart into it.
    pub fn download_update(self: &Arc<Self>) {
        self.updates.spawn_download();
    }

    /// Whether the update the user clicked Download for is installed and the app should restart
    /// into it now. True once per click.
    pub fn take_update_restart(&self) -> bool {
        self.updates.take_restart()
    }

    /// Whether the app may restart into the installed update. Replies that are running are cut
    /// off by the restart and resumed after it, so it only holds back, unless `force` is on, when
    /// Settings says a launch never resumes them.
    pub fn restart_to_update(&self, force: bool) -> RestartResult {
        let resumes = self.store.settings().resume_at_launch != ResumeAtLaunch::Never;
        self.updates
            .restart_readiness(self.running_turns(), force, resumes)
    }

    /// Downloads and installs the newest release, then restarts into it, on a thread of its own,
    /// because a paired device asked. `update_status` shows its progress and its errors.
    ///
    /// # Errors
    ///
    /// Returns an error when this copy cannot install updates itself, when an installed update
    /// is held back by replies that are running, or when the thread cannot start.
    pub fn install_update_and_restart(self: &Arc<Self>) -> Result<(), Error> {
        if !self.updates.status().can_install {
            return Err(
                "This copy of Patchwork can't update itself. Update it on your computer".into(),
            );
        }
        if self.updates.is_ready()
            && matches!(self.restart_to_update(false), RestartResult::Busy { .. })
        {
            return Err(
                "Replies are still running on your computer. Try again once they finish".into(),
            );
        }
        let core = Arc::clone(self);
        std::thread::Builder::new()
            .name("update-install".into())
            .spawn(move || {
                if !core.updates.is_ready() {
                    core.updates.check(true);
                    let until = Instant::now() + INSTALL_WAIT;
                    while matches!(
                        core.updates.status().state,
                        UpdateState::Checking | UpdateState::Downloading { .. }
                    ) && Instant::now() < until
                    {
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
                if matches!(core.restart_to_update(false), RestartResult::Restart) {
                    std::thread::sleep(ANSWER_SENT);
                    core.command(WindowCommand::RestartToUpdate);
                }
            })
            .map_err(|e| format!("Patchwork could not start the update: {e}"))?;
        Ok(())
    }

    /// Starts the background checks, for the life of the app. A dev build runs its checkout's
    /// version, which is behind the latest release until it is pulled, so it never checks on its
    /// own; Settings can still check.
    pub fn start_update_checks(self: &Arc<Self>) {
        let core = Arc::clone(self);
        self.updates
            .start_background_checks(move || core.store.settings().updates.check_every_minutes);
    }

    /// The version whose update card the user closed, so each version's card shows once.
    pub fn dismissed_update(&self) -> Option<String> {
        self.store.state(DISMISSED_KEY)
    }

    /// Remembers that the user closed the update card of `version`.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be saved.
    pub fn dismiss_update(&self, version: &str) -> Result<(), Error> {
        self.store.set_state(DISMISSED_KEY, version)
    }
}
