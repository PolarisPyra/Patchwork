//! The app's menu, which slides in from the left over any first screen.
//!
//! It holds a search over every chat and project, the places to go, and the chats grouped as the
//! desktop's sidebar has them: each agent with its runs, then each project with its threads.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;
use std::rc::Rc;

use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::component::list::ListItem;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TextInputAction,
    Window, div, px,
};
use patchwork_client::{Features, PendingApproval, Session};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};
use patchwork_protocol::chats::{Chat, ChatStatus};
use patchwork_protocol::app::ProjectInfo;

use patchwork_mobile_shared::actions::{self, chat_key, project_key, title_of};
use crate::chats::{approval_badge, approval_counts, hold};
use patchwork_mobile_shared::hold::{Hold, Run, on_hold};
use patchwork_mobile_shared::overlay;
use patchwork_mobile_shared::pull::{Pull, on_pull, pull_gap};
use patchwork_mobile_shared::{CONTROL_RADIUS, TOUCH, field_box, live_dot, round_button};

/// How many chats a project or an agent lists before the rest wait behind a row.
const SHOWN: usize = 5;
/// The height of one row in the menu.
const ROW: f32 = 36.;

/// What the menu asks the app for. Each also shuts the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawerEvent {
    /// Start a chat in this project, or with `None` in no project.
    NewChat(Option<String>),
    /// Open this chat.
    OpenChat(String),
    /// Show this project's chats, or with `None` the chats in no project.
    OpenProject(Option<String>),
    /// Show the projects.
    ShowProjects,
    /// Show the approvals waiting.
    ShowApprovals,
    /// Show the archived chats.
    ShowArchived,
    /// Show the settings.
    ShowSettings,
}

/// What a group of the menu's chats belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GroupKey {
    /// The agent with this id.
    Agent(String),
    /// The project with this id; `None` for the chats in no project.
    Project(Option<String>),
}

/// An agent's runs or a project's threads, in the order the menu lists them.
#[derive(Debug, PartialEq, Eq)]
pub struct Group<'a> {
    pub key: GroupKey,
    /// The agent's or the project's name.
    pub name: String,
    pub chats: Vec<&'a Chat>,
}

/// The chats the menu lists when nothing is searched, each in one group only.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Groups<'a> {
    /// The agents that have runs, by name, each with its runs newest first.
    pub agents: Vec<Group<'a>>,
    /// The projects that have threads in sidebar order, then the threads in no project. Pinned
    /// threads come first, then the most recently changed.
    pub projects: Vec<Group<'a>>,
}

/// Sorts `chats` into the menu's groups; archived chats are in none.
#[must_use]
pub fn groups<'a>(chats: &'a [Chat], projects: &[ProjectInfo]) -> Groups<'a> {
    let mut out = Groups::default();
    let mut listed: Vec<Group<'a>> = projects
        .iter()
        .map(|project| Group {
            key: GroupKey::Project(Some(project.id.clone())),
            name: project.name.clone(),
            chats: Vec::new(),
        })
        .collect();
    let mut loose = Group {
        key: GroupKey::Project(None),
        name: "Other chats".into(),
        chats: Vec::new(),
    };
    for chat in chats.iter().filter(|c| c.archived_at.is_none()) {
        if let Some(agent) = &chat.run_of {
            let at = out
                .agents
                .iter()
                .position(|group| matches!(&group.key, GroupKey::Agent(id) if *id == agent.id));
            if let Some(at) = at {
                out.agents[at].chats.push(chat);
            } else {
                out.agents.push(Group {
                    key: GroupKey::Agent(agent.id.clone()),
                    name: agent.name.clone(),
                    chats: vec![chat],
                });
            }
            continue;
        }
        let own = chat.project_id.as_deref().and_then(|id| {
            listed
                .iter_mut()
                .find(|group| matches!(&group.key, GroupKey::Project(Some(known)) if known == id))
        });
        own.unwrap_or(&mut loose).chats.push(chat);
    }
    out.agents.sort_by_key(|group| group.name.to_lowercase());
    for group in &mut out.agents {
        group.chats.sort_by_key(|c| std::cmp::Reverse(c.created_at));
    }
    listed.push(loose);
    listed.retain(|group| !group.chats.is_empty());
    for group in &mut listed {
        group
            .chats
            .sort_by_key(|c| (!c.pinned, std::cmp::Reverse(c.updated_at)));
    }
    out.projects = listed;
    out
}

/// Where a chat's row is listed, which decides what leads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowKind {
    /// Under its project, led by a `#`.
    Thread,
    /// Under its agent.
    Run,
    /// Among what a search found.
    Found,
}

