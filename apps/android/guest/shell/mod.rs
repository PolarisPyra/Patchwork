//! The app's root: which screen shows, the menu over it, and the loop that turns what Java
//! reports into actions and each change into a frame for Java.

mod overlays;
mod routes;

use std::cell::Cell;
use std::collections::HashSet;

use gpui::{App, Subscription, WindowAppearance};
use loom_android::{HostEvent, Surface};
use loom_core::Element;
use patchwork_client::{Features, Pairing, Session};
use patchwork_ui::theme;
use crate::shared::prefs::MobilePrefs;
use crate::shared::{Haptic, haptic};
use patchwork_protocol::chats::ChatStatus;

pub(crate) use overlays::{Confirm, Menu, MenuItem, Toast};
use overlays::PendingPopup;
pub(crate) use routes::Place;

use crate::device::phone;
use crate::screens::{self, Screens};
use crate::ui::{self, Cx, Ui as _, depth};

/// A screen the phone can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Pairing,
    Projects,
    Chats,
    Chat,
    Approvals,
    Archived,
    Settings,
    Usage,
}

impl Screen {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Pairing => "pairing",
            Self::Projects => "projects",
            Self::Chats => "chats",
            Self::Chat => "chat",
            Self::Approvals => "approvals",
            Self::Archived => "archived",
            Self::Settings => "settings",
            Self::Usage => "usage",
        }
    }
}

/// Where the person is in the app.
#[derive(Debug)]
pub(crate) struct Nav {
    /// The screen shown.
    pub(crate) shown: Screen,
    /// Where back goes: the screens the shown one was opened from.
    pub(crate) history: Vec<Screen>,
    /// Whether the app's menu is out.
    pub(crate) drawer: bool,
    /// How many times back was taken, so Java puts a screen it slid away back in place.
    pub(crate) moves: u16,
    /// Whether the screen being drawn is the one beneath a swipe back.
    pub(crate) beneath: Cell<bool>,
}

impl Nav {
    /// Whether the screen being drawn is a first screen, with the menu button and not back.
    pub(crate) fn rooted(&self) -> bool {
        self.history.len() <= usize::from(self.beneath.get())
    }
}

struct HapticState {
    running_chats: HashSet<String>,
    seen_approvals: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectionPhase {
    Disconnected,
    Connected,
}

/// The app's root: the screens, what is over them, and the surface Java's views mirror.
pub struct Shell {
    surface: Surface,
    pub(crate) nav: Nav,
    pub(crate) screens: Screens,
    popup: Option<(u64, PendingPopup)>,
    popups: u64,
    pub(crate) toast: Option<Toast>,
    toasts: u64,
    /// The turn the menu is on its way out from, kept drawn until it has settled shut, so an
    /// old turn does not end a new one. 0 is settled.
    drawer_close: u16,
    /// What the shown screen's content last did inside itself: 1 deeper, -1 back, 0 nothing.
    pub(crate) internal_nav: i32,
    resuming: bool,
    paired: bool,
    connection_phase: ConnectionPhase,
    haptics: Option<HapticState>,
    announced: Option<String>,
    dirty: bool,
    bars: String,
    host_reduce_motion: Option<bool>,
    back: Option<bool>,
    /// When the activity last went into the background, until it comes back.
    paused_at: Option<std::time::Instant>,
    _subscriptions: Vec<Subscription>,
}

/// The appearance the system is in, as Java last said.
#[must_use]
pub(crate) fn appearance() -> WindowAppearance {
    if loom_android::is_dark() {
        WindowAppearance::Dark
    } else {
        WindowAppearance::Light
    }
}

impl Shell {
    /// Starts on pairing, or on a new chat when a kept pairing is connecting, and follows the
    /// session and the preferences.
    pub fn new(cx: &mut Cx<'_>) -> Self {
        let mut subscriptions = vec![
            cx.observe_global::<Session>(Self::session_changed),
            cx.observe_global::<MobilePrefs>(|shell, cx| {
                patchwork_ui::apply(MobilePrefs::get(cx).applied(), appearance(), cx);
                shell.refresh();
            }),
        ];
        subscriptions.extend(screens::subscribe(cx));
        let mut shell = Self {
            surface: Surface::new(),
            nav: Nav {
                shown: Screen::Pairing,
                history: Vec::new(),
                drawer: false,
                moves: 0,
                beneath: Cell::new(false),
            },
            screens: Screens::default(),
            popup: None,
            popups: 0,
            toast: None,
            toasts: 0,
            drawer_close: 0,
            internal_nav: 0,
            resuming: matches!(Session::get(cx).connection.pairing, Pairing::Connecting),
            paired: false,
            connection_phase: ConnectionPhase::Disconnected,
            haptics: None,
            announced: None,
            dirty: true,
            bars: String::new(),
            host_reduce_motion: None,
            back: None,
            paused_at: None,
            _subscriptions: subscriptions,
        };
        shell.session_changed(cx);
        shell
    }

