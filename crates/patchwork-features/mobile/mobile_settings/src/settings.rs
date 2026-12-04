//! Settings for the mobile app: connection, paired devices, capabilities, appearance, app
//! toggles, updates, and unpairing.
//!
//! Sub-pages (`Paired devices` and `Capabilities`) push cleanly inside the Settings screen and
//! integrate with Android's system back button via [`SettingsScreen::in_subpage`] and
//! [`SettingsScreen::go_back`].
//!
//! Unpairing asks first, in place: the row opens a confirmation with Cancel and Unpair, and
//! unpairing *other* devices is gated on [`Features::DEVICES`] via [`patchwork_mobile_shared::compat::gate`], while
//! unpairing *this* phone always remains available even when incompatible.

// Rust guideline compliant 2026-10-09

use std::time::{Duration, Instant};

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::progress::ProgressCircle;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::switch::Switch;
use gpui::component::{FocusableExt as _, h_flex, v_flex};
use gpui::{
    AnyElement, App, BoxShadow, ClipboardItem, Context, Div, EventEmitter, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Subscription, Styled as _, Window, div, point, px,
};
use patchwork_client::{AppRelease, Capabilities, Compatibility, Features, Pairing, Session, is_newer};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xs, theme};
use patchwork_protocol::app::{DesktopUpdate, DesktopUpdateState, ServerInfo};
use patchwork_protocol::devices::Device;
use patchwork_model::themes::TextSize;

use patchwork_mobile_shared::compat::{self, VERSION};
use crate::hud::Hud;
use patchwork_mobile_shared::install::{self, Progress};
use patchwork_mobile_shared::overlay;
use patchwork_mobile_shared::prefs::{ColorMode, MobilePrefs};
use patchwork_mobile_shared::time::{now_ms, short_ms};
use patchwork_mobile_shared::{Haptic, TOUCH, back_button, dev_tag, haptic, lead_button};

/// The corner radius of a settings card, matching Claude's 16dp grouped cards.
const CARD_RADIUS: f32 = 16.;
/// Minimum height of a settings row (>= 44pt touch target).
const ROW_MIN_H: f32 = 52.;
/// The size of a row's leading icon.
const GLYPH: f32 = 22.;
/// The size of the centered title in the top bar.
const BAR_TITLE: f32 = 20.;
/// How long a Settings sub-page takes to push in or pop out, matching Claude Android's Push curve.
const SUBPAGE_SLIDE_DURATION: Duration = Duration::from_millis(280);
/// How far the underlying Root Settings page shifts left as a sub-page covers it.
const SUBPAGE_PARALLAX: f32 = 0.3;
/// Maximum dimming scrim opacity over Root Settings under a sliding sub-page.
const SUBPAGE_SCRIM: f32 = 0.45;

/// Cubic bezier `(0.2, 0.0, 0.0, 1.0)`, the standard curve of Claude Android's interpolator.
fn standard(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    if x <= 0. || x >= 1. {
        return x;
    }
    let mut t = x;
    for _ in 0..5 {
        let inv = 1. - t;
        let bx = 0.6 * t * inv * inv + t * t * t;
        let dx = 0.6 * (1. - 4. * t + 3. * t * t) + 3. * t * t;
        t = (t - (bx - x) / dx).clamp(0., 1.);
    }
    t * t * (3. - 2. * t)
}

/// Active push or pop transition for a Settings sub-page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SlideMotion {
    /// Sub-page sliding in from the right (`pos`: `from` -> `0.0`).
    Enter {
        page: Page,
        from: f32,
        start: Instant,
    },
    /// Sub-page sliding off to the right (`pos`: `from` -> `1.0`).
    Leave {
        page: Page,
        from: f32,
        start: Instant,
    },
}

/// Snapshot of the Settings sub-page transition for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SubpageFrame {
    /// The sub-page drawn above Root, if any (`None` when settled on `Page::Root`).
    overlay: Option<Page>,
    /// Normalized horizontal offset of the sub-page (`0.0` = home, `1.0` = offscreen right).
    pos: f32,
    /// Whether the animation is still running and another frame should be requested.
    moving: bool,
}

/// Horizontal push/pop slide animation between Root Settings and its sub-pages.
#[derive(Debug, Default)]
struct SubpageSlide {
    pos: f32,
    motion: Option<SlideMotion>,
}

impl SubpageSlide {
    /// Starts sliding `page` in from the right at `now`, smoothly reversing if `page` was leaving.
    fn enter(&mut self, page: Page, now: Instant) {
        let current = self.sample_pos(now);
        let from = match self.motion {
            Some(SlideMotion::Leave { page: leaving, .. }) if leaving == page => current,
            Some(SlideMotion::Enter { page: entering, .. }) if entering == page => current,
            _ => 1.,
        };
        self.pos = from;
        self.motion = Some(SlideMotion::Enter {
            page,
            from,
            start: now,
        });
    }

    /// Starts sliding `page` off to the right at `now` from wherever it currently stands.
    fn leave(&mut self, page: Page, now: Instant) {
        let from = self.sample_pos(now);
        self.pos = from;
        self.motion = Some(SlideMotion::Leave {
            page,
            from,
            start: now,
        });
    }

    /// Stops any active transition immediately.
    fn reset(&mut self) {
        self.pos = 0.;
        self.motion = None;
    }

    /// Evaluates the current normalized offset at `now` without clearing finished state.
    fn sample_pos(&self, now: Instant) -> f32 {
        match self.motion {
            Some(SlideMotion::Enter { from, start, .. }) => {
                let x = now.saturating_duration_since(start).as_secs_f32()
                    / SUBPAGE_SLIDE_DURATION.as_secs_f32();
                if x < 1. {
                    from * (1. - standard(x))
                } else {
                    0.
                }
            }
            Some(SlideMotion::Leave { from, start, .. }) => {
                let x = now.saturating_duration_since(start).as_secs_f32()
                    / SUBPAGE_SLIDE_DURATION.as_secs_f32();
                if x < 1. {
                    from + (1. - from) * standard(x)
                } else {
                    1.
                }
            }
            None => self.pos,
        }
    }

    /// Advances the transition to `now` and returns what the frame should draw for `active` page.
    fn frame(&mut self, active: Page, now: Instant) -> SubpageFrame {
        match self.motion {
            Some(SlideMotion::Enter { page, from, start }) => {
                let x = now.saturating_duration_since(start).as_secs_f32()
                    / SUBPAGE_SLIDE_DURATION.as_secs_f32();
                if x < 1. {
                    let pos = from * (1. - standard(x));
                    self.pos = pos;
                    SubpageFrame {
                        overlay: Some(page),
                        pos,
                        moving: true,
                    }
                } else {
                    self.pos = 0.;
                    self.motion = None;
                    SubpageFrame {
                        overlay: Some(page),
                        pos: 0.,
                        moving: false,
                    }
                }
            }
            Some(SlideMotion::Leave { page, from, start }) => {
                let x = now.saturating_duration_since(start).as_secs_f32()
                    / SUBPAGE_SLIDE_DURATION.as_secs_f32();
                if x < 1. {
                    let pos = from + (1. - from) * standard(x);
                    self.pos = pos;
                    SubpageFrame {
                        overlay: Some(page),
                        pos,
                        moving: true,
                    }
                } else {
                    self.pos = 0.;
                    self.motion = None;
                    SubpageFrame {
                        overlay: (active != Page::Root).then_some(active),
                        pos: 0.,
                        moving: false,
                    }
                }
            }
            None => SubpageFrame {
                overlay: (active != Page::Root).then_some(active),
                pos: 0.,
                moving: false,
            },
        }
    }
}

/// What the settings screen asks the app for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsEvent {
    /// Go back to the previous screen.
    Back,
    /// Open the app's menu, when settings is the first screen.
    Menu,
}

/// Which page inside Settings is currently shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    /// The top-level grouped Settings list.
    #[default]
    Root,
    /// Paired devices sub-page.
    Devices,
    /// Protocol & feature-bitmask inspection sub-page.
    Capabilities,
}

/// Which unpairing is waiting for a second tap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Confirm {
    /// None.
    #[default]
    Nothing,
    /// Unpairing the device with this id.
    Device(String),
    /// Unpairing this phone.
    ThisPhone,
}

/// How this app stands against the Patchwork on the computer: whether they are compatible, and
/// whether an optional or required update to the computer's release is available.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Update {
    /// The Patchwork's info hasn't loaded yet.
    Unknown,
    /// Compatible, and both are on the same release.
    UpToDate,
    /// Compatible, and the computer has a newer release this app can optionally update to.
    Available(AppRelease),
    /// Incompatible: the computer requires a newer capability version than this app speaks.
    Required {
        release: Option<AppRelease>,
        desktop: String,
    },
    /// Compatible, and a release newer than both this app and the computer's is out.
    Newer(AppRelease),
    /// Compatible, and the computer is on an older release.
    DesktopOlder(String),
    /// Incompatible: this app requires a newer capability version than the computer speaks.
    DesktopTooOld(String),
}

