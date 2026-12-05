//! Settings: the app's look, the paired Patchwork, its devices and updates.

// Rust guideline compliant 2026-10-09

mod devices;
mod kit;
mod protocol;
mod root;
mod status;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::theme;
use patchwork_mobile::shared::{Haptic, haptic, install};

use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, scroll, top_bar};

/// What the screen keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The page shown.
    page: Page,
    /// The unpairing waiting to be confirmed.
    confirm: Confirm,
}

/// A page of Settings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The list of settings.
    #[default]
    Root,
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
            Self::Devices => "Paired devices",
            Self::Capabilities => "Capabilities",
        }
    }
}

/// An unpairing waiting to be confirmed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum Confirm {
    #[default]
    Nothing,
    /// Unpairing another device, by its id.
    Device(String),
    /// Unpairing this phone.
    ThisPhone,
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.settings;
    let (bar, body) = match state.page {
        Page::Root => (
            top_bar(shell, Page::Root.title(), Vec::new(), cx),
            root::view(cx),
        ),
        Page::Devices => (
            kit::sub_bar(Page::Devices.title(), t, cx),
            devices::view(&state.confirm, cx),
        ),
        Page::Capabilities => (
            kit::sub_bar(Page::Capabilities.title(), t, cx),
            protocol::view(cx),
        ),
    };
    col().bg(t.bg_app).with_child(bar).with_child(
        scroll().grow(1.0).with_child(
            col()
                .pad_h(12.0)
                .pad_top(8.0)
                .pad_bottom(24.0)
                .gap(20.0)
                .with_children(body),
        ),
    )
}

/// Opens `page`, loading what it shows.
fn open(shell: &mut Shell, page: Page, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    match page {
        Page::Root => {}
        Page::Devices => Session::load_devices(cx),
        Page::Capabilities => Session::load_server_info(cx),
    }
    let state = &mut shell.screens.settings;
    state.page = page;
    state.confirm = Confirm::Nothing;
    shell.refresh();
}

/// Asks to confirm `confirm`, or drops the question with [`Confirm::Nothing`].
fn ask(shell: &mut Shell, confirm: Confirm) {
    shell.screens.settings.confirm = confirm;
    shell.refresh();
}

/// Takes the back gesture for something of the screen's own. Returns whether it did.
pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if !has_back(shell) {
        return false;
    }
    let state = &mut shell.screens.settings;
    state.page = Page::Root;
    state.confirm = Confirm::Nothing;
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
    Session::load_devices(cx);
    Session::load_server_info(cx);
    Session::load_desktop_update(cx);
    shell.refresh();
}

/// What Settings follows besides the session: how an install of this app is going.
pub(crate) fn subscribe(cx: &mut Cx<'_>) -> Vec<gpui::Subscription> {
    vec![
        install::observe(cx),
        cx.observe_self(|shell, _| shell.refresh()),
    ]
}

#[cfg(test)]
mod tests {
    use super::{Confirm, Page, State};

    #[test]
    fn settings_open_at_the_list() {
        let state = State::default();
        assert_eq!(state.page, Page::Root);
        assert_eq!(state.confirm, Confirm::Nothing);
        assert_eq!(Page::Devices.title(), "Paired devices");
    }
}
