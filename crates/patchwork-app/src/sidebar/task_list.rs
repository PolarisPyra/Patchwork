//! The sidebar's tasks view: the projects and their chats.

use quilt::button::ButtonVariants as _;
use quilt::menu::{DropdownMenu as _, PopupMenuItem};
use quilt::ScrollableElement as _;
use quilt::Sizable as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    Anchor, AnyElement, ClickEvent, DragMoveEvent, FontWeight, KeyDownEvent, Role, SharedString,
    Window, div, prelude::*, px,
};
use patchwork_domain::chats::Chat;
use patchwork_domain::projects::ProjectSort;
use patchwork_client::local::core::projects::{Folder, Project};
use patchwork_client::AppState;
use patchwork_ui::chat::chat_drag::{ChatDrag, ChatGhost};
use patchwork_ui::editor::Input;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_md, fs_sm, radius_sm, theme};

use crate::sidebar::chats_section::chats_section;
use crate::sidebar::chat_row::{
    RowStatus, TREE_GUTTER, TREE_ROW_H, chat_row, needs_attention, plain_tree_row, plus_button,
    reveal_button, tree_row, working_shimmer,
};
use crate::sidebar::frame::{empty_row, fold_caret, group_icon, section_heading, section_label};
use crate::sidebar::motion::{disclosure_box, exiting_project_row};
use crate::sidebar::reorder::ProjectDrag;
use crate::sidebar::{Row, Sidebar, SidebarEvent};

pub(crate) const PROJECTS_SECTION: &str = "section:projects";

/// The label a row reads out for its name in `status`.
fn status_label(name: &str, status: RowStatus) -> String {
    match status {
        RowStatus::Waiting => format!("{name}, a task needs input"),
        RowStatus::Working => format!("{name}, working"),
        RowStatus::Failed => format!("{name}, a task failed"),
        RowStatus::Unread => format!("{name}, unread tasks"),
        RowStatus::Idle => name.to_owned(),
    }
}

#[derive(PartialEq, Eq)]
struct TasksProjectionKey {
    revision: u64,
    host: Option<String>,
    attention_only: bool,
    filter_trimmed: String,
    project_sort: ProjectSort,
}

struct ProjectedFolder {
    folder: Folder,
    tasks: Vec<Arc<Chat>>,
}

struct ProjectedProject {
    project: Project,
    all_tasks: Vec<Arc<Chat>>,
    pinned: Vec<Arc<Chat>>,
    folders: Vec<ProjectedFolder>,
    unfoldered: Vec<Arc<Chat>>,
    sorted_by_provider: bool,
}

pub(crate) struct TasksProjection {
    key: TasksProjectionKey,
    filtering: bool,
    known_on_host: HashSet<String>,
    favorites: Vec<Arc<Chat>>,
    standalone_chats: Vec<Arc<Chat>>,
    projects: Vec<ProjectedProject>,
    current_order: Vec<(String, String)>,
    project_ids: Vec<String>,
    has_pinned: bool,
}

