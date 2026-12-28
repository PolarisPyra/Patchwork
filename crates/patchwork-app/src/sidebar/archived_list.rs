//! `ArchivedView`: chats and tasks moved out of the task list, under the project and
//! folder each came from, in their task-list order. Restoring one puts it back where it was.

use std::cmp::Reverse;
use std::sync::Arc;

use quilt::ScrollableElement as _;
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_domain::chats::Chat;
use patchwork_client::local::core::projects::Project;
use patchwork_client::AppState;
use quilt::button::ButtonVariants as _;
use quilt::Sizable as _;
use patchwork_ui::text::display_title;
use patchwork_ui::logos::{agent_label, agent_logo};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{fs_md, radius_sm, theme};

use crate::sidebar::chat_row::{TREE_GUTTER, TREE_ROW_H, indent_guide, tree_row};
use crate::sidebar::frame::{empty_row, twistie};
use crate::sidebar::{Row, Sidebar};

/// The Archived view.
pub(crate) fn archived_view(w: &mut Sidebar, cx: &mut Context<Sidebar>) -> impl IntoElement {
    let t = *theme(cx);
    let state = AppState::get(cx).clone();
    let archived = state
        .chats
        .iter()
        .filter(|th| th.archived_at.is_some() && th.parent.is_none())
        .cloned();
    let selected = w.host.open_chat(cx);
    let selected = selected.as_deref();
    let archived: Vec<Arc<Chat>> = archived.collect();
    let chats: Vec<&Chat> = archived
        .iter()
        .map(Arc::as_ref)
        .filter(|th| th.project_id.is_none())
        .collect();
    let mut archived_projects: Vec<&Project> = state
        .settings
        .projects
        .iter()
        .filter(|p| p.archived_at.is_some())
        .collect();
    archived_projects.sort_by_key(|p| Reverse(p.archived_at));
    let empty = archived.is_empty() && archived_projects.is_empty();

    let muted = t.text_muted;
    let heading = div()
        .h_8()
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .pl_3()
        .pr(px(18.))
        .text_size(px(fs_md()))
        .font_weight(FontWeight::BOLD)
        .child("Archived")
        .when(!empty, |s| {
            s.child(
                patchwork_ui::button("archived-collapse-all")
                    .ghost()
                    .small()
                    .icon(IconName::ArrowsInLineVertical)
                    .accessibility_label("Collapse all")
                    .text_color(muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let projects = AppState::get(cx)
                            .settings
                            .projects
                            .iter()
                            .map(|p| p.id.clone());
                        this.archived_collapsed.insert("projects".into());
                        this.archived_collapsed.insert("chats".into());
                        this.archived_collapsed.extend(projects);
                        cx.notify();
                    })),
            )
        });

    let mut groups = div().mx(px(-patchwork_ui::roomy(4.))).flex_none();
    if !archived_projects.is_empty() {
        let rows: Vec<AnyElement> = archived_projects
            .iter()
            .map(|p| archived_project_row(w, p, cx))
            .collect();
        groups = groups.child(archived_projects_group(w, rows, cx));
    }
    if !chats.is_empty() {
        let mut rows = Vec::new();
        for th in &chats {
            rows.push(archived_row(w, th, false, selected, cx));
        }
        groups = groups.child(group(
            w,
            "chats",
            "Chats".into(),
            false,
            &chats,
            16.,
            rows,
            cx,
        ));
    }
    for p in &state.settings.projects {
        let tasks: Vec<&Chat> = archived
            .iter()
            .map(Arc::as_ref)
            .filter(|th| th.project_id.as_ref() == Some(&p.id))
            .collect();
        if tasks.is_empty() {
            continue;
        }
        let mut rows = Vec::new();
        for f in state.projects.iter().filter(|f| f.project_id == p.id) {
            let inside: Vec<&Chat> = tasks
                .iter()
                .copied()
                .filter(|th| th.folder_id.as_ref() == Some(&f.id))
                .collect();
            if inside.is_empty() {
                continue;
            }
            let mut folder_rows = Vec::new();
            for th in &inside {
                folder_rows.push(archived_row(w, th, true, selected, cx));
            }
            let key = format!("folder:{}", f.id);
            rows.push(
                group(w, &key, f.name.clone(), true, &inside, 24., folder_rows, cx)
                    .into_any_element(),
            );
        }
        let folder_ids: Vec<&str> = state
            .projects
            .iter()
            .filter(|f| f.project_id == p.id)
            .map(|f| f.id.as_str())
            .collect();
        let top: Vec<&Chat> = tasks
            .iter()
            .copied()
            .filter(|th| {
                !th.folder_id
                    .as_deref()
                    .is_some_and(|f| folder_ids.contains(&f))
            })
            .collect();
        for th in &top {
            rows.push(archived_row(w, th, false, selected, cx));
        }
        groups = groups.child(group(
            w,
            &p.id,
            p.name.clone(),
            false,
            &tasks,
            16.,
            rows,
            cx,
        ));
    }

    let tree = div()
        .id("archived")
        .role(Role::Tree)
        .aria_label("Archived")
        .group("tree")
        .flex()
        .flex_col()
        .gap(px(1.))
        .size_full()
        .p_2()
        .pl_1p5()
        // Rows end where the Tasks tree's do.
        .pr(px(patchwork_ui::roomy(4.) + TREE_GUTTER))
        .when(empty, |s| {
            s.child(empty_row("Nothing archived", &t).mt(px(-10.)).px_1())
        })
        .child(groups);
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(heading)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(tree.overflow_y_scrollbar()),
        )
}

