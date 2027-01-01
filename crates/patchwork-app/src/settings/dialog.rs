//! The Settings dialog's state: the page showing, the search, and each page's own state.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use gpui::{
    App, Entity, EventEmitter, FocusHandle, Focusable, Pixels, Point, ScrollHandle, SharedString,
    Subscription, Window, prelude::*, px,
};
use patchwork_client::local::core::Core;
use patchwork_client::local::core::settings::Settings;
use patchwork_ui::editor::TextArea;
use patchwork_ui::theme;
use super::controls::{Field, SelectSlot, center_when_drawn, seek};
use super::pages::resolve;
use super::history::Sub;
use super::accounts;
use super::extensions;
use super::gateway;
use super::general;
use super::logs;
use super::mcp;
use super::permissions;
use super::projects;
use super::providers;
use super::scheduled;
use super::security;
use super::shortcuts;
use super::ssh;
use super::themes;
use super::costs;
use super::devices;
use super::tokens;
use super::updates;
use super::worktrees;

/// What the dialog tells the workspace.
#[derive(Debug)]
pub enum SettingsEvent {
    /// A setting was saved; the workspace reads them again.
    Changed,
    /// Chats were added or removed; the workspace lists them again.
    ChatsChanged,
    /// The user asked to restart into the installed update.
    RestartToUpdate,
    /// Start a chat with this message, whose agent writes a theme, on this agent, model and
    /// effort when they were picked.
    GenerateTheme(
        String,
        Option<patchwork_client::local::core::chats::AgentPick>,
    ),
    /// Close Settings and run this in a new terminal tab: a program, its arguments, folder and
    /// variables, and the tab's name.
    RunInTerminal {
        program: String,
        args: Vec<String>,
        cwd: std::path::PathBuf,
        env: Vec<(String, String)>,
        name: String,
    },
    /// Close Settings and open this chat.
    OpenChat(String),
    Closed,
}

