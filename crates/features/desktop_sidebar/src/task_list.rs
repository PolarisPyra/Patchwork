//! The sidebar's tasks view: the projects and their chats.

// Rust guideline compliant 2026-10-09

use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use std::sync::Arc;

use gpui::{
    ClickEvent, Div, FontWeight, MouseButton, MouseDownEvent, Role, SharedString, Stateful, div,
    prelude::*, px,
};
use patchwork_model::chats::Chat;
use patchwork_client::local::core::projects::Project;
use patchwork_client::AppState;
use patchwork_views_chat::chat_drag::ChatDrag;
use patchwork_design_components::{button, scrollbar};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{fs_md, theme};

use crate::agents_section::agents_section;
use crate::chat_row::{TREE_GUTTER, chat_row, indent_guide, reveal_button, tree_row};
use crate::frame::{empty_row, section_label, twistie};
use crate::{Row, Sidebar};

/// The Tasks view: the favorites, the agents, and the projects with their folders and tasks.
pub(crate) fn tasks_view(w: &mut Sidebar, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let t = *theme(cx);
    // An agent's runs are listed under the agent, not with the chats and projects.
    let (agent_runs, live): (Vec<Arc<Chat>>, Vec<Arc<Chat>>) = AppState::get(cx)
        .chats
        .iter()
        .filter(|th| th.archived_at.is_none() && th.parent.is_none())
        .cloned()
        .partition(|th| th.agent_id.is_some());
    // An agent's page takes the chat's place, so no chat shows as picked under it.
    let selected = w
        .host
        .open_chat(cx)
        .filter(|_| w.host.agent_shown(cx).is_none());
    // The list shows only what is on the machine picked in the toolbar.
    let host = w.host.machine(cx);
    let here: Vec<Project> = AppState::get(cx)
        .settings
        .projects
        .iter()
        .filter(|p| p.host() == host.as_deref())
        .cloned()
        .collect();
    // A chat outside any project runs on this computer.
    let on_machine = |th: &Chat| match &th.project_id {
        Some(id) => here.iter().any(|p| &p.id == id),
        None => host.is_none(),
    };
    // The rows in the order they are drawn, for Shift+click to pick a run of them.
    let mut rows: Vec<Row> = Vec::new();
    let favorites: Vec<&Chat> = live
        .iter()
        .map(Arc::as_ref)
        .filter(|th| th.favorite && on_machine(th))
        .collect();

    let mut tree = div()
        .id("tasks")
        .role(Role::Tree)
        .aria_label("Tasks")
        .group("tree")
        .track_scroll(&w.tree_scroll)
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(1.))
        .size_full()
        .p(px(8.))
        // The web tree's `overflow-y: scroll` keeps a 10px scrollbar gutter, so rows end clear of it.
        .pr(px(8. + TREE_GUTTER));

    if !favorites.is_empty() {
        tree = tree.child(section_label("Favorites", true, None, &t));
        for th in &favorites {
            rows.push(Row::Chat(th.id.clone()));
            tree = tree.child(chat_row(w, th, 0, selected.as_deref(), cx));
        }
    }
    // Chats outside a project are reached from search and the Archived page.
    if host.is_none() {
        let runs: Vec<&Chat> = agent_runs.iter().map(Arc::as_ref).collect();
        tree = tree.children(agents_section(
            w,
            &runs,
            favorites.is_empty(),
            &mut rows,
            selected.as_deref(),
            cx,
        ));
    }

    let (muted, fg) = (t.text_muted, t.text);
    let projects_action = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(
            button("collapse-all", "Collapse all")
                .gap(px(4.))
                .text_color(muted)
                .hover(move |s| s.text_color(fg))
                .child(icon(IconName::ArrowsInLineVertical, 15.))
                .child("Collapse all")
                .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
        )
        .child(
            Button::new("open-folder")
                .cursor_pointer()
                .ghost()
                .small()
                .icon(IconName::FolderPlus)
                .accessibility_label("Open folder")
                .on_click(cx.listener(|this, _, _, cx| this.open_folder(cx))),
        )
        .into_any_element();
    tree = tree.child(section_label(
        "Projects",
        host.is_some() && favorites.is_empty(),
        Some(projects_action),
        &t,
    ));
    if here.is_empty() {
        tree = tree.child(empty_row("No projects yet", &t));
    }

    let mut projects = div().mx(px(-8.)).flex_none();
    for p in &here {
        let open = !w.collapsed.contains(&p.id);
        let tasks: Vec<&Chat> = live
            .iter()
            .map(Arc::as_ref)
            .filter(|th| th.project_id.as_ref() == Some(&p.id) && !th.favorite)
            .collect();
        let pinned: Vec<&&Chat> = tasks.iter().filter(|th| th.pinned).collect();
        let unpinned: Vec<&&Chat> = tasks.iter().filter(|th| !th.pinned).collect();
        let folders: Vec<_> = AppState::get(cx)
            .projects
            .iter()
            .filter(|f| f.project_id == p.id)
            .cloned()
            .collect();
        let id = p.id.clone();
        let target = Row::Project(p.id.clone());
        rows.push(target.clone());
        let picked = w.is_picked(&target);
        let pick = target.clone();
        let name = w.rename_field(&target, cx).unwrap_or_else(|| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(p.name.clone())
                .into_any_element()
        });
        let sorted = folders.iter().any(|f| f.sorted_by.is_some());
        let (sort_id, folder_id, task_id) = (p.id.clone(), p.id.clone(), p.id.clone());
        let key = SharedString::from(format!("project:{}", p.id));
        let group = SharedString::from(format!("project-row:{}", p.id));
        // Shown on hover or focus, and always in the accessibility tree, over the end of the name.
        let reveal = |b: Stateful<Div>| {
            b.opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .focus(|s| s.opacity(1.))
        };
        let undo_id = p.id.clone();
        let actions = div()
            .absolute()
            .right(px(2.))
            .flex()
            .items_center()
            .gap(px(4.))
            .when(sorted, |row| {
                row.child(reveal(
                    reveal_button(
                        &format!("undo-sort:{}", p.id),
                        format!("Undo sorting tasks in {} by provider", p.name),
                        IconName::ArrowCounterClockwise,
                        &t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.undo_sort_by_agent(&undo_id, cx);
                    })),
                ))
            })
            .child(reveal(
                reveal_button(
                    &format!("sort:{}", p.id),
                    format!("Sort tasks in {} into folders by provider", p.name),
                    IconName::MagicWand,
                    &t,
                )
                // The wand is drawn right of centre, so it needs 2px more to look evenly spaced.
                .mr(px(2.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.sort_by_agent(&sort_id, cx);
                })),
            ))
            .child(reveal(
                reveal_button(
                    &format!("folder:{}", p.id),
                    format!("New folder in {}", p.name),
                    IconName::FolderPlus,
                    &t,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.new_folder(&folder_id, window, cx);
                })),
            ))
            .child(reveal(
                reveal_button(
                    &format!("task:{}", p.id),
                    format!("New task in {}", p.name),
                    IconName::Plus,
                    &t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.new_chat_in(Some(task_id.clone()), None, cx);
                })),
            ));
        // On hover the name ends before the buttons: 24px each, 4px apart (6px after the wand),
        // 2px from the edge.
        let buttons = if sorted { 4. } else { 3. };
        let clear = buttons * 28. + 6.;
        let row = tree_row(key, p.name.clone(), 1, open, picked, &t)
            .group(group.clone())
            .group_hover(group, move |s| s.pr(px(clear)))
            .relative()
            .pl(px(4.))
            .child(twistie(open))
            .child(name)
            .child(actions)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    let row = this.menu_row(target.clone());
                    this.open_menu(row, e, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if !this.pick_row(&pick, e.modifiers(), cx) {
                    this.toggle_collapsed(&id, cx);
                }
            }));

        let mut group = div().flex_none().child(row);
        if open {
            let mut children = div()
                .relative()
                .flex()
                .flex_col()
                .py(px(1.))
                .child(indent_guide(16.));
            if tasks.is_empty() && folders.is_empty() {
                children = children.child(
                    div()
                        .h(px(patchwork_design_theme::roomy(28.)))
                        .flex()
                        .items_center()
                        .pl(px(30.))
                        .text_size(px(fs_md()))
                        .text_color(t.text_muted)
                        .child("No tasks yet"),
                );
            }
            for th in &pinned {
                rows.push(Row::Chat(th.id.clone()));
                children = children.child(chat_row(w, th, 1, selected.as_deref(), cx));
            }
            for f in &folders {
                let key = format!("folder:{}", f.id);
                let open = !w.collapsed.contains(&key);
                let toggle_key = key.clone();
                let target = Row::Folder(f.id.clone());
                rows.push(target.clone());
                let picked = w.is_picked(&target);
                let pick = target.clone();
                let name = w.rename_field(&target, cx).unwrap_or_else(|| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .child(f.name.clone())
                        .into_any_element()
                });
                let (project_id, folder_id) = (p.id.clone(), f.id.clone());
                let (drop_project, drop_folder) = (p.id.clone(), f.id.clone());
                let drop_bg = t.bg_hover;
                let key = SharedString::from(key);
                let group = SharedString::from(format!("folder-row:{}", f.id));
                let folder = tree_row(key, f.name.clone(), 2, open, picked, &t)
                    .group(group.clone())
                    .pl(px(12.))
                    .child(twistie(open))
                    .child(name)
                    .child(
                        reveal_button(
                            &format!("folder-task:{}", f.id),
                            format!("New task in {}", f.name),
                            IconName::Plus,
                            &t,
                        )
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .focus(|s| s.opacity(1.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let (project, folder) = (project_id.clone(), folder_id.clone());
                            this.new_chat_in(Some(project), Some(folder), cx);
                        })),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            let row = this.menu_row(target.clone());
                            this.open_menu(row, e, window, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        if !this.pick_row(&pick, e.modifiers(), cx) {
                            this.toggle_collapsed(&toggle_key, cx);
                        }
                    }))
                    // A task dropped on a folder goes last in it.
                    .drag_over::<ChatDrag>(move |s, _, _, _| s.bg(drop_bg))
                    .on_drop(cx.listener(move |this, drag: &ChatDrag, _, cx| {
                        this.drop_task_in_folder(&drag.chat, &drop_project, &drop_folder, cx);
                    }));
                children = children.child(folder);
                if open {
                    let mut inside = div().relative().py(px(1.)).child(indent_guide(24.));
                    for th in unpinned
                        .iter()
                        .filter(|th| th.folder_id.as_ref() == Some(&f.id))
                    {
                        rows.push(Row::Chat(th.id.clone()));
                        inside = inside.child(chat_row(w, th, 2, selected.as_deref(), cx));
                    }
                    children = children.child(inside);
                }
            }
            for th in unpinned.iter().filter(|th| th.folder_id.is_none()) {
                rows.push(Row::Chat(th.id.clone()));
                children = children.child(chat_row(w, th, 1, selected.as_deref(), cx));
            }
            group = group.child(children);
        }
        projects = projects.child(group);
    }
    tree = tree.child(projects);
    w.picking.tree = rows;

    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(tree)
        .children(scrollbar(&w.tree_scroll, TREE_GUTTER, 2., t.border_strong))
}
