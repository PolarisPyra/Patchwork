//! What a row's menu offers and what each of its items does.

use patchwork_client::AppState;
use super::target::OpenMenu;
use super::target::Act;
use super::target::Item;
use super::target::Target;
use super::target::grouped;
use quilt::menu::{PopupMenu, PopupMenuItem};
use quilt::h_flex;
use patchwork_ui::actions::{
    MaximizePane, ReopenTab, SplitPaneDown, SplitPaneRight, SwapPaneDown, SwapPaneLeft,
    SwapPaneRight, SwapPaneUp,
};
use std::sync::Arc;
use gpui::{Entity, SharedString, Window, prelude::*, px};
use patchwork_services::core::chats::Chat;
use crate::chat::panes::{Dir, PaneId, Preset, Zone};
use crate::window::Workspace;
use crate::dialogs::granular::GranularScope;
use patchwork_ui::icons::IconName;

/// Toast key for undoing an archived project.
struct ProjectArchived;

impl Workspace {
    pub(crate) fn chat_by_id<'a>(&'a self, id: &str, cx: &'a gpui::App) -> Option<&'a Chat> {
        AppState::get(cx)
            .chats
            .iter()
            .find(|t| t.id == id)
            .map(Arc::as_ref)
    }

    pub(super) fn items(&self, target: &Target, from_tab: bool, cx: &gpui::App) -> Vec<Item> {
        let item = Item::new;
        let delete = || item("Delete permanently", IconName::Trash, Act::Remove).danger();
        let restore = || item("Restore", IconName::ArrowCounterClockwise, Act::Restore);
        let state = AppState::get(cx);
        match target {
            Target::Archived(_) => vec![delete()],
            Target::Many(targets) => self.many_items(targets, cx),
            Target::Tabs(project) => self.tab_items(project.as_deref(), cx),
            Target::Layouts => {
                let presets = Preset::ALL
                    .into_iter()
                    .map(|p| item(p.label(), p.icon(), Act::Preset(p)))
                    .collect();
                let named = self
                    .named_layouts
                    .iter()
                    .map(|(name, _)| {
                        Item::new(name.clone(), IconName::Star, Act::Layout(name.clone()))
                    })
                    .collect();
                grouped([presets, named])
            }
            Target::Pane(pane) => self.pane_items(*pane, cx),
            Target::Chat(id)
                if self
                    .chat_by_id(id, cx)
                    .is_some_and(|t| t.archived_at.is_some()) =>
            {
                grouped([vec![restore()], vec![delete()]])
            }
            Target::Chat(id) => self.chat_items(id, from_tab, cx),
            Target::Project(id) => {
                let project = state.settings.projects.iter().find(|p| &p.id == id);
                if project.is_some_and(|p| p.archived_at.is_some()) {
                    return grouped([
                        vec![item(
                            "Restore",
                            IconName::ArrowCounterClockwise,
                            Act::ArchiveProject(false),
                        )],
                        vec![item("Remove", IconName::Trash, Act::Remove).danger()],
                    ]);
                }
                let pinned = project.is_some_and(|p| p.pinned);
                // A project on an SSH host has no folder here to show.
                let remote =
                    project.is_some_and(|p| patchwork_services::platform::ssh::is_remote(&p.path));
                let mut tasks = vec![
                    item("Rename", IconName::PencilSimple, Act::Rename),
                    if pinned {
                        item("Unpin", IconName::PushPinSlash, Act::Pin(false))
                    } else {
                        item("Pin", IconName::PushPin, Act::Pin(true))
                    },
                    item(
                        "New task in a worktree",
                        IconName::Folders,
                        Act::WorktreeTask,
                    ),
                ];
                if !remote {
                    let in_place = !state.settings.uses_worktree(id);
                    tasks.push(if in_place {
                        item(
                            "Give tasks their own worktree",
                            IconName::Folders,
                            Act::EditInPlace(false),
                        )
                    } else {
                        item(
                            "Edit tasks in the project folder",
                            IconName::Folder,
                            Act::EditInPlace(true),
                        )
                    });
                }
                let mut settings = Vec::new();
                let defaults_label = if state.settings.granular_chats {
                    "Orchestration…"
                } else {
                    "Project defaults…"
                };
                settings.push(item(defaults_label, IconName::Gauge, Act::Granular));
                settings.push(item("Change folder…", IconName::Folder, Act::ChangeFolder));
                if !remote {
                    settings.push(item("Open folder", IconName::FolderOpen, Act::OpenFolder));
                }
                let archive = item("Archive", IconName::Archive, Act::ArchiveProject(true))
                    .disabled(self.is_project_working(id, cx));
                grouped([
                    tasks,
                    settings,
                    vec![
                        archive,
                        item("Remove", IconName::Trash, Act::Remove).danger(),
                    ],
                ])
            }
            Target::Folder(_) => grouped([
                vec![item("Rename", IconName::PencilSimple, Act::Rename)],
                vec![item("Remove", IconName::Trash, Act::Remove).danger()],
            ]),
        }
    }