impl Update {
    /// How an app at `app` with capability range `local` stands against `server`, when known.
    fn of(app: &str, server: Option<&ServerInfo>, local: Capabilities) -> Self {
        let Some(server) = server else {
            return Self::Unknown;
        };
        let desktop = server.version.as_str();
        match local.check(server.capabilities) {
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
                    Self::DesktopOlder(desktop.to_string())
                }
            }
        }
    }

    /// Offers `latest`, the newest release the computer knows of, when it is newer than `app`
    /// and the computer's own version offered nothing.
    fn or_newer(self, app: &str, latest: Option<&str>) -> Self {
        let Some(latest) = latest.filter(|latest| is_newer(latest, app)) else {
            return self;
        };
        match self {
            Self::UpToDate | Self::DesktopOlder(_) => Self::Newer(AppRelease::of(latest)),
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

    /// How this app stands against the Patchwork in `cx`'s session.
    fn now(cx: &App) -> Self {
        let session = Session::get(cx);
        Self::of(VERSION, session.server.as_ref(), Capabilities::current()).or_newer(
            VERSION,
            session
                .desktop_update
                .as_ref()
                .and_then(DesktopUpdate::latest),
        )
    }

    /// The release this app can download and install, if one is offered.
    fn release(&self) -> Option<&AppRelease> {
        match self {
            Self::Available(release) | Self::Newer(release) => Some(release),
            Self::Required { release, .. } => release.as_ref(),
            Self::Unknown | Self::UpToDate | Self::DesktopOlder(_) | Self::DesktopTooOld(_) => None,
        }
    }

    /// Whether the update is required for compatibility rather than optional.
    fn is_required(&self) -> bool {
        matches!(self, Self::Required { .. })
    }

    /// The quiet line under this app's version.
    fn detail(&self) -> String {
        match self {
            Self::Unknown => "Checking Patchwork on your computer".to_string(),
            Self::UpToDate => "Up to date with your computer".to_string(),
            Self::Available(release) => {
                format!(
                    "Update available \u{b7} your computer has {}",
                    release.version
                )
            }
            Self::Newer(release) => format!("Update available \u{b7} {}", release.version),
            Self::Required { desktop, .. } => {
                format!("Update required \u{b7} your computer has {desktop}")
            }
            Self::DesktopOlder(desktop) => {
                format!("Compatible \u{b7} your computer has {desktop}")
            }
            Self::DesktopTooOld(desktop) => {
                format!("Your computer has {desktop}. Update Patchwork there to keep talking")
            }
        }
    }
}

/// The quiet line under this app's version: how it stands against the computer's, or how the
/// update to the computer's version is installing.
fn about_detail(update: &Update, progress: Option<&Progress>) -> String {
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

/// The semantic color for the About version subtitle.
fn about_detail_color(update: &Update, progress: Option<&Progress>, t: &Theme) -> Hsla {
    if matches!(progress, Some(Progress::Failed(_))) {
        return t.danger;
    }
    match update {
        Update::Required { .. } | Update::DesktopTooOld(_) => t.warning,
        Update::Available(_) | Update::Newer(_) => t.accent_text,
        Update::UpToDate => t.success,
        Update::Unknown | Update::DesktopOlder(_) => t.text_muted,
    }
}

/// The quiet line under the computer's version, and its color: how its update stands, or why
/// the last ask to update it failed.
fn desktop_detail(update: &DesktopUpdate, error: Option<&str>, t: &Theme) -> (String, Hsla) {
    if let Some(error) = error {
        return (error.to_string(), t.danger);
    }
    match &update.state {
        DesktopUpdateState::Idle | DesktopUpdateState::Checking => {
            ("Checking for updates".to_string(), t.text_muted)
        }
        DesktopUpdateState::UpToDate => ("Up to date".to_string(), t.success),
        DesktopUpdateState::Available { version } if update.can_install => {
            (format!("Update available \u{b7} {version}"), t.accent_text)
        }
        DesktopUpdateState::Available { version } => (
            format!("{version} is out \u{b7} update Patchwork on your computer"),
            t.text_muted,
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
            t.accent_text,
        ),
        DesktopUpdateState::Downloading { version, .. } => {
            (format!("Downloading {version}"), t.accent_text)
        }
        DesktopUpdateState::Ready { version } => (
            format!("{version} is ready \u{b7} restart to finish"),
            t.accent_text,
        ),
        DesktopUpdateState::Failed { message } => (message.clone(), t.danger),
    }
}

/// The diagnostic version string copied when the user taps the Version row.
fn version_copy_text(server: Option<&ServerInfo>) -> String {
    let local = Capabilities::current();
    match server {
        Some(info) => format!(
            "Patchwork for Android {VERSION} (cap v{} min v{}, features {:#x}) \u{b7} \
             Computer {} ({}, cap v{} min v{}, features {:#x})",
            local.current.0,
            local.min.0,
            local.effective_features().bits(),
            info.version,
            info.platform,
            info.capabilities.current.0,
            info.capabilities.min.0,
            info.capabilities.effective_features().bits(),
        ),
        None => format!(
            "Patchwork for Android {VERSION} (cap v{} min v{}, features {:#x})",
            local.current.0,
            local.min.0,
            local.effective_features().bits(),
        ),
    }
}

/// The settings, drawn from [`Session`], [`MobilePrefs`], and [`Hud`].
struct SettingsSession {
    server: Option<ServerInfo>,
    pairing: Pairing,
    error: Option<String>,
    devices: Vec<Device>,
    devices_loaded: bool,
    devices_error: Option<String>,
    this_device: Vec<bool>,
}

impl SettingsSession {
    fn new(session: &Session) -> Self {
        Self {
            server: session.server.clone(),
            pairing: session.connection.pairing.clone(),
            error: session.connection.error.clone(),
            devices: session.devices.list.clone(),
            devices_loaded: session.devices.loaded,
            devices_error: session.devices.error.clone(),
            this_device: session
                .devices
                .list
                .iter()
                .map(|d| session.connection.is_this_device(d))
                .collect(),
        }
    }

    fn matches(&self, session: &Session) -> bool {
        self.server == session.server
            && self.pairing == session.connection.pairing
            && self.error == session.connection.error
            && self.devices == session.devices.list
            && self.devices_loaded == session.devices.loaded
            && self.devices_error == session.devices.error
            && self.this_device.iter().copied().eq(session
                .devices
                .list
                .iter()
                .map(|d| session.connection.is_this_device(d)))
    }
}

pub struct SettingsScreen {
    /// Current page inside Settings (root or a pushed detail sub-page).
    page: Page,
    /// Horizontal push/pop animation between Root and a detail sub-page.
    slide: SubpageSlide,
    /// The unpairing waiting for a second tap.
    confirm: Confirm,
    /// Whether the settings are the first screen, so the top left opens the menu.
    menu: bool,
    /// Redraws the screen whenever session, preferences, HUD, or updater state changes.
    _subscriptions: [Subscription; 4],
}

impl std::fmt::Debug for SettingsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsScreen")
            .field("page", &self.page)
            .field("confirm", &self.confirm)
            .finish_non_exhaustive()
    }
}

