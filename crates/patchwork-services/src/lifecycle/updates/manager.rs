//! The `Updates` state machine and background update polling.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::platform::Locked;

use super::UpdateChannel;
use super::install;
use super::release;
use super::status::{ChannelNotes, ReleaseNotes, UpdateState, UpdateStatus};
use crate::lifecycle::restart::{self, RestartResult};

const FIRST_CHECK: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_secs(60);

type Listener = Box<dyn Fn() + Send + Sync>;

/// Whether a check runs now, and who is looking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Check {
    #[default]
    Idle,
    /// On the timer. It changes what is shown only when it finds something, so going offline does
    /// not hide an update already found.
    Background,
    /// The user asked, so it shows its progress and its errors.
    Watched,
}

#[derive(Default)]
struct Inner {
    channel: Option<UpdateChannel>,
    shown: UpdateState,
    check: Check,
    /// Counts the checks started, which tells a check from the one after it.
    run: u64,
    last_check: Option<Instant>,
    /// The notes of the newer release the last check found.
    notes: Option<ReleaseNotes>,
    /// The latest release notes fetched from the active channel's manifest.
    channel_notes: Option<ChannelNotes>,
    /// The latest release's tag as the last probe read it.
    probed: Option<String>,
    /// The user asked for the update, so the app restarts into it once it is installed.
    restart_when_ready: bool,
}

/// Where updating stands, and what to tell when it changes.
#[derive(Default)]
pub struct Updates {
    inner: Mutex<Inner>,
    listener: Mutex<Option<Listener>>,
}

impl fmt::Debug for Updates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Updates").finish_non_exhaustive()
    }
}

/// Ends a check that stopped without an outcome, as a panic would leave it. It holds the
/// check's number, so one that ended properly never ends the check started after it.
struct Running<'a>(&'a Updates, u64);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut inner = self.0.lock();
        if inner.check == Check::Idle || inner.run != self.1 {
            return;
        }
        inner.check = Check::Idle;
        if matches!(
            inner.shown,
            UpdateState::Checking | UpdateState::Downloading { .. }
        ) {
            inner.shown = UpdateState::Failed {
                message: "The update check stopped.".into(),
            };
        }
        drop(inner);
        self.0.changed();
    }
}

impl Updates {
    /// The channel this copy follows: the one saved in Settings, else the one a standalone install
    /// was set up for, else the one the running version was built for.
    pub(crate) fn channel(&self) -> UpdateChannel {
        *self.lock().channel.get_or_insert_with(|| {
            std::fs::read_to_string(crate::platform::dirs().config.join("update-channel"))
                .ok()
                .and_then(|name| UpdateChannel::from_name(&name))
                .or_else(install::channel)
                .unwrap_or_else(|| release::channel_of(crate::platform::VERSION))
        })
    }

    pub(crate) fn select_channel(&self, channel: UpdateChannel) -> Result<(), String> {
        let mut inner = self.lock();
        if inner.check != Check::Idle || matches!(inner.shown, UpdateState::Ready { .. }) {
            return Err("Finish the current update before switching channels.".into());
        }
        let path = crate::platform::dirs().config.join("update-channel");
        std::fs::write(path, channel.as_str()).map_err(|e| e.to_string())?;
        inner.channel = Some(channel);
        inner.shown = UpdateState::Idle;
        inner.notes = None;
        inner.channel_notes = None;
        inner.last_check = None;
        inner.probed = None;
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.locked()
    }

    /// Calls `listener` whenever the status changes, from the thread that changed it.
    pub fn set_listener(&self, listener: Listener) {
        *self.listener.locked() = Some(listener);
    }

    fn changed(&self) {
        let listener = self.listener.locked();
        if let Some(listener) = listener.as_ref() {
            listener();
        }
    }

    /// Where updating stands.
    #[must_use]
    pub fn status(&self) -> UpdateStatus {
        let inner = self.lock();
        UpdateStatus {
            can_install: install::can_install(),
            state: inner.shown.clone(),
            notes: inner.notes.clone(),
            channel_notes: inner.channel_notes.clone(),
        }
    }

