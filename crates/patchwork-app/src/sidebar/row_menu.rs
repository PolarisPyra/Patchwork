//! A row's right-click menu: what the sidebar offers itself, such as a project's new task and
//! new folder, ahead of what the window adds through [`SidebarHost::row_menu`].
//!
//! [`SidebarHost::row_menu`]: crate::sidebar::SidebarHost::row_menu

use std::rc::Rc;

use quilt::menu::{ContextMenu, ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use quilt::button::ButtonVariants as _;
use gpui::{Anchor, SharedString, Window, prelude::*, px};
use patchwork_client::AppState;
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, radius_sm};

use crate::sidebar::{Row, Sidebar};

/// What a row's menu does that the sidebar does itself. The row's hover buttons do the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Own {
    NewTask,
    NewFolder,
    SortByProvider,
    UndoSort,
}

impl Own {
    fn label(self) -> &'static str {
        match self {
            Self::NewTask => "New task",
            Self::NewFolder => "New folder",
            Self::SortByProvider => "Sort into folders by provider",
            Self::UndoSort => "Undo sorting by provider",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::NewTask => IconName::Plus,
            Self::NewFolder => IconName::FolderPlus,
            Self::SortByProvider => IconName::MagicWand,
            Self::UndoSort => IconName::ArrowCounterClockwise,
        }
    }
}

/// What `row`'s menu offers from the sidebar, in order. `sorted` says whether the project has
/// folders sorted by provider, which can be undone.
fn own_items(row: &Row, sorted: bool) -> Vec<Own> {
    match row {
        Row::Project(_) if sorted => vec![
            Own::NewTask,
            Own::NewFolder,
            Own::SortByProvider,
            Own::UndoSort,
        ],
        Row::Project(_) => vec![Own::NewTask, Own::NewFolder, Own::SortByProvider],
        Row::Folder(_) => vec![Own::NewTask],
        _ => Vec::new(),
    }
}

impl Sidebar {
    /// Gives `el`, the element of `row`, its right-click menu.
    ///
    /// With `picks`, a right-click on one of the picked rows acts on all of them, and on any other
    /// row lets the picks go, as [`Sidebar::menu_row`] decides.
    pub(crate) fn with_menu<E>(
        &self,
        el: E,
        row: Row,
        picks: bool,
        cx: &Context<Self>,
    ) -> ContextMenu<E>
    where
        E: InteractiveElement + ParentElement + Styled,
    {
        let (sidebar, host) = (cx.weak_entity(), Rc::clone(&self.host));
        el.context_menu(move |menu, window, cx| {
            let row = if picks {
                sidebar
                    .update(cx, |s, cx| {
                        cx.notify();
                        s.menu_row(row.clone())
                    })
                    .unwrap_or_else(|_| row.clone())
            } else {
                row.clone()
            };
            fill_menu(row, &sidebar, &host, menu, window, cx)
        })
    }

    pub(crate) fn menu_button(
        &self,
        id: &str,
        row: Row,
        label: String,
        t: &Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (sidebar, host) = (cx.weak_entity(), Rc::clone(&self.host));
        let (owner, menu_chat) = (cx.weak_entity(), id.to_string());
        patchwork_ui::button(SharedString::from(format!("actions:{id}")))
            .text()
            .child(patchwork_ui::icons::icon(IconName::DotsThreeBold, 18.))
            .accessibility_label(label)
            .size_6()
            .p_0()
            .tab_stop(true)
            .rounded(px(radius_sm()))
            .text_color(t.text_muted)
            .focus(|s| s.opacity(1.))
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                fill_menu(row.clone(), &sidebar, &host, menu, window, cx)
            })
            // The button is drawn only while its row is hovered, and the menu lives in it, so
            // it stays drawn while the menu is open; otherwise the menu closes as it opens.
            .on_open_change(move |open, _, cx| {
                let _ = owner.update(cx, |s, cx| {
                    s.menu_row = open.then(|| menu_chat.clone());
                    cx.notify();
                });
            })
    }
}

fn fill_menu(
    row: Row,
    sidebar: &gpui::WeakEntity<Sidebar>,
    host: &Rc<dyn crate::sidebar::SidebarHost>,
    mut menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (project, folder) = match &row {
        Row::Project(id) => (Some(id.clone()), None),
        Row::Folder(id) => {
            let project = AppState::get(cx)
                .projects
                .iter()
                .find(|f| &f.id == id)
                .map(|f| f.project_id.clone());
            (project, Some(id.clone()))
        }
        _ => (None, None),
    };
    let sorted = project.as_ref().is_some_and(|p| {
        AppState::get(cx)
            .projects
            .iter()
            .any(|f| &f.project_id == p && f.sorted_by.is_some())
    });
    let own = own_items(&row, sorted);
    if let Some(project) = project.filter(|_| !own.is_empty()) {
        for act in own {
            let (sidebar, project, folder) = (sidebar.clone(), project.clone(), folder.clone());
            let item =
                PopupMenuItem::new(act.label())
                    .icon(act.icon())
                    .on_click(move |_, window, cx| {
                        let _ = sidebar.update(cx, |s, cx| match act {
                            Own::NewTask => {
                                s.new_chat_in(Some(project.clone()), folder.clone(), cx);
                            }
                            Own::NewFolder => s.new_folder(&project, window, cx),
                            Own::SortByProvider => s.sort_by_agent(&project, cx),
                            Own::UndoSort => s.undo_sort_by_agent(&project, cx),
                        });
                    });
            menu = menu.item(item);
        }
        menu = menu.separator();
    }
    host.row_menu(row, menu, window, cx)
}