impl SettingsScreen {
    /// Makes the screen, which draws again whenever the session, preferences, HUD, or updater
    /// change.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let mut session_state = SettingsSession::new(Session::get(cx));
        Self {
            page: Page::Root,
            slide: SubpageSlide::default(),
            confirm: Confirm::Nothing,
            menu: false,
            _subscriptions: [
                cx.observe_global::<Session>(move |_, cx| {
                    let session = Session::get(cx);
                    if !session_state.matches(session) {
                        session_state = SettingsSession::new(session);
                        cx.notify();
                    }
                }),
                cx.observe_global::<Hud>(|_, cx| cx.notify()),
                cx.observe_global::<MobilePrefs>(|_, cx| cx.notify()),
                install::observe(cx),
            ],
        }
    }

    /// Readies the screen to be shown: returns to the root settings list, clears pending
    /// confirmations, and reloads paired devices and server info.
    pub fn show(&mut self, cx: &mut Context<'_, Self>) {
        self.page = Page::Root;
        self.slide.reset();
        self.confirm = Confirm::Nothing;
        Session::load_devices(cx);
        Session::load_server_info(cx);
        Session::load_desktop_update(cx);
        cx.notify();
    }

    /// Makes the button at the top left open the app's menu, when `menu`, or go back.
    pub fn set_menu(&mut self, menu: bool, cx: &mut Context<'_, Self>) {
        if self.menu != menu {
            self.menu = menu;
            cx.notify();
        }
    }

    /// Whether a Settings sub-page (Paired devices or Capabilities) is currently shown, so the
    /// Android system back button returns to the root Settings list instead of leaving Settings.
    #[must_use]
    pub fn in_subpage(&self) -> bool {
        self.page != Page::Root
    }

    /// Leaves the active Settings sub-page back to the root Settings list with a slide-out
    /// transition.
    pub fn go_back(&mut self, cx: &mut Context<'_, Self>) {
        if self.page != Page::Root {
            let leaving = self.page;
            self.page = Page::Root;
            self.confirm = Confirm::Nothing;
            self.slide.leave(leaving, Instant::now());
            cx.notify();
        }
    }

    fn open_page(&mut self, page: Page, cx: &mut Context<'_, Self>) {
        self.page = page;
        self.confirm = Confirm::Nothing;
        if page == Page::Root {
            self.slide.reset();
        } else {
            self.slide.enter(page, Instant::now());
        }
        if page == Page::Devices {
            Session::load_devices(cx);
        } else if page == Page::Capabilities {
            Session::load_server_info(cx);
        }
        cx.notify();
    }

    /// Asks for a second tap before `confirm`.
    fn ask(&mut self, confirm: Confirm, cx: &mut Context<'_, Self>) {
        self.confirm = confirm;
        cx.notify();
    }

    /// Does the unpairing waiting for its second tap.
    fn unpair(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        match std::mem::take(&mut self.confirm) {
            Confirm::Nothing => {}
            Confirm::Device(id) => {
                if compat::gate("unpair other devices", Features::DEVICES, window, cx) {
                    Session::unpair_device(id, cx);
                }
            }
            Confirm::ThisPhone => Session::unpair(cx),
        }
        cx.notify();
    }

    /// The identity header card at the top, modeled after Claude's profile / This Computer card:
    /// computer name/version, address, platform, and live connection/compatibility pill.
    fn computer(t: &Theme, cx: &App) -> Div {
        let session = Session::get(cx);
        let address = match &session.connection.pairing {
            Pairing::Connected(address) => address.clone(),
            Pairing::Unpaired | Pairing::Connecting | Pairing::Failed(_) => String::new(),
        };
        let title = session.server.as_ref().map_or_else(
            || "Patchwork".to_string(),
            |s| format!("Patchwork {}", s.version),
        );
        let subtitle = match (
            !address.is_empty(),
            session.server.as_ref().map(|s| s.platform.as_str()),
        ) {
            (true, Some(platform)) if !platform.is_empty() => {
                format!("{address} \u{b7} {platform}")
            }
            (true, _) => address,
            (false, Some(platform)) => platform.to_string(),
            (false, None) => String::new(),
        };
        let reconnecting = session.connection.error.as_deref() == Some("Reconnecting");
        let update = Update::now(cx);
        let (pill_surface, pill_ink, pill_label) = if reconnecting {
            (t.bg_hover, t.text_muted, "Reconnecting")
        } else if !patchwork_mobile_shared::DEV_BUILD && matches!(update, Update::Required { .. }) {
            (t.warning_soft, t.warning, "Update required")
        } else if !patchwork_mobile_shared::DEV_BUILD && matches!(update, Update::DesktopTooOld(_))
        {
            (t.warning_soft, t.warning, "Computer too old")
        } else {
            (t.success_soft(), t.success, "Connected")
        };
        let avatar = div()
            .flex_none()
            .size(px(40.))
            .rounded_full()
            .bg(t.bg_hover)
            .border_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(IconName::Desktop, 20.).text_color(t.text));
        let pill = div()
            .flex_none()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(pill_surface)
            .text_size(px(fs_xs()))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(pill_ink)
            .child(pill_label);
        h_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(px(CARD_RADIUS))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .child(avatar)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(title),
                    )
                    .children((!subtitle.is_empty()).then(|| note(subtitle, t).truncate())),
            )
            .child(pill)
    }

    /// The Connection group: Paired devices sub-page, Capabilities & protocol sub-page, and
    /// Refresh connection.
    fn connection_group(t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        let session = Session::get(cx);
        let devices_count = session
            .devices
            .loaded
            .then(|| session.devices.list.len().to_string());
        let devices_sub = if let Some(error) = &session.devices.error {
            explain(error)
        } else {
            "Manage phones, browsers, and computers".to_string()
        };
        let devices_row = interactive_row(
            "settings.nav.devices",
            IconName::Devices,
            "Paired devices",
            devices_sub,
            chevron_trailing(devices_count, t.text_muted, t),
            t,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            haptic(Haptic::VirtualKey, cx);
            this.open_page(Page::Devices, cx);
        }));

        let local = Capabilities::current();
        let (cap_icon, cap_sub, cap_badge, cap_tint) = match session.server.as_ref() {
            Some(info) => {
                let compat = local.check(info.capabilities);
                let negotiated = local.negotiated_features(info.capabilities);
                let active = negotiated.count();
                let total = Features::ALL_NAMED.len() as u32;
                match compat {
                    Compatibility::Compatible => (
                        IconName::ShieldCheck,
                        format!(
                            "Protocol v{} \u{b7} {active} of {total} features active",
                            info.capabilities.current.0
                        ),
                        Some(format!("v{}", info.capabilities.current.0)),
                        t.success,
                    ),
                    Compatibility::LocalTooOld { .. } => (
                        IconName::ShieldWarning,
                        "App update required for this computer".to_string(),
                        Some("Update".to_string()),
                        t.warning,
                    ),
                    Compatibility::PeerTooOld { .. } => (
                        IconName::ShieldWarning,
                        "Computer needs a newer Patchwork".to_string(),
                        Some("Old".to_string()),
                        t.warning,
                    ),
                }
            }
            None => (
                IconName::ShieldCheck,
                "Checking protocol and feature flags".to_string(),
                None,
                t.text_muted,
            ),
        };
        let caps_row = interactive_row(
            "settings.nav.capabilities",
            cap_icon,
            "Capabilities & protocol",
            cap_sub,
            chevron_trailing(cap_badge, cap_tint, t),
            t,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            haptic(Haptic::VirtualKey, cx);
            this.open_page(Page::Capabilities, cx);
        }));

        let refresh_row = interactive_row(
            "settings.refresh",
            IconName::ArrowsClockwise,
            "Refresh connection",
            "Re-check capabilities, projects, and devices",
            div(),
            t,
        )
        .on_click(cx.listener(|_, _, _, cx| {
            haptic(Haptic::VirtualKey, cx);
            Session::reload(cx);
            Session::load_devices(cx);
            overlay::toast("Refreshing connection", None, cx);
        }));

        group(
            Some("Connection"),
            vec![
                devices_row.into_any_element(),
                caps_row.into_any_element(),
                refresh_row.into_any_element(),
            ],
            t,
        )
    }

    /// The Appearance group: Claude's 3-tile visual preview Theme selector (System / Light / Dark),
    /// True black (OLED) toggle, and Text size picker.
    fn appearance_group(t: &Theme, cx: &App) -> Div {
        let prefs = MobilePrefs::get(cx);
        let mode_picker = v_flex()
            .w_full()
            .gap_3()
            .p_4()
            .child(
                div()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child("Color mode"),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .child(color_mode_tile(ColorMode::System, prefs, t))
                    .child(color_mode_tile(ColorMode::Light, prefs, t))
                    .child(color_mode_tile(ColorMode::Dark, prefs, t)),
            );

        let oled_switch = div().debug_selector(|| "settings.oled".into()).child(
            Switch::new("settings.oled")
                .checked(prefs.oled)
                .focus_ring(false)
                .accessibility_label("True black OLED")
                .on_change(move |oled, window, cx| {
                    window.blur(cx);
                    let current = MobilePrefs::get(cx);
                    MobilePrefs::apply(
                        MobilePrefs {
                            oled: *oled,
                            ..current
                        },
                        window,
                        cx,
                    );
                    haptic(
                        if *oled {
                            Haptic::ToggleOn
                        } else {
                            Haptic::ToggleOff
                        },
                        cx,
                    );
                }),
        );
        let oled_row = row(
            IconName::Moon,
            "True black (OLED)",
            "Pure black surfaces in dark mode",
            oled_switch,
            t,
        );

        let size_picker = h_flex()
            .gap_1()
            .p_0p5()
            .rounded_full()
            .bg(t.bg_app)
            .border_1()
            .border_color(t.border)
            .children(
                [
                    (TextSize::Small, "S", "settings.text-size.small"),
                    (TextSize::Medium, "M", "settings.text-size.medium"),
                    (TextSize::Large, "L", "settings.text-size.large"),
                ]
                .into_iter()
                .map(|(size, label, id)| {
                    let selected = prefs.text_size == size;
                    div()
                        .id(id)
                        .debug_selector(move || id.to_string())
                        .cursor_pointer()
                        .h(px(34.))
                        .min_w(px(36.))
                        .px_2p5()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(fs_sm()))
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .bg(if selected {
                            t.accent
                        } else {
                            gpui::transparent_black()
                        })
                        .text_color(if selected {
                            t.text_on_accent
                        } else {
                            t.text_muted
                        })
                        .on_click(move |_, window, cx| {
                            let current = MobilePrefs::get(cx);
                            if current.text_size != size {
                                MobilePrefs::apply(
                                    MobilePrefs {
                                        text_size: size,
                                        ..current
                                    },
                                    window,
                                    cx,
                                );
                                haptic(Haptic::SegmentTick, cx);
                            }
                        })
                        .child(label)
                }),
            );
        let text_size_row = row(
            IconName::TextB,
            "Text size",
            "Interface and chat text",
            size_picker,
            t,
        );

        group(
            Some("Appearance"),
            vec![
                mode_picker.into_any_element(),
                oled_row.into_any_element(),
                text_size_row.into_any_element(),
            ],
            t,
        )
    }

    /// The App group: Haptic feedback and Framerate HUD toggles.
    fn app_group(t: &Theme, cx: &App) -> Div {
        let prefs = MobilePrefs::get(cx);
        let haptics_switch = div().debug_selector(|| "settings.haptics".into()).child(
            Switch::new("settings.haptics")
                .checked(prefs.haptics)
                .focus_ring(false)
                .accessibility_label("Haptic feedback")
                .on_change(move |enabled, window, cx| {
                    window.blur(cx);
                    let current = MobilePrefs::get(cx);
                    MobilePrefs::set(
                        MobilePrefs {
                            haptics: *enabled,
                            ..current
                        },
                        cx,
                    );
                    if *enabled {
                        haptic(Haptic::ToggleOn, cx);
                    }
                }),
        );
        let haptics_row = row(
            IconName::Sparkle,
            "Haptic feedback",
            "Vibrate on send and controls",
            haptics_switch,
            t,
        );

        let hud = Hud::get(cx);
        let fps_switch = div().debug_selector(|| "settings.frame-rate".into()).child(
            Switch::new("settings.frame-rate")
                .checked(hud.shown)
                .focus_ring(false)
                .accessibility_label("Show framerate")
                .on_change(move |shown, window, cx| {
                    window.blur(cx);
                    Hud::set(
                        Hud {
                            shown: *shown,
                            ..Hud::get(cx)
                        },
                        cx,
                    );
                    haptic(
                        if *shown {
                            Haptic::ToggleOn
                        } else {
                            Haptic::ToggleOff
                        },
                        cx,
                    );
                }),
        );
        let fps_row = row(
            IconName::Gauge,
            "Framerate",
            "Show an FPS overlay",
            fps_switch,
            t,
        );

        group(
            Some("App"),
            vec![haptics_row.into_any_element(), fps_row.into_any_element()],
            t,
        )
    }

    /// The About / Support group: this app's version, tagged Dev in the dev build, tap-to-copy
    /// diagnostic info, and an Update button when the Patchwork on the computer is newer.
    fn about_group(t: &Theme, cx: &App) -> Div {
        let progress = install::state(cx);
        let update = Update::now(cx);
        let detail_text = about_detail(&update, progress.as_ref());
        let detail_color = about_detail_color(&update, progress.as_ref(), t);
        let trailing: AnyElement = match update.release() {
            Some(_) if patchwork_mobile_shared::DEV_BUILD => icon(IconName::Copy, 16.)
                .text_color(t.text_subtle)
                .into_any_element(),
            Some(_) if install::busy(progress.as_ref()) => {
                let done = match progress {
                    Some(Progress::Downloading(done)) if done >= 0. => Some(done),
                    _ => None,
                };
                ProgressCircle::new("settings.update.progress")
                    .size(px(28.))
                    .color(t.accent)
                    .value(done.unwrap_or(0.) * 100.)
                    .loading(done.is_none())
                    .accessibility_label("Updating")
                    .into_any_element()
            }
            Some(release) => {
                let url = release.download_url.clone();
                let failed = matches!(progress, Some(Progress::Failed(_)));
                let button = Button::new("settings.update")
                    .h(px(TOUCH))
                    .px_4()
                    .rounded_full()
                    .label(if failed { "Try again" } else { "Update" })
                    .debug_selector(|| "settings.update".into())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        install::start(&url, cx);
                    });
                if update.is_required() {
                    button.primary()
                } else {
                    button.outline()
                }
                .into_any_element()
            }
            None => icon(IconName::Copy, 16.)
                .text_color(t.text_subtle)
                .into_any_element(),
        };
        let title = h_flex()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .truncate()
                    .child(format!("Patchwork for Android {VERSION}")),
            )
            .children(dev_tag(t));
        let version_row = div()
            .id("settings.version")
            .debug_selector(|| "settings.version".into())
            .cursor_pointer()
            .active(|r| r.bg(t.bg_hover))
            .on_click(|_, _, cx| {
                let text = version_copy_text(Session::get(cx).server.as_ref());
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                haptic(Haptic::Confirm, cx);
                overlay::toast("Version info copied", None, cx);
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .min_h(px(ROW_MIN_H))
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(icon(IconName::DeviceMobile, GLYPH).text_color(t.text))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(fs_md()))
                                    .text_color(t.text)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(detail_color)
                                    .child(detail_text),
                            ),
                    )
                    .child(div().flex_none().child(trailing)),
            );

        let rows = Self::desktop_row(t, cx)
            .into_iter()
            .chain([version_row.into_any_element()])
            .collect();
        group(Some("About"), rows, t)
    }

    /// The computer's Patchwork version and how its update stands, with what updates it from
    /// here, once the computer says.
    fn desktop_row(t: &Theme, cx: &App) -> Option<AnyElement> {
        let session = Session::get(cx);
        let server = session.server.as_ref()?;
        let update = session.desktop_update.as_ref()?;
        let (detail, color) = desktop_detail(update, session.desktop_update_error.as_deref(), t);
        let action = |label: &'static str| {
            Button::new("settings.desktop-update")
                .h(px(TOUCH))
                .px_4()
                .rounded_full()
                .outline()
                .label(label)
                .debug_selector(|| "settings.desktop-update".into())
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                    haptic(Haptic::Confirm, cx);
                    Session::install_desktop_update(cx);
                })
                .into_any_element()
        };
        let trailing = match &update.state {
            _ if !update.can_install => None,
            DesktopUpdateState::Checking => Some(
                ProgressCircle::new("settings.desktop-update.progress")
                    .size(px(28.))
                    .color(t.accent)
                    .loading(true)
                    .accessibility_label("Checking for updates")
                    .into_any_element(),
            ),
            DesktopUpdateState::Downloading {
                downloaded, total, ..
            } => {
                let done = total
                    .filter(|total| *total > 0)
                    .map(|total| *downloaded as f32 / total as f32);
                Some(
                    ProgressCircle::new("settings.desktop-update.progress")
                        .size(px(28.))
                        .color(t.accent)
                        .value(done.unwrap_or(0.) * 100.)
                        .loading(done.is_none())
                        .accessibility_label("Updating your computer")
                        .into_any_element(),
                )
            }
            DesktopUpdateState::Available { .. } => Some(action("Update")),
            DesktopUpdateState::Failed { .. } => Some(action("Try again")),
            DesktopUpdateState::Ready { .. } => Some(action("Restart")),
            DesktopUpdateState::Idle | DesktopUpdateState::UpToDate => None,
        };
        Some(
            h_flex()
                .id("settings.desktop")
                .debug_selector(|| "settings.desktop".into())
                .w_full()
                .min_w_0()
                .min_h(px(ROW_MIN_H))
                .gap_3()
                .px_4()
                .py_3()
                .child(icon(device_icon(&server.platform), GLYPH).text_color(t.text))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(fs_md()))
                                .text_color(t.text)
                                .child(format!("Patchwork on your computer {}", server.version)),
                        )
                        .child(div().text_size(px(fs_sm())).text_color(color).child(detail)),
                )
                .children(trailing.map(|trailing| div().flex_none().child(trailing)))
                .into_any_element(),
        )
    }

    /// Standalone danger card at the bottom for unpairing this phone, matching Claude's Sign Out
    /// card. Always works even when the protocol is incompatible.
    fn this_phone(&self, t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        let confirm = (self.confirm == Confirm::ThisPhone).then(|| {
            Self::confirmation(
                "This phone forgets the Patchwork, and the Patchwork stops letting it in. \
                 To use it again, pair with a new code"
                    .to_string(),
                t,
                cx,
            )
        });
        let button = div()
            .id("settings.unpair-this-phone")
            .debug_selector(|| "settings.unpair-this-phone".into())
            .cursor_pointer()
            .active(|row| row.bg(t.bg_hover))
            .on_click(cx.listener(|this, _, _, cx| this.ask(Confirm::ThisPhone, cx)))
            .child(
                h_flex()
                    .w_full()
                    .min_h(px(ROW_MIN_H))
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(icon(IconName::Plugs, GLYPH).text_color(t.danger))
                    .child(
                        div()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.danger)
                            .child("Unpair this phone"),
                    ),
            );
        let mut rows = vec![button.into_any_element()];
        rows.extend(confirm.map(IntoElement::into_any_element));
        group(None, rows, t)
    }

    /// The Paired devices sub-page: lists every paired device with its persisted capability badge
    /// and a compatibility-gated Unpair button.
    fn devices_subpage(&self, t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        let session = Session::get(cx);
        let store = session.devices.clone();
        let mine: Vec<bool> = store
            .list
            .iter()
            .map(|d| session.connection.is_this_device(d))
            .collect();
        let now = now_ms();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (device, this) in store.list.iter().zip(mine) {
            let trailing: AnyElement = if this {
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(t.bg_hover)
                    .text_size(px(fs_xs()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_muted)
                    .child("This phone")
                    .into_any_element()
            } else {
                let id = device.id.clone();
                let selector = format!("settings.unpair:{}", device.id);
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .cursor_pointer()
                    .min_h(px(TOUCH))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(fs_sm()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.danger)
                    .active(|b| b.opacity(0.6))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if compat::gate("unpair other devices", Features::DEVICES, window, cx) {
                            this.ask(Confirm::Device(id.clone()), cx);
                        }
                    }))
                    .child("Unpair")
                    .into_any_element()
            };
            let lines = detail_lines(device, now);
            rows.push(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .px_4()
                    .py_3()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(icon(device_icon(&device.platform), GLYPH).text_color(t.text))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(fs_md()))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(device.name.clone()),
                            )
                            .child(div().flex_none().child(trailing)),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .pl(px(GLYPH + 12.))
                            .gap_0p5()
                            .children(lines.into_iter().map(|line| note(line, t))),
                    )
                    .into_any_element(),
            );
            if self.confirm == Confirm::Device(device.id.clone()) {
                rows.push(
                    Self::confirmation(
                        format!(
                            "{} stops reaching this Patchwork at once. To use it again, pair it \
                             with a new code",
                            device.name
                        ),
                        t,
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        if rows.is_empty() {
            let text = if let Some(error) = &store.error {
                explain(error)
            } else if store.loaded {
                "No devices are paired".to_string()
            } else {
                "Loading devices".to_string()
            };
            rows.push(div().p_4().child(note(text, t)).into_any_element());
        } else if let Some(error) = &store.error {
            rows.push(
                div()
                    .px_4()
                    .pb_3()
                    .child(note(explain(error), t))
                    .into_any_element(),
            );
        }
        v_flex()
            .gap_4()
            .px_3()
            .pt_2()
            .pb_6()
            .children(compat::banner(t, cx))
            .child(group(Some("Devices on this Patchwork"), rows, t))
            .child(self.this_phone(t, cx))
    }

    /// The Capabilities sub-page: shows local vs computer protocol versions, compatibility
    /// verdict, raw negotiated bitmask, and a per-feature checklist for every bit in
    /// [`Features::ALL_NAMED`].
    fn capabilities_subpage(t: &Theme, cx: &App) -> Div {
        let local = Capabilities::current();
        let server = Session::get(cx).server.as_ref();
        let local_bits = local.effective_features();

        let (peer_value, verdict_label, verdict_surface, verdict_ink, negotiated_hex) = match server
        {
            Some(info) => {
                let peer_bits = info.capabilities.effective_features();
                let negotiated = local.negotiated_features(info.capabilities);
                let (label, surface, ink) = match local.check(info.capabilities) {
                    Compatibility::Compatible => ("Compatible", t.success_soft(), t.success),
                    Compatibility::LocalTooOld { .. } => {
                        ("App update required", t.warning_soft, t.warning)
                    }
                    Compatibility::PeerTooOld { .. } => {
                        ("Computer too old", t.warning_soft, t.warning)
                    }
                };
                (
                    format!(
                        "{} \u{b7} v{} (min v{}) \u{b7} {:#x}",
                        info.version,
                        info.capabilities.current.0,
                        info.capabilities.min.0,
                        peer_bits.bits(),
                    ),
                    label,
                    surface,
                    ink,
                    format!("{:#x}", negotiated.bits()),
                )
            }
            None => (
                "Not loaded".to_string(),
                "Checking",
                t.bg_hover,
                t.text_muted,
                "\u{2014}".to_string(),
            ),
        };

        let summary_rows = vec![
            row(
                IconName::DeviceMobile,
                "This phone",
                format!(
                    "{VERSION} \u{b7} v{} (min v{}) \u{b7} {:#x}",
                    local.current.0,
                    local.min.0,
                    local_bits.bits(),
                ),
                div(),
                t,
            )
            .into_any_element(),
            row(IconName::Desktop, "Computer", peer_value, div(), t).into_any_element(),
            row(
                IconName::ShieldCheck,
                "Negotiated bitmask",
                format!("Active mask {negotiated_hex}"),
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(verdict_surface)
                    .text_size(px(fs_xs()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(verdict_ink)
                    .child(verdict_label),
                t,
            )
            .into_any_element(),
        ];

        let feature_rows: Vec<AnyElement> = Features::ALL_NAMED
            .iter()
            .enumerate()
            .map(|(idx, (bit, name))| {
                let local_has = local_bits.contains(*bit);
                let peer_has = server.map(|info| info.has_feature(*bit));
                let (status, bg, fg) = match (local_has, peer_has) {
                    (true, Some(true)) => ("Active", t.success_soft(), t.success),
                    (true, Some(false)) => ("Phone only", t.warning_soft, t.warning),
                    (false, Some(true)) => ("Computer only", t.bg_hover, t.text_muted),
                    (false, Some(false)) => ("Unavailable", t.bg_hover, t.text_muted),
                    (_, None) => ("Unknown", t.bg_hover, t.text_muted),
                };
                h_flex()
                    .w_full()
                    .min_w_0()
                    .min_h(px(ROW_MIN_H))
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(fs_md()))
                                    .text_color(t.text)
                                    .child(*name),
                            )
                            .child(note(format!("Bit {idx} ({:#x})", bit.bits()), t)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(bg)
                            .text_size(px(fs_xs()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(status),
                    )
                    .into_any_element()
            })
            .collect();

        v_flex()
            .gap_4()
            .px_3()
            .pt_2()
            .pb_6()
            .children(compat::banner(t, cx))
            .child(group(Some("Protocol"), summary_rows, t))
            .child(group(Some("Features"), feature_rows, t))
    }

    /// The line under a tapped Unpair: what happens, then Cancel and Unpair.
    fn confirmation(text: String, t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        v_flex().gap_3().p_4().child(note(text, t)).child(
            h_flex()
                .gap_3()
                .child(
                    Button::new("settings.confirm.cancel")
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Cancel")
                        .debug_selector(|| "settings.confirm.cancel".into())
                        .on_click(cx.listener(|this, _, _, cx| this.ask(Confirm::Nothing, cx))),
                )
                .child(
                    Button::new("settings.confirm.unpair")
                        .danger()
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Unpair")
                        .debug_selector(|| "settings.confirm.unpair".into())
                        .on_click(cx.listener(|this, _, window, cx| this.unpair(window, cx))),
                ),
        )
    }
    /// Renders one complete Settings page (`top_bar` + scrollable content) so Root and an active
    /// or leaving sub-page can animate smoothly past each other.
    fn render_page(&self, page: Page, t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        let (title, left, scroll_id) = match page {
            Page::Root => (
                "Settings",
                lead_button("settings.back", self.menu, t, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        cx.emit(if this.menu {
                            SettingsEvent::Menu
                        } else {
                            SettingsEvent::Back
                        });
                    },
                )),
                "settings.root",
            ),
            Page::Devices => (
                "Paired devices",
                back_button("settings.subpage.back", t, cx)
                    .debug_selector(|| "settings.subpage.back".into())
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                "settings.devices",
            ),
            Page::Capabilities => (
                "Capabilities",
                back_button("settings.subpage.back", t, cx)
                    .debug_selector(|| "settings.subpage.back".into())
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                "settings.capabilities",
            ),
        };

        let body = match page {
            Page::Root => v_flex()
                .gap_4()
                .px_3()
                .pt_2()
                .pb_6()
                .child(Self::computer(t, cx))
                .children(compat::banner(t, cx))
                .child(Self::connection_group(t, cx))
                .child(Self::appearance_group(t, cx))
                .child(Self::app_group(t, cx))
                .child(Self::about_group(t, cx)),
            Page::Devices => self.devices_subpage(t, cx),
            Page::Capabilities => Self::capabilities_subpage(t, cx),
        };

        v_flex()
            .size_full()
            .bg(t.bg_app)
            .child(top_bar(left, title, t))
            .child(
                div()
                    .id(scroll_id)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(body),
            )
    }
}

impl EventEmitter<SettingsEvent> for SettingsScreen {}

impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let safe = window.insets().effective();
        let width = f32::from(window.viewport_size().width - safe.left - safe.right).max(1.);
        let frame = self.slide.frame(self.page, Instant::now());
        if frame.moving {
            window.request_animation_frame();
        }

        match frame.overlay {
            None => div()
                .id("settings.layer.root")
                .size_full()
                .child(self.render_page(Page::Root, &t, cx))
                .into_any_element(),
            Some(subpage) if !frame.moving && frame.pos <= 0. => div()
                .id("settings.layer.subpage")
                .size_full()
                .child(self.render_page(subpage, &t, cx))
                .into_any_element(),
            Some(subpage) => {
                let offset = frame.pos * width;
                let cover = (1. - frame.pos).clamp(0., 1.);
                div()
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("settings.layer.root")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .w_full()
                            .left(px(-cover * width * SUBPAGE_PARALLAX))
                            .child(self.render_page(Page::Root, &t, cx)),
                    )
                    .child(
                        div()
                            .id("settings.subpage.scrim")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .bg(gpui::black().opacity(SUBPAGE_SCRIM * cover)),
                    )
                    .child(
                        div()
                            .id("settings.layer.subpage")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .w_full()
                            .left(px(offset))
                            .bg(t.bg_app)
                            .occlude()
                            .shadow(vec![BoxShadow {
                                color: gpui::black().opacity(0.35 * cover),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(24.),
                                spread_radius: px(0.),
                                inset: false,
                            }])
                            .child(self.render_page(subpage, &t, cx)),
                    )
                    .into_any_element()
            }
        }
    }
}