impl TasksProjection {
    fn build(key: TasksProjectionKey, cx: &gpui::App) -> Self {
        let state = AppState::get(cx);
        let attention_only = key.attention_only;
        let project_sort = key.project_sort;
        let live: Vec<Arc<Chat>> = state
            .chats
            .iter()
            .filter(|th| {
                th.archived_at.is_none()
                    && th.parent.is_none()
                    && (!attention_only || needs_attention(th))
            })
            .cloned()
            .collect();
        let all_on_host: Vec<Project> = state
            .settings
            .projects
            .iter()
            .filter(|p| p.host() == key.host.as_deref())
            .cloned()
            .collect();
        let known_on_host: HashSet<String> = all_on_host.iter().map(|p| p.id.clone()).collect();
        let mut here: Vec<Project> = all_on_host
            .iter()
            .filter(|p| p.archived_at.is_none())
            .cloned()
            .collect();
        let active_ids: HashSet<&str> = here.iter().map(|p| p.id.as_str()).collect();
        let favorites: Vec<Arc<Chat>> = live
            .iter()
            .filter(|th| {
                th.favorite
                    && th
                        .project_id
                        .as_deref()
                        .map_or(key.host.is_none(), |id| active_ids.contains(id))
            })
            .cloned()
            .collect();
        let filtering = !key.filter_trimmed.is_empty();
        if filtering {
            here.retain(|p| {
                p.name.to_lowercase().contains(&key.filter_trimmed)
                    || p.path.to_lowercase().contains(&key.filter_trimmed)
            });
        }
        if attention_only {
            let active: HashSet<&str> = live
                .iter()
                .filter(|th| !th.favorite)
                .filter_map(|th| th.project_id.as_deref())
                .collect();
            here.retain(|p| active.contains(p.id.as_str()));
        }
        let mut latest_by_project: HashMap<&str, u64> = HashMap::new();
        for th in &live {
            if let Some(pid) = th.project_id.as_deref() {
                let at = th.messages.last().map_or(th.created_at, |m| m.created_at);
                latest_by_project
                    .entry(pid)
                    .and_modify(|prev| {
                        if at > *prev {
                            *prev = at;
                        }
                    })
                    .or_insert(at);
            }
        }
        let manual_index: HashMap<&str, usize> = all_on_host
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.as_str(), i))
            .collect();
        here.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| match project_sort {
                    ProjectSort::Manual => std::cmp::Ordering::Equal,
                    ProjectSort::Recent => {
                        let ta = latest_by_project.get(a.id.as_str()).copied().unwrap_or(0);
                        let tb = latest_by_project.get(b.id.as_str()).copied().unwrap_or(0);
                        tb.cmp(&ta)
                    }
                    ProjectSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                })
                .then_with(|| {
                    let ia = manual_index
                        .get(a.id.as_str())
                        .copied()
                        .unwrap_or(usize::MAX);
                    let ib = manual_index
                        .get(b.id.as_str())
                        .copied()
                        .unwrap_or(usize::MAX);
                    ia.cmp(&ib)
                })
        });
        let here_ids: HashSet<&str> = here.iter().map(|p| p.id.as_str()).collect();
        let current_order: Vec<(String, String)> = here
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let project_ids: Vec<String> = here.iter().map(|p| p.id.clone()).collect();
        let has_pinned = here.iter().any(|p| p.pinned);

        let mut standalone_chats: Vec<Arc<Chat>> = if key.host.is_none() {
            live.iter()
                .filter(|th| th.project_id.is_none() && !th.favorite)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        standalone_chats.sort_by_key(|th| !th.pinned);

        let mut tasks_by_project: HashMap<&str, Vec<Arc<Chat>>> = HashMap::new();
        for th in live.iter().filter(|th| !th.favorite) {
            if let Some(id) = th.project_id.as_deref().filter(|id| here_ids.contains(id)) {
                tasks_by_project.entry(id).or_default().push(Arc::clone(th));
            }
        }
        let mut folders_by_project: HashMap<&str, Vec<Folder>> = HashMap::new();
        for f in state.projects.iter() {
            if here_ids.contains(f.project_id.as_str()) {
                folders_by_project
                    .entry(f.project_id.as_str())
                    .or_default()
                    .push(f.clone());
            }
        }

        let projects = here
            .into_iter()
            .map(|project| {
                let all_tasks = tasks_by_project
                    .remove(project.id.as_str())
                    .unwrap_or_default();
                let mut pinned = Vec::new();
                let mut tasks_by_folder: HashMap<&str, Vec<Arc<Chat>>> = HashMap::new();
                let mut unfoldered = Vec::new();
                for th in &all_tasks {
                    if th.pinned {
                        pinned.push(Arc::clone(th));
                    } else if let Some(fid) = th.folder_id.as_deref() {
                        tasks_by_folder.entry(fid).or_default().push(Arc::clone(th));
                    } else {
                        unfoldered.push(Arc::clone(th));
                    }
                }
                let raw_folders = folders_by_project
                    .remove(project.id.as_str())
                    .unwrap_or_default();
                let sorted_by_provider = raw_folders.iter().any(|f| f.sorted_by.is_some());
                let folders = raw_folders
                    .into_iter()
                    .map(|folder| {
                        let tasks = tasks_by_folder
                            .remove(folder.id.as_str())
                            .unwrap_or_default();
                        ProjectedFolder { folder, tasks }
                    })
                    .collect();
                ProjectedProject {
                    project,
                    all_tasks,
                    pinned,
                    folders,
                    unfoldered,
                    sorted_by_provider,
                }
            })
            .collect();

        Self {
            key,
            filtering,
            known_on_host,
            favorites,
            standalone_chats,
            projects,
            current_order,
            project_ids,
            has_pinned,
        }
    }
}

