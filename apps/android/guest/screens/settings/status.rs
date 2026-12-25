//! How this app and the computer's Patchwork stand: compatibility, updates and their words.

use gpui::App;
use patchwork_client::{AppRelease, Capabilities, Compatibility, Features, Session, is_newer};
use crate::shared::channel::{self, Offer};
use crate::shared::compat::{self, VERSION};
use crate::shared::install::Progress;
use crate::shared::time::short_ms;
use patchwork_protocol::app::DesktopUpdateState;
use patchwork_protocol::devices::Device;

/// Which of the theme's colors a line of status is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Muted,
    Success,
    Accent,
    Warning,
    Danger,
}

/// How this app stands against the Patchwork on the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Update {
    /// The Patchwork's info hasn't loaded yet.
    Unknown,
    /// Compatible, and both are on the same release.
    UpToDate,
    /// Compatible, and the computer has a newer release this app can update to.
    Available(AppRelease),
    /// Incompatible: the computer requires a newer capability version than this app speaks.
    Required {
        release: Option<AppRelease>,
        desktop: String,
    },
    /// Compatible, and a release newer than both this app and the computer's is out.
    Newer(AppRelease),
    /// Compatible, and the computer is on a release this app doesn't move to.
    Compatible(String),
    /// Incompatible: this app requires a newer capability version than the computer speaks.
    DesktopTooOld(String),
}

impl Update {
    /// How an app at `app` stands against a computer at `desktop` whose capabilities check as
    /// `compatibility`.
    pub(super) fn of(app: &str, desktop: &str, compatibility: Compatibility) -> Self {
        match compatibility {
            Compatibility::LocalTooOld { .. } => Self::Required {
                release: is_newer(desktop, app).then(|| AppRelease::of(desktop)),
                desktop: desktop.to_string(),
            },
            Compatibility::PeerTooOld { .. } => Self::DesktopTooOld(desktop.to_string()),
            Compatibility::Compatible => {
                if desktop == app {
                    Self::UpToDate
                } else if is_newer(desktop, app) {
                    Self::Available(AppRelease::of(desktop))
                } else {
                    Self::Compatible(desktop.to_string())
                }
            }
        }
    }

    /// Offers `latest`, the newest release the computer knows of, when it is newer than `app`
    /// and the computer's own version offered nothing.
    pub(super) fn or_newer(self, app: &str, latest: Option<&str>) -> Self {
        let Some(latest) = latest.filter(|latest| is_newer(latest, app)) else {
            return self;
        };
        match self {
            Self::UpToDate | Self::Compatible(_) => Self::Newer(AppRelease::of(latest)),
            Self::Required {
                release: None,
                desktop,
            } => Self::Required {
                release: Some(AppRelease::of(latest)),
                desktop,
            },
            other => other,
        }
    }

    /// Offers `offer`, the build on this app's update channel that Android will install over it,
    /// in place of the computer's version, which may be on another channel and lower in Android's
    /// order. A required update falls back to the computer's version when the channel has none.
    fn on_channel(self, offer: Option<AppRelease>) -> Self {
        match (self, offer) {
            (Self::Required { release, desktop }, offer) => Self::Required {
                release: offer.or(release),
                desktop,
            },
            (Self::Available(_) | Self::UpToDate | Self::Compatible(_), Some(offer)) => {
                Self::Newer(offer)
            }
            (Self::Available(release), None) => Self::Compatible(release.version),
            (other, _) => other,
        }
    }

    /// How this app stands against the Patchwork in the session and its update channel. Until
    /// the channel answers, it follows the computer's version.
    pub(super) fn now(cx: &App) -> Self {
        let offer = channel::offer(cx);
        let session = Session::get(cx);
        let Some(server) = session.server.as_ref() else {
            return offer.build().map_or(Self::Unknown, Self::Newer);
        };
        let compatibility = Capabilities::current().check(server.capabilities);
        let stands = Self::of(VERSION, &server.version, compatibility);
        if offer != Offer::Asking {
            return stands.on_channel(offer.build());
        }
        let latest = session
            .desktop_update
            .as_ref()
            .and_then(|update| update.latest());
        stands.or_newer(VERSION, latest)
    }

    /// The release this app can download and install, if one is offered.
    pub(super) fn release(&self) -> Option<&AppRelease> {
        match self {
            Self::Available(release) | Self::Newer(release) => Some(release),
            Self::Required { release, .. } => release.as_ref(),
            Self::Unknown | Self::UpToDate | Self::Compatible(_) | Self::DesktopTooOld(_) => None,
        }
    }