/// The bar at the top, matching Claude's centered-title top bar with a balanced right spacer.
fn top_bar(left: impl IntoElement, title: &'static str, t: &Theme) -> Div {
    h_flex()
        .flex_none()
        .px_3()
        .pt_3()
        .pb_2()
        .gap_2()
        .items_center()
        .child(left)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_center()
                .text_size(px(BAR_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child(title),
        )
        // As wide as the button, so the title stays centered in the window.
        .child(div().flex_none().size(px(TOUCH)))
}

/// A grouped section: optional quiet label, then a 16dp rounded card with a 1px hairline border
/// and 1px hairline separators between rows, matching Claude's settings cards.
fn group(label: Option<&'static str>, rows: Vec<AnyElement>, t: &Theme) -> Div {
    let mut items = Vec::with_capacity(rows.len() * 2);
    for (idx, row) in rows.into_iter().enumerate() {
        if idx > 0 {
            items.push(div().w_full().h(px(1.)).bg(t.border).into_any_element());
        }
        items.push(row);
    }
    let card = v_flex()
        .rounded(px(CARD_RADIUS))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .children(items);
    v_flex()
        .gap_2()
        .children(label.map(|label| section_label(label, t)))
        .child(card)
}

/// A group's label, inset 12px from the card edge.
fn section_label(text: &'static str, t: &Theme) -> Div {
    div()
        .px_3()
        .text_size(px(fs_sm()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text_muted)
        .child(text)
}

/// One non-interactive settings row: leading glyph, title + optional subtitle, and trailing slot.
fn row(
    glyph: IconName,
    title: impl IntoElement,
    detail: impl Into<SharedString>,
    trailing: impl IntoElement,
    t: &Theme,
) -> Div {
    let detail: SharedString = detail.into();
    h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(ROW_MIN_H))
        .gap_3()
        .px_4()
        .py_3()
        .child(icon(glyph, GLYPH).text_color(t.text))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(title),
                )
                .children((!detail.is_empty()).then(|| note(detail, t).truncate())),
        )
        .child(div().flex_none().child(trailing))
}