    /// A chat's menu: its tabs and panes, how it is listed, what else it does, and archiving it.
    fn chat_items(&self, id: &str, from_tab: bool, cx: &gpui::App) -> Vec<Item> {
        let item = Item::new;
        let state = AppState::get(cx);
        let mut tabs = Vec::new();
        let mut close = Vec::new();
        let mut bulk = Vec::new();
        if self.has_tab(id) {
            if self.is_tab_pinned(id) {
                tabs.push(item(
                    "Unpin tab",
                    IconName::PushPinSlash,
                    Act::PinTab(false),
                ));
            } else {
                tabs.push(item("Pin tab", IconName::PushPin, Act::PinTab(true)));
            }
            close.push(item("Close tab", IconName::X, Act::CloseTab));
            let (left, right) = self.tabs_beside(id);
            if left || right {
                bulk.push(item(
                    if from_tab && left && right {
                        "All other tabs"
                    } else {
                        "Close other tabs"
                    },
                    IconName::XCircle,
                    Act::CloseOthers,
                ));
            }
            if right && (left || !from_tab) {
                bulk.push(item(
                    if from_tab {
                        "Tabs to the right"
                    } else {
                        "Close tabs to the right"
                    },
                    IconName::XCircle,
                    Act::CloseRight,
                ));
            }
        } else {
            tabs.push(item("Open in new tab", IconName::Plus, Act::OpenInNewTab));
        }
        if !from_tab {
            tabs.append(&mut close);
            tabs.append(&mut bulk);
        }
        if self.can_split(id, cx) {
            tabs.push(Item::submenu(
                "Split",
                IconName::SquareSplitHorizontal,
                vec![
                    item(
                        "Split right",
                        IconName::SquareSplitHorizontal,
                        Act::Split(Zone::Right),
                    ),
                    item(
                        "Split down",
                        IconName::SquareSplitVertical,
                        Act::Split(Zone::Bottom),
                    ),
                ],
            ));
        }
        let rename = item("Rename", IconName::PencilSimple, Act::Rename);
        let mut listed = Vec::new();
        if let Some(chat) = self.chat_by_id(id, cx) {
            listed.push(if chat.favorite {
                item(
                    "Remove from favorites",
                    IconName::Star,
                    Act::Favorite(false),
                )
            } else {
                item("Add to favorites", IconName::Star, Act::Favorite(true))
            });
            listed.push(if chat.pinned {
                item(
                    if from_tab {
                        "Unpin from sidebar"
                    } else {
                        "Unpin"
                    },
                    IconName::PushPinSlash,
                    Act::Pin(false),
                )
            } else {
                item(
                    if from_tab { "Pin in sidebar" } else { "Pin" },
                    IconName::PushPin,
                    Act::Pin(true),
                )
            });
        }
        let mut more = Vec::new();
        if state.settings.granular_chats {
            more.push(item("Orchestration…", IconName::Gauge, Act::Granular));
        }
        more.extend(self.chat_app_items(id, cx));
        let export = vec![
            item("Copy as Markdown", IconName::Copy, Act::CopyMarkdown),
            item("Export to…", IconName::Export, Act::Export),
        ];
        let logs = state
            .settings
            .logging
            .chat_menu
            .then(|| item("Open logs", IconName::FileText, Act::OpenLogs));
        let archive =
            item("Archive", IconName::Archive, Act::Remove).disabled(self.is_chat_working(id, cx));
        if !from_tab {
            listed.insert(0, rename);
            more.extend(export);
            more.extend(logs);
            return grouped([tabs, listed, more, vec![archive]]);
        }
        tabs.insert(0, rename);
        listed.extend(more);
        listed.extend(logs);
        listed.push(archive);
        tabs.push(Item::submenu("Chat", IconName::ChatCircle, listed));
        tabs.push(Item::submenu("Copy or export", IconName::Export, export));
        if bulk.len() > 1 {
            tabs.push(Item::submenu("Close other tabs", IconName::XCircle, bulk));
        } else {
            tabs.extend(bulk);
        }
        tabs.extend(close);
        tabs
    }