    /// Whether the update is required for compatibility rather than optional.
    pub(super) fn is_required(&self) -> bool {
        matches!(self, Self::Required { .. })
    }

    /// The line under this app's version.
    pub(super) fn detail(&self) -> String {
        match self {
            Self::Unknown => "Checking Patchwork on your computer".to_string(),
            Self::UpToDate => "Up to date with your computer".to_string(),
            Self::Available(release) | Self::Newer(release) => {
                format!("Update available \u{b7} {}", release.version)
            }
            Self::Required { desktop, .. } => {
                format!("Update required \u{b7} your computer has {desktop}")
            }
            Self::Compatible(desktop) => format!("Compatible \u{b7} your computer has {desktop}"),
            Self::DesktopTooOld(desktop) => {
                format!("Your computer has {desktop}. Update Patchwork there to keep talking")
            }
        }
    }
}

/// The line under this app's version: how it stands against the computer's, or how the update
/// is installing.
pub(super) fn about_detail(update: &Update, progress: Option<&Progress>) -> String {
    let Some(release) = update.release() else {
        return update.detail();
    };
    match progress {
        Some(Progress::Downloading(done)) if *done >= 0. => {
            format!("Downloading {} \u{b7} {:.0}%", release.version, done * 100.)
        }
        Some(Progress::Downloading(_)) => format!("Downloading {}", release.version),
        Some(Progress::Installing) => format!("Installing {}", release.version),
        Some(Progress::Failed(error)) => error.clone(),
        Some(Progress::Cancelled) | None => update.detail(),
    }
}

/// The color of the line under this app's version.
pub(super) fn about_tone(update: &Update, progress: Option<&Progress>) -> Tone {
    if matches!(progress, Some(Progress::Failed(_))) {
        return Tone::Danger;
    }
    match update {
        Update::Required { .. } | Update::DesktopTooOld(_) => Tone::Warning,
        Update::Available(_) | Update::Newer(_) => Tone::Accent,
        Update::Unknown | Update::UpToDate | Update::Compatible(_) => Tone::Muted,
    }
}

/// The line under the computer's version and its color: where its update stands, or why the
/// last ask to update it failed.
pub(super) fn desktop_detail(
    state: &DesktopUpdateState,
    can_install: bool,
    error: Option<&str>,
) -> (String, Tone) {
    if let Some(error) = error {
        return (error.to_string(), Tone::Danger);
    }
    match state {
        DesktopUpdateState::Idle | DesktopUpdateState::Checking => {
            ("Checking for updates".to_string(), Tone::Muted)
        }
        DesktopUpdateState::UpToDate => ("Up to date".to_string(), Tone::Muted),
        DesktopUpdateState::Available { version } if can_install => {
            (format!("Update available \u{b7} {version}"), Tone::Accent)
        }
        DesktopUpdateState::Available { version } => (
            format!("{version} is out \u{b7} update Patchwork on your computer"),
            Tone::Muted,
        ),
        DesktopUpdateState::Downloading {
            version,
            downloaded,
            total: Some(total),
        } if *total > 0 => (
            format!(
                "Downloading {version} \u{b7} {}%",
                downloaded.saturating_mul(100) / total
            ),
            Tone::Accent,
        ),
        DesktopUpdateState::Downloading { version, .. } => {
            (format!("Downloading {version}"), Tone::Accent)
        }
        DesktopUpdateState::Ready { version } => (
            format!("{version} is ready \u{b7} restart to finish"),
            Tone::Accent,
        ),
        DesktopUpdateState::Failed { message } => (message.clone(), Tone::Danger),
    }
}

/// The words of the button that updates the computer from here, when it can.
pub(super) fn desktop_action(
    state: &DesktopUpdateState,
    can_install: bool,
) -> Option<&'static str> {
    if !can_install {
        return None;
    }
    match state {
        DesktopUpdateState::Available { .. } => Some("Update"),
        DesktopUpdateState::Failed { .. } => Some("Try again"),
        DesktopUpdateState::Ready { .. } => Some("Restart"),
        DesktopUpdateState::Idle
        | DesktopUpdateState::Checking
        | DesktopUpdateState::UpToDate
        | DesktopUpdateState::Downloading { .. } => None,
    }
}

/// Why this app cannot do something against the paired Patchwork, and the release to install
/// when the computer is newer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Gap {
    pub(super) note: String,
    pub(super) update: Option<AppRelease>,
}