    /// Whether an update has been installed and is ready to run after a restart.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        matches!(self.lock().shown, UpdateState::Ready { .. })
    }

    /// Evaluates whether the app may restart into the installed update.
    #[must_use]
    pub fn restart_readiness(
        &self,
        running_turns: usize,
        force: bool,
        resumes_at_launch: bool,
    ) -> RestartResult {
        restart::evaluate(self.is_ready(), running_turns, force, resumes_at_launch)
    }

    /// Whether a background check can run now: idle and not already waiting for a restart into an
    /// installed update.
    fn can_background_check(&self) -> bool {
        let inner = self.lock();
        inner.check == Check::Idle && !matches!(inner.shown, UpdateState::Ready { .. })
    }

    /// Whether the latest Stable release's tag moved since the last probe, which means one was
    /// just published. Preview and Nightly do not publish to `latest.txt`.
    fn published(&self) -> bool {
        if self.channel() != UpdateChannel::Stable {
            return false;
        }
        let Some(tag) = release::latest_tag() else {
            return false;
        };
        let mut inner = self.lock();
        if inner.channel != Some(UpdateChannel::Stable)
            || inner.check != Check::Idle
            || matches!(inner.shown, UpdateState::Ready { .. })
        {
            return false;
        }
        let moved = inner.probed.as_ref().is_some_and(|probed| *probed != tag);
        inner.probed = Some(tag);
        moved
    }

    fn due(&self, every: Duration) -> bool {
        self.lock()
            .last_check
            .is_none_or(|last| last.elapsed() >= every)
    }

    /// Takes the check, and returns whether the caller runs it: not while another runs, which a
    /// request from the user then watches, and not once an update is installed, since checking
    /// again would download it again.
    fn begin(&self, manual: bool) -> bool {
        let mut inner = self.lock();
        let started = match inner.check {
            Check::Background | Check::Watched => {
                if manual {
                    inner.check = Check::Watched;
                    if let Some(shown) = watched_start(&inner.shown) {
                        inner.shown = shown;
                    }
                }
                false
            }
            Check::Idle => {
                inner.last_check = Some(Instant::now());
                let waiting = matches!(inner.shown, UpdateState::Ready { .. });
                if !waiting {
                    inner.run += 1;
                    inner.check = if manual {
                        if let Some(shown) = watched_start(&inner.shown) {
                            inner.shown = shown;
                        }
                        Check::Watched
                    } else {
                        Check::Background
                    };
                }
                !waiting
            }
        };
        drop(inner);
        if manual {
            self.changed();
        }
        started
    }

    /// Ends the running check. `outcome` is told whether the user watches it and what is shown,
    /// and returns what to show instead, if anything; a request that arrives now starts a new
    /// check rather than watching this one.
    fn finish(&self, outcome: impl FnOnce(bool, &UpdateState) -> Option<UpdateState>) {
        let mut inner = self.lock();
        let watched = inner.check == Check::Watched;
        if let Some(state) = outcome(watched, &inner.shown) {
            inner.shown = state;
        }
        inner.check = Check::Idle;
        drop(inner);
        self.changed();
    }

    /// Checks for a newer release, or an older one when the running version was withdrawn. A
    /// check the user watches then downloads and installs it; a background check only shows it as
    /// available, since a download the user did not ask for can get in their way. Blocks.
    pub fn check(&self, manual: bool) {
        if !self.begin(manual) {
            return;
        }
        let _running = Running(self, self.lock().run);
        let channel = self.channel();
        let release = match release::latest(channel) {
            Ok(release) => release,
            Err(e) => {
                log::warn!(error:% = e; "update check failed: {{error}}");
                let message = e.to_string();
                return self
                    .finish(|watched, _| watched.then_some(UpdateState::Failed { message }));
            }
        };
        let version = release.version().to_string();
        let parsed_notes = release
            .body
            .as_deref()
            .map(|body| release::notes(&version, body))
            .filter(|notes| !notes.text.is_empty());
        self.lock().channel_notes = parsed_notes.clone().map(|notes| ChannelNotes {
            version: version.clone(),
            notes,
        });
        if !release.replaces(crate::platform::VERSION) {
            self.lock().notes = None;
            return self.finish(|watched, shown| {
                let stale = matches!(shown, UpdateState::Idle | UpdateState::Failed { .. });
                (watched || stale).then_some(UpdateState::UpToDate)
            });
        }
        self.lock().notes = parsed_notes;
        if !install::can_install() || self.lock().check != Check::Watched {
            return self.finish(|_, _| Some(UpdateState::Available { version }));
        }
        let progress = |downloaded, total| {
            self.lock().shown = UpdateState::Downloading {
                version: version.clone(),
                downloaded,
                total,
            };
            self.changed();
        };
        let folder = crate::platform::dirs().cache.join("updates");
        let installed = if let Some(launcher) = install::standalone() {
            progress(0, None);
            crate::platform::command(launcher)
                .args(["update", "--expect", &version])
                .arg(channel.as_str())
                .output()
                .map_err(|e| crate::platform::Error::from(e.to_string()))
                .and_then(|result| {
                    if result.status.success() {
                        Ok(())
                    } else {
                        Err(format!(
                            "Standalone update failed: {}",
                            String::from_utf8_lossy(&result.stderr).trim()
                        )
                        .into())
                    }
                })
        } else {
            release
                .download()
                .and_then(|download| download.fetch(&folder, &progress))
                .and_then(|file| install::install(&file))
        };
        let state = match installed {
            Ok(()) => UpdateState::Ready { version },
            Err(e) => {
                log::warn!(version:% = version, error:% = e; "update {{version}} failed: {{error}}");
                UpdateState::Failed {
                    message: e.to_string(),
                }
            }
        };
        self.finish(|_, _| Some(state));
    }

    /// Downloads and installs the newest release on its own thread, as a check the user asked for
    /// does, and remembers to restart into it once it is installed.
    pub fn spawn_download(self: &Arc<Self>) {
        if cfg!(debug_assertions) {
            return;
        }
        self.lock().restart_when_ready = true;
        self.spawn_check(true);
    }

    /// Whether the update the user asked for is installed, so the app restarts into it now.
    /// The ask is forgotten once its check ends, installed or not.
    pub fn take_restart(&self) -> bool {
        let mut inner = self.lock();
        if !inner.restart_when_ready || inner.check != Check::Idle {
            return false;
        }
        match inner.shown {
            UpdateState::Ready { .. } => {
                inner.restart_when_ready = false;
                true
            }
            UpdateState::UpToDate | UpdateState::Failed { .. } => {
                inner.restart_when_ready = false;
                false
            }
            UpdateState::Idle
            | UpdateState::Checking
            | UpdateState::Available { .. }
            | UpdateState::Downloading { .. } => false,
        }
    }

    /// Looks for a newer release on its own thread and shows it as available, without
    /// downloading it, as a background check does.
    pub fn spawn_lookup(self: &Arc<Self>) {
        self.spawn_check(false);
    }

    /// Runs an update check on its own thread; a `manual` one downloads and installs what it finds.
    fn spawn_check(self: &Arc<Self>, manual: bool) {
        if cfg!(debug_assertions) {
            return;
        }
        let updates = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || updates.check(manual));
        if let Err(e) = started {
            log::warn!(error:% = e; "could not start the update check: {{error}}");
        }
    }

    /// Starts the background checks, for the life of the app. A dev build runs its checkout's
    /// version, which is behind the latest release until it is pulled, so it never checks on its
    /// own; Settings can still check.
    pub fn start_background_checks(
        self: &Arc<Self>,
        check_every_minutes: impl Fn() -> u32 + Send + 'static,
    ) {
        #[cfg(windows)]
        install::sweep();
        if cfg!(debug_assertions) {
            return;
        }
        let updates = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name("update-checks".into())
            .spawn(move || {
                std::thread::sleep(FIRST_CHECK);
                loop {
                    if updates.can_background_check() {
                        let minutes = check_every_minutes();
                        let every = Duration::from_secs(u64::from(minutes.clamp(10, 60)) * 60);
                        if updates.published() || updates.due(every) {
                            updates.check(false);
                        }
                    }
                    std::thread::sleep(TICK);
                }
            });
        if let Err(e) = started {
            log::warn!(error:% = e; "updates will not be checked: {{error}}");
        }
    }
}

/// What a check the user watches shows as it starts, in place of `shown`; none keeps it.
///
/// An update already shown as available is downloaded by the check, so it shows as downloading
/// from the start. Showing it as checking while the release is looked up again would take the
/// title bar's update button away for that time and let the icons beside it shift.
fn watched_start(shown: &UpdateState) -> Option<UpdateState> {
    match shown {
        UpdateState::Available { version } if install::can_install() => {
            Some(UpdateState::Downloading {
                version: version.clone(),
                downloaded: 0,
                total: None,
            })
        }
        UpdateState::Idle | UpdateState::UpToDate | UpdateState::Failed { .. } => {
            Some(UpdateState::Checking)
        }
        UpdateState::Available { .. }
        | UpdateState::Checking
        | UpdateState::Downloading { .. }
        | UpdateState::Ready { .. } => None,
    }
}