/// The chats that are not archived whose title holds `query`, most recently changed first.
#[must_use]
pub fn search_chats<'a>(chats: &'a [Chat], query: &str) -> Vec<&'a Chat> {
    let query = query.trim().to_lowercase();
    search_normalized(chats, &query)
}

fn search_normalized<'a>(chats: &'a [Chat], query: &str) -> Vec<&'a Chat> {
    let mut found: Vec<_> = chats
        .iter()
        .filter(|c| {
            c.archived_at.is_none()
                && (query.is_empty()
                    || if c.title.trim().is_empty() {
                        actions::UNTITLED.to_lowercase().contains(query)
                    } else {
                        c.title.to_lowercase().contains(query)
                    })
        })
        .collect();
    found.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
    found
}

/// The app's menu, drawn from [`Session`].
pub struct DrawerScreen {
    /// The search field at the top.
    search: Entity<InputState>,
    /// The menu list's scroll position and pull to refresh.
    pull: Pull,
    /// The groups that list every chat they have, not only the first [`SHOWN`].
    expanded: HashSet<GroupKey>,
    /// The groups a tap on their row folded away, which stay so while the app runs.
    folded: HashSet<GroupKey>,
    session: DrawerSession,
    /// Redraws the menu whenever the session changes, and as the search is typed in.
    _subscriptions: [Subscription; 2],
}

#[derive(Default)]
struct DrawerSession {
    chats: Vec<Chat>,
    open: Option<String>,
    projects: Vec<ProjectInfo>,
    projects_loaded: bool,
    approvals: Vec<PendingApproval>,
}

impl DrawerSession {
    fn refresh(&mut self, session: &Session) -> bool {
        fn update<T: Clone + PartialEq>(current: &mut T, next: &T) -> bool {
            if current == next {
                return false;
            }
            current.clone_from(next);
            true
        }
        update(&mut self.chats, &session.chats.list)
            | update(&mut self.open, &session.chats.open)
            | update(&mut self.projects, &session.projects.list)
            | update(&mut self.projects_loaded, &session.projects.loaded)
            | update(&mut self.approvals, &session.approvals.list)
    }
}

impl std::fmt::Debug for DrawerScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawerScreen").finish_non_exhaustive()
    }
}

impl DrawerScreen {
    /// Makes the menu, which draws again whenever the session changes.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search chats and projects")
                .input_action(TextInputAction::Search)
        });
        let typed = cx.subscribe_in(&search, window, |_, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => window.dismiss_virtual_keyboard(),
            InputEvent::Blur | InputEvent::Focus => {}
        });
        let mut session = DrawerSession::default();
        session.refresh(Session::get(cx));
        Self {
            search,
            pull: Pull::default(),
            expanded: HashSet::new(),
            folded: HashSet::new(),
            session,
            _subscriptions: [
                cx.observe_global::<Session>(|this, cx| {
                    if this.session.refresh(Session::get(cx)) {
                        cx.notify();
                    }
                }),
                typed,
            ],
        }
    }

    /// Clears the search, cancels any in-flight pull, and puts the keyboard away, as the menu
    /// shuts.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.pull.cancel();
        self.expanded.clear();
        self.search
            .update(cx, |field, cx| field.set_value("", window, cx));
        if self.search.focus_handle(cx).is_focused(window) {
            window.blur(cx);
        }
        window.dismiss_virtual_keyboard();
    }
}

impl EventEmitter<DrawerEvent> for DrawerScreen {}

impl Focusable for DrawerScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

/// A section's quiet heading.
fn heading(text: &'static str, t: &Theme) -> impl IntoElement {
    div()
        .px_3()
        .pt_3()
        .pb_1()
        .text_size(px(fs_sm()))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text_muted)
        .child(text)
}

fn place(
    id: &'static str,
    glyph: IconName,
    label: &'static str,
    count: usize,
    highlight: bool,
    t: &Theme,
) -> ListItem {
    let badge = (count > 0).then(|| {
        div()
            .flex_none()
            .min_w(px(22.))
            .h(px(22.))
            .px_1p5()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if highlight {
                t.warning_soft
            } else {
                t.bg_hover
            })
            .text_size(px(fs_sm()))
            .when(highlight, |d| d.font_weight(FontWeight::SEMIBOLD))
            .text_color(if highlight { t.warning } else { t.text_muted })
            .child(count.to_string())
    });
    ListItem::new(id)
        .h(px(ROW))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(icon(glyph, 20.).text_color(t.text_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(label),
                )
                .children(badge),
        )
}