/// Why `action`, needing `feature`, cannot run against the session's Patchwork, if it cannot.
pub(super) fn gap(action: &str, feature: Features, cx: &App) -> Option<Gap> {
    compat::check(action, feature, cx)?;
    let app = VERSION;
    let Some(server) = Session::get(cx).server.as_ref() else {
        return Some(Gap {
            note: format!(
                "This app ({app}) couldn't check compatibility with Patchwork on your computer \
                 yet. Check the computer is on and reachable, then try again."
            ),
            update: None,
        });
    };
    let desktop = server.version.as_str();
    Some(match Capabilities::current().check(server.capabilities) {
        Compatibility::LocalTooOld { .. } => Gap {
            note: format!(
                "Patchwork on your computer ({desktop}) requires a newer Patchwork for Android. \
                 This app is {app}. Update Patchwork for Android to {desktop} to {action}."
            ),
            update: is_newer(desktop, app).then(|| AppRelease::of(desktop)),
        },
        Compatibility::PeerTooOld { .. } => Gap {
            note: format!(
                "Patchwork for Android {app} requires a newer Patchwork on your computer. Your \
                 computer has {desktop}. Update Patchwork on your computer to {action}."
            ),
            update: None,
        },
        Compatibility::Compatible => {
            let missing = Features::from_bits(
                feature.bits() & !server.capabilities.effective_features().bits(),
            )
            .names();
            let missing = if missing.is_empty() {
                "this feature".to_string()
            } else {
                missing.join(", ").to_ascii_lowercase()
            };
            Gap {
                note: format!(
                    "Patchwork on your computer ({desktop}) doesn't support {missing} yet. Update \
                     Patchwork on your computer to {action}."
                ),
                update: None,
            }
        }
    })
}

/// The icon for a device on `platform`: a phone, a browser, or a computer.
pub(super) fn device_icon(platform: &str) -> &'static str {
    match platform {
        "android" | "ios" => "device-mobile",
        "web" => "globe",
        "linux" | "macos" | "darwin" | "windows" | "win32" => "laptop",
        _ => "devices",
    }
}

/// The lines under a paired device's name: what it said it is, its protocol, and when it was
/// last seen, as of `now`.
pub(super) fn device_lines(device: &Device, now: u64) -> Vec<String> {
    let said = |part: &Option<String>| {
        part.as_deref()
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_string)
    };
    let mut lines = Vec::with_capacity(6);
    lines.extend(said(&device.about.model));
    lines.extend(said(&device.about.os));
    lines.extend(said(&device.about.app_version).map(|version| format!("Patchwork {version}")));
    lines.extend(said(&device.network).map(|network| format!("Paired over {network}")));
    if let Some(caps) = device.capabilities {
        if caps.current.0 == 0 {
            lines.push("Legacy protocol".to_string());
        } else {
            let count = caps.effective_features().count();
            let label = if count == 1 { "feature" } else { "features" };
            lines.push(format!("Protocol v{} ({count} {label})", caps.current.0));
        }
    }
    let ms = |at: i64| u64::try_from(at).unwrap_or(0);
    lines.push(match device.last_seen_at {
        Some(at) => format!("Last seen {}", short_ms(ms(at), now)),
        None => format!("Paired {}", short_ms(ms(device.created_at), now)),
    });
    lines
}

/// `error` as the devices page words it. An older Patchwork lets only itself list and unpair
/// devices, so its refusal says where to do it instead.
pub(super) fn explain(error: &str) -> String {
    if error.contains("may not call") {
        "The Patchwork on your computer is too old to manage devices from the phone. Update it, \
         or unpair devices in its Settings \u{203a} Devices"
            .to_string()
    } else {
        error.to_string()
    }
}

/// The diagnostic line Copy diagnostics copies: both sides' versions, protocols and features.
pub(super) fn version_copy_text(cx: &App) -> String {
    let local = Capabilities::current();
    let phone = format!(
        "Patchwork for Android {VERSION} (cap v{} min v{}, features {:#x})",
        local.current.0,
        local.min.0,
        local.effective_features().bits(),
    );
    match computer_version(cx) {
        Some(computer) => format!("{phone} \u{b7} Computer {computer}"),
        None => phone,
    }
}

fn computer_version(cx: &App) -> Option<String> {
    Session::get(cx).server.as_ref().map(|info| {
        format!(
            "{} ({}, cap v{} min v{}, features {:#x})",
            info.version,
            info.platform,
            info.capabilities.current.0,
            info.capabilities.min.0,
            info.capabilities.effective_features().bits(),
        )
    })
}
