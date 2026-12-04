//! The moves between screens: opening one over another, starting afresh, and where the menu's
//! places lead.

// Rust guideline compliant 2026-10-09

use gpui::{AnyView, Context, Window};
use patchwork_client::Session;
use patchwork_mobile_drawer::DrawerEvent;
use patchwork_mobile_settings::SettingsScreen;

use super::{Nav, Screen};

impl Nav {
    /// Goes where the menu's `event` asks. Each place the menu opens stands first, with the
    /// menu's button at its top left, as the Claude app's do; a project's chats stand over the
    /// project list, so back returns to it.
    pub(super) fn go_to(
        &mut self,
        event: &DrawerEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match event {
            DrawerEvent::NewChat(project) => self.new_chat(project.clone(), true, cx),
            DrawerEvent::OpenChat(chat_id) => {
                if Session::get(cx).chats.is_open(chat_id) && self.shown == Screen::Chat {
                    return;
                }
                self.leave_chat(cx);
                Session::open(chat_id.clone(), cx);
                self.restart(Screen::Chat, cx);
            }
            DrawerEvent::OpenProject(project) => {
                self.chats
                    .update(cx, |chats, cx| chats.show(project.clone(), window, cx));
                self.restart(Screen::Projects, cx);
                self.open(Screen::Chats, cx);
            }
            DrawerEvent::ShowProjects => self.restart(Screen::Projects, cx),
            DrawerEvent::ShowApprovals => self.restart(Screen::Approvals, cx),
            DrawerEvent::ShowArchived => self.restart(Screen::Archived, cx),
            DrawerEvent::ShowSettings => {
                // Match Claude Android: Settings pushes over the active screen with a Back arrow
                // and slide-in transition, preserving any open chat underneath.
                self.settings.update(cx, SettingsScreen::show);
                if self.shown != Screen::Settings {
                    self.open(Screen::Settings, cx);
                }
            }
        }
    }

    /// Begins a chat in `project`, or in none, and shows it: over the shown page, or with `first`
    /// as the first screen, as the menu's New chat does. The Patchwork makes the chat when its
    /// first message is sent, so one left empty leaves nothing behind.
    pub(super) fn new_chat(
        &mut self,
        project: Option<String>,
        first: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.leave_chat(cx);
        if first {
            self.restart(Screen::Chat, cx);
        } else {
            self.open(Screen::Chat, cx);
        }
        Session::start_draft(project, cx);
    }

    /// Closes the open chat, or the one begun and not sent, as the chat page goes.
    pub(super) fn leave_chat(&mut self, cx: &mut Context<'_, Self>) {
        if self.shown == Screen::Chat {
            Session::close(cx);
        }
    }

    /// Opens `screen` over the shown one with a horizontal push slide, so back returns here.
    pub(super) fn open(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        if self.shown != screen {
            self.history.open(self.shown, screen);
            self.pull.enter();
            self.show(screen, cx);
        }
    }

    /// Shows `screen` with nothing behind it, closing the chat when leaving it.
    pub(super) fn restart(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        if screen != Screen::Chat {
            self.leave_chat(cx);
        }
        self.history.clear();
        self.pull.reset();
        self.show(screen, cx);
    }

    /// The view of `screen`.
    pub(super) fn view(&self, screen: Screen) -> AnyView {
        match screen {
            Screen::Pairing => self.pairing.clone().into(),
            Screen::Projects => self.projects.clone().into(),
            Screen::Chats => self.chats.clone().into(),
            Screen::Chat => self.chat.clone().into(),
            Screen::Approvals => self.approvals.clone().into(),
            Screen::Archived => self.archived.clone().into(),
            Screen::Settings => self.settings.clone().into(),
        }
    }

    /// Shows `screen`, and puts the keyboard away when it changes. A first screen's top left
    /// button opens the menu; any other's goes back.
    pub(super) fn show(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        self.hide_keyboard |= self.shown != screen;
        self.shown = screen;
        let menu = !self.history.any();
        self.chats.update(cx, |s, cx| s.set_menu(menu, cx));
        self.chat.update(cx, |s, cx| s.set_menu(menu, cx));
        self.approvals.update(cx, |s, cx| s.set_menu(menu, cx));
        self.archived.update(cx, |s, cx| s.set_menu(menu, cx));
        self.settings.update(cx, |s, cx| s.set_menu(menu, cx));
        cx.notify();
    }
}