/// How a project or folder row's name is laid out.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate layout difference between project and folder rows"
)]
struct NameStyle {
    shimmer_id: String,
    bold_working: bool,
    flex_1: bool,
    offset: bool,
    bold_idle: bool,
    idle_color: Option<gpui::Hsla>,
    hover_group: Option<SharedString>,
}

/// `name` drawn in the color and weight of `status`, shimmering while it works.
fn status_name(
    style: NameStyle,
    name: String,
    status: RowStatus,
    t: &Theme,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let styled = |color: Option<gpui::Hsla>, bold: bool| {
        let el = div().min_w_0().truncate().text_size(px(fs_md()));
        let el = if style.flex_1 {
            el.flex_1()
        } else {
            el.flex_shrink_1()
        };
        let el = if style.offset {
            el.relative().top(px(1.))
        } else {
            el
        };
        let el = if bold {
            el.font_weight(FontWeight::BOLD)
        } else {
            el
        };
        let el = match color {
            Some(color) => el.text_color(color),
            None => el,
        };
        let el = match (&style.hover_group, status) {
            (Some(group), RowStatus::Idle) => {
                let text = t.text;
                el.group_hover(group.clone(), move |s| s.text_color(text))
            }
            _ => el,
        };
        el.child(name.clone()).into_any_element()
    };
    match status {
        RowStatus::Working => {
            let el = working_shimmer(
                SharedString::from(style.shimmer_id),
                name,
                t.text_muted,
                style.bold_working,
                t,
                cx,
            );
            let el = if style.flex_1 {
                el.flex_1()
            } else {
                el.flex_shrink_1()
            };
            let el = if style.offset {
                el.relative().top(px(1.))
            } else {
                el
            };
            el.text_size(px(fs_md())).into_any_element()
        }
        RowStatus::Waiting => styled(Some(t.warning), true),
        RowStatus::Failed => styled(Some(t.danger), true),
        RowStatus::Unread => styled(Some(t.success), true),
        RowStatus::Idle => styled(style.idle_color, style.bold_idle),
    }
}

