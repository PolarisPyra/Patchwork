//! The screens, each a state the shell keeps and a view drawn from it and the session.

// Rust guideline compliant 2026-10-09

pub(crate) mod approvals;
pub(crate) mod archived;
pub(crate) mod chat;
pub(crate) mod chats;
pub(crate) mod drawer;
pub(crate) mod pairing;
pub(crate) mod projects;
pub(crate) mod settings;
pub(crate) mod usage;

use gpui::{App, Subscription};
use loom_core::Element;

use crate::shell::{Screen, Shell};
use crate::ui::Cx;

/// What each screen keeps between frames.
#[derive(Default)]
pub(crate) struct Screens {
    pub(crate) pairing: pairing::State,
    pub(crate) drawer: drawer::State,
    pub(crate) projects: projects::State,
    pub(crate) chats: chats::State,
    pub(crate) chat: chat::State,
    pub(crate) approvals: approvals::State,
    pub(crate) archived: archived::State,
    pub(crate) settings: settings::State,
}

/// The shown screen's view.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    view_of(shell, shell.nav.shown, cx)
}

/// Screen `screen`'s view.
fn view_of(shell: &Shell, screen: Screen, cx: &App) -> Element {
    match screen {
        Screen::Pairing => pairing::view(shell, cx),
        Screen::Projects => projects::view(shell, cx),
        Screen::Chats => chats::view(shell, cx),
        Screen::Chat => chat::view(shell, cx),
        Screen::Approvals => approvals::view(shell, cx),
        Screen::Archived => archived::view(shell, cx),
        Screen::Settings => settings::view(shell, cx),
        Screen::Usage => usage::view(shell, cx),
    }
}

/// Lets the shown screen take the back gesture, as to close a tray of its own. Returns whether
/// it did.
pub(crate) fn back(shell: &mut Shell, cx: &mut Cx<'_>) -> bool {
    match shell.nav.shown {
        Screen::Pairing => pairing::back(shell, cx),
        Screen::Projects => projects::back(shell, cx),
        Screen::Chats => chats::back(shell, cx),
        Screen::Chat => chat::back(shell, cx),
        Screen::Approvals => approvals::back(shell, cx),
        Screen::Archived => archived::back(shell, cx),
        Screen::Settings => settings::back(shell, cx),
        Screen::Usage => usage::back(shell, cx),
    }
}

/// Whether the shown screen has something of its own the back gesture would close.
pub(crate) fn has_back(shell: &Shell) -> bool {
    match shell.nav.shown {
        Screen::Pairing => pairing::has_back(shell),
        Screen::Projects => projects::has_back(shell),
        Screen::Chats => chats::has_back(shell),
        Screen::Chat => chat::has_back(shell),
        Screen::Approvals => approvals::has_back(shell),
        Screen::Archived => archived::has_back(shell),
        Screen::Settings => settings::has_back(shell),
        Screen::Usage => usage::has_back(shell),
    }
}

/// Whether a swipe to the right takes the shown screen back: to the screen it was opened from,
/// or from a page of Settings to its first.
pub(crate) fn swipes_back(shell: &Shell) -> bool {
    if has_back(shell) {
        shell.nav.shown == Screen::Settings
    } else {
        !shell.nav.history.is_empty()
    }
}

/// What a swipe back from the shown screen uncovers, kept drawn beneath it so a swipe starts at once.
pub(crate) fn beneath(shell: &Shell, cx: &App) -> Option<Element> {
    if has_back(shell) {
        return (shell.nav.shown == Screen::Settings)
            .then(|| settings::first_page(shell, cx).with_key("settings-first"));
    }
    let previous = *shell.nav.history.last()?;
    shell.nav.beneath.set(true);
    let key = if previous == shell.nav.shown {
        "beneath"
    } else {
        previous.key()
    };
    let under = view_of(shell, previous, cx).with_key(key);
    shell.nav.beneath.set(false);
    Some(under)
}

/// Tells the screen it just came up.
pub(crate) fn shown(shell: &mut Shell, cx: &mut Cx<'_>) {
    match shell.nav.shown {
        Screen::Pairing => pairing::shown(shell, cx),
        Screen::Projects => projects::shown(shell, cx),
        Screen::Chats => chats::shown(shell, cx),
        Screen::Chat => chat::shown(shell, cx),
        Screen::Approvals => approvals::shown(shell, cx),
        Screen::Archived => archived::shown(shell, cx),
        Screen::Settings => settings::shown(shell, cx),
        Screen::Usage => usage::shown(shell, cx),
    }
}

/// What the screens follow besides the session, which redraws them when it changes.
pub(crate) fn subscribe(cx: &mut Cx<'_>) -> Vec<Subscription> {
    let mut subscriptions = Vec::new();
    subscriptions.extend(chat::subscribe(cx));
    subscriptions.extend(settings::subscribe(cx));
    subscriptions
}
