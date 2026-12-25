//! The sidebar's tasks view: the projects and their chats.

use quilt::button::ButtonVariants as _;
use quilt::ScrollableElement as _;
use quilt::Sizable as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    ClickEvent, DragMoveEvent, FontWeight, KeyDownEvent, Role, SharedString, div, prelude::*, px,
};
use patchwork_domain::chats::Chat;
use patchwork_client::local::core::projects::Project;
use patchwork_client::AppState;
use patchwork_ui::chat::chat_drag::{ChatDrag, ChatGhost};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_md, theme};

use crate::sidebar::chats_section::chats_section;
use crate::sidebar::chat_row::{
    RowStatus, TREE_GUTTER, TREE_ROW_H, TREE_SECTION_H, chat_row, needs_attention, plain_tree_row,
    plus_button, reveal_button, tree_row, working_shimmer,
};
use crate::sidebar::frame::{empty_row, fold_caret, group_icon, section_label};
use crate::sidebar::reorder::ProjectDrag;
use crate::sidebar::{Row, Sidebar};

pub(crate) const PROJECTS_SECTION: &str = "section:projects";

/// The Tasks view: the favorites, the chats, and the projects with their folders and tasks.
pub(crate) fn tasks_view(w: &mut Sidebar, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let t = *theme(cx);
    let attention_only = w.attention_only;
    let live: Vec<Arc<Chat>> = AppState::get(cx)
        .chats
        .iter()
        .filter(|th| {
            th.archived_at.is_none()
                && th.parent.is_none()
                && (!attention_only || needs_attention(th))
        })
        .cloned()
        .collect();
    let selected = w.host.open_chat(cx);
    // The list shows only what is on the machine picked in the toolbar.
    let host = w.host.machine(cx);
    let mut here: Vec<Project> = AppState::get(cx)
        .settings
        .projects
        .iter()
        .filter(|p| p.host() == host.as_deref())
        .cloned()
        .collect();
    let here_ids: HashSet<&str> = here.iter().map(|p| p.id.as_str()).collect();
    let mut rows: Vec<Row> = Vec::new();
    let favorites: Vec<&Arc<Chat>> = live
        .iter()
        .filter(|th| {
            th.favorite
                && th
                    .project_id
                    .as_deref()
                    .map_or(host.is_none(), |id| here_ids.contains(id))
        })
        .collect();
    if attention_only {
        let active: HashSet<&str> = live
            .iter()
            .filter(|th| !th.favorite)
            .filter_map(|th| th.project_id.as_deref())
            .collect();
        here.retain(|p| active.contains(p.id.as_str()));
    }
    let here_ids: HashSet<&str> = here.iter().map(|p| p.id.as_str()).collect();

    let mut tree = div()
        .id("tasks")
        .role(Role::Tree)
        .aria_label("Tasks")
        .group("tree")
        .flex()
        .flex_col()
        .gap(px(1.))
        .size_full()
        .p_2()
        .pl_1p5()
        .track_focus(&w.tree_focus)
        .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.tree_key(e, cx)))
        // Clear the thin overlay scrollbar along the tree's right edge while scrolling.
        .pr(px(patchwork_ui::roomy(4.) + TREE_GUTTER));

    if !favorites.is_empty() {
        tree = tree.child(section_label("Favorites", true, None, &t));
        let mut fav_list = div().flex_none().mx(px(-8.));
        for th in &favorites {
            rows.push(Row::Chat(th.id.clone()));
            fav_list = fav_list.child(chat_row(w, th, 0, selected.as_deref(), cx));
        }
        tree = tree.child(fav_list);
    }
    if host.is_none() {
        let mut chats: Vec<&Arc<Chat>> = live
            .iter()
            .filter(|th| th.project_id.is_none() && !th.favorite)
            .collect();
        chats.sort_by_key(|th| !th.pinned);
        tree = tree.children(chats_section(
            w,
            &chats,
            favorites.is_empty(),
            &mut rows,
            selected.as_deref(),
            attention_only,
            cx,
        ));
    }

    let project_ids: Vec<String> = here.iter().map(|p| p.id.clone()).collect();
    let projects_action = div()
        .flex()
        .flex_none()
        .items_center()
        .child(
            patchwork_ui::button("collapse-projects")
                .ghost()
                .size_6()
                .p_0()
                .icon(IconName::ArrowsOutLineVertical)
                .accessibility_label("Collapse projects")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.collapsed.extend(project_ids.iter().cloned());
                    this.save_collapsed(cx);
                    cx.notify();
                })),
        )
        .child(
            patchwork_ui::button("open-folder")
                .ghost()
                .size_6()
                .p_0()
                .icon(IconName::FolderPlus)
                .accessibility_label("Open folder")
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_folder(cx);
                })),
        )
        .into_any_element();
    let projects_open = !w.collapsed.contains(PROJECTS_SECTION);
    let projects_heading = div()
        .id("projects-section-heading")
        .role(Role::TreeItem)
        .aria_level(1)
        .aria_label("Projects")
        .aria_expanded(projects_open)
        .flex_none()
        .mr(px(-patchwork_ui::roomy(4.)))
        .flex()
        .items_center()
        .justify_between()
        .mt(px(if host.is_some() && favorites.is_empty() {
            4.
        } else {
            10.
        }))
        .h(px(patchwork_ui::roomy(TREE_SECTION_H)))
        .mb_0p5()
        .pl_0p5()
        .pr_2()
        .text_size(px(patchwork_ui::fs_sm()))
        .font_weight(FontWeight::BOLD)
        .text_color(t.text_subtle)
        .cursor_pointer()
        .hover(move |s| s.text_color(t.text))
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_collapsed(PROJECTS_SECTION, cx);
        }))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(
                    patchwork_ui::button("toggle-projects-section")
                        .ghost()
                        .small()
                        .w_4()
                        .h_5()
                        .p_0()
                        .flex_none()
                        .icon(if projects_open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretRight
                        })
                        .accessibility_label(if projects_open {
                            "Collapse projects"
                        } else {
                            "Expand projects"
                        })
                        .aria_expanded(projects_open)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_collapsed(PROJECTS_SECTION, cx);
                        })),
                )
                .child(div().min_w_0().truncate().child("PROJECTS")),
        )
        .child(projects_action);
    tree = tree.child(projects_heading);
    if projects_open && here.is_empty() {
        tree = tree.child(empty_row(
            if attention_only {
                "No project tasks need attention"
            } else {
                "No projects yet"
            },
            &t,
        ));
    }

    let mut tasks_by_project: HashMap<&str, Vec<&Arc<Chat>>> = HashMap::new();
    for th in live.iter().filter(|th| !th.favorite) {
        if let Some(id) = th.project_id.as_deref().filter(|id| here_ids.contains(id)) {
            tasks_by_project.entry(id).or_default().push(th);
        }
    }
    let mut folders_by_project: HashMap<String, Vec<_>> = HashMap::new();
    for f in AppState::get(cx).projects.iter() {
        if here_ids.contains(f.project_id.as_str()) {
            folders_by_project
                .entry(f.project_id.clone())
                .or_default()
                .push(f.clone());
        }
    }
    let mut projects = div().mx(px(-8.)).flex_none();
    for (project_ix, p) in here.iter().enumerate().filter(|_| projects_open) {
        let open = !w.collapsed.contains(&p.id);
        let tasks: Vec<&Arc<Chat>> = tasks_by_project
            .get(p.id.as_str())
            .cloned()
            .unwrap_or_default();
        let pinned: Vec<&&Arc<Chat>> = tasks.iter().filter(|th| th.pinned).collect();
        let unpinned: Vec<&&Arc<Chat>> = tasks.iter().filter(|th| !th.pinned).collect();
        let folders: Vec<_> = folders_by_project.get(&p.id).cloned().unwrap_or_default();
        let id = p.id.clone();
        let caret_id = p.id.clone();
        let target = Row::Project(p.id.clone());
        rows.push(target.clone());
        let picked = w.is_picked(&target);
        let cursor = !picked && w.is_cursor(&target);
        let probe = w.cursor_probe(&target);
        let pick = target.clone();
        let group = SharedString::from(format!("project-row:{}", p.id));
        let hover_id = format!("project:{}", p.id);
        let hovered = w.hovered_row.as_deref() == Some(hover_id.as_str());
        let collapsed_status = if open {
            RowStatus::Idle
        } else {
            RowStatus::highest(
                tasks
                    .iter()
                    .map(|th| RowStatus::of(th, selected.as_deref() == Some(th.id.as_str()))),
            )
        };
        let row_label = match collapsed_status {
            RowStatus::Waiting => format!("{}, a task needs input", p.name),
            RowStatus::Working => format!("{}, working", p.name),
            RowStatus::Failed => format!("{}, a task failed", p.name),
            RowStatus::Unread => format!("{}, unread tasks", p.name),
            RowStatus::Idle => p.name.clone(),
        };
        let renaming = w.rename_field(&target, cx);
        let is_renaming = renaming.is_some();
        let name = renaming.unwrap_or_else(|| match collapsed_status {
            RowStatus::Working => working_shimmer(
                SharedString::from(format!("sidebar-project-working:{}", p.id)),
                p.name.clone(),
                t.text_muted,
                true,
                &t,
                cx,
            )
            .flex_shrink_1()
            .text_size(px(fs_md()))
            .into_any_element(),
            RowStatus::Waiting => div()
                .flex_shrink_1()
                .min_w_0()
                .truncate()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::BOLD)
                .text_color(t.warning)
                .child(p.name.clone())
                .into_any_element(),
            RowStatus::Failed => div()
                .flex_shrink_1()
                .min_w_0()
                .truncate()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::BOLD)
                .text_color(t.danger)
                .child(p.name.clone())
                .into_any_element(),
            RowStatus::Unread => div()
                .flex_shrink_1()
                .min_w_0()
                .truncate()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::BOLD)
                .text_color(t.success)
                .child(p.name.clone())
                .into_any_element(),
            RowStatus::Idle => div()
                .flex_shrink_1()
                .min_w_0()
                .truncate()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::BOLD)
                .text_color(if open || hovered {
                    t.text
                } else {
                    t.text_muted
                })
                .child(p.name.clone())
                .into_any_element(),
        });
        let sorted = folders.iter().any(|f| f.sorted_by.is_some());
        let task_id = p.id.clone();
        let key = SharedString::from(format!("project:{}", p.id));
        let undo_id = p.id.clone();
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .when(sorted, |row| {
                row.child(
                    reveal_button(
                        &format!("undo-sort:{}", p.id),
                        format!("Undo sorting tasks in {} by provider", p.name),
                        IconName::ArrowCounterClockwise,
                        &t,
                    )
                    .opacity(0.65)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .focus(|s| s.opacity(1.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.undo_sort_by_agent(&undo_id, cx);
                    })),
                )
            })
            .child(
                plus_button(&format!("task:{}", p.id), format!("New task in {}", p.name)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.new_chat_in(Some(task_id.clone()), None, cx);
                    }),
                ),
            );
        let drop_project = p.id.clone();
        let drop_bg = t.bg_hover;
        let project_drag = ProjectDrag {
            project: p.id.clone(),
            name: p.name.clone().into(),
        };
        let row = plain_tree_row(key, row_label, 1, open, picked, &t)
            .when(!is_renaming, |s| s.h(px(patchwork_ui::roomy(TREE_ROW_H))))
            .group(group.clone())
            .when(cursor, |s| s.bg(t.tree_hover))
            .children(probe)
            .pl_0p5()
            .pr_1()
            .gap_1()
            .child(
                patchwork_ui::button(SharedString::from(format!("toggle-project:{caret_id}")))
                    .ghost()
                    .small()
                    .w_4()
                    .h_5()
                    .p_0()
                    .flex_none()
                    .icon(if open {
                        IconName::CaretDown
                    } else {
                        IconName::CaretRight
                    })
                    .accessibility_label(if open {
                        format!("Collapse {}", p.name)
                    } else {
                        format!("Expand {}", p.name)
                    })
                    .aria_expanded(open)
                    .tab_stop(false)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_collapsed(&caret_id, cx);
                    })),
            )
            .child(name)
            .when(!is_renaming, |row| row.child(div().flex_1()))
            .child(actions)
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                hover_row(this, *over, &hover_id, cx);
            }))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if !this.pick_row(&pick, e.modifiers(), cx) {
                    this.toggle_collapsed(&id, cx);
                }
            }))
            .drag_over::<ChatDrag>(move |s, _, _, _| s.bg(drop_bg))
            .on_drop(cx.listener(move |this, drag: &ChatDrag, _, cx| {
                this.drop_task_in_project(&drag.chat, &drop_project, cx);
            }))
            .when(!is_renaming, |row| {
                row.on_drag(project_drag, |drag, _, _, cx| {
                    let name = drag.name.clone();
                    cx.new(|_| ChatGhost::new(name))
                })
            });
        let row = w.with_menu(row, target, true, cx);

        let drop_after = w
            .project_drop
            .as_ref()
            .filter(|(id, _)| cx.has_active_drag() && *id == p.id)
            .map(|(_, after)| *after);
        let (hover_onto, drop_onto) = (p.id.clone(), p.id.clone());
        let mut group = div()
            .flex_none()
            .relative()
            .when(project_ix > 0, gpui::Styled::mt_2p5)
            .on_drag_move::<ProjectDrag>(cx.listener(
                move |this, e: &DragMoveEvent<ProjectDrag>, window, cx| {
                    let pos = e.event.position;
                    let after = e.bounds.contains(&pos).then(|| pos.y > e.bounds.center().y);
                    let drag = e.drag(cx).project.clone();
                    this.hover_project_drop(&drag, &hover_onto, after, window);
                },
            ))
            .on_drop(cx.listener(move |this, drag: &ProjectDrag, window, cx| {
                this.drop_project(&drag.project, &drop_onto, window, cx);
            }))
            .when_some(drop_after, |group, after| {
                let mark = div().absolute().left_2().right_2().h_0p5().bg(t.accent);
                group.child(if after {
                    mark.bottom(px(-5.))
                } else {
                    mark.top(px(if project_ix > 0 { -5. } else { -2. }))
                })
            })
            .child(row);
        if open {
            let mut children = div().flex().flex_col().pt_0p5().pb(px(1.));
            if tasks.is_empty() && folders.is_empty() {
                children = children.child(empty_row("No tasks yet", &t).pl(px(22.)));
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
                let cursor = !picked && w.is_cursor(&target);
                let probe = w.cursor_probe(&target);
                let pick = target.clone();
                let collapsed_status = if open {
                    RowStatus::Idle
                } else {
                    RowStatus::highest(
                        unpinned
                            .iter()
                            .filter(|th| th.folder_id.as_ref() == Some(&f.id))
                            .map(|th| {
                                RowStatus::of(th, selected.as_deref() == Some(th.id.as_str()))
                            }),
                    )
                };
                let row_label = match collapsed_status {
                    RowStatus::Waiting => format!("{}, a task needs input", f.name),
                    RowStatus::Working => format!("{}, working", f.name),
                    RowStatus::Failed => format!("{}, a task failed", f.name),
                    RowStatus::Unread => format!("{}, unread tasks", f.name),
                    RowStatus::Idle => f.name.clone(),
                };
                let name = w
                    .rename_field(&target, cx)
                    .unwrap_or_else(|| match collapsed_status {
                        RowStatus::Working => working_shimmer(
                            SharedString::from(format!("sidebar-folder-working:{}", f.id)),
                            f.name.clone(),
                            t.text_muted,
                            false,
                            &t,
                            cx,
                        )
                        .flex_1()
                        .relative()
                        .top(px(1.))
                        .text_size(px(fs_md()))
                        .into_any_element(),
                        RowStatus::Waiting => div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .relative()
                            .top(px(1.))
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.warning)
                            .child(f.name.clone())
                            .into_any_element(),
                        RowStatus::Failed => div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .relative()
                            .top(px(1.))
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.danger)
                            .child(f.name.clone())
                            .into_any_element(),
                        RowStatus::Unread => div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .relative()
                            .top(px(1.))
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.success)
                            .child(f.name.clone())
                            .into_any_element(),
                        RowStatus::Idle => div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .relative()
                            .top(px(1.))
                            .text_size(px(fs_md()))
                            .child(f.name.clone())
                            .into_any_element(),
                    });
                let (project_id, folder_id) = (p.id.clone(), f.id.clone());
                let (drop_project, drop_folder) = (p.id.clone(), f.id.clone());
                let drop_bg = t.bg_hover;
                let key = SharedString::from(key);
                let group = SharedString::from(format!("folder-row:{}", f.id));
                let folder_hover = format!("folder:{}", f.id);
                let lit = w.hovered_row.as_deref() == Some(folder_hover.as_str());
                let folder = tree_row(key, row_label, 2, open, picked, &t)
                    .group(group.clone())
                    .when(cursor, |s| s.bg(t.tree_hover))
                    .children(probe)
                    .pl(px(18.))
                    .pr_1()
                    .child(group_icon(IconName::FolderSimple, lit, &t))
                    .child(name)
                    .child(fold_caret(open, lit, &t))
                    .child(
                        plus_button(
                            &format!("folder-task:{}", f.id),
                            format!("New task in {}", f.name),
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
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        hover_row(this, *over, &folder_hover, cx);
                    }))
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
                let folder = w.with_menu(folder, target, true, cx);
                children = children.child(folder);
                if open {
                    let mut inside = div().py(px(1.));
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

    let tree = tree.w_full().h_auto().min_h_full().flex_none();
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id("tasks-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&w.tree_scroll)
                .child(tree),
        )
        .vertical_scrollbar(&w.tree_scroll)
}

fn hover_row(w: &mut Sidebar, over: bool, key: &str, cx: &mut Context<Sidebar>) {
    if over || w.hovered_row.as_deref() == Some(key) {
        w.hovered_row = over.then(|| key.to_string());
        cx.notify();
    }
}
