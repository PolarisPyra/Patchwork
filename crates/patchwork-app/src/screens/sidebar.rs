//! The sidebar: made with its view of the window, and what the window does when it asks.

use std::rc::Rc;

use gpui::{AnyView, App, Entity, WeakEntity, Window, prelude::*};
use patchwork_services::core::worktree::WorktreeMark;
use quilt::menu::PopupMenu;
use crate::sidebar::{Row, Sidebar, SidebarEvent, SidebarHost, View};

use crate::window::Workspace;

/// The sidebar's view of the workspace: what is open, the project, and the views it shows.
struct Host(WeakEntity<Workspace>);

impl SidebarHost for Host {
    fn view(&self, cx: &App) -> Option<View> {
        self.0.upgrade()?.read(cx).sidebar_view()
    }

    fn open_chat(&self, cx: &App) -> Option<String> {
        let workspace = self.0.upgrade()?;
        workspace.read(cx).chat.as_ref().map(|t| t.id.clone())
    }

    fn machine(&self, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).machine_host(cx)
    }

    fn worktree_mark(&self, chat: &str, cx: &App) -> Option<WorktreeMark> {
        self.0.upgrade()?.read(cx).worktree_marks.get(chat).copied()
    }

    fn has_draft(&self, chat: &str, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|w| w.read(cx).has_chat_draft(chat, cx))
    }

    fn changes(&self, cx: &App) -> Option<AnyView> {
        Some(self.0.upgrade()?.read(cx).changes_view.clone().into())
    }

    fn usage(&self, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        let workspace = self.0.upgrade()?;
        if let Some(view) = &workspace.read(cx).usage {
            return Some(view.clone().into());
        }
        Some(workspace.update(cx, |w, cx| {
            let view = Workspace::new_usage(window, cx);
            w.usage = Some(view.clone());
            view.into()
        }))
    }

    fn account_switcher(&self, _window: &mut Window, cx: &mut App) -> Option<AnyView> {
        let workspace = self.0.upgrade()?;
        if let Some(view) = &workspace.read(cx).account_switcher {
            return Some(view.clone().into());
        }
        Some(workspace.update(cx, |w, cx| {
            let view = w.new_account_switcher(cx);
            w.account_switcher = Some(view.clone());
            view.into()
        }))
    }

    fn row_menu(
        &self,
        row: Row,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        match self.0.upgrade() {
            Some(workspace) => {
                Workspace::fill_menu(&workspace, row.into(), false, menu, window, cx)
            }
            None => menu,
        }
    }
}

/// What the sidebar reads from the workspace, so a reply streaming into the open chat, which
/// redraws the workspace, does not redraw the sidebar too.
struct Shown {
    view: Option<View>,
    open_chat: Option<String>,
    machine: Option<String>,
    worktree_marks_version: u64,
    kept_drafts_version: u64,
    open_has_draft: bool,
}

impl Shown {
    fn matches(&self, w: &Workspace, cx: &App) -> bool {
        self.view == w.sidebar_view()
            && self.open_chat.as_deref() == w.chat.as_ref().map(|t| t.id.as_str())
            && self.machine.as_deref() == w.machine_host_str(cx)
            && self.worktree_marks_version == w.worktree_marks_version
            && self.kept_drafts_version == w.chat_drafts.kept_version()
            && self.open_has_draft == (w.chat.is_some() && w.composer.read(cx).has_draft(cx))
    }

    fn read(w: &Workspace, cx: &App) -> Self {
        Self {
            view: w.sidebar_view(),
            open_chat: w.chat.as_ref().map(|t| t.id.clone()),
            machine: w.machine_host(cx),
            worktree_marks_version: w.worktree_marks_version,
            kept_drafts_version: w.chat_drafts.kept_version(),
            open_has_draft: w.chat.is_some() && w.composer.read(cx).has_draft(cx),
        }
    }

    fn sync(
        seen: &std::cell::RefCell<Option<Self>>,
        workspace: &Entity<Workspace>,
        cx: &App,
    ) -> bool {
        let w = workspace.read(cx);
        if seen
            .borrow()
            .as_ref()
            .is_some_and(|prev| prev.matches(w, cx))
        {
            return false;
        }
        *seen.borrow_mut() = Some(Self::read(w, cx));
        true
    }
}

impl Workspace {
    pub(crate) fn new_sidebar(
        composer: &Entity<crate::chat::composer::Composer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Sidebar> {
        let workspace = cx.entity();
        let composer = composer.clone();
        let host = Rc::new(Host(workspace.downgrade()));
        let seen = std::rc::Rc::new(std::cell::RefCell::new(None::<Shown>));
        let sidebar = cx.new(|cx| {
            let seen_ws = std::rc::Rc::clone(&seen);
            cx.observe(&workspace, move |_, workspace, cx| {
                if Shown::sync(&seen_ws, &workspace, cx) {
                    cx.notify();
                }
            })
            .detach();
            let ws_for_composer = workspace.clone();
            let mut draft_seen = composer.read(cx).draft_stamp(cx);
            cx.observe(&composer, move |_, composer, cx| {
                if composer.read(cx).sync_draft_stamp(&mut draft_seen, cx) {
                    ws_for_composer.update(cx, Workspace::queue_draft_save);
                    if Shown::sync(&seen, &ws_for_composer, cx) {
                        cx.notify();
                    }
                }
            })
            .detach();
            Sidebar::new(host, cx)
        });
        cx.subscribe_in(&sidebar, window, Self::on_sidebar).detach();
        sidebar
    }

    /// Does what the sidebar asks.
    fn on_sidebar(
        &mut self,
        _: &Entity<Sidebar>,
        event: &SidebarEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SidebarEvent::Search => self.toggle_palette(window, cx),
            SidebarEvent::AddFolders(paths) => self.add_dropped_folders(paths, cx),
            SidebarEvent::OpenChat(id) => self.open_chat(id, cx),
            SidebarEvent::Archive(id) => self.archive(id, cx),
            SidebarEvent::NewChat { project, folder } => {
                self.new_chat_in(project.clone(), folder.as_deref(), window, cx);
            }
            SidebarEvent::OpenFolder => self.open_folder(window, cx),
            SidebarEvent::Changed => self.reload(cx),
            SidebarEvent::FocusWindow => window.focus(&self.focus, cx),
        }
    }
}

impl Workspace {
    /// Makes the sidebar footer's account switcher, which reads the window it sits beside.
    pub(crate) fn new_account_switcher(
        &self,
        cx: &mut Context<Self>,
    ) -> Entity<crate::sidebar::AccountSwitcher> {
        let workspace = cx.entity().downgrade();
        cx.new(|cx| crate::sidebar::AccountSwitcher::new(workspace, cx))
    }
}