    /// The items that stop a chat app's conversation talking to the chat `id`.
    fn chat_app_items(&self, id: &str, cx: &gpui::App) -> Vec<Item> {
        let bound = AppState::get(cx)
            .chat_apps
            .get(id)
            .map_or(&[][..], |apps| apps.conversations.as_slice());
        bound
            .iter()
            // A conversation whose agent only works with this chat talks to another.
            .filter(|b| b.chat_id == id)
            .map(|b| {
                Item::new(
                    format!("Stop continuing on {}", b.platform.label()),
                    IconName::X,
                    Act::StopOn(b.platform, b.conversation.clone()),
                )
            })
            .collect()
    }

    /// The items for rows picked together: favorites and pins when they are all chats or tasks,
    /// pins and archive when they are all projects, and the one that archives or removes them all.
    fn many_items(&self, targets: &[Target], cx: &gpui::App) -> Vec<Item> {
        let chats: Vec<&Chat> = targets
            .iter()
            .filter_map(|t| match t {
                Target::Chat(id) => self.chat_by_id(id, cx),
                _ => None,
            })
            .collect();
        let state = AppState::get(cx);
        let projects: Vec<_> = targets
            .iter()
            .filter_map(|t| match t {
                Target::Project(id) => state.settings.projects.iter().find(|p| &p.id == id),
                _ => None,
            })
            .collect();
        let archiving = chats.len() == targets.len();
        let all_active_projects =
            projects.len() == targets.len() && projects.iter().all(|p| p.archived_at.is_none());
        let item = |label: &str, icon, act| Item::new(label.to_string(), icon, act);
        let mut open = Vec::new();
        if archiving && (2..=4).contains(&chats.len()) {
            open.push(item(
                "Open side by side",
                IconName::SquareSplitHorizontal,
                Act::SideBySide,
            ));
        }
        let mut listed = Vec::new();
        if archiving {
            // Some not yet a favorite, or not yet pinned: the item adds them all; otherwise it
            // takes them all off.
            let favorite = chats.iter().any(|t| !t.favorite);
            listed.push(if favorite {
                item("Add to favorites", IconName::Star, Act::Favorite(true))
            } else {
                item(
                    "Remove from favorites",
                    IconName::Star,
                    Act::Favorite(false),
                )
            });
            listed.push(if chats.iter().any(|t| !t.pinned) {
                item("Pin", IconName::PushPin, Act::Pin(true))
            } else {
                item("Unpin", IconName::PushPinSlash, Act::Pin(false))
            });
        } else if all_active_projects {
            listed.push(if projects.iter().any(|p| !p.pinned) {
                item("Pin", IconName::PushPin, Act::Pin(true))
            } else {
                item("Unpin", IconName::PushPinSlash, Act::Pin(false))
            });
        }
        let n = targets.len();
        let mut finish = Vec::new();
        if archiving {
            let archivable = chats
                .iter()
                .filter(|t| !self.is_chat_working(&t.id, cx))
                .count();
            let label = if archivable == 0 || archivable == n {
                format!("Archive {n} items")
            } else if archivable == 1 {
                "Archive 1 item".to_string()
            } else {
                format!("Archive {archivable} items")
            };
            finish.push(item(&label, IconName::Archive, Act::Remove).disabled(archivable == 0));
        } else {
            if all_active_projects {
                let archivable = projects
                    .iter()
                    .filter(|p| !self.is_project_working(&p.id, cx))
                    .count();
                let label = if archivable == 0 || archivable == n {
                    format!("Archive {n} projects")
                } else if archivable == 1 {
                    "Archive 1 project".to_string()
                } else {
                    format!("Archive {archivable} projects")
                };
                finish.push(
                    item(&label, IconName::Archive, Act::ArchiveProject(true))
                        .disabled(archivable == 0),
                );
            }
            finish.push(item(&format!("Remove {n} items"), IconName::Trash, Act::Remove).danger());
        }
        grouped([open, listed, finish])
    }