/// One tappable settings row (for sub-page navigation or instant actions).
fn interactive_row(
    id: &'static str,
    glyph: IconName,
    title: impl IntoElement,
    detail: impl Into<SharedString>,
    trailing: impl IntoElement,
    t: &Theme,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .cursor_pointer()
        .active(|r| r.bg(t.bg_hover))
        .child(row(glyph, title, detail, trailing, t))
}

/// Trailing value text + `CaretRight` chevron for rows that push a sub-page.
fn chevron_trailing(value: Option<String>, tint: Hsla, t: &Theme) -> Div {
    h_flex()
        .gap_1p5()
        .items_center()
        .children(value.map(|v| {
            div()
                .text_size(px(fs_sm()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tint)
                .child(v)
        }))
        .child(icon(IconName::CaretRight, 16.).text_color(t.text_subtle))
}

/// One tile in Claude's 3-tile visual preview Color mode selector (`System`, `Light`, `Dark`).
fn color_mode_tile(mode: ColorMode, prefs: MobilePrefs, t: &Theme) -> gpui::Stateful<Div> {
    let selected = prefs.color_mode == mode;
    let light = Theme::light();
    let dark = if prefs.oled {
        Theme::oled()
    } else {
        Theme::dark()
    };
    // GPUI's `overflow_hidden()` clips to a rectangle rather than a rounded path, so give each
    // preview surface the exact concentric corner radius inside the 12px outer frame (2px border +
    // 2px padding = 8px inner radius) so square corners never poke past the border.
    let inner_radius = px(8.);
    let preview = match mode {
        ColorMode::System => h_flex()
            .w_full()
            .h(px(58.))
            .child(mini_preview(&light, true).rounded_l(inner_radius))
            .child(mini_preview(&dark, true).rounded_r(inner_radius)),
        ColorMode::Light => div()
            .w_full()
            .h(px(58.))
            .child(mini_preview(&light, false).rounded(inner_radius)),
        ColorMode::Dark => div()
            .w_full()
            .h(px(58.))
            .child(mini_preview(&dark, false).rounded(inner_radius)),
    };
    let badge = selected.then(|| {
        div()
            .absolute()
            .right(px(5.))
            .bottom(px(5.))
            .size(px(18.))
            .rounded_full()
            .bg(t.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(IconName::Check, 11.).text_color(t.text_on_accent))
    });
    let id = match mode {
        ColorMode::System => "settings.theme.system",
        ColorMode::Light => "settings.theme.light",
        ColorMode::Dark => "settings.theme.dark",
    };
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_1()
        .min_w_0()
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            let current = MobilePrefs::get(cx);
            if current.color_mode != mode {
                MobilePrefs::apply(
                    MobilePrefs {
                        color_mode: mode,
                        ..current
                    },
                    window,
                    cx,
                );
                haptic(Haptic::SegmentTick, cx);
            }
        })
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .items_center()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .rounded(px(12.))
                        .p(px(2.))
                        .border_2()
                        .border_color(if selected { t.accent } else { t.border })
                        .child(preview)
                        .children(badge),
                )
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if selected {
                            t.accent_text
                        } else {
                            t.text_muted
                        })
                        .child(mode.label()),
                ),
        )
}

