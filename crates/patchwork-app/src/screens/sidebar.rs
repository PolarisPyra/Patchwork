//! The sidebar: made with its view of the window, and what the window does when it asks.

// Rust guideline compliant 2026-11-29

use patchwork_desktop_chat::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyView, App, Entity, WeakEntity, Window, prelude::*};
use patchwork_services::core::projects::Project;
use patchwork_services::core::worktree::WorktreeMark;
use gpui::component::menu::PopupMenu;
use patchwork_desktop_sidebar::{Row, Sidebar, SidebarEvent, SidebarHost, View};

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

    fn project(&self, cx: &App) -> Option<Project> {
        self.0.upgrade()?.read(cx).project(cx).cloned()
    }

    fn machine(&self, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).machine_host(cx)
    }

    fn worktree_mark(&self, chat: &str, cx: &App) -> Option<WorktreeMark> {
        self.0.upgrade()?.read(cx).worktree_marks.get(chat).copied()
    }

    fn changes(&self, cx: &App) -> Option<AnyView> {
        Some(self.0.upgrade()?.read(cx).changes_view.clone().into())
    }

    fn usage(&self, cx: &App) -> Option<AnyView> {
        Some(self.0.upgrade()?.read(cx).usage.clone().into())
    }

    fn row_menu(
        &self,
        row: Row,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        match self.0.upgrade() {
            Some(workspace) => Workspace::fill_menu(&workspace, row.into(), menu, window, cx),
            None => menu,
        }
    }
}

/// What the sidebar reads from the workspace, so a reply streaming into the open chat, which
/// redraws the workspace, does not redraw the sidebar too.
#[derive(PartialEq)]
struct Shown {
    view: Option<View>,
    open_chat: Option<String>,
    machine: Option<String>,
    worktree_marks: HashMap<String, WorktreeMark>,
}

impl Shown {
    fn read(workspace: &Entity<Workspace>, cx: &App) -> Self {
        let w = workspace.read(cx);
        Self {
            view: w.sidebar_view(),
            open_chat: w.chat.as_ref().map(|t| t.id.clone()),
            machine: w.machine_host(cx),
            worktree_marks: w.worktree_marks.clone(),
        }
    }
}

impl Workspace {
    /// Makes the sidebar, which draws again when what it shows from the workspace changes.
    pub(crate) fn new_sidebar(window: &mut Window, cx: &mut Context<Self>) -> Entity<Sidebar> {
        let workspace = cx.entity();
        let host = Rc::new(Host(workspace.downgrade()));
        let mut seen = None;
        let sidebar = cx.new(|cx| {
            cx.observe(&workspace, move |_, workspace, cx| {
                let now = Some(Shown::read(&workspace, cx));
                if now != seen {
                    seen = now;
                    cx.notify();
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
            SidebarEvent::StartTask { title, prompt } => self.start_task(title, prompt.clone(), cx),
            SidebarEvent::Changed => self.reload(cx),
            SidebarEvent::FocusWindow => window.focus(&self.focus, cx),
        }
    }
}