    /// A tab strip's menu: split the pane, show it alone, close it.
    fn pane_items(&self, pane: PaneId, _cx: &gpui::App) -> Vec<Item> {
        let item = Item::new;
        let layout = self.layouts.get(&None);
        let several = layout.is_some_and(|l| l.panes.len() > 1);
        let maximized = layout.is_some_and(|l| l.maximized.is_some());
        // The keys act on the focused pane, so only its menu shows them.
        let focused = layout.is_none_or(|l| l.focused == pane);
        let keyed = |item: Item, action: Box<dyn gpui::Action>| {
            if focused {
                Item {
                    keys: Some(std::rc::Rc::from(action)),
                    ..item
                }
            } else {
                item
            }
        };
        let split = vec![
            keyed(
                item(
                    "Split right",
                    IconName::SquareSplitHorizontal,
                    Act::SplitPane(Zone::Right),
                ),
                Box::new(SplitPaneRight),
            ),
            keyed(
                item(
                    "Split down",
                    IconName::SquareSplitVertical,
                    Act::SplitPane(Zone::Bottom),
                ),
                Box::new(SplitPaneDown),
            ),
        ];
        let mut view = Vec::new();
        if maximized {
            view.push(keyed(
                item("Show all panes", IconName::ArrowsInSimple, Act::Maximize),
                Box::new(MaximizePane),
            ));
        } else if several && layout.is_some_and(|l| l.focused == pane) {
            view.push(keyed(
                item("Maximize pane", IconName::ArrowsOutSimple, Act::Maximize),
                Box::new(MaximizePane),
            ));
        }
        let mut swap = Vec::new();
        let mut close = Vec::new();
        if several {
            view.push(if self.broadcasting {
                item(
                    "Stop sending to every pane",
                    IconName::PaperPlaneRight,
                    Act::Broadcast,
                )
            } else {
                item(
                    "Send messages to every pane",
                    IconName::PaperPlaneRight,
                    Act::Broadcast,
                )
            });
            if let Some(layout) = layout {
                let sides: [(&str, Dir, Box<dyn gpui::Action>); 4] = [
                    ("Pane left", Dir::Left, Box::new(SwapPaneLeft)),
                    ("Pane right", Dir::Right, Box::new(SwapPaneRight)),
                    ("Pane above", Dir::Up, Box::new(SwapPaneUp)),
                    ("Pane below", Dir::Down, Box::new(SwapPaneDown)),
                ];
                let sides: Vec<Item> = sides
                    .into_iter()
                    .filter_map(|(label, dir, action)| {
                        let other = layout.neighbour(pane, dir)?;
                        let swap = item(label, IconName::ArrowsLeftRight, Act::SwapPane(other));
                        Some(keyed(swap, action))
                    })
                    .collect();
                if !sides.is_empty() {
                    swap.push(Item::submenu("Swap with", IconName::ArrowsLeftRight, sides));
                }
            }
            close.push(item("Close pane", IconName::X, Act::ClosePane));
        }
        let mut reopen = Vec::new();
        if !self.closed_tabs.is_empty() {
            reopen.push(keyed(
                item(
                    "Reopen closed tab",
                    IconName::ArrowCounterClockwise,
                    Act::ReopenTab,
                ),
                Box::new(ReopenTab),
            ));
        }
        grouped([reopen, split, view, swap, close])
    }