    pub(crate) fn paired(&self) -> bool {
        self.paired
    }

    /// Draws the screen again on the next turn of the loop.
    pub(crate) fn refresh(&mut self) {
        self.dirty = true;
        loom_android::wake();
    }

    fn session_changed(&mut self, cx: &mut Cx<'_>) {
        let pairing = &Session::get(cx).connection.pairing;
        let connected = matches!(pairing, Pairing::Connected(_));
        let next_phase = if connected {
            ConnectionPhase::Connected
        } else {
            ConnectionPhase::Disconnected
        };
        let reconnected = next_phase == ConnectionPhase::Connected
            && self.connection_phase != ConnectionPhase::Connected;
        self.connection_phase = next_phase;
        if matches!(pairing, Pairing::Unpaired | Pairing::Connected(_)) {
            self.resuming = false;
        }
        let paired = connected || self.resuming;
        if paired != self.paired {
            self.paired = paired;
            if paired {
                self.new_chat(None, None, true, cx);
            } else {
                self.haptics = None;
                self.screens.chat.clear_picked_files();
                self.restart(Screen::Pairing, cx);
            }
        }
        if paired {
            self.update_haptics(cx);
            self.announce_update(cx);
            let session = Session::get(cx);
            let needs_usage = (!session.usage.loaded && session.usage.error.is_none())
                || (reconnected
                    && (session.usage.error.is_some()
                        || session
                            .usage
                            .loaded_at
                            .is_none_or(|at| at.elapsed().as_secs() >= 60)));
            if self.nav.shown == Screen::Usage
                && connected
                && needs_usage
                && !session.usage.loading
                && session.server.is_some()
                && crate::shared::compat::check("check usage limits", Features::USAGE, cx).is_none()
            {
                Session::load_usage(false, None, cx);
            }
        }
        self.screens
            .approvals
            .prune(&Session::get(cx).approvals.list);
        self.refresh();
    }

    fn announce_update(&mut self, cx: &mut Cx<'_>) {
        if !MobilePrefs::get(cx).notify_updates {
            return;
        }
        let Some(version) = screens::settings::offered_update(cx) else {
            return;
        };
        if self.announced.as_deref() == Some(version.as_str()) {
            return;
        }
        self.toast(
            format!("Patchwork {version} is available. Update it in Settings"),
            None,
            cx,
        );
        self.announced = Some(version);
    }