/// Miniature chat-window skeleton rendered inside a color mode preview tile.
fn mini_preview(sample: &Theme, half: bool) -> Div {
    v_flex()
        .flex_1()
        .h_full()
        .bg(sample.bg_app)
        .p(px(6.))
        .gap(px(5.))
        .justify_between()
        .child(
            v_flex()
                .gap(px(4.))
                .child(
                    div()
                        .h(px(6.))
                        .w(if half { px(18.) } else { px(32.) })
                        .rounded_full()
                        .bg(sample.text.opacity(0.65)),
                )
                .child(
                    div()
                        .h(px(5.))
                        .w(if half { px(14.) } else { px(44.) })
                        .rounded_full()
                        .bg(sample.text_muted.opacity(0.45)),
                ),
        )
        .child(
            div()
                .h(px(10.))
                .w_full()
                .rounded(px(4.))
                .bg(sample.bg_panel)
                .border_1()
                .border_color(sample.border),
        )
}

/// Quiet small text.
fn note(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .child(text.into())
}

/// The glyph for a device on `platform`: a phone, a browser, or a computer.
fn device_icon(platform: &str) -> IconName {
    match platform {
        "android" | "ios" => IconName::DeviceMobile,
        "web" => IconName::Globe,
        "linux" | "macos" | "darwin" | "windows" | "win32" => IconName::Laptop,
        _ => IconName::Devices,
    }
}

/// The stacked detail lines under a paired device's name: what it said it is (model, OS, app
/// version), its persisted capability summary when recorded, and when it was last seen, as of
/// `now`.
fn detail_lines(device: &Device, now: u64) -> Vec<String> {
    let mut lines = Vec::with_capacity(5);
    if let Some(model) = device
        .about
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(model.to_string());
    }
    if let Some(os) = device
        .about
        .os
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(os.to_string());
    }
    if let Some(version) = device
        .about
        .app_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(format!("Patchwork {version}"));
    }
    if let Some(cap) = capability_badge(device.capabilities) {
        lines.push(cap);
    }
    lines.push(seen(device, now));
    lines
}

/// Short summary of a paired device's persisted [`Capabilities`], if any were reported.
fn capability_badge(capabilities: Option<Capabilities>) -> Option<String> {
    let caps = capabilities?;
    if caps.current.0 == 0 {
        return Some("Legacy protocol".to_string());
    }
    let count = caps.effective_features().count();
    let label = if count == 1 { "feature" } else { "features" };
    Some(format!("Protocol v{} ({count} {label})", caps.current.0))
}

/// When `device` was last seen, or else when it was paired, as of `now`.
fn seen(device: &Device, now: u64) -> String {
    let ms = |at: i64| u64::try_from(at).unwrap_or(0);
    match device.last_seen_at {
        Some(at) => format!("Last seen {}", short_ms(ms(at), now)),
        None => format!("Paired {}", short_ms(ms(device.created_at), now)),
    }
}