    /// The tab add button's menu: a new task, then each of the project's tasks with no tab.
    fn tab_items(&self, project: Option<&str>, cx: &gpui::App) -> Vec<Item> {
        let new = Item::new(
            if project.is_some() {
                "New task"
            } else {
                "New chat"
            },
            IconName::Plus,
            Act::NewTaskTab,
        );
        let tasks = self
            .untabbed_tasks(project, cx)
            .into_iter()
            .chain(
                AppState::get(cx)
                    .chats
                    .iter()
                    .map(AsRef::as_ref)
                    .filter(|c| {
                        c.archived_at.is_none()
                            && c.parent.is_none()
                            && c.project_id.as_deref() != project
                            && !self.has_tab(&c.id)
                    }),
            )
            .map(|c| {
                let title = patchwork_ui::text::display_title(&c.title);
                let title = if title.trim().is_empty() {
                    "New chat".to_owned()
                } else {
                    title
                };
                let project = c.project_id.as_ref().and_then(|id| {
                    AppState::get(cx)
                        .settings
                        .projects
                        .iter()
                        .find(|p| p.id == *id)
                });
                let label: SharedString = match project {
                    Some(p) => format!("{}: {title}", p.name).into(),
                    None => title.into(),
                };
                Item::new(label, IconName::ChatCircle, Act::OpenTab(c.id.clone()))
            })
            .collect();
        grouped([vec![new], tasks])
    }

    /// Adds the rows for `items` to `menu`, each acting on `target` in this window.
    fn menu_items(
        mut menu: PopupMenu,
        items: Vec<Item>,
        target: &Target,
        workspace: &gpui::WeakEntity<Self>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        for item in items {
            if item.separated {
                menu = menu.separator();
            }
            if let Some(items) = item.submenu {
                let (target, workspace) = (target.clone(), workspace.clone());
                // The kit builds a submenu once, as it is added.
                let items = std::cell::Cell::new(Some(items));
                menu = menu.submenu_with_icon(
                    Some(item.icon.into()),
                    item.label,
                    window,
                    cx,
                    move |m, window, cx| {
                        let items = items.take().unwrap_or_default();
                        Self::menu_items(m, items, &target, &workspace, window, cx)
                    },
                );
                continue;
            }
            let (workspace, target, act) = (workspace.clone(), target.clone(), item.act);
            let row = if item.danger {
                let label = item.label.clone();
                PopupMenuItem::element(move |_, cx| {
                    h_flex()
                        .text_color(patchwork_ui::theme(cx).danger)
                        .child(label.clone())
                })
            } else {
                PopupMenuItem::new(item.label)
            };
            let mut row =
                row.icon(item.icon)
                    .disabled(item.disabled)
                    .on_click(move |_, window, cx| {
                        let _ = workspace.update(cx, |this, cx| {
                            this.act(target.clone(), act.clone(), window, cx);
                        });
                    });
            if let Some(keys) = item.keys {
                row = row.action(keys.boxed_clone());
            }
            menu = menu.item(row);
        }
        menu
    }

    /// Fills `menu`, the kit's menu for `target`, with its items, and keeps `target` as the open
    /// menu's until the menu closes, for the Delete key.
    ///
    /// The kit calls it as the menu opens, after the press, so `this` is not being updated.
    pub(crate) fn fill_menu(
        this: &Entity<Self>,
        target: Target,
        from_tab: bool,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let items = this.read(cx).items(&target, from_tab, cx);
        let menu = Self::menu_items(
            menu.min_w(px(180.)),
            items,
            &target,
            &this.downgrade(),
            window,
            cx,
        );
        let shown = cx.entity();
        this.update(cx, |this, cx| {
            let closed = cx.subscribe(&shown, |this, menu, _: &gpui::DismissEvent, _| {
                if this
                    .context_menu
                    .as_ref()
                    .is_some_and(|open| open.menu == menu.downgrade())
                {
                    this.context_menu = None;
                }
            });
            this.context_menu = Some(OpenMenu {
                target,
                menu: shown.downgrade(),
                _closed: closed,
            });
        });
        menu
    }