pub struct SettingsDialog {
    pub core: Arc<Core>,
    pub settings: Settings,
    #[cfg(feature = "voice")]
    pub(super) voice: super::voice::Library,
    /// The page showing, by id.
    pub(super) section: &'static str,
    pub(super) icon_motion: Option<(&'static str, std::time::Instant)>,
    /// The pages shown before, for the mouse's back and forward buttons.
    pub(super) history: super::history::History,
    /// How far each place was scrolled when it was left, by [`SettingsDialog::place`], so going
    /// back or forward to it comes back to the same spot.
    scrolls: HashMap<String, Point<Pixels>>,
    pub(super) focus: FocusHandle,
    /// The list's search field, made when the list is first drawn.
    pub(super) search: Option<Entity<TextArea>>,
    /// The dialog's subscription to the search field.
    pub(super) search_watch: Option<Subscription>,
    /// The search result the arrow keys have highlighted.
    pub(super) search_at: usize,
    /// The focus of the list of pages, made when the list is first drawn.
    pub(super) page_list: Option<FocusHandle>,
    pub(super) scroll: ScrollHandle,
    /// The view the open page is drawn in, made when the dialog is first drawn.
    pub(super) page_region: Option<Entity<super::layout::PageRegion>>,
    /// The text fields drawn, by a name each pane gives them.
    pub(super) fields: HashMap<SharedString, Field>,
    /// The selects drawn on the page showing, by a name each pane gives them.
    pub(super) selects: RefCell<HashMap<SharedString, SelectSlot>>,
    /// Why the last save failed.
    pub(super) error: Option<String>,
    pub(super) general: general::GeneralState,
    pub(super) logs: logs::LogsState,
    pub(super) worktrees: worktrees::WorktreesState,
    pub(super) shortcuts: shortcuts::ShortcutsState,
    pub(super) accounts: accounts::AccountsState,
    pub(super) providers: providers::ProvidersState,
    pub(super) extensions: extensions::ExtensionsState,
    pub(super) gateway: gateway::GatewayState,
    pub(super) mcp: mcp::McpState,
    pub(super) permissions: permissions::PermissionsState,
    pub(super) projects: projects::ProjectsState,
    pub(super) ssh: ssh::SshState,
    pub(super) devices: devices::DevicesState,
    pub(super) themes: themes::ThemesState,
    pub(super) scheduled: scheduled::ScheduledState,
    pub(super) security: security::SecurityState,
    pub(super) tokens: tokens::TokensState,
    pub(super) costs: costs::CostsState,
    pub(super) updates: updates::UpdatesState,
    /// Whether the Terminal page's Advanced section is open.
    pub(super) terminal_advanced: bool,
}

impl std::fmt::Debug for SettingsDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsDialog")
            .field("section", &self.section)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<SettingsEvent> for SettingsDialog {}

impl Focusable for SettingsDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SettingsDialog {
    /// Opens on the page `section`, by its id or the id of a pane from before the pages were
    /// merged, scrolled to the section that pane became; None opens on General.
    pub fn new(
        core: Arc<Core>,
        section: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let (page, jump) = section
            .and_then(resolve)
            .map_or(("general", None), |(page, jump)| (page.id, jump));
        if let Some(name) = jump {
            seek(Some((name, theme(cx).bg_accent_soft)));
        }
        let mut dialog = Self {
            settings: core.settings(),
            #[cfg(feature = "voice")]
            voice: super::voice::Library::new(),
            core,
            section: page,
            icon_motion: None,
            history: super::history::History::default(),
            scrolls: HashMap::new(),
            focus,
            search: None,
            search_watch: None,
            search_at: 0,
            page_list: None,
            scroll: ScrollHandle::new(),
            page_region: None,
            fields: HashMap::new(),
            selects: RefCell::default(),
            error: None,
            general: general::GeneralState::default(),
            logs: logs::LogsState::default(),
            worktrees: worktrees::WorktreesState::default(),
            shortcuts: shortcuts::ShortcutsState::default(),
            accounts: accounts::AccountsState::default(),
            providers: providers::ProvidersState::default(),
            extensions: extensions::ExtensionsState::default(),
            gateway: gateway::GatewayState::default(),
            mcp: mcp::McpState::default(),
            permissions: permissions::PermissionsState::default(),
            projects: projects::ProjectsState::default(),
            ssh: ssh::SshState::default(),
            devices: devices::DevicesState::default(),
            themes: themes::ThemesState::default(),
            scheduled: scheduled::ScheduledState::default(),
            security: security::SecurityState::default(),
            tokens: tokens::TokensState::default(),
            costs: costs::CostsState::default(),
            updates: updates::UpdatesState::default(),
            terminal_advanced: false,
        };
        if jump.is_some() {
            center_when_drawn(dialog.scroll.clone(), window);
        }
        dialog.watch_keys(window, cx);
        dialog
    }

    /// Saves the settings as `change` leaves them.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let mut next = self.core.settings();
        change(&mut next);
        match self.core.update_settings(|s| *s = next) {
            Ok(()) => {
                self.error = None;
                self.settings = self.core.settings();
                cx.emit(SettingsEvent::Changed);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Runs `work` off the main thread, then hands its result to `done`.
    pub fn run<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        patchwork_ui::tasks::off_thread(cx, work, move |d, out, cx| {
            done(d, out, cx);
            cx.notify();
        });
    }

    /// Opens the page `id`, at its top, as the next page of the history.
    pub(super) fn open_section(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if id != self.section {
            self.remember_scroll();
        }
        self.history.visit(self.section, id);
        self.show_section(id, cx);
    }

    /// Leaves the inner page open, else opens the page before this one, as the mouse's back
    /// button does. A form that is saving stays.
    pub(super) fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.mcp_form() == Some(true) {
            return;
        }
        self.remember_scroll();
        if let Some(sub) = self.sub_page() {
            self.history.leave_sub(self.section, sub);
            self.close_sub_page(cx);
        } else if let Some(id) = self.history.back(self.section) {
            self.show_section(id, cx);
        } else {
            return;
        }
        self.restore_scroll();
    }