    fn update_haptics(&mut self, cx: &mut Cx<'_>) {
        let session = Session::get(cx);
        let running: HashSet<String> = session
            .chats
            .list
            .iter()
            .filter(|c| c.archived_at.is_none() && c.status == ChatStatus::Running)
            .map(|c| c.id.clone())
            .collect();
        let approvals: HashSet<String> = session
            .approvals
            .list
            .iter()
            .map(|a| a.id.clone())
            .collect();
        let Some(prev) = &mut self.haptics else {
            if session.projects.loaded || !session.chats.list.is_empty() || !approvals.is_empty() {
                self.haptics = Some(HapticState {
                    running_chats: running,
                    seen_approvals: approvals,
                });
            }
            return;
        };
        let open = session.chats.open.as_deref();
        let new_approval = approvals.iter().any(|id| !prev.seen_approvals.contains(id));
        let mut finished_error = false;
        let mut finished_idle = false;
        for chat in &session.chats.list {
            if chat.archived_at.is_none()
                && (self.paused_at.is_some() || open != Some(chat.id.as_str()))
                && prev.running_chats.contains(&chat.id)
            {
                match chat.status {
                    ChatStatus::Error => finished_error = true,
                    ChatStatus::Idle => finished_idle = true,
                    ChatStatus::Running => {}
                }
            }
        }
        prev.running_chats = running;
        prev.seen_approvals = approvals;
        if self.paused_at.is_some() {
            for (changed, message) in [
                (new_approval, "A request needs your approval"),
                (finished_error, "A task failed"),
                (finished_idle, "A task finished"),
            ] {
                if changed {
                    loom_android::call("chat_notification", message);
                }
            }
            return;
        }
        let prefs = MobilePrefs::get(cx);
        if new_approval && prefs.notify_asks {
            haptic(Haptic::NotificationWarning, cx);
        } else if finished_error && prefs.notify_failed {
            haptic(Haptic::NotificationError, cx);
        } else if finished_idle && prefs.notify_finished {
            haptic(Haptic::NotificationSuccess, cx);
        }
    }

    /// Runs what Java reported since the last turn, then sends Java what changed.
    pub fn pump(&mut self, cx: &mut Cx<'_>) {
        for event in loom_android::take_events() {
            self.dirty = true;
            match event {
                HostEvent::Ui { id, event } => {
                    self.surface.dispatch(id, &event);
                    for act in ui::take(self.surface.context()) {
                        act(self, cx);
                    }
                }
                HostEvent::Back => self.back(cx),
                HostEvent::Resume => {
                    let away = self
                        .paused_at
                        .take()
                        .map_or(std::time::Duration::ZERO, |at| at.elapsed());
                    Session::on_resume(away, cx);
                }
                HostEvent::Pause => self.paused_at = Some(std::time::Instant::now()),
                HostEvent::Swipe { .. } => {}
                HostEvent::ReducedMotion { reduced } => {
                    let mut prefs = MobilePrefs::get(cx);
                    if prefs.system_reduce_motion != reduced {
                        prefs.system_reduce_motion = reduced;
                        MobilePrefs::set(prefs, cx);
                    }
                }
                HostEvent::Keyboard { visible } => crate::shared::keyboard::report(visible, cx),
                HostEvent::MotionLayout { name, layout } => {
                    crate::shared::motion::report_layout(name, layout, cx);
                }
                HostEvent::MotionSize {
                    name,
                    width,
                    height,
                } => {
                    crate::shared::motion::report_size(name, width, height, cx);
                }
                HostEvent::Capabilities(text) => crate::shared::host::set(&text, cx),
                HostEvent::Appearance { .. } => patchwork_ui::follow(appearance(), cx),
                HostEvent::Attach => {
                    self.popup = None;
                    self.surface.reset();
                    self.bars.clear();
                    self.back = None;
                    self.screens.chat.reset_for_attach(cx);
                }
                HostEvent::LowMemory => {
                    self.screens.chat.trim_memory();
                    Session::forget_kept_messages(cx);
                }
                HostEvent::NetworkChanged { available } => {
                    Session::on_network_changed(available, cx);
                }
                HostEvent::Background { backgrounded } => {
                    let voice_active = self.screens.chat.dictating()
                        || !self.screens.chat.pending_dictations.is_empty()
                        || self.screens.chat.talk.is_some();
                    Session::set_backgrounded(backgrounded, voice_active, cx);
                }
                HostEvent::Speech(speech) => phone::heard(speech, cx),
                HostEvent::File { token, name, data } => phone::picked(token, name, data, cx),
                HostEvent::Install(step) => phone::installing(step, cx),
                HostEvent::Camera(picture) => screens::pairing::camera(self, picture, cx),
                HostEvent::Drawer { open } => {
                    if open && !self.nav.drawer {
                        self.open_drawer(cx);
                    } else if !open {
                        self.close_drawer(cx);
                    }
                }
                HostEvent::Popup { seq, choice, .. } => {
                    self.popup_answered(seq, choice, cx);
                }
            }
        }
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let root = self.view(cx);
        if let Some(frame) = self.surface.render(&root) {
            loom_android::frame(&frame);
        }
        self.sync(cx);
    }