/// A project's, folder's or the chats' header, which opens and closes the rows under it. Its menu
/// deletes every archived chat or task under it.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is a separate piece of what it draws"
)]
fn group(
    w: &Sidebar,
    key: &str,
    name: String,
    folder: bool,
    inside: &[&Chat],
    guide: f32,
    rows: Vec<AnyElement>,
    cx: &mut Context<Sidebar>,
) -> Div {
    let t = *theme(cx);
    let open = !w.archived_collapsed.contains(key);
    let (toggle_key, key_toggle, ids) = (
        key.to_string(),
        key.to_string(),
        inside.iter().map(|th| th.id.clone()).collect::<Vec<_>>(),
    );
    let label = div().flex_1().min_w_0().truncate().child(name.clone());
    let header = tree_row(
        SharedString::from(format!("archived:{key}")),
        name,
        if folder { 2 } else { 1 },
        open,
        false,
        &t,
    )
    .pl(px(if folder { 12. } else { 4. }))
    .child(twistie(open))
    .child(if folder {
        label.text_size(px(fs_md()))
    } else {
        label.font_weight(FontWeight::BOLD)
    })
    .on_click(cx.listener(move |this, _, _, cx| {
        if !this.archived_collapsed.remove(&toggle_key) {
            this.archived_collapsed.insert(toggle_key.clone());
        }
        cx.notify();
    }))
    .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
        match event.keystroke.key.as_str() {
            "enter" | "space" => {
                if !this.archived_collapsed.remove(&key_toggle) {
                    this.archived_collapsed.insert(key_toggle.clone());
                }
                cx.stop_propagation();
                cx.notify();
            }
            "left" => {
                if this.archived_collapsed.insert(key_toggle.clone()) {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "right" => {
                if this.archived_collapsed.remove(&key_toggle) {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }));
    let header = w.with_menu(header, Row::Archived(ids), false, cx);
    div().flex_none().child(header).when(open, |s| {
        s.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .py(px(1.))
                .child(indent_guide(guide, &t))
                .children(rows),
        )
    })
}

/// An archived chat or task: its title, the restore button it shows while hovered, and its agent.
fn archived_row(
    w: &Sidebar,
    th: &Chat,
    nested: bool,
    selected: Option<&str>,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let t = *theme(cx);
    let picked = selected == Some(th.id.as_str());
    let title = display_title(&th.title);
    let group = SharedString::from(format!("row:{}", th.id));
    let (fill, hover) = if picked {
        (t.bg_accent_soft, t.tree_selected)
    } else {
        (gpui::transparent_black(), t.tree_hover)
    };
    let (id, key_id, restore_id) = (th.id.clone(), th.id.clone(), th.id.clone());
    let target = Row::Chat(th.id.clone());
    let row = div()
        .id(SharedString::from(format!("archived-chat:{}", th.id)))
        .group(group.clone())
        .role(Role::TreeItem)
        .aria_level(if nested { 3 } else { 2 })
        .aria_selected(picked)
        .aria_label(title.clone())
        .tab_index(0)
        .h(px(patchwork_ui::roomy(TREE_ROW_H)))
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .ml(px(if nested { 26. } else { 18. }))
        .mr_1()
        .pl_1p5()
        .pr_1p5()
        .mb_0p5()
        .rounded(px(radius_sm()))
        .text_color(t.text)
        .bg(fill)
        .hover(move |s| s.bg(hover))
        .focus(move |s| s.bg(hover))
        .cursor_pointer()
        .child(div().flex_1().min_w_0().truncate().child(title.clone()))
        .child(
            patchwork_ui::button(SharedString::from(format!("restore:{}", th.id)))
                .ghost()
                .accessibility_label(format!("Restore {title}"))
                .size_5()
                .p_0()
                .rounded(px(radius_sm()))
                .text_color(t.text_muted)
                .opacity(0.)
                .group_hover(group, |s| s.opacity(1.))
                .focus(|s| s.opacity(1.))
                .child(icon(IconName::ArrowCounterClockwise, 16.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let id = restore_id.clone();
                    this.change(
                        "restore the chat",
                        move |core| core.chats().archive(&id, false),
                        cx,
                    );
                })),
        )
        .child(
            div()
                .id("agent")
                .role(Role::Image)
                .size_4()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .aria_label(agent_label(th.agent))
                .child(agent_logo(th.agent, th.model.as_deref(), 14.)),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.open_chat(&id, cx)))
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                this.open_chat(&key_id, cx);
                cx.stop_propagation();
            }
        }));
    w.with_menu(row, target, false, cx).into_any_element()
}

