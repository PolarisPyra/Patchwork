//! `ArchivedView`: agents, chats and tasks moved out of the task list, under the project and
//! folder each came from, in their task-list order. Restoring one puts it back where it was.

// Rust guideline compliant 2026-11-28

use std::sync::Arc;

use gpui::component::scroll::ScrollableElement as _;
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::agents::Agent;
use patchwork_model::chats::Chat;
use patchwork_client::AppState;
use gpui::component::avatar::Avatar;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use patchwork_design_text::display_title;
use patchwork_views_logos::{agent_label, agent_logo};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{fs_md, fs_sm, radius_sm, theme};

use crate::chat_row::{TREE_GUTTER, indent_guide, tree_row};
use crate::frame::{empty_row, twistie};
use crate::{Row, Sidebar};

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
    // An agent's runs are listed under the agent, not with the chats and projects.
    let agent_of = |th: &Chat| {
        th.agent_id
            .as_ref()
            .and_then(|id| state.agents.iter().find(|b| &b.id == id))
            .cloned()
    };
    let (runs, archived): (Vec<Arc<Chat>>, Vec<Arc<Chat>>) =
        archived.partition(|th| agent_of(th).is_some());
    let run_agents: Vec<Agent> = state
        .agents
        .iter()
        .filter(|b| runs.iter().any(|th| th.agent_id.as_ref() == Some(&b.id)))
        .cloned()
        .collect();
    let chats: Vec<&Chat> = archived
        .iter()
        .map(Arc::as_ref)
        .filter(|th| th.project_id.is_none())
        .collect();

    let agents: Vec<&Agent> = state
        .agents
        .iter()
        .filter(|b| b.archived_at.is_some())
        .collect();
    let empty = archived.is_empty() && runs.is_empty() && agents.is_empty();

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
        .font_weight(FontWeight::SEMIBOLD)
        .child("Archived")
        .when(!empty, |s| {
            s.child(
                patchwork_design_theme::button("archived-collapse-all")
                    .text()
                    .small()
                    .accessibility_label("Collapse all")
                    .font_weight(FontWeight::NORMAL)
                    .text_color(muted)
                    .child(icon(IconName::ArrowsInLineVertical, 15.))
                    .child(div().text_size(px(fs_sm())).child("Collapse all"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let projects = AppState::get(cx)
                            .settings
                            .projects
                            .iter()
                            .map(|p| p.id.clone());
                        this.archived_collapsed.insert("chats".into());
                        this.archived_collapsed.insert("agents".into());
                        let runs = AppState::get(cx)
                            .agents
                            .iter()
                            .map(|b| format!("agent:{}", b.id));
                        this.archived_collapsed.extend(runs);
                        this.archived_collapsed.extend(projects);
                        cx.notify();
                    })),
            )
        });

    let mut groups = div().mx(px(-8.)).flex_none();
    if !agents.is_empty() {
        groups = groups.child(agents_group(w, &agents, cx));
    }
    for agent in &run_agents {
        let mine: Vec<&Chat> = runs
            .iter()
            .map(Arc::as_ref)
            .filter(|th| th.agent_id.as_ref() == Some(&agent.id))
            .collect();
        let rows = mine
            .iter()
            .map(|th| archived_row(w, th, false, selected, cx))
            .collect();
        let key = format!("agent:{}", agent.id);
        groups = groups.child(group(
            w,
            &key,
            agent.name.clone(),
            false,
            &mine,
            16.,
            rows,
            cx,
        ));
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
        // Rows end where the Tasks tree's do.
        .pr(px(8. + TREE_GUTTER))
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
    let (toggle_key, ids) = (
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
        label.font_weight(FontWeight::MEDIUM)
    })
    .on_click(cx.listener(move |this, _, _, cx| {
        if !this.archived_collapsed.remove(&toggle_key) {
            this.archived_collapsed.insert(toggle_key.clone());
        }
        cx.notify();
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

/// The archived agents' header, which opens and closes them, and each agent with its restore button.
/// The header's menu deletes every archived agent.
fn agents_group(w: &Sidebar, agents: &[&Agent], cx: &mut Context<Sidebar>) -> Div {
    let t = *theme(cx);
    let open = !w.archived_collapsed.contains("agents");
    let header = tree_row(
        "archived:agents".into(),
        "Agents".into(),
        1,
        open,
        false,
        &t,
    )
    .pl_1()
    .child(twistie(open))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .child("Agents"),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        if !this.archived_collapsed.remove("agents") {
            this.archived_collapsed.insert("agents".into());
        }
        cx.notify();
    }));
    let ids = agents.iter().map(|a| a.id.clone()).collect();
    let header = w.with_menu(header, Row::ArchivedAgents(ids), false, cx);
    let row_hover = t.tree_hover;
    let rows = agents.iter().map(|agent| {
        let restore = agent.id.clone();
        let target = Row::Agent(agent.id.clone());
        let row = div()
            .id(SharedString::from(format!("archived-agent:{}", agent.id)))
            .role(Role::TreeItem)
            .aria_level(2)
            .aria_label(agent.name.clone())
            .tab_index(0)
            .h(px(patchwork_design_theme::roomy(28.)))
            .flex_none()
            .flex()
            .items_center()
            .gap_1p5()
            .ml(px(30.))
            .mr_1()
            .pl_2()
            .pr_2()
            .mb_0p5()
            .rounded(px(radius_sm()))
            .text_color(t.text)
            .hover(move |s| s.bg(row_hover))
            .child(Avatar::new().name(agent.name.clone()).with_size(px(16.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(agent.name.clone()),
            )
            .child(
                patchwork_design_theme::button(SharedString::from(format!(
                    "restore-agent:{}",
                    agent.id
                )))
                .ghost()
                .accessibility_label(format!("Restore {}", agent.name))
                .tooltip("Restore")
                .size_5()
                .p_0()
                .rounded(px(radius_sm()))
                .text_color(t.text_muted)
                .child(icon(IconName::ArrowCounterClockwise, 16.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_agent_archived(&restore, false, cx);
                })),
            );
        w.with_menu(row, target, false, cx)
    });
    let rows: Vec<_> = rows.collect();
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
    let (id, restore_id) = (th.id.clone(), th.id.clone());
    let target = Row::Chat(th.id.clone());
    let row = div()
        .id(SharedString::from(format!("archived-chat:{}", th.id)))
        .group(group.clone())
        .role(Role::TreeItem)
        .aria_level(if nested { 3 } else { 2 })
        .aria_selected(picked)
        .aria_label(title.clone())
        .tab_index(0)
        .h(px(patchwork_design_theme::roomy(28.)))
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .ml(px(if nested { 38. } else { 30. }))
        .mr_1()
        .pl_2()
        .pr_2()
        .mb_0p5()
        .rounded(px(radius_sm()))
        .text_color(t.text)
        .bg(fill)
        .hover(move |s| s.bg(hover))
        .child(div().flex_1().min_w_0().truncate().child(title.clone()))
        .child(
            patchwork_design_theme::button(SharedString::from(format!("restore:{}", th.id)))
                .ghost()
                .accessibility_label(format!("Restore {title}"))
                .tooltip("Restore")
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
        .on_click(cx.listener(move |this, _, _, cx| this.open_chat(&id, cx)));
    w.with_menu(row, target, false, cx).into_any_element()
}
