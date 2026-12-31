//! The moves between screens: opening one over another, starting afresh, and where the menu's
//! places lead.

use std::time::Duration;

use patchwork_client::Session;

use super::{Screen, Shell};
use crate::screens;
use crate::ui::Cx;

/// How long the menu is kept drawn after it is put away, for the host's slide out.
const DRAWER_SETTLE: Duration = Duration::from_millis(320);

/// A place the app's menu leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// Start a chat in this project, or with `None` in no project.
    NewChat(Option<String>, Option<String>),
    /// Open this chat.
    OpenChat(String),
    /// Show this project's chats, or with `None` the chats in no project.
    OpenProject(Option<String>),
    /// Show the approvals waiting.
    Approvals,
    /// Show the archived chats.
    Archived,
    /// Show Settings.
    Settings,
    /// Show the agents' subscription usage.
    Usage,
}

impl Shell {
    /// Goes where the menu's `place` leads. Each place stands first, with the menu's button at
    /// its top left; a project's chats stand over the project list, and Settings and Usage over the
    /// shown screen.
    pub(crate) fn go_to(&mut self, place: Place, cx: &mut Cx<'_>) {
        self.close_drawer(cx);
        match place {
            Place::NewChat(project, folder) => self.new_chat(project, folder, true, cx),
            Place::OpenChat(chat_id) => {
                if Session::get(cx).chats.is_open(&chat_id) && self.nav.shown == Screen::Chat {
                    return;
                }
                self.leave_chat(cx);
                Session::open(chat_id, cx);
                self.restart(Screen::Chat, cx);
            }
            Place::OpenProject(project) => {
                screens::chats::show(self, project, cx);
                self.restart(Screen::Projects, cx);
                self.open(Screen::Chats, cx);
            }
            Place::Approvals => self.restart(Screen::Approvals, cx),
            Place::Archived => self.restart(Screen::Archived, cx),
            Place::Settings => {
                screens::settings::show(self, cx);
                if self.nav.shown != Screen::Settings {
                    self.open(Screen::Settings, cx);
                }
            }
            Place::Usage => {
                if self.nav.shown != Screen::Usage {
                    self.open(Screen::Usage, cx);
                }
            }
        }
    }

    /// Opens `chat_id` over the shown screen, so back returns to it.
    pub(crate) fn open_chat(&mut self, chat_id: String, cx: &mut Cx<'_>) {
        Session::open(chat_id, cx);
        self.open(Screen::Chat, cx);
    }

    /// Begins a chat in `project`, or in none, and shows it: over the shown screen, or with
    /// `first` as the first screen. The Patchwork makes the chat when its first message is sent.
    pub(crate) fn new_chat(
        &mut self,
        project: Option<String>,
        folder: Option<String>,
        first: bool,
        cx: &mut Cx<'_>,
    ) {
        self.leave_chat(cx);
        if first {
            self.restart(Screen::Chat, cx);
        } else {
            self.open(Screen::Chat, cx);
        }
        Session::start_draft(project, folder, cx);
        let defaults = crate::shared::prefs::MobilePrefs::get(cx).chats;
        let agents = &Session::get(cx).agents;
        let agent = defaults
            .agent
            .as_ref()
            .filter(|id| agents.list.is_empty() || agents.list.iter().any(|entry| entry.id == **id))
            .cloned()
            .or_else(|| agents.fallback().map(str::to_owned));
        if let Some(agent) = agent {
            let model = defaults.models.get(&agent).cloned();
            let effort = defaults.effort(&agent, model.as_deref());
            if defaults.agent.is_some() || model.is_some() || effort.is_some() {
                Session::pick_draft_model(agent, model, cx);
                Session::pick_draft_effort(effort, cx);
            }
        }
    }

    /// Closes the open chat, or the one begun and not sent, as the chat screen goes.
    pub(crate) fn leave_chat(&mut self, cx: &mut Cx<'_>) {
        if self.nav.shown == Screen::Chat {
            Session::close(cx);
        }
    }

    /// Opens `screen` over the shown one, so back returns here.
    pub(crate) fn open(&mut self, screen: Screen, cx: &mut Cx<'_>) {
        if self.nav.shown != screen {
            self.nav.history.push(self.nav.shown);
            self.show(screen, cx);
        }
    }

    /// Shows `screen` with nothing behind it, closing the chat when leaving it.
    pub(crate) fn restart(&mut self, screen: Screen, cx: &mut Cx<'_>) {
        if screen != Screen::Chat {
            self.leave_chat(cx);
        }
        self.nav.history.clear();
        self.show(screen, cx);
    }

    /// Goes back to the screen the shown one was opened from.
    pub(crate) fn leave(&mut self, cx: &mut Cx<'_>) {
        let Some(previous) = self.nav.history.pop() else {
            return;
        };
        self.leave_chat(cx);
        self.show(previous, cx);
    }

    /// Slides the app's menu out.
    pub(crate) fn open_drawer(&mut self, cx: &mut Cx<'_>) {
        loom_android::call("keyboard_hide", "");
        screens::drawer::opened(self, cx);
        self.nav.drawer = true;
        self.refresh();
    }

    /// Puts the app's menu away. The menu stays drawn while it settles shut, so the host slides
    /// it out with the same motion as the screen coming in, instead of it vanishing in a frame.
    pub(crate) fn close_drawer(&mut self, cx: &mut Cx<'_>) {
        if !self.nav.drawer {
            return;
        }
        self.nav.drawer = false;
        self.drawer_close = self.drawer_close.wrapping_add(1);
        let turn = self.drawer_close;
        self.refresh();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DRAWER_SETTLE).await;
            _ = this.update(cx, |shell, _| {
                if shell.drawer_close == turn {
                    shell.drawer_close = 0;
                    shell.refresh();
                }
            });
        })
        .detach();
    }

    fn show(&mut self, screen: Screen, cx: &mut Cx<'_>) {
        if self.nav.shown != screen {
            loom_android::call("keyboard_hide", "");
        }
        self.nav.shown = screen;
        self.dismiss_popup();
        screens::shown(self, cx);
        self.refresh();
    }
}