    /// Opens the page or inner page gone back from, as the mouse's forward button does.
    pub(super) fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.mcp_form() == Some(true) {
            return;
        }
        let here = self.place();
        let Some((id, sub)) = self.history.forward(self.section) else {
            return;
        };
        self.scrolls.insert(here, self.scroll.offset());
        if id != self.section {
            self.show_section(id, cx);
        }
        match sub {
            Some(Sub::McpServer(id)) => self.show_mcp_server(Some(id), cx),
            Some(Sub::McpForm) => self.reopen_mcp_form(cx),
            Some(Sub::Provider(kind)) => self.open_details(kind, cx),
            Some(Sub::ChatApp(platform)) => self.show_chat_app(Some(platform), cx),
            None => {}
        }
        self.restore_scroll();
    }

    /// The place showing, as a key for [`Self::scrolls`]: the page and its inner page.
    fn place(&self) -> String {
        format!("{}/{:?}", self.section, self.sub_page())
    }

    /// Notes how far the place showing is scrolled, before it is left.
    pub(super) fn remember_scroll(&mut self) {
        let offset = self.scroll.offset();
        self.scrolls.insert(self.place(), offset);
    }

    /// Scrolls the place now showing to where it was left, or to its top.
    fn restore_scroll(&mut self) {
        let offset = self
            .scrolls
            .get(&self.place())
            .copied()
            .unwrap_or_else(|| gpui::point(px(0.), px(0.)));
        self.scroll.set_offset(offset);
    }

    /// Leaves every inner page open for the page's list, as the breadcrumb's page does.
    pub(super) fn back_to_page_list(&mut self, cx: &mut Context<Self>) {
        // A form over a server's page closes, then the page; a step that leaves one open stops.
        for _ in 0..3 {
            let Some(open) = self.sub_page() else { return };
            self.go_back(cx);
            if self.sub_page() == Some(open) {
                return;
            }
        }
    }

    /// What the breadcrumb calls the inner page open, if any.
    pub(super) fn sub_page_label(&self) -> Option<String> {
        Some(match self.sub_page()? {
            Sub::McpServer(id) => self.mcp_server_name(&id)?,
            Sub::McpForm => self.mcp_form_title(),
            Sub::Provider(kind) => patchwork_ui::logos::agent_label(kind).to_string(),
            Sub::ChatApp(platform) => platform.label().to_string(),
        })
    }

    /// The inner page open on the page showing, if any. The server form comes before the
    /// server page it was opened from.
    fn sub_page(&self) -> Option<Sub> {
        match self.section {
            "mcp" if self.mcp_form().is_some() => Some(Sub::McpForm),
            "mcp" => self.mcp_server().map(Sub::McpServer),
            "providers" => self.details_kind().map(Sub::Provider),
            "chat-apps" => self.chat_app().map(Sub::ChatApp),
            _ => None,
        }
    }

    /// Goes back from the inner page open to its page's list.
    fn close_sub_page(&mut self, cx: &mut Context<Self>) {
        match self.section {
            "mcp" if self.mcp_form().is_some() => self.set_mcp_form_aside(cx),
            "mcp" => self.show_mcp_server(None, cx),
            "providers" => self.close_details(cx),
            "chat-apps" => self.show_chat_app(None, cx),
            _ => {}
        }
    }

    /// Shows the page `id` at its top, leaving the history as it is.
    fn show_section(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if id != self.section {
            self.icon_motion = Some((id, std::time::Instant::now()));
        }
        self.section = id;
        self.selects.get_mut().clear();
        // A theme written since the last look shows up.
        self.themes.loaded = false;
        // Costs add up again, counting replies since the last look.
        self.costs.invalidate();
        self.shortcuts.recording = None;
        self.shortcuts.recording_sigil = None;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }
}