/// `error` as the devices group words it. An older Patchwork lets only itself list and unpair
/// devices, so its refusal says where to do it instead.
fn explain(error: &str) -> String {
    if error.contains("may not call") {
        "The Patchwork on your computer is too old to manage devices from the phone. Update it, \
         or unpair devices in its Settings \u{203a} Devices"
            .to_string()
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{BorrowAppContext as _, TestAppContext, VisualTestContext};
    use patchwork_client::{AppRelease, Capabilities, CapabilityVersion, Features, Session};
    use patchwork_design_theme::icons::IconName;
    use patchwork_design_theme::Theme;
    use patchwork_protocol::app::ServerInfo;
    use patchwork_protocol::devices::{Device, DeviceAbout};

    use super::{
        Confirm, Page, SUBPAGE_SLIDE_DURATION, SettingsScreen, SettingsSession, SubpageFrame,
        SubpageSlide, Update, desktop_detail, detail_lines, device_icon, explain, seen, standard,
    };
    use patchwork_protocol::app::{DesktopUpdate, DesktopUpdateState};

    fn caps(current: u32, min: u32, features: Features) -> Capabilities {
        Capabilities {
            current: CapabilityVersion(current),
            min: CapabilityVersion(min),
            features,
        }
    }

    fn server(version: &str, capabilities: Capabilities) -> ServerInfo {
        ServerInfo {
            version: version.into(),
            platform: "linux".into(),
            home_dir: None,
            data_dir: std::path::PathBuf::new(),
            capabilities,
        }
    }

    fn device(id: &str, last_seen_at: Option<i64>) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            platform: "android".into(),
            scopes: Vec::new(),
            created_at: 1_000,
            last_seen_at,
            token_hint: String::new(),
            about: DeviceAbout::default(),
            capabilities: None,
        }
    }

    #[gpui::test]
    fn settings_session_tracks_displayed_state(cx: &mut TestAppContext) {
        cx.update(|cx| {
            Session::init(cx);
            let state = SettingsSession::new(Session::get(cx));
            assert!(state.matches(Session::get(cx)));
            cx.update_global::<Session, _>(|session, _| {
                session.devices.list.push(device("phone", None));
            });
            assert!(!state.matches(Session::get(cx)));
            let state = SettingsSession::new(Session::get(cx));
            cx.update_global::<Session, _>(|session, _| {
                session.connection.error = Some("Reconnecting".into());
            });
            assert!(!state.matches(Session::get(cx)));
        });
    }

    #[test]
    fn a_device_shows_when_it_was_last_seen_or_else_paired() {
        let now = 1_000;
        assert!(seen(&device("a", Some(1_000)), now).starts_with("Last seen "));
        assert!(seen(&device("a", None), now).starts_with("Paired "));
    }

    #[test]
    fn a_device_shows_what_it_said_it_is_and_its_capabilities_before_when_it_was_seen() {
        let now = 1_000;
        let mut phone = device("a", Some(1_000));
        let minimal = detail_lines(&phone, now);
        assert_eq!(minimal.len(), 1);
        assert!(minimal[0].starts_with("Last seen "));

        phone.about = DeviceAbout {
            model: Some("Samsung SM-S926U".into()),
            os: Some("Android 16".into()),
            app_version: Some("26.12.0".into()),
        };
        phone.capabilities = Some(Capabilities::current());
        let lines = detail_lines(&phone, now);
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert_eq!(lines[0], "Samsung SM-S926U");
        assert_eq!(lines[1], "Android 16");
        assert_eq!(lines[2], "Patchwork 26.12.0");
        assert_eq!(
            lines[3],
            format!("Protocol v1 ({} features)", Features::ALL_CURRENT.count())
        );
        assert!(lines[4].starts_with("Last seen "), "{}", lines[4]);
    }

    #[test]
    fn update_distinguishes_optional_required_and_compatible_states() {
        let local = caps(2, 2, Features::ALL_CURRENT);
        assert_eq!(Update::of("26.12.7", None, local), Update::Unknown);
        assert_eq!(
            Update::of(
                "26.12.7",
                Some(&server("26.12.7", caps(2, 1, Features::ALL_CURRENT))),
                local
            ),
            Update::UpToDate
        );
        // Compatible newer computer offers an optional update to its release.
        let optional = Update::of(
            "26.12.7",
            Some(&server("26.12.9", caps(3, 1, Features::ALL_CURRENT))),
            local,
        );
        assert_eq!(optional, Update::Available(AppRelease::of("26.12.9")));
        assert!(!optional.is_required());
        assert_eq!(
            optional.detail(),
            "Update available \u{b7} your computer has 26.12.9"
        );

        // Breaking bump on computer requires an update.
        let required = Update::of(
            "26.12.7",
            Some(&server("26.13.0", caps(4, 3, Features::ALL_CURRENT))),
            local,
        );
        assert_eq!(
            required,
            Update::Required {
                release: Some(AppRelease::of("26.13.0")),
                desktop: "26.13.0".into(),
            }
        );
        assert!(required.is_required());
        assert_eq!(
            required.detail(),
            "Update required \u{b7} your computer has 26.13.0"
        );

        // Compatible older computer does not nag to match or offer a downgrade.
        let older = Update::of(
            "26.12.9",
            Some(&server("26.12.7", caps(2, 1, Features::ALL_CURRENT))),
            local,
        );
        assert_eq!(older, Update::DesktopOlder("26.12.7".into()));
        assert_eq!(older.release(), None);
        assert_eq!(
            older.detail(),
            "Compatible \u{b7} your computer has 26.12.7"
        );

        // Legacy or incompatible older computer asks to update desktop.
        let too_old = Update::of(
            "26.12.7",
            Some(&server("26.12.6", Capabilities::LEGACY)),
            local,
        );
        assert_eq!(too_old, Update::DesktopTooOld("26.12.6".into()));
        assert_eq!(too_old.release(), None);
        assert_eq!(
            too_old.detail(),
            "Your computer has 26.12.6. Update Patchwork there to keep talking"
        );
    }

    #[test]
    fn each_platform_has_its_glyph() {
        assert_eq!(device_icon("android"), IconName::DeviceMobile);
        assert_eq!(device_icon("web"), IconName::Globe);
        assert_eq!(device_icon("linux"), IconName::Laptop);
        assert_eq!(device_icon("toaster"), IconName::Devices);
    }

    #[test]
    fn an_older_patchworks_refusal_says_where_to_unpair_instead() {
        assert!(
            explain("This device's token may not call auth.devices")
                .contains("Settings \u{203a} Devices")
        );
        assert_eq!(explain("Connection refused"), "Connection refused");
    }

    #[test]
    fn standard_curve_matches_endpoints_and_monotonicity() {
        assert_eq!(standard(0.), 0.);
        assert_eq!(standard(1.), 1.);
        let early = standard(0.25);
        let mid = standard(0.5);
        let late = standard(0.75);
        assert!(0. < early && early < mid && mid < late && late < 1.);
        // Fast-out-slow-in covers well over half the distance by halfway through the duration.
        assert!(mid > 0.75, "expected fast start at t=0.5, got {mid}");
    }

    #[test]
    fn subpage_slide_enters_reverses_and_leaves_cleanly() {
        let mut slide = SubpageSlide::default();
        let t0 = Instant::now();
        assert_eq!(
            slide.frame(Page::Root, t0),
            SubpageFrame {
                overlay: None,
                pos: 0.,
                moving: false,
            }
        );

        // Push Paired devices: starts at right edge (1.0), moves left toward 0.0, then settles.
        slide.enter(Page::Devices, t0);
        let start = slide.frame(Page::Devices, t0);
        assert_eq!(start.overlay, Some(Page::Devices));
        assert!(start.moving);
        assert!((start.pos - 1.).abs() < 1e-4);

        let mid = slide.frame(Page::Devices, t0 + SUBPAGE_SLIDE_DURATION / 2);
        assert_eq!(mid.overlay, Some(Page::Devices));
        assert!(mid.moving);
        assert!(mid.pos > 0. && mid.pos < 0.5);

        // Mid-flight pop reverses smoothly from `mid.pos` back toward 1.0 without jumping.
        let t_rev = t0 + SUBPAGE_SLIDE_DURATION / 2;
        slide.leave(Page::Devices, t_rev);
        let rev_start = slide.frame(Page::Root, t_rev);
        assert_eq!(rev_start.overlay, Some(Page::Devices));
        assert!(rev_start.moving);
        assert!((rev_start.pos - mid.pos).abs() < 1e-4);

        let rev_mid = slide.frame(Page::Root, t_rev + SUBPAGE_SLIDE_DURATION / 2);
        assert_eq!(rev_mid.overlay, Some(Page::Devices));
        assert!(rev_mid.moving);
        assert!(rev_mid.pos > mid.pos && rev_mid.pos < 1.);

        // Once the slide finishes, the overlay disappears and Root sits at rest.
        let done = slide.frame(
            Page::Root,
            t_rev + SUBPAGE_SLIDE_DURATION + Duration::from_millis(5),
        );
        assert_eq!(
            done,
            SubpageFrame {
                overlay: None,
                pos: 0.,
                moving: false,
            }
        );
    }

    fn settle_subpage(cx: &mut VisualTestContext) {
        std::thread::sleep(SUBPAGE_SLIDE_DURATION + Duration::from_millis(40));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn subpages_and_unpair_confirmations_work(cx: &mut TestAppContext) {
        let (window, screen) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            cx.update_global::<Session, _>(|session, _| {
                session.server = Some(server("26.12.7", Capabilities::current()));
                session.devices.list = vec![device("laptop", None)];
                session.devices.loaded = true;
            });
            let options = gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds {
                    origin: gpui::Point::default(),
                    size: gpui::size(gpui::px(420.), gpui::px(1400.)),
                })),
                ..gpui::WindowOptions::default()
            };
            gpui::open_window(options, cx, |_, cx| {
                gpui::AppContext::new(cx, SettingsScreen::new)
            })
            .expect("a test window")
        });
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.run_until_parked();
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::none());
            cx.run_until_parked();
        };

        // Root Settings no longer shows Unpair this phone; it lives inside Paired devices.
        assert!(visual.debug_bounds("settings.unpair-this-phone").is_none());

        // Open Paired devices sub-page: animates in, then settles so controls are interactive.
        assert!(!screen.read_with(&visual, |s, _| s.in_subpage()));
        click(&mut visual, "settings.nav.devices");
        assert_eq!(screen.read_with(&visual, |s, _| s.page), Page::Devices);
        assert!(screen.read_with(&visual, |s, _| s.in_subpage()));
        assert!(screen.read_with(&visual, |s, _| s.slide.motion.is_some()));
        settle_subpage(&mut visual);
        assert!(screen.read_with(&visual, |s, _| s.slide.motion.is_none()));

        click(&mut visual, "settings.unpair:laptop");
        assert_eq!(
            screen.read_with(&visual, |s, _| s.confirm.clone()),
            Confirm::Device("laptop".into())
        );
        click(&mut visual, "settings.confirm.cancel");
        assert_eq!(
            screen.read_with(&visual, |s, _| s.confirm.clone()),
            Confirm::Nothing
        );

        // Return to root (slides out), then open Capabilities sub-page and go back.
        click(&mut visual, "settings.subpage.back");
        assert_eq!(screen.read_with(&visual, |s, _| s.page), Page::Root);
        assert!(screen.read_with(&visual, |s, _| s.slide.motion.is_some()));
        settle_subpage(&mut visual);
        click(&mut visual, "settings.nav.capabilities");
        assert_eq!(screen.read_with(&visual, |s, _| s.page), Page::Capabilities);
        settle_subpage(&mut visual);
        click(&mut visual, "settings.subpage.back");
        assert_eq!(screen.read_with(&visual, |s, _| s.page), Page::Root);
        settle_subpage(&mut visual);

        // Unpairing this phone inside Paired devices forgets the Patchwork and starts over.
        click(&mut visual, "settings.nav.devices");
        settle_subpage(&mut visual);
        click(&mut visual, "settings.unpair-this-phone");
        assert_eq!(
            screen.read_with(&visual, |s, _| s.confirm.clone()),
            Confirm::ThisPhone
        );
        click(&mut visual, "settings.confirm.unpair");
        assert_eq!(
            screen.read_with(&visual, |s, _| s.confirm.clone()),
            Confirm::Nothing
        );
        visual.read(|cx| assert!(Session::get(cx).devices.list.is_empty()));
    }

    #[gpui::test]
    fn unpairing_another_device_is_blocked_when_devices_feature_bit_is_missing(
        cx: &mut TestAppContext,
    ) {
        if patchwork_mobile_shared::DEV_BUILD {
            return;
        }
        let _overlay = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            cx.update_global::<Session, _>(|session, _| {
                // Computer supports v1 chats, but does NOT advertise Features::DEVICES.
                session.server = Some(server("26.12.7", caps(1, 1, Features::CHATS)));
                session.devices.list = vec![device("laptop", None)];
                session.devices.loaded = true;
            });
            gpui::AppContext::new(cx, patchwork_mobile_shared::Overlay::new)
        });
        let (screen, cx) = cx.add_window_view(|_, cx| SettingsScreen::new(cx));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::none());
            cx.run_until_parked();
        };
        click(cx, "settings.nav.devices");
        settle_subpage(cx);
        click(cx, "settings.unpair:laptop");
        // Blocked by compatibility gate: confirmation did NOT open, overlay dialog opened instead.
        assert_eq!(
            screen.read_with(cx, |s, _| s.confirm.clone()),
            Confirm::Nothing
        );
        cx.read(|cx| assert!(patchwork_mobile_shared::overlay::is_open(cx)));
    }

    #[gpui::test]
    fn toggles_do_not_stay_focused_after_tapping(cx: &mut TestAppContext) {
        let (window, _screen) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            let options = gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds {
                    origin: gpui::Point::default(),
                    size: gpui::size(gpui::px(420.), gpui::px(1400.)),
                })),
                ..gpui::WindowOptions::default()
            };
            gpui::open_window(options, cx, |_, cx| {
                gpui::AppContext::new(cx, SettingsScreen::new)
            })
            .expect("a test window")
        });
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.run_until_parked();
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::none());
            cx.run_until_parked();
        };

        let oled_before = visual.read(|cx| super::MobilePrefs::get(cx).oled);
        click(&mut visual, "settings.oled");
        visual.update(|window, cx| {
            assert_eq!(super::MobilePrefs::get(cx).oled, !oled_before);
            assert!(window.focused(cx).is_none(), "oled switch stayed focused");
        });

        let haptics_before = visual.read(|cx| super::MobilePrefs::get(cx).haptics);
        click(&mut visual, "settings.haptics");
        visual.update(|window, cx| {
            assert_eq!(super::MobilePrefs::get(cx).haptics, !haptics_before);
            assert!(
                window.focused(cx).is_none(),
                "haptics switch stayed focused"
            );
        });

        let fps_before = visual.read(|cx| super::Hud::get(cx).shown);
        click(&mut visual, "settings.frame-rate");
        visual.update(|window, cx| {
            assert_eq!(super::Hud::get(cx).shown, !fps_before);
            assert!(
                window.focused(cx).is_none(),
                "frame-rate switch stayed focused after toggling on"
            );
        });
        click(&mut visual, "settings.frame-rate");
        visual.update(|window, cx| {
            assert_eq!(super::Hud::get(cx).shown, fps_before);
            assert!(
                window.focused(cx).is_none(),
                "frame-rate switch stayed focused after toggling off"
            );
        });
    }

    #[test]
    fn update_offers_the_newest_release_even_when_the_computer_is_older() {
        let local = caps(2, 2, Features::ALL_CURRENT);
        let older = Update::of(
            "26.12.9",
            Some(&server("26.12.7", caps(2, 1, Features::ALL_CURRENT))),
            local,
        );
        assert_eq!(
            older.clone().or_newer("26.12.9", Some("26.12.11")),
            Update::Newer(AppRelease::of("26.12.11"))
        );
        assert_eq!(older.clone().or_newer("26.12.9", Some("26.12.9")), older);
        assert_eq!(older.clone().or_newer("26.12.9", None), older);

        let same = Update::of(
            "26.12.9",
            Some(&server("26.12.9", caps(2, 1, Features::ALL_CURRENT))),
            local,
        )
        .or_newer("26.12.9", Some("26.12.11"));
        assert_eq!(same.detail(), "Update available \u{b7} 26.12.11");
        assert_eq!(same.release(), Some(&AppRelease::of("26.12.11")));

        let newer_desktop = Update::of(
            "26.12.9",
            Some(&server("26.12.10", caps(2, 1, Features::ALL_CURRENT))),
            local,
        );
        assert_eq!(
            newer_desktop.clone().or_newer("26.12.9", Some("26.12.11")),
            newer_desktop
        );
    }

    #[test]
    fn desktop_detail_follows_the_computers_update() {
        let t = Theme::dark();
        let update = |can_install, state| DesktopUpdate { can_install, state };
        let downloading = update(
            true,
            DesktopUpdateState::Downloading {
                version: "26.12.11".into(),
                downloaded: 25,
                total: Some(100),
            },
        );
        assert_eq!(
            desktop_detail(&downloading, None, &t).0,
            "Downloading 26.12.11 \u{b7} 25%"
        );
        let available = DesktopUpdateState::Available {
            version: "26.12.11".into(),
        };
        assert_eq!(
            desktop_detail(&update(true, available.clone()), None, &t).0,
            "Update available \u{b7} 26.12.11"
        );
        assert_eq!(
            desktop_detail(&update(false, available), None, &t).0,
            "26.12.11 is out \u{b7} update Patchwork on your computer"
        );
        assert_eq!(
            desktop_detail(&downloading, Some("Replies are still running"), &t),
            ("Replies are still running".to_string(), t.danger)
        );
    }
}