/// The Tasks view: the favorites, the chats, and the projects with their folders and tasks.
pub(crate) fn tasks_view(
    w: &mut Sidebar,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement {
    let t = *theme(cx);
    let now = Instant::now();
    let reduce_motion = cx.reduce_motion();
    let attention_only = w.attention_only;
    let state = AppState::get(cx);
    let project_sort = state.settings.project_sort;
    let selected = w.host.open_chat(cx);
    // The list shows only active projects on the machine picked in the toolbar.
    let host = w.host.machine(cx);
    let key = TasksProjectionKey {
        revision: state.revision(),
        host: host.clone(),
        attention_only,
        filter_trimmed: w.filter_query.trim().to_lowercase(),
        project_sort,
    };
    let projection = match w.tasks_cache.as_ref() {
        Some(cached) if cached.key == key => Arc::clone(cached),
        _ => {
            let built = Arc::new(TasksProjection::build(key, cx));
            w.tasks_cache = Some(Arc::clone(&built));
            built
        }
    };
    let filtering = projection.filtering;
    let mut rows: Vec<Row> = Vec::new();
    let projects_open = !w.collapsed.contains(PROJECTS_SECTION);
    w.motion.sync_projects(
        host.as_deref(),
        projects_open,
        &projection.current_order,
        &projection.known_on_host,
        patchwork_ui::roomy(TREE_ROW_H),
        now,
        reduce_motion,
    );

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
        .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
            this.tree_key(e, window, cx);
        }))
        // Clear the thin overlay scrollbar along the tree's right edge while scrolling.
        .pr(px(patchwork_ui::roomy(4.) + TREE_GUTTER));

    if !projection.favorites.is_empty() {
        tree = tree.child(section_label("Favorites", true, None, &t));
        let mut fav_list = div().flex_none().mx(px(-8.));
        for th in &projection.favorites {
            rows.push(Row::Chat(th.id.clone()));
            fav_list = fav_list.child(chat_row(w, th, 0, selected.as_deref(), cx));
        }
        tree = tree.child(fav_list);
    }
    if host.is_none() {
        tree = tree.children(chats_section(
            w,
            &projection.standalone_chats,
            projection.favorites.is_empty(),
            &mut rows,
            selected.as_deref(),
            attention_only,
            cx,
        ));
    }

    let project_ids = projection.project_ids.clone();
    let sidebar_for_sort = cx.weak_entity();
    let filter_lit = w.filter_open || filtering;
    let sort_lit = project_sort != ProjectSort::Manual || attention_only;
    let projects_action = div()
        .flex()
        .flex_none()
        .items_center()
        .child(
            patchwork_ui::button("filter-projects")
                .ghost()
                .size_6()
                .p_0()
                .icon(IconName::MagnifyingGlass)
                .text_color(if filter_lit { t.text } else { t.text_muted })
                .accessibility_label(if w.filter_open {
                    "Close project filter"
                } else {
                    "Filter projects"
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle_filter(window, cx);
                })),
        )
        .child(
            patchwork_ui::button("sort-projects")
                .ghost()
                .size_6()
                .p_0()
                .icon(IconName::SortAscending)
                .text_color(if sort_lit { t.text } else { t.text_muted })
                .accessibility_label("Sort and filter projects")
                .on_click(|_, _, cx| cx.stop_propagation())
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
                    let current_sort = AppState::get(cx).settings.project_sort;
                    let current_attention = sidebar_for_sort
                        .upgrade()
                        .is_some_and(|s| s.read(cx).attention_only);
                    for sort in ProjectSort::ALL {
                        let sb = sidebar_for_sort.clone();
                        menu = menu.item(
                            PopupMenuItem::new(sort.label())
                                .checked(current_sort == sort)
                                .on_click(move |_, _, cx| {
                                    let _ = sb.update(cx, |s, cx| s.set_project_sort(sort, cx));
                                }),
                        );
                    }
                    let sb = sidebar_for_sort.clone();
                    menu.separator().item(
                        PopupMenuItem::new("Needs attention only")
                            .checked(current_attention)
                            .on_click(move |_, _, cx| {
                                let _ = sb.update(cx, |s, cx| {
                                    s.attention_only = !s.attention_only;
                                    cx.notify();
                                });
                            }),
                    )
                }),
        )
        .child(
            patchwork_ui::button("collapse-projects")
                .ghost()
                .size_6()
                .p_0()
                .icon(IconName::ArrowsOutLineVertical)
                .accessibility_label("Collapse projects")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let reduced = cx.reduce_motion();
                    for id in &project_ids {
                        if this.collapsed.insert(id.clone()) {
                            this.motion.toggle_disclosure(id, false, reduced);
                        }
                    }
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
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(SidebarEvent::OpenFolder);
                })),
        )
        .into_any_element();
    let projects_heading = section_heading(
        "projects-section-heading",
        "toggle-projects-section",
        PROJECTS_SECTION,
        "projects",
        "PROJECTS",
        projects_open,
        host.is_some() && projection.favorites.is_empty(),
        projects_action,
        &t,
        cx,
    );
    tree = tree.child(projects_heading);

    let filter_phase = w
        .motion
        .disclosure_phase("filter-bar", w.filter_open, now, reduce_motion);
    let filter_slot = w.motion.measure_disclosure_slot("filter-bar");
    if let Some(filter_bar) = disclosure_box(filter_phase, Some(filter_slot), 34., || {
        let mut bar = div()
            .id("project-filter-bar")
            .flex_none()
            .pt_0p5()
            .pb_1p5()
            .px_0p5()
            .child(
                div()
                    .h_7()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2()
                    .rounded(px(radius_sm()))
                    .bg(t.bg_input)
                    .text_size(px(fs_sm()))
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            this.close_filter(window, cx);
                        }
                    }))
                    .child(icon(IconName::MagnifyingGlass, 14.).text_color(t.text_muted))
                    .when_some(w.filter_field.as_ref(), |row, field| {
                        row.child(
                            div().flex_1().min_w_0().child(
                                Input::new(field)
                                    .appearance(false)
                                    .cleanable(false)
                                    .aria_label("Filter projects"),
                            ),
                        )
                    })
                    .when(filtering, |row| {
                        row.child(
                            patchwork_ui::button("clear-project-filter")
                                .ghost()
                                .size_5()
                                .p_0()
                                .icon(IconName::X)
                                .text_color(t.text_muted)
                                .accessibility_label("Clear filter")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.clear_filter(window, cx);
                                })),
                        )
                    }),
            );
        if attention_only {
            bar = bar.child(
                div()
                    .pt_1()
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child("Showing tasks needing attention")
                    .child(
                        patchwork_ui::button("clear-attention-filter")
                            .ghost()
                            .small()
                            .h_5()
                            .px_1()
                            .label("Show all")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attention_only = false;
                                cx.notify();
                            })),
                    ),
            );
        }
        bar.into_any_element()
    }) {
        tree = tree.child(filter_bar);
    }

    if projects_open && projection.projects.is_empty() && w.motion.exiting_after(None).is_empty() {
        tree = tree.child(empty_row(
            if filtering {
                "No matching projects"
            } else if attention_only {
                "No project tasks need attention"
            } else {
                "No projects yet"
            },
            &t,
        ));
    }

    let manual_drag = project_sort == ProjectSort::Manual;
    let mut projects = div().mx(px(-8.)).flex_none();
    if projects_open {
        for exiting in w.motion.exiting_after(None) {
            if let Some(el) = exiting_project_row(&exiting, now, &t) {
                projects = projects.child(el);
            }
        }
    }
    let has_pinned = projection.has_pinned;
    for (project_ix, proj) in projection
        .projects
        .iter()
        .enumerate()
        .filter(|_| projects_open)
    {
        let p = &proj.project;
        let open = !w.collapsed.contains(&p.id);
        let first_unpinned = has_pinned
            && !p.pinned
            && project_ix > 0
            && projection.projects[project_ix - 1].project.pinned;
        let tasks = &proj.all_tasks;
        let pinned = &proj.pinned;
        let folders = &proj.folders;
        let unfoldered = &proj.unfoldered;
        let id = p.id.clone();
        let caret_id = p.id.clone();
        let target = Row::Project(p.id.clone());
        rows.push(target.clone());
        let picked = w.is_picked(&target);
        let cursor = !picked && w.is_cursor(&target);
        let probe = w.cursor_probe(&target);
        let pick = target.clone();
        let group = SharedString::from(format!("project-row:{}", p.id));
        let collapsed_status = if open {
            RowStatus::Idle
        } else {
            RowStatus::highest(
                tasks
                    .iter()
                    .map(|th| RowStatus::of(th, selected.as_deref() == Some(th.id.as_str()))),
            )
        };
        let row_label = status_label(&p.name, collapsed_status);
        let renaming = w.rename_field(&target, cx);
        let is_renaming = renaming.is_some();
        let name = renaming.unwrap_or_else(|| {
            status_name(
                NameStyle {
                    shimmer_id: format!("sidebar-project-working:{}", p.id),
                    bold_working: true,
                    flex_1: false,
                    offset: false,
                    bold_idle: true,
                    idle_color: Some(if open { t.text } else { t.text_muted }),
                    hover_group: (!open).then(|| group.clone()),
                },
                p.name.clone(),
                collapsed_status,
                &t,
                cx,
            )
        });
        let sorted = proj.sorted_by_provider;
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
            .when(p.pinned, |row| {
                row.child(
                    icon(IconName::PushPinFill, 13.)
                        .flex_none()
                        .text_color(t.text_muted),
                )
            })
            .child(name)
            .when(!is_renaming, |row| row.child(div().flex_1()))
            .child(actions)
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if !this.pick_row(&pick, e.modifiers(), cx) {
                    this.toggle_collapsed(&id, cx);
                }
            }))
            .drag_over::<ChatDrag>(move |s, _, _, _| s.bg(drop_bg))
            .on_drop(cx.listener(move |this, drag: &ChatDrag, _, cx| {
                this.drop_task_in_project(&drag.chat, &drop_project, cx);
            }))
            .when(!is_renaming && manual_drag, |row| {
                row.on_drag(project_drag, |drag, _, _, cx| {
                    let name = drag.name.clone();
                    cx.new(|_| ChatGhost::new(name))
                })
            });
        let row = w.with_menu(row, target, true, cx);

        let drop_after = w
            .project_drop
            .as_ref()
            .filter(|(id, _)| manual_drag && cx.has_active_drag() && *id == p.id)
            .map(|(_, after)| *after);
        let (hover_onto, drop_onto) = (p.id.clone(), p.id.clone());
        let glide_y = w.motion.glide_offset(&p.id, now, reduce_motion);
        let measure_probe = w.motion.project_measure_probe(&p.id);
        let mut group = div()
            .flex_none()
            .relative()
            .when(glide_y.abs() > 0.25, |g| g.top(px(glide_y)))
            .when(first_unpinned, gpui::Styled::mt_3)
            .when(project_ix > 0 && !first_unpinned, gpui::Styled::mt_2p5)
            .when(manual_drag, |g| {
                g.on_drag_move::<ProjectDrag>(cx.listener(
                    move |this, e: &DragMoveEvent<ProjectDrag>, window, cx| {
                        let pos = e.event.position;
                        let after = e.bounds.contains(&pos).then(|| pos.y > e.bounds.center().y);
                        let drag = e.drag(cx).project.clone();
                        this.hover_project_drop(&drag, &hover_onto, after, window, cx);
                    },
                ))
                .on_drop(cx.listener(
                    move |this, drag: &ProjectDrag, window, cx| {
                        this.drop_project(&drag.project, &drop_onto, window, cx);
                    },
                ))
            })
            .when_some(drop_after, |group, after| {
                let mark = div().absolute().left_2().right_2().h_0p5().bg(t.accent);
                group.child(if after {
                    mark.bottom(px(-5.))
                } else {
                    mark.top(px(if project_ix > 0 { -5. } else { -2. }))
                })
            })
            .child(measure_probe)
            .child(row);

        let proj_phase = w.motion.disclosure_phase(&p.id, open, now, reduce_motion);
        let proj_slot = w.motion.measure_disclosure_slot(&p.id);
        let est_rows = (pinned.len() + folders.len() + unfoldered.len()).max(1);
        let proj_est_h = f32::from(u16::try_from(est_rows).unwrap_or(u16::MAX))
            * patchwork_ui::roomy(TREE_ROW_H);
        let folder_phases: Vec<_> = folders
            .iter()
            .map(|pf| {
                let fkey = format!("folder:{}", pf.folder.id);
                let fopen = !w.collapsed.contains(&fkey);
                let phase = w.motion.disclosure_phase(&fkey, fopen, now, reduce_motion);
                let slot = w.motion.measure_disclosure_slot(&fkey);
                (fkey, fopen, phase, slot)
            })
            .collect();
        if let Some(body) = disclosure_box(proj_phase, Some(proj_slot), proj_est_h, || {
            let mut children = div().flex().flex_col().pt_0p5().pb(px(1.));
            if tasks.is_empty() && folders.is_empty() {
                children = children.child(empty_row("No tasks yet", &t).pl(px(22.)));
            }
            for th in pinned {
                if open {
                    rows.push(Row::Chat(th.id.clone()));
                }
                children = children.child(chat_row(w, th, 1, selected.as_deref(), cx));
            }
            for (pf, (fkey, fopen, fphase, fslot)) in folders.iter().zip(folder_phases) {
                let f = &pf.folder;
                let folder_tasks = &pf.tasks;
                let toggle_key = fkey.clone();
                let target = Row::Folder(f.id.clone());
                if open {
                    rows.push(target.clone());
                }
                let picked = w.is_picked(&target);
                let cursor = !picked && w.is_cursor(&target);
                let probe = w.cursor_probe(&target);
                let pick = target.clone();
                let collapsed_status =
                    if fopen {
                        RowStatus::Idle
                    } else {
                        RowStatus::highest(folder_tasks.iter().map(|th| {
                            RowStatus::of(th, selected.as_deref() == Some(th.id.as_str()))
                        }))
                    };
                let row_label = status_label(&f.name, collapsed_status);
                let group = SharedString::from(format!("folder-row:{}", f.id));
                let name = w.rename_field(&target, cx).unwrap_or_else(|| {
                    status_name(
                        NameStyle {
                            shimmer_id: format!("sidebar-folder-working:{}", f.id),
                            bold_working: false,
                            flex_1: true,
                            offset: true,
                            bold_idle: false,
                            idle_color: None,
                            hover_group: None,
                        },
                        f.name.clone(),
                        collapsed_status,
                        &t,
                        cx,
                    )
                });
                let (project_id, folder_id) = (p.id.clone(), f.id.clone());
                let (drop_project, drop_folder) = (p.id.clone(), f.id.clone());
                let drop_bg = t.bg_hover;
                let key = SharedString::from(fkey);
                let folder = tree_row(key, row_label, 2, fopen, picked, &t)
                    .group(group.clone())
                    .when(cursor, |s| s.bg(t.tree_hover))
                    .children(probe)
                    .pl(px(18.))
                    .pr_1()
                    .child(group_icon(IconName::FolderSimple, group.clone(), &t))
                    .child(name)
                    .child(fold_caret(fopen, group.clone(), &t))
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
                let fest_h =
                    f32::from(u16::try_from(folder_tasks.len().max(1)).unwrap_or(u16::MAX))
                        * patchwork_ui::roomy(TREE_ROW_H);
                if let Some(inside_box) = disclosure_box(fphase, Some(fslot), fest_h, || {
                    let mut inside = div().py(px(1.));
                    for th in folder_tasks {
                        if open && fopen {
                            rows.push(Row::Chat(th.id.clone()));
                        }
                        inside = inside.child(chat_row(w, th, 2, selected.as_deref(), cx));
                    }
                    inside.into_any_element()
                }) {
                    children = children.child(inside_box);
                }
            }
            for th in unfoldered {
                if open {
                    rows.push(Row::Chat(th.id.clone()));
                }
                children = children.child(chat_row(w, th, 1, selected.as_deref(), cx));
            }
            children.into_any_element()
        }) {
            group = group.child(body);
        }
        projects = projects.child(group);
        for exiting in w.motion.exiting_after(Some(p.id.as_str())) {
            if let Some(el) = exiting_project_row(&exiting, now, &t) {
                projects = projects.child(el);
            }
        }
    }
    tree = tree.child(projects);
    w.picking.tree = rows;
    w.motion.finish_frame(now, reduce_motion, window);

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