impl DrawerScreen {
    fn chat_row(
        kind: RowKind,
        chat: &Chat,
        open: Option<&str>,
        pending_approvals: usize,
        t: &Theme,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let id = chat.id.clone();
        let live = chat.status == ChatStatus::Running;
        let section = match kind {
            RowKind::Thread => "thread",
            RowKind::Run => "run",
            RowKind::Found => "found",
        };
        let key = ElementId::from(SharedString::from(format!("drawer.{section}:{id}")));
        let provider = patchwork_mobile_shared::agent_mark(&chat.agent, chat.model.as_deref(), 16.)
            .map(|mark| {
                div()
                    .flex_none()
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.text_muted)
                    .child(mark)
            });
        let hash = (kind == RowKind::Thread).then(|| {
            div()
                .flex_none()
                .text_size(px(fs_md()))
                .text_color(t.text_muted)
                .child("#")
        });
        let (lead, trail) = if hash.is_some() {
            (hash, provider)
        } else {
            (provider, None)
        };
        let item = ListItem::new(key.clone())
            .h(px(ROW))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .when(
                open == Some(id.as_str())
                    || overlay::held(cx).is_some_and(|held| held.as_ref() == chat_key(&id)),
                |item| item.bg(patchwork_mobile_shared::lit(t)),
            )
            .child(
                h_flex()
                    .w_full()
                    .map(|row| match kind {
                        RowKind::Thread => row.gap_1p5(),
                        RowKind::Run | RowKind::Found => row.gap_3(),
                    })
                    .when(kind != RowKind::Found, gpui::Styled::pl_6)
                    .children(lead)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .text_color(t.text)
                            .child(title_of(chat)),
                    )
                    .children((pending_approvals > 0).then(|| approval_badge(pending_approvals, t)))
                    .children((pending_approvals == 0 && live).then(|| live_dot(key, t)))
                    .children(trail),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(DrawerEvent::OpenChat(id.clone()));
            }));
        div()
            .relative()
            .child(item)
            .child(on_hold(hold(chat)))
            .into_any_element()
    }

    /// Folds group `key` away, or lists its chats again.
    fn fold(&mut self, key: &GroupKey, cx: &mut Context<'_, Self>) {
        if !self.folded.remove(key) {
            self.folded.insert(key.clone());
        }
        cx.notify();
    }

    /// The caret at the right of a group's row: down while its chats are listed, right while
    /// they are `folded` away.
    fn fold_caret(folded: bool, t: &Theme) -> impl IntoElement {
        let glyph = if folded {
            IconName::CaretRight
        } else {
            IconName::CaretDown
        };
        icon(glyph, 14.).text_color(t.text_muted)
    }

    /// The row an agent named `name` heads its runs with; a tap folds them away or lists them.
    fn agent_row(
        id: &str,
        name: &str,
        folded: bool,
        t: &Theme,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let key = GroupKey::Agent(id.to_string());
        ListItem::new(SharedString::from(format!("drawer.agent:{id}")))
            .h(px(ROW))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(icon(IconName::ChatCircle, 20.).text_color(t.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .text_color(t.text)
                            .child(name.to_string()),
                    )
                    .child(Self::fold_caret(folded, t)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.fold(&key, cx)))
            .into_any_element()
    }

    /// The row that stands for the `more` chats of group `key` past the first [`SHOWN`]; a tap
    /// lists them.
    fn more_row(key: &GroupKey, more: usize, t: &Theme, cx: &Context<'_, Self>) -> AnyElement {
        let id = match key {
            GroupKey::Agent(id) => format!("drawer.more.agent:{id}"),
            GroupKey::Project(id) => {
                format!("drawer.more.project:{}", id.as_deref().unwrap_or_default())
            }
        };
        let key = key.clone();
        ListItem::new(SharedString::from(id))
            .h(px(ROW))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .pl_6()
                    .child(div().flex_none().size(px(20.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .text_color(t.text_muted)
                            .child(format!("{more} more")),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.expanded.insert(key.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    /// A row for a project named `name`; a long press opens its menu beside it, lit meanwhile.
    /// Heading its threads it is `folded` or not, and a tap folds them away or lists them; among
    /// what a search found, with `None`, a tap shows its chats.
    fn project_row(
        project: Option<String>,
        name: &str,
        folded: Option<bool>,
        t: &Theme,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let key = SharedString::from(format!(
            "drawer.project:{}",
            project.as_deref().unwrap_or_default()
        ));
        let lit = project.as_deref().is_some_and(|id| {
            overlay::held(cx).is_some_and(|held| held.as_ref() == project_key(id))
        });
        let item = ListItem::new(key)
            .h(px(ROW))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .when(lit, |item| item.bg(patchwork_mobile_shared::lit(t)))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(icon(IconName::FolderSimple, 20.).text_color(t.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .text_color(t.text)
                            .child(name.to_string()),
                    )
                    .children(folded.map(|folded| Self::fold_caret(folded, t))),
            )
            .on_click({
                let project = project.clone();
                cx.listener(move |this, _, _, cx| {
                    if folded.is_some() {
                        this.fold(&GroupKey::Project(project.clone()), cx);
                    } else {
                        cx.emit(DrawerEvent::OpenProject(project.clone()));
                    }
                })
            });
        let hold = project.map(|project| {
            let (this, name) = (cx.entity().downgrade(), name.to_string());
            let hold: Hold = Rc::new(move |at, window, cx| {
                let (this, chat_in) = (this.clone(), project.clone());
                let new_chat: Run = Rc::new(move |_, cx| {
                    let _ = this.update(cx, |_, cx| {
                        cx.emit(DrawerEvent::NewChat(Some(chat_in.clone())));
                    });
                });
                actions::project_menu(project.clone(), &name, new_chat, at, window, cx);
            });
            on_hold(hold)
        });
        div()
            .relative()
            .child(item)
            .children(hold)
            .into_any_element()
    }

    /// The search field, with a clear button while it holds text.
    fn search_field(
        &self,
        window: &Window,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let focused = self.search.focus_handle(cx).is_focused(window);
        let typed = !self.search.read(cx).value().is_empty();
        let field = self.search.clone();
        let clear = typed.then(|| {
            div()
                .id("drawer.search.clear")
                .flex_none()
                .size(px(TOUCH))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(IconName::X, 16.).text_color(t.text_muted))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.search
                        .update(cx, |field, cx| field.set_value("", window, cx));
                    cx.notify();
                }))
        });
        field_box(focused, t)
            .id("drawer.search")
            .rounded_full()
            .gap_2()
            .pr_0()
            .child(icon(IconName::MagnifyingGlass, 18.).text_color(t.text_muted))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.search)
                        .appearance(false)
                        .px_0()
                        .text_size(px(fs_md()))
                        .text_color(t.text),
                ),
            )
            .children(clear)
            .on_click(move |_, window, cx| {
                field.update(cx, |field, cx| field.focus(window, cx));
                window.request_virtual_keyboard();
            })
    }
}