/// The collapsible header for archived projects.
fn archived_projects_group(w: &Sidebar, rows: Vec<AnyElement>, cx: &mut Context<Sidebar>) -> Div {
    let t = *theme(cx);
    let key = "projects";
    let open = !w.archived_collapsed.contains(key);
    let header = tree_row(
        SharedString::from("archived:projects"),
        "Projects".to_string(),
        1,
        open,
        false,
        &t,
    )
    .pl(px(4.))
    .child(twistie(open))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::BOLD)
            .child("Projects"),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        if !this.archived_collapsed.remove("projects") {
            this.archived_collapsed.insert("projects".to_string());
        }
        cx.notify();
    }))
    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
        match event.keystroke.key.as_str() {
            "enter" | "space" => {
                if !this.archived_collapsed.remove("projects") {
                    this.archived_collapsed.insert("projects".to_string());
                }
                cx.stop_propagation();
                cx.notify();
            }
            "left" => {
                if this.archived_collapsed.insert("projects".to_string()) {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "right" => {
                if this.archived_collapsed.remove("projects") {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }));
    div().flex_none().child(header).when(open, |s| {
        s.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .py(px(1.))
                .child(indent_guide(16., &t))
                .children(rows),
        )
    })
}

/// An archived project row: its folder icon, name, and hover/click restore action.
fn archived_project_row(w: &Sidebar, project: &Project, cx: &mut Context<Sidebar>) -> AnyElement {
    let t = *theme(cx);
    let group = SharedString::from(format!("archived-project-row:{}", project.id));
    let (id, key_id, restore_id) = (project.id.clone(), project.id.clone(), project.id.clone());
    let name = project.name.clone();
    let target = Row::Project(project.id.clone());
    let row = div()
        .id(SharedString::from(format!(
            "archived-project:{}",
            project.id
        )))
        .group(group.clone())
        .role(Role::TreeItem)
        .aria_level(2)
        .aria_label(format!("Restore {name}"))
        .tab_index(0)
        .h(px(patchwork_ui::roomy(TREE_ROW_H)))
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .ml(px(18.))
        .mr_1()
        .pl_1p5()
        .pr_1p5()
        .mb_0p5()
        .rounded(px(radius_sm()))
        .text_color(t.text)
        .hover(move |s| s.bg(t.tree_hover))
        .focus(move |s| s.bg(t.tree_hover))
        .cursor_pointer()
        .child(icon(IconName::FolderSimple, 15.).text_color(t.text_muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(name.clone()),
        )
        .child(
            patchwork_ui::button(SharedString::from(format!(
                "restore-project:{}",
                project.id
            )))
            .ghost()
            .accessibility_label(format!("Restore {name}"))
            .size_5()
            .p_0()
            .rounded(px(radius_sm()))
            .text_color(t.text_muted)
            .opacity(0.)
            .group_hover(group, |s| s.opacity(1.))
            .focus(|s| s.opacity(1.))
            .child(icon(IconName::ArrowCounterClockwise, 16.))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let id = restore_id.clone();
                this.change(
                    "restore the project",
                    move |core| core.archive_project(&id, false),
                    cx,
                );
            })),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let id = id.clone();
            this.change(
                "restore the project",
                move |core| core.archive_project(&id, false),
                cx,
            );
        }))
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                let id = key_id.clone();
                this.change(
                    "restore the project",
                    move |core| core.archive_project(&id, false),
                    cx,
                );
                cx.stop_propagation();
            }
        }));
    w.with_menu(row, target, false, cx).into_any_element()
}
