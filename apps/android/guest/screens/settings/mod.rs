//! Settings: the app's look, the paired Patchwork, its devices and updates.

mod devices;
mod kit;
mod protocol;
mod providers;
mod root;
mod status;
pub(crate) use root::usage_warning;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::theme;
use crate::shared::{Haptic, channel, haptic, install};

use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, scroll, top_bar};

#[derive(Debug, Default)]
pub(crate) struct State {
    page: Page,
    query: String,
    log: String,
    query_seq: u64,
}

/// A page of Settings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The list of settings.
    #[default]
    Root,
    General,
    Logs,
    Permissions,
    Shortcuts,
    About,
    Voice,
    Notifications,
    Models,
    Providers,
    Appearance,
    Projects,
    /// The devices paired with the Patchwork.
    Devices,
    /// The protocol and feature flags both sides speak.
    Capabilities,
}

impl Page {
    /// The page's title.
    fn title(self) -> &'static str {
        match self {
            Self::Root => "Settings",
            Self::Providers => "Providers",
            Self::Models => "Models",
            Self::Notifications => "Notifications",
            Self::Voice => "Voice",
            Self::About => "About",
            Self::Shortcuts => "Shortcuts",
            Self::Permissions => "Permissions",
            Self::Logs => "Logs",
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Projects => "Projects",
            Self::Devices => "Paired devices",
            Self::Capabilities => "Capabilities",
        }
    }
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    page_view(shell, shell.screens.settings.page, cx)
}

/// The first page, as a swipe back from another page uncovers it.
pub(crate) fn first_page(shell: &Shell, cx: &App) -> Element {
    page_view(shell, Page::Root, cx)
}

/// Page `page` of the screen.
fn page_view(shell: &Shell, page: Page, cx: &App) -> Element {
    let t = theme(cx);
    let (bar, body) = match page {
        Page::Root => (
            top_bar(shell, Page::Root.title(), Vec::new(), cx),
            root::view(&shell.screens.settings, shell.paired(), cx),
        ),
        Page::Providers => (
            kit::sub_bar(page.title(), t, cx),
            providers::providers(cx, t),
        ),
        Page::Models => (kit::sub_bar(page.title(), t, cx), providers::models(cx, t)),
        Page::Notifications => (
            kit::sub_bar(page.title(), t, cx),
            root::notifications(cx, t),
        ),
        Page::Voice => (kit::sub_bar(page.title(), t, cx), root::voice(cx, t)),
        Page::About => (kit::sub_bar(page.title(), t, cx), root::about(cx, t)),
        Page::Shortcuts => (kit::sub_bar(page.title(), t, cx), root::shortcuts(cx, t)),
        Page::Permissions => (
            kit::sub_bar(page.title(), t, cx),
            root::permissions(shell.paired(), cx, t),
        ),
        Page::Logs => (
            kit::sub_bar(page.title(), t, cx),
            root::logs(&shell.screens.settings.log, t),
        ),
        Page::General => (kit::sub_bar(page.title(), t, cx), root::general(cx, t)),
        Page::Appearance => (
            kit::sub_bar(page.title(), t, cx),
            root::appearance_page(cx, t),
        ),
        Page::Projects => (kit::sub_bar(page.title(), t, cx), root::projects(cx, t)),
        Page::Devices => (
            kit::sub_bar(Page::Devices.title(), t, cx),
            devices::view(cx),
        ),
        Page::Capabilities => (
            kit::sub_bar(Page::Capabilities.title(), t, cx),
            protocol::view(cx),
        ),
    };
    col().bg(t.bg_app).with_child(bar).with_child(
        scroll().grow(1.0).with_child(
            col()
                .pad_h(16.0)
                .pad_top(8.0)
                .pad_bottom(28.0)
                .gap(20.0 * crate::shared::prefs::MobilePrefs::get(cx).density.scale())
                .with_children(body),
        ),
    )
}

/// Opens `page`, loading what it shows.
fn open(shell: &mut Shell, page: Page, cx: &mut Cx<'_>) {
    loom_android::call("keyboard_hide", "");
    haptic(Haptic::VirtualKey, cx);
    match page {
        Page::Providers | Page::Models | Page::General => {
            Session::load_agents(cx);
            if let Some(agent) = providers::active(cx) {
                Session::load_models(agent, cx);
            }
        }
        Page::Root
        | Page::Appearance
        | Page::Projects
        | Page::Notifications
        | Page::Voice
        | Page::Shortcuts
        | Page::Permissions
        | Page::About => {}
        Page::Logs => shell.screens.settings.log = crate::device::crashes::read(),
        Page::Devices => Session::load_devices(cx),
        Page::Capabilities => Session::load_server_info(cx),
    }
    let state = &mut shell.screens.settings;
    state.page = page;
    // Tell the host which way the screen's content moved, so a deeper page pushes in over the
    // page beneath it instead of the host treating the swap as a whole new screen.
    shell.internal_nav = if page == Page::Root { -1 } else { 1 };
    shell.nav.moves = shell.nav.moves.wrapping_add(1);
    shell.refresh();
}

/// Takes the back gesture for something of the screen's own. Returns whether it did.
pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if !has_back(shell) {
        return false;
    }
    let state = &mut shell.screens.settings;
    state.page = Page::Root;
    shell.internal_nav = -1;
    shell.refresh();
    true
}

/// Whether the screen has something of its own the back gesture would close.
pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.settings.page != Page::Root
}

/// The screen just came up.
pub(crate) fn shown(_shell: &mut Shell, _cx: &mut Cx<'_>) {}

/// Opens Settings at its first page, and asks the Patchwork for what it shows.
pub(crate) fn show(shell: &mut Shell, cx: &mut Cx<'_>) {
    shell.screens.settings = State::default();
    if shell.paired() {
        Session::load_agents(cx);
        Session::load_devices(cx);
        Session::load_server_info(cx);
        Session::load_desktop_update(cx);
    }
    channel::check(cx);
    shell.refresh();
}

/// The version of this app a release offers to update to, if any.
pub(crate) fn offered_update(cx: &App) -> Option<String> {
    status::Update::now(cx)
        .release()
        .map(|release| release.version.clone())
}

/// What Settings follows besides the session: how an install of this app is going, and what its
/// update channel offers.
pub(crate) fn subscribe(cx: &mut Cx<'_>) -> Vec<gpui::Subscription> {
    vec![
        install::observe(cx),
        channel::observe(cx),
        cx.observe_self(|shell, _| shell.refresh()),
    ]
}