impl Render for DrawerScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        patchwork_mobile_shared::pwperf(1);
        let t = *theme(cx);
        let gap = pull_gap(&mut self.pull, &t, window);
        let session = Session::get(cx);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let archived = if query.is_empty() {
            session
                .chats
                .list
                .iter()
                .filter(|chat| chat.archived_at.is_some())
                .count()
        } else {
            0
        };
        let (parts, found) = if query.is_empty() {
            (
                groups(&session.chats.list, &session.projects.list),
                Vec::new(),
            )
        } else {
            (
                Groups::default(),
                search_normalized(&session.chats.list, &query),
            )
        };
        let open = session.chats.open.clone();
        let projects: Vec<(String, String)> = if query.is_empty() {
            Vec::new()
        } else {
            session
                .projects
                .list
                .iter()
                .filter(|p| p.name.to_lowercase().contains(&query))
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect()
        };
        let waiting = session.approvals.list.len();
        let pending = approval_counts(&session.approvals.list);
        let loaded = session.projects.loaded;
        let mut body: Vec<AnyElement> = Vec::new();
        if query.is_empty() {
            let places = [
                place(
                    "drawer.projects",
                    IconName::FolderSimple,
                    "Projects",
                    0,
                    false,
                    &t,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowProjects))),
                place(
                    "drawer.approvals",
                    IconName::Bell,
                    "Approvals",
                    waiting,
                    waiting > 0,
                    &t,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowApprovals))),
                place(
                    "drawer.archived",
                    IconName::Archive,
                    "Archived",
                    archived,
                    false,
                    &t,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowArchived))),
            ];
            body.extend(places.into_iter().map(IntoElement::into_any_element));
            for (label, list) in [("Agents", &parts.agents), ("Projects", &parts.projects)] {
                if list.is_empty() {
                    continue;
                }
                body.push(heading(label, &t).into_any_element());
                for group in list {
                    let folded = self.folded.contains(&group.key);
                    let kind = match &group.key {
                        GroupKey::Agent(id) => {
                            body.push(Self::agent_row(id, &group.name, folded, &t, cx));
                            RowKind::Run
                        }
                        GroupKey::Project(id) => {
                            body.push(Self::project_row(
                                id.clone(),
                                &group.name,
                                Some(folded),
                                &t,
                                cx,
                            ));
                            RowKind::Thread
                        }
                    };
                    if folded {
                        continue;
                    }
                    let shown = if self.expanded.contains(&group.key) {
                        group.chats.len()
                    } else {
                        SHOWN.min(group.chats.len())
                    };
                    for chat in &group.chats[..shown] {
                        let count = pending.get(&chat.id).copied().unwrap_or(0);
                        body.push(Self::chat_row(kind, chat, open.as_deref(), count, &t, cx));
                    }
                    if shown < group.chats.len() {
                        body.push(Self::more_row(
                            &group.key,
                            group.chats.len() - shown,
                            &t,
                            cx,
                        ));
                    }
                }
            }
            if parts.agents.is_empty() && parts.projects.is_empty() && loaded {
                body.push(
                    div()
                        .px_3()
                        .pt_4()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child("Your chats show here once you start one.")
                        .into_any_element(),
                );
            }
        } else {
            if !found.is_empty() {
                body.push(heading("Chats", &t).into_any_element());
                for chat in &found {
                    let count = pending.get(&chat.id).copied().unwrap_or(0);
                    body.push(Self::chat_row(
                        RowKind::Found,
                        chat,
                        open.as_deref(),
                        count,
                        &t,
                        cx,
                    ));
                }
            }
            if !projects.is_empty() {
                body.push(heading("Projects", &t).into_any_element());
                for (id, name) in projects {
                    body.push(Self::project_row(Some(id), &name, None, &t, cx));
                }
            }
            if body.is_empty() {
                body.push(
                    div()
                        .px_3()
                        .pt_4()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child("Nothing matches.")
                        .into_any_element(),
                );
            }
        }
        let settings = round_button("drawer.settings", IconName::GearSix, "Settings", &t, cx)
            .debug_selector(|| "drawer.settings".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowSettings)));
        let usage = round_button("drawer.usage", IconName::Gauge, "Usage", &t, cx)
            .debug_selector(|| "drawer.usage".into())
            .on_click(cx.listener(|_, _, window, cx| {
                if patchwork_mobile_shared::compat::gate(
                    "check usage limits",
                    Features::USAGE,
                    window,
                    cx,
                ) {
                    overlay::usage(window, cx);
                }
            }));
        let new_chat = Button::new("drawer.new")
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(t.text)
                    .foreground(t.bg_app)
                    .hover(t.text)
                    .active(t.text_muted),
            )
            .icon(IconName::Plus)
            .label("New chat")
            .h(px(TOUCH))
            .px_4()
            .rounded_full()
            .bg(t.text)
            .text_color(t.bg_app)
            .debug_selector(|| "drawer.new".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::NewChat(None))));
        let search = self.search_field(window, &t, cx);
        v_flex()
            .size_full()
            // The pull opens above the search field, so the whole menu slides down with the finger.
            .child(gap)
            .child(div().flex_none().px_3().pt_3().pb_2().child(search))
            .child(
                div()
                    .id("drawer.list")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .on_scroll(on_pull(
                        |this: &mut Self| &mut this.pull,
                        Session::reload,
                        cx,
                    ))
                    .child(
                        div()
                            .id("drawer.rows")
                            .flex_1()
                            .min_h_0()
                            .px_2()
                            .pb_2()
                            .track_scroll(self.pull.scroll())
                            .overflow_y_scroll()
                            .restrict_scroll_to_axis()
                            .child(v_flex().w_full().min_h_full().children(body)),
                    )
                    .vertical_scrollbar(self.pull.scroll()),
            )
            .child(
                // Round Settings and Usage buttons on the left, and the New chat pill across from
                // them.
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_3()
                    .items_center()
                    .gap_2()
                    .child(settings)
                    .child(usage)
                    .children(patchwork_mobile_shared::dev_tag(&t))
                    .child(div().flex_1())
                    .child(new_chat),
            )
    }
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};
    use patchwork_protocol::usage::{AgentUsage, UsageWindow};

    use patchwork_protocol::app::ProjectInfo;
    use patchwork_protocol::chats::RunOf;

    use super::{DrawerSession, GroupKey, groups, search_chats};

    fn chat(id: &str, updated_at: u64) -> Chat {
        Chat {
            id: id.to_string(),
            project_id: Some("p".to_string()),
            title: id.to_string(),
            agent: "claude".to_string(),
            model: None,
            access_mode: AccessMode::default(),
            session_id: None,
            effort: None,
            status: ChatStatus::Idle,
            position: 0,
            created_at: 0,
            updated_at,
            archived_at: None,
            pinned: false,
            worktree_path: None,
            branch: None,
            checkpoint_ref: None,
            run_of: None,
        }
    }

    fn ids(list: &[&Chat]) -> Vec<String> {
        list.iter().map(|c| c.id.clone()).collect()
    }

    #[test]
    fn drawer_session_ignores_unrelated_session_updates() {
        let mut session = patchwork_client::Session::default();
        let mut drawer = DrawerSession::default();
        assert!(!drawer.refresh(&session));
        session.about.model = Some("phone".into());
        assert!(!drawer.refresh(&session));
        session.chats.list.push(chat("chat", 1));
        assert!(drawer.refresh(&session));
        assert!(!drawer.refresh(&session));
        session.chats.open = Some("chat".into());
        assert!(drawer.refresh(&session));
        session.projects.loaded = true;
        assert!(drawer.refresh(&session));
    }

    #[test]
    fn drawer_session_tracks_all_drawer_data_after_message_updates() {
        use patchwork_client::PendingApproval;
        use patchwork_protocol::app::ProjectInfo;
        use patchwork_protocol::messages::{Message, MessageStatus, Role};

        let mut session = patchwork_client::Session::default();
        let mut drawer = DrawerSession::default();
        session.messages.upsert(Message {
            id: "message".into(),
            chat_id: "chat".into(),
            role: Role::User,
            parts: Vec::new(),
            status: MessageStatus::Complete,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
            background: Vec::new(),
        });
        assert!(!drawer.refresh(&session));
        session.chats.list.push(chat("chat", 1));
        session.chats.open = Some("chat".into());
        session.projects.list.push(ProjectInfo {
            id: "project".into(),
            name: "Project".into(),
            path: "path".into(),
            position: 0,
            created_at: 0,
            exists: true,
        });
        session.projects.loaded = true;
        session.approvals.list.push(PendingApproval {
            chat_id: "chat".into(),
            message_id: "message".into(),
            id: "approval".into(),
            title: "Approval".into(),
            detail: String::new(),
        });
        assert!(drawer.refresh(&session));
        assert!(!drawer.refresh(&session));
        session.approvals.list.clear();
        assert!(drawer.refresh(&session));
        session.projects.list.clear();
        assert!(drawer.refresh(&session));
    }

    fn project(id: &str, name: &str) -> ProjectInfo {
        ProjectInfo {
            id: id.to_string(),
            name: name.to_string(),
            path: "/p".to_string(),
            position: 0,
            created_at: 0,
            exists: true,
        }
    }

    fn run(id: &str, agent: &str, created_at: u64) -> Chat {
        let mut run = chat(id, 0);
        run.created_at = created_at;
        run.run_of = Some(RunOf {
            id: agent.to_lowercase(),
            name: agent.to_string(),
        });
        run
    }

    #[test]
    fn threads_are_under_their_project_and_runs_under_their_agent() {
        let mut pinned = chat("pinned", 2);
        pinned.pinned = true;
        let mut gone = chat("gone", 9);
        gone.archived_at = Some(10);
        let mut loose = chat("loose", 4);
        loose.project_id = Some("unknown".into());
        let mut other = chat("other", 5);
        other.project_id = Some("q".into());
        let chats = vec![
            chat("old", 3),
            run("first", "Velvet Gecko", 1),
            pinned,
            run("lemur", "Mellow Lemur", 1),
            chat("new", 8),
            gone,
            loose,
            other,
            run("second", "Velvet Gecko", 2),
        ];
        let projects = [
            project("q", "Quilt"),
            project("empty", "Empty"),
            project("p", "Patchwork"),
        ];
        let parts = groups(&chats, &projects);

        let agents: Vec<_> = parts
            .agents
            .iter()
            .map(|group| (group.name.as_str(), ids(&group.chats)))
            .collect();
        assert_eq!(
            agents,
            [
                ("Mellow Lemur", vec!["lemur".to_string()]),
                (
                    "Velvet Gecko",
                    vec!["second".to_string(), "first".to_string()]
                ),
            ]
        );
        let listed: Vec<_> = parts
            .projects
            .iter()
            .map(|group| (group.name.as_str(), ids(&group.chats)))
            .collect();
        assert_eq!(
            listed,
            [
                ("Quilt", vec!["other".to_string()]),
                (
                    "Patchwork",
                    vec!["pinned".to_string(), "new".to_string(), "old".to_string()]
                ),
                ("Other chats", vec!["loose".to_string()]),
            ]
        );
        assert_eq!(parts.projects[2].key, GroupKey::Project(None));
        assert_eq!(parts.agents[1].key, GroupKey::Agent("velvet gecko".into()));
    }

    #[test]
    fn search_finds_titles_in_any_case_and_skips_the_archive() {
        let mut gone = chat("Fix build", 5);
        gone.archived_at = Some(6);
        let chats = vec![chat("Fix tests", 1), chat("Write docs", 2), gone];
        assert_eq!(ids(&search_chats(&chats, "fix")), ["Fix tests"]);
    }

    #[test]
    fn search_trims_and_matches_unicode_case() {
        let chats = vec![chat("École", 1), chat("Other", 2)];
        assert_eq!(ids(&search_chats(&chats, "  ÉCOLE  ")), ["École"]);
        assert_eq!(ids(&search_chats(&chats, "  ")), ["Other", "École"]);
    }

    #[gpui::test]
    fn drawer_notifies_only_when_its_session_data_changes(cx: &mut gpui::TestAppContext) {
        use gpui::{
            AppContext as _, BorrowAppContext as _, Bounds, Point, WindowBounds, WindowOptions, px,
            size,
        };
        use patchwork_client::Session;
        use patchwork_design_theme::Theme;
        use std::{cell::Cell, rc::Rc};

        let (window, drawer) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(320.), px(700.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                cx.new(|cx| super::DrawerScreen::new(window, cx))
            })
            .expect("a test window")
        });
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        let notifications = Rc::new(Cell::new(0));
        let subscription = cx.update(|cx| {
            let notifications = Rc::clone(&notifications);
            cx.observe(&drawer, move |_, _| {
                notifications.set(notifications.get() + 1);
            })
        });
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| session.messages.keep("chat", Vec::new()));
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 0);
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| session.chats.list.push(chat("chat", 1)));
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 1);
        drop(subscription);
    }

    #[gpui::test]
    fn pulling_down_in_the_sidebar_opens_the_gap_and_refreshes(cx: &mut gpui::TestAppContext) {
        use gpui::{
            AppContext as _, Bounds, InputEvent as _, Modifiers, Point, ScrollDelta, ScrollEvent,
            ScrollSource, TouchPhase, WindowBounds, WindowOptions, point, px, size,
        };
        use patchwork_client::Session;
        use patchwork_design_theme::Theme;

        use super::DrawerScreen;

        let (window, drawer) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(320.), px(700.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                cx.new(|cx| DrawerScreen::new(window, cx))
            })
            .expect("a test window")
        });
        let draw = |cx: &mut gpui::TestAppContext| {
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("the window is open");
            cx.run_until_parked();
        };
        let scroll = |cx: &mut gpui::TestAppContext, phase: TouchPhase, dy: f32| {
            cx.update_window(window, |_, window, cx| {
                let event = ScrollEvent {
                    position: point(px(160.), px(260.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    modifiers: Modifiers::none(),
                    touch_phase: phase,
                    source: ScrollSource::Touch,
                };
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .expect("the window is open");
            draw(cx);
        };

        draw(cx);
        assert_eq!(drawer.read_with(cx, |d, _| d.pull.shown()), 0.);
        assert!(!drawer.read_with(cx, |d, _| d.pull.is_refreshing()));

        // A pull interrupted by closing the drawer cancels without starting a refresh.
        scroll(cx, TouchPhase::Started, 0.);
        scroll(cx, TouchPhase::Moved, 80.);
        assert!(drawer.read_with(cx, |d, _| d.pull.shown()) > 0.);
        cx.update_window(window, |_, window, cx| {
            drawer.update(cx, |d, cx| d.reset(window, cx));
        })
        .expect("the window is open");
        assert!(!drawer.read_with(cx, |d, _| d.pull.is_refreshing()));

        // A full pull down past the top even with no chats loaded opens the gap and refreshes.
        scroll(cx, TouchPhase::Started, 0.);
        scroll(cx, TouchPhase::Moved, 180.);
        assert!(drawer.read_with(cx, |d, _| d.pull.shown()) >= 64.);
        scroll(cx, TouchPhase::Ended, 0.);
        assert!(drawer.read_with(cx, |d, _| d.pull.is_refreshing()));
    }

    #[gpui::test]
    fn a_sideways_swipe_on_the_sidebar_leaves_its_list_where_it_is(cx: &mut gpui::TestAppContext) {
        use gpui::{
            AppContext as _, BorrowAppContext as _, Bounds, InputEvent as _, Modifiers, Point,
            ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, WindowBounds, WindowOptions, point,
            px, size,
        };
        use patchwork_client::Session;
        use patchwork_design_theme::Theme;

        use super::DrawerScreen;

        let (window, drawer) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            cx.update_global::<Session, _>(|session, _| {
                session.chats.list = (0..80)
                    .map(|i| run(&format!("chat-{i}"), &format!("Agent {i}"), i))
                    .collect();
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(320.), px(700.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                cx.new(|cx| DrawerScreen::new(window, cx))
            })
            .expect("a test window")
        });
        let draw = |cx: &mut gpui::TestAppContext| {
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("the window is open");
            cx.run_until_parked();
        };
        let scroll = |cx: &mut gpui::TestAppContext, phase: TouchPhase, dx: f32, dy: f32| {
            cx.update_window(window, |_, window, cx| {
                let event = ScrollEvent {
                    position: point(px(160.), px(360.)),
                    delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                    modifiers: Modifiers::none(),
                    touch_phase: phase,
                    source: ScrollSource::Touch,
                };
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .expect("the window is open");
            draw(cx);
        };
        let top = |cx: &mut gpui::TestAppContext| {
            drawer.read_with(cx, |d, _| d.pull.scroll().offset().y.as_f32())
        };

        draw(cx);
        scroll(cx, TouchPhase::Started, 0., -40.);
        scroll(cx, TouchPhase::Moved, 0., -40.);
        scroll(cx, TouchPhase::Ended, 0., 0.);
        let scrolled = top(cx);
        assert!(scrolled < 0., "the list scrolls up and down");

        scroll(cx, TouchPhase::Started, -30., 0.);
        for _ in 0..4 {
            scroll(cx, TouchPhase::Moved, -40., 0.);
        }
        scroll(cx, TouchPhase::Ended, 0., 0.);
        assert_eq!(top(cx), scrolled);
    }

    fn sample_agent() -> AgentUsage {
        AgentUsage {
            id: "claude".into(),
            name: "Claude".into(),
            installed: true,
            signed_in: true,
            status_detail: None,
            plan: Some("max".into()),
            windows: vec![UsageWindow {
                label: "Session (5h)".into(),
                group: None,
                used_percent: 45.,
                resets_at: Some(1_000_000),
            }],
            error: None,
            updated_at: Some(900_000),
            retry_at: None,
        }
    }

    #[gpui::test]
    fn drawer_usage_button_opens_and_closes_usage_popup(cx: &mut gpui::TestAppContext) {
        use std::path::PathBuf;

        use gpui::{
            AppContext as _, BorrowAppContext as _, Bounds, Entity, IntoElement,
            ParentElement as _, Point, Render, Styled as _, VisualTestContext, Window,
            WindowBounds, WindowOptions, div, px, size,
        };
        use patchwork_client::{Capabilities, Features, Session};
        use patchwork_design_theme::Theme;
        use patchwork_protocol::app::ServerInfo;

        use patchwork_mobile_shared::overlay::{self, Overlay};

        use super::DrawerScreen;

        struct Shell {
            drawer: Entity<DrawerScreen>,
            overlay: Entity<Overlay>,
        }

        impl Render for Shell {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui::Context<'_, Self>,
            ) -> impl IntoElement {
                div()
                    .relative()
                    .size_full()
                    .child(self.drawer.clone())
                    .child(self.overlay.clone())
            }
        }

        let (window, _) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            cx.update_global::<Session, _>(|session, _| {
                session.server = Some(ServerInfo {
                    version: "26.12.7".into(),
                    platform: "linux".into(),
                    home_dir: None,
                    data_dir: PathBuf::new(),
                    capabilities: Capabilities::current(),
                });
                session.usage.loaded = true;
                session.usage.configured = true;
                session.usage.agents = vec![sample_agent()];
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(360.), px(760.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                let drawer = cx.new(|cx| DrawerScreen::new(window, cx));
                let overlay = cx.new(Overlay::new);
                cx.new(|_| Shell { drawer, overlay })
            })
            .expect("a test window")
        });

        let mut vcx = VisualTestContext::from_window(window, cx);
        vcx.run_until_parked();

        let settings = vcx
            .debug_bounds("drawer.settings")
            .expect("drawer.settings laid out");
        let usage = vcx
            .debug_bounds("drawer.usage")
            .expect("drawer.usage laid out");
        assert!(
            usage.left() > settings.right(),
            "usage button should sit to the right of settings: settings={settings:?}, usage={usage:?}"
        );
        assert!(
            (f32::from(usage.top()) - f32::from(settings.top())).abs() < 2.,
            "usage and settings should share the footer row"
        );
        assert!(!vcx.read(overlay::is_open));

        // Tap the Usage circle icon to open the usage popup.
        vcx.simulate_click(usage.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        assert!(vcx.read(overlay::is_open));
        let close = vcx
            .debug_bounds("overlay.usage.close")
            .expect("usage popup close button laid out");

        // Tap close to dismiss the popup.
        vcx.simulate_click(close.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        assert!(!vcx.read(overlay::is_open));

        // When the paired desktop doesn't advertise Features::USAGE (release builds), gating opens
        // the warning dialog instead of the usage popup.
        if !patchwork_mobile_shared::DEV_BUILD {
            vcx.update(|_, cx| {
                cx.update_global::<Session, _>(|session, _| {
                    if let Some(server) = session.server.as_mut() {
                        server.capabilities.features = Features::BASELINE;
                    }
                });
            });
            vcx.simulate_click(usage.center(), gpui::Modifiers::none());
            vcx.run_until_parked();
            assert!(vcx.debug_bounds("overlay.confirm.cancel").is_some());
            assert!(vcx.debug_bounds("overlay.usage.close").is_none());
        }
    }
}