    fn sync(&mut self, cx: &App) {
        let t = theme(cx);
        let bars = format!("{},{}", ui::argb(t.bg_app), u8::from(t.is_dark()));
        if bars != self.bars {
            loom_android::call("bars", &bars);
            self.bars = bars;
        }
        let reduce_motion = MobilePrefs::get(cx).reduce_motion;
        if self.host_reduce_motion != Some(reduce_motion) {
            loom_android::call("reduce_motion", if reduce_motion { "1" } else { "0" });
            self.host_reduce_motion = Some(reduce_motion);
        }
        let back = self.nav.drawer || !self.nav.history.is_empty() || screens::has_back(self);
        if self.back != Some(back) {
            loom_android::call("back_enabled", if back { "1" } else { "0" });
            self.back = Some(back);
        }
    }

    fn back(&mut self, cx: &mut Cx<'_>) {
        if self.nav.drawer {
            if !screens::drawer::back(self) {
                self.close_drawer(cx);
            }
            return;
        }
        self.nav.moves = self.nav.moves.wrapping_add(1);
        if screens::back(self, cx) {
            return;
        }
        self.leave(cx);
    }

    fn drawer_allowed(&self) -> bool {
        self.nav.shown != Screen::Pairing && self.nav.history.is_empty() && !screens::has_back(self)
    }

    fn swipe_allowed(&self) -> bool {
        !self.nav.drawer && screens::swipes_back(self)
    }

    fn view(&self, cx: &App) -> Element {
        let t = theme(cx);
        let shown = self.nav.shown;
        let swipe = self.swipe_allowed();
        // The window already paints bg_app behind the entire tree. Only a page
        // covering another page needs its own opaque backdrop.
        let mut root = depth();
        // The settings screen keeps its first page drawn beneath it even while resting, so the
        // host has the right under-layer when its content goes deeper or comes back.
        let under = if swipe {
            screens::beneath(self, cx)
        } else if shown == Screen::Settings {
            Some(crate::screens::settings::first_page(self, cx))
        } else {
            None
        };
        let mut page = screens::view(self, cx).with_key(shown.key());
        if let Some(under) = under {
            root = root.with_child(under.prop("peek", 1.0_f32));
            page = page.bg(t.bg_app);
        }
        root = root.with_child(
            page.prop("internal", self.internal_nav as f32)
                .prop("page", f32::from(self.nav.moves))
                .prop("swipe_back", if swipe { 1.0_f32 } else { 0.0 }),
        );
        if self.nav.drawer || self.drawer_allowed() || self.drawer_close != 0 {
            root = root.with_child(overlays::drawer(self, cx));
        }
        if let Some(toast) = &self.toast {
            root = root.with_child(toast.view(shown == Screen::Chat, cx));
        }
        root
    }
}

impl std::fmt::Debug for Shell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shell")
            .field("nav", &self.nav)
            .field("dirty", &self.dirty)
            .finish_non_exhaustive()
    }
}