    /// Closes the open menu, if the kit still shows it, and gives the focus back to the window.
    fn close_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.context_menu.take() else {
            return;
        };
        if let Some(menu) = open.menu.upgrade() {
            menu.update(cx, |_, cx| cx.emit(gpui::DismissEvent));
            window.focus(&self.focus, cx);
        }
    }

    /// Runs the Delete key: on the row whose menu is open, else the picked rows, else the chat row
    /// just clicked while it is still the open one. A chat or task is archived, and an archived one
    /// is deleted for good once asked.
    pub(crate) fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.sidebar.read(cx).picked();
        let clicked = self.sidebar.read(cx).clicked();
        let open = self
            .context_menu
            .as_ref()
            .filter(|open| open.menu.upgrade().is_some())
            .map(|open| open.target.clone());
        let target = if let Some(target) = open {
            self.close_context_menu(window, cx);
            target
        } else if !picked.is_empty() {
            Target::Many(picked.into_iter().map(Target::from).collect())
        } else if let Some(crate::sidebar::Row::Chat(id)) = clicked
            && self
                .chat
                .as_ref()
                .is_some_and(|t| t.id == id && t.parent.is_none())
        {
            Target::Chat(id)
        } else {
            return;
        };
        self.act(target, Act::Remove, window, cx);
    }

    pub(super) fn act(
        &mut self,
        target: Target,
        act: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (&target, &act) {
            (_, Act::Rename) => {
                if let Some(row) = target.row() {
                    self.sidebar
                        .update(cx, |s, cx| s.start_rename(row, window, cx));
                }
                return;
            }
            (Target::Chat(id), Act::CloseTab) => return self.close_tab(id, cx),
            (Target::Chat(id), Act::PinTab(pin)) => return self.set_tab_pinned(id, *pin, cx),
            (Target::Pane(_), Act::ReopenTab) => return self.reopen_tab(cx),
            (Target::Chat(id), Act::CloseOthers) => return self.close_tabs_beside(id, false, cx),
            (Target::Chat(id), Act::CloseRight) => return self.close_tabs_beside(id, true, cx),
            (Target::Pane(pane), Act::SplitPane(zone)) => {
                return self.split_pane_at(*pane, *zone, cx);
            }
            (Target::Pane(_), Act::Maximize) => return self.toggle_maximized(cx),
            (Target::Pane(pane), Act::ClosePane) => return self.close_pane(*pane, cx),
            (Target::Pane(pane), Act::SwapPane(other)) => {
                return self.swap_panes(*pane, *other, cx);
            }
            (Target::Pane(_), Act::Broadcast) => return self.toggle_broadcast(cx),
            (Target::Many(targets), Act::SideBySide) => {
                let ids: Vec<String> = targets
                    .iter()
                    .filter_map(|t| match t {
                        Target::Chat(id) => Some(id.clone()),
                        _ => None,
                    })
                    .collect();
                return self.open_side_by_side(&ids, cx);
            }
            (Target::Tabs(project), Act::NewTaskTab) => {
                return self.new_task_tab(project.clone(), window, cx);
            }
            (Target::Layouts, Act::Preset(preset)) => return self.apply_preset(*preset, cx),
            (Target::Layouts, Act::Layout(name)) => return self.apply_named_layout(name, cx),
            (Target::Chat(id), Act::Split(zone)) => return self.open_in_split(id, *zone, cx),
            (Target::Chat(id), Act::OpenInNewTab) | (_, Act::OpenTab(id)) => {
                return self.open_in_new_tab(id, cx);
            }
            (Target::Chat(id), Act::Favorite(_) | Act::Pin(_) | Act::Restore) => {
                let id = id.clone();
                let change = move |core: &Arc<patchwork_services::core::Core>| match act {
                    Act::Favorite(on) => core.set_chat_favorite(&id, on),
                    Act::Pin(on) => core.set_chat_pinned(&id, on),
                    _ => core.chats().archive(&id, false),
                };
                return self.change("change the task list", change, cx);
            }
            (Target::Chat(id), Act::Remove)
                if self
                    .chat_by_id(id, cx)
                    .is_some_and(|t| t.archived_at.is_some()) =>
            {
                return self.confirm_delete(vec![id.clone()], window, cx);
            }
            (Target::Archived(ids), Act::Remove) => {
                return self.confirm_delete(ids.clone(), window, cx);
            }
            (Target::Chat(id), Act::Remove) => {
                if self.is_chat_working(id, cx) {
                    patchwork_ui::push_toast(
                        patchwork_ui::Toast::new("Stop the reply before archiving"),
                        window,
                        cx,
                    );
                    return;
                }
                return self.archive(id, cx);
            }
            (Target::Chat(id), Act::Granular) => {
                let scope = GranularScope::Chat(id.clone());
                return self.open_granular_dialog(scope, window, cx);
            }
            (Target::Project(id), Act::Granular) => {
                let scope = GranularScope::Project(id.clone());
                return self.open_granular_dialog(scope, window, cx);
            }
            (Target::Chat(id), Act::CopyMarkdown) => return self.copy_chat_markdown(id, cx),
            (Target::Chat(id), Act::Export) => return self.export_chat(id, cx),
            (Target::Chat(_), Act::StopOn(platform, chat)) => {
                let (platform, chat) = (*platform, chat.clone());
                let change = move |core: &Arc<patchwork_services::core::Core>| {
                    core.stop_continuing_on_chat(platform, &chat);
                    Ok(())
                };
                return self.change("stop continuing the chat on a chat app", change, cx);
            }
            (Target::Chat(id), Act::OpenLogs) => {
                let (core, id) = (Arc::clone(&self.core), id.clone());
                let report = cx.background_spawn(async move { core.chat_report(&id) });
                cx.spawn(async move |_, cx| match report.await {
                    Ok(path) => cx.update(|cx| patchwork_ui::reveal_path(&path, cx)),
                    Err(e) => {
                        log::warn!(error:% = e; "could not show the logs of the chat: {{error}}");
                    }
                })
                .detach();
                return;
            }
            (Target::Project(id), Act::Pin(on)) => {
                let (id, on) = (id.clone(), *on);
                let change = move |core: &Arc<patchwork_services::core::Core>| {
                    core.set_project_pinned(&id, on)
                };
                return self.change("pin the project", change, cx);
            }
            (Target::Project(id), Act::ArchiveProject(archive)) => {
                let (id, archive) = (id.clone(), *archive);
                if archive && self.is_project_working(&id, cx) {
                    patchwork_ui::push_toast(
                        patchwork_ui::Toast::new(
                            "Stop running tasks before archiving this project",
                        ),
                        window,
                        cx,
                    );
                    return;
                }
                let name = AppState::get(cx)
                    .settings
                    .projects
                    .iter()
                    .find(|p| p.id == id)
                    .map_or_else(|| "Project".to_string(), |p| p.name.clone());
                if archive
                    && self
                        .chat
                        .as_ref()
                        .is_some_and(|c| c.project_id.as_deref() == Some(id.as_str()))
                {
                    self.close_chat(cx);
                }
                let undo_id = id.clone();
                let workspace = cx.weak_entity();
                self.change(
                    if archive {
                        "archive the project"
                    } else {
                        "restore the project"
                    },
                    move |core| core.archive_project(&id, archive),
                    cx,
                );
                if archive {
                    let note = patchwork_ui::undo_toast::<ProjectArchived>(
                        format!("Archived {name}"),
                        format!("undo-archive-project-{undo_id}"),
                        move |_, cx| {
                            let restore_id = undo_id.clone();
                            let _ = workspace.update(cx, |this, cx| {
                                this.change(
                                    "restore the project",
                                    move |core| core.archive_project(&restore_id, false),
                                    cx,
                                );
                            });
                        },
                    );
                    patchwork_ui::push_toast(note, window, cx);
                }
                return;
            }
            (Target::Project(id), Act::WorktreeTask) => {
                return self.new_task_in_worktree(id.clone(), window, cx);
            }
            (Target::Project(id), Act::EditInPlace(on)) => {
                let (id, on) = (id.clone(), *on);
                let change = move |core: &Arc<patchwork_services::core::Core>| {
                    core.set_edits_in_place(&id, on)
                };
                return self.change("change where the project's tasks work", change, cx);
            }
            (Target::Project(id), Act::ChangeFolder) => {
                return self.change_project_folder(id.clone(), cx);
            }
            (Target::Project(id), Act::OpenFolder) => {
                let Some(project) = AppState::get(cx)
                    .settings
                    .projects
                    .iter()
                    .find(|p| &p.id == id)
                else {
                    return;
                };
                patchwork_ui::reveal_path(std::path::Path::new(&project.path), cx);
            }
            (Target::Project(_) | Target::Folder(_), Act::Remove) => {
                return self.remove_targets(&[target], window, cx);
            }
            (Target::Many(targets), Act::Remove) => {
                return self.remove_targets(targets, window, cx);
            }
            (Target::Many(targets), Act::ArchiveProject(true)) => {
                let ids: Vec<String> = targets
                    .iter()
                    .filter_map(|t| match t {
                        Target::Project(id) if !self.is_project_working(id, cx) => Some(id.clone()),
                        _ => None,
                    })
                    .collect();
                if ids.is_empty() {
                    patchwork_ui::push_toast(
                        patchwork_ui::Toast::new("Stop running tasks before archiving"),
                        window,
                        cx,
                    );
                    return;
                }
                if self
                    .chat
                    .as_ref()
                    .is_some_and(|c| c.project_id.as_ref().is_some_and(|pid| ids.contains(pid)))
                {
                    self.close_chat(cx);
                }
                let count = ids.len();
                let undo_ids = ids.clone();
                let workspace = cx.weak_entity();
                self.change(
                    "archive the projects",
                    move |core| {
                        for id in &ids {
                            core.archive_project(id, true)?;
                        }
                        Ok(())
                    },
                    cx,
                );
                let label = if count == 1 {
                    "Archived 1 project".to_string()
                } else {
                    format!("Archived {count} projects")
                };
                let note = patchwork_ui::undo_toast::<ProjectArchived>(
                    label,
                    "undo-archive-projects",
                    move |_, cx| {
                        let restore_ids = undo_ids.clone();
                        let _ = workspace.update(cx, |this, cx| {
                            this.change(
                                "restore the projects",
                                move |core| {
                                    for id in &restore_ids {
                                        core.archive_project(id, false)?;
                                    }
                                    Ok(())
                                },
                                cx,
                            );
                        });
                    },
                );
                patchwork_ui::push_toast(note, window, cx);
                return;
            }
            (Target::Many(targets), Act::Favorite(_) | Act::Pin(_)) => {
                let chat_ids: Vec<String> = targets
                    .iter()
                    .filter_map(|t| match t {
                        Target::Chat(id) => Some(id.clone()),
                        _ => None,
                    })
                    .collect();
                let project_ids: Vec<String> = targets
                    .iter()
                    .filter_map(|t| match t {
                        Target::Project(id) => Some(id.clone()),
                        _ => None,
                    })
                    .collect();
                let change = move |core: &Arc<patchwork_services::core::Core>| {
                    chat_ids.iter().try_for_each(|id| match act {
                        Act::Favorite(on) => core.set_chat_favorite(id, on),
                        _ => core.set_chat_pinned(id, matches!(act, Act::Pin(true))),
                    })?;
                    if let Act::Pin(on) = act {
                        project_ids
                            .iter()
                            .try_for_each(|id| core.set_project_pinned(id, on))?;
                    }
                    Ok(())
                };
                return self.change("change the task list", change, cx);
            }
            _ => {}
        }
        self.reload(cx);
    }
}
