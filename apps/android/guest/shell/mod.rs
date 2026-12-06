//! The app's root: which screen shows, the menu over it, and the loop that turns what Java
//! reports into actions and each change into a frame for Java.

// Rust guideline compliant 2026-10-09

mod overlays;
mod routes;

use std::cell::Cell;

use gpui::{App, Subscription, WindowAppearance};
use loom_android::{FrameTimes, HostEvent, Surface};
use loom_core::Element;
use patchwork_client::{Pairing, Session};
use patchwork_design_theme::theme;
use patchwork_mobile::shared::prefs::MobilePrefs;

pub(crate) use overlays::{Menu, MenuItem, Prompt, Toast};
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
    /// Whether a swipe back is under way, so the screen it uncovers is drawn beneath.
    pub(crate) swiping: bool,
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

/// The app's root: the screens, what is over them, and the surface Java's views mirror.
pub struct Shell {
    surface: Surface,
    pub(crate) nav: Nav,
    pub(crate) screens: Screens,
    pub(crate) menu: Option<Menu>,
    pub(crate) prompt: Option<Prompt>,
    pub(crate) toast: Option<Toast>,
    toasts: u64,
    resuming: bool,
    paired: bool,
    dirty: bool,
    bars: String,
    back: Option<bool>,
    pub(crate) frames: FrameTimes,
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
                patchwork_design_theme::apply(MobilePrefs::get(cx).applied(), appearance(), cx);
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
                swiping: false,
                moves: 0,
                beneath: Cell::new(false),
            },
            screens: Screens::default(),
            menu: None,
            prompt: None,
            toast: None,
            toasts: 0,
            resuming: matches!(Session::get(cx).connection.pairing, Pairing::Connecting),
            paired: false,
            dirty: true,
            bars: String::new(),
            back: None,
            frames: FrameTimes::default(),
            _subscriptions: subscriptions,
        };
        shell.session_changed(cx);
        shell
    }

    /// Draws the screen again on the next turn of the loop.
    pub(crate) fn refresh(&mut self) {
        self.dirty = true;
        loom_android::wake();
    }

    fn session_changed(&mut self, cx: &mut Cx<'_>) {
        let pairing = &Session::get(cx).connection.pairing;
        if matches!(pairing, Pairing::Unpaired | Pairing::Connected(_)) {
            self.resuming = false;
        }
        let paired = matches!(pairing, Pairing::Connected(_)) || self.resuming;
        if paired != self.paired {
            self.paired = paired;
            if paired {
                self.new_chat(None, true, cx);
            } else {
                self.restart(Screen::Pairing, cx);
            }
        }
        self.refresh();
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
                HostEvent::Resume | HostEvent::Pause => {}
                HostEvent::Appearance { .. } => patchwork_design_theme::follow(appearance(), cx),
                HostEvent::Attach => {
                    self.surface.reset();
                    self.bars.clear();
                    self.back = None;
                }
                HostEvent::Speech(speech) => phone::heard(speech, cx),
                HostEvent::File { name, data } => phone::picked(name, data, cx),
                HostEvent::Install(step) => phone::installing(step, cx),
                HostEvent::Camera(picture) => screens::pairing::camera(self, picture, cx),
                HostEvent::Swipe { going } => {
                    self.nav.swiping = going;
                    self.refresh();
                }
                HostEvent::Drawer { open } => {
                    if open && !self.nav.drawer {
                        self.open_drawer(cx);
                    } else if !open {
                        self.close_drawer();
                    }
                }
            }
        }
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let started = std::time::Instant::now();
        let root = self.view(cx);
        if let Some(frame) = self.surface.render(&root) {
            loom_android::frame(&frame);
            self.frames.record(started.elapsed());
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
        let back = self.nav.drawer
            || self.menu.is_some()
            || self.prompt.is_some()
            || !self.nav.history.is_empty()
            || screens::has_back(self);
        if self.back != Some(back) {
            loom_android::call("back_enabled", if back { "1" } else { "0" });
            self.back = Some(back);
        }
    }

    fn back(&mut self, cx: &mut Cx<'_>) {
        self.nav.moves = self.nav.moves.wrapping_add(1);
        self.nav.swiping = false;
        if self.prompt.take().is_some() || self.menu.take().is_some() {
            return;
        }
        if self.nav.drawer {
            self.close_drawer();
            return;
        }
        if screens::back(self, cx) {
            return;
        }
        self.leave(cx);
    }

    fn drawer_allowed(&self) -> bool {
        self.nav.shown != Screen::Pairing
            && self.nav.history.is_empty()
            && self.menu.is_none()
            && self.prompt.is_none()
            && !screens::has_back(self)
    }

    fn swipe_allowed(&self) -> bool {
        !self.nav.drawer
            && self.menu.is_none()
            && self.prompt.is_none()
            && screens::swipes_back(self)
    }

    fn view(&self, cx: &App) -> Element {
        let t = theme(cx);
        let shown = self.nav.shown;
        let swipe = self.swipe_allowed();
        let mut root = depth().bg(t.bg_app);
        if swipe
            && self.nav.swiping
            && let Some(under) = screens::beneath(self, cx)
        {
            root = root.with_child(under.bg(t.bg_app).prop("peek", 1.0_f32));
        }
        root = root.with_child(
            screens::view(self, cx)
                .with_key(shown.key())
                .bg(t.bg_app)
                .prop("page", f32::from(self.nav.moves))
                .prop("swipe_back", if swipe { 1.0_f32 } else { 0.0 }),
        );
        if self.nav.drawer || self.drawer_allowed() {
            root = root.with_child(overlays::drawer(self, cx));
        }
        if let Some(menu) = &self.menu {
            root = root.with_child(menu.view(cx));
        }
        if let Some(prompt) = &self.prompt {
            root = root.with_child(prompt.view(cx));
        }
        if let Some(toast) = &self.toast {
            root = root.with_child(toast.view(cx));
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
