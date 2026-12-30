use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::Focusable as _;
use quilt::Selectable as _;
use quilt::Sizable as _;
use quilt::overlay::DialogExt as _;
use quilt::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use quilt::overlay::Dialog;
use patchwork_ui::editor::{Input, InputEvent, TextArea, Textarea};
use quilt::menu::{DropdownMenu as _, PopupMenuItem};
use quilt::ScrollableElement as _;
use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, CursorStyle, Div, DragMoveEvent, Entity,
    Pixels, Role, SharedString, Subscription, WeakEntity, Window, canvas, div, ease_out_quint,
    prelude::*, px,
};
use patchwork_client::AppState;
use patchwork_client::local::core::board::{PERSON, Status, Task};
use patchwork_domain::chats::{Chat, Standing};
use patchwork_ui::chat::chat_drag::ChatDrag;
use patchwork_ui::text::display_title;
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_sm, fs_xs, radius_lg};

use super::cards::{mark, word};
use super::layout::{alarm, card, glass, ink};
use super::host::OrchestratorEvent;
use super::requests::Orchestrator;

const OLD_IDEAS_KEY: &str = "orchestrator.ideas";
const RELOAD_GAP: std::time::Duration = std::time::Duration::from_millis(800);
const AUTOSAVE_GAP: std::time::Duration = std::time::Duration::from_millis(600);

/// A project's board as stored.
struct ReadBoard {
    /// Its tasks and the groups folded away, or why they could not be read.
    layout: Result<(Vec<Task>, std::collections::BTreeSet<String>), SharedString>,
    /// The worktree branch of each linked chat that has one, by chat id.
    branches: HashMap<String, String>,
}

impl ReadBoard {
    fn read(core: &patchwork_client::local::core::Core, project: &str) -> Self {
        let layout = core
            .task_layout(project)
            .map_err(|e| SharedString::from(e.to_string()));
        let branches = layout
            .iter()
            .flat_map(|(tickets, _)| tickets)
            .flat_map(|t| &t.chats)
            .filter_map(|id| core.chat_worktree(id).map(|w| (id.clone(), w.branch)))
            .collect();
        Self { layout, branches }
    }
}

pub(super) fn column_dot(status: Status, cx: &App) -> gpui::Hsla {
    let theme = patchwork_ui::theme(cx);
    match status {
        Status::Draft => ink(0.3),
        Status::Open => ink(0.6),
        Status::Claimed => theme.accent,
        Status::Done => theme.success,
    }
}

const COLUMNS: [(Status, &str); 4] = [
    (Status::Draft, "Drafts"),
    (Status::Open, "Ready"),
    (Status::Claimed, "In progress"),
    (Status::Done, "Done"),
];

const SLOT_OPEN: std::time::Duration = std::time::Duration::from_millis(140);
const SLOT_ROOM: f32 = 240.;
const GHOST_WIDTH: f32 = 240.;

#[derive(Clone, Debug)]
struct Face {
    title: SharedString,
    label: SharedString,
    pick: AgentPick,
    preview: Option<SharedString>,
    blocked: usize,
    standing: Option<Standing>,
    startable: bool,
    draft: bool,
}

#[derive(Clone, Debug)]
pub(super) struct TicketDrag {
    id: String,
    face: Face,
    status: Status,
    next: Option<String>,
}

#[derive(Debug)]
pub(super) struct Dragging {
    id: String,
    face: Face,
    home: (Status, Option<String>),
    status: Status,
    before: Option<String>,
    group_target: Option<String>,
    source_group: String,
    inside: Option<Status>,
    step: usize,
}

#[derive(Clone, Debug)]
struct FolderDrag {
    project: String,
    group: String,
    source: Status,
    count: usize,
    after: Option<String>,
}

#[derive(Debug)]
pub(super) struct FolderAim {
    group: String,
    source: Status,
    status: Status,
    before: Option<String>,
}

fn folder_slot(group: &str, count: usize, status: Status, cx: &App) -> AnyElement {
    let tone = column_dot(status, cx);
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_3()
        .rounded(px(radius_lg()))
        .border_1()
        .border_dashed()
        .border_color(tone.opacity(0.7))
        .bg(tone.opacity(0.08))
        .text_size(px(fs_sm()))
        .text_color(ink(0.6))
        .child(patchwork_ui::icons::icon(IconName::Folder, fs_sm()))
        .child(div().min_w_0().truncate().child(group.to_owned()))
        .child(count.to_string())
        .with_animation(
            SharedString::from(format!("folder-slot-{group}")),
            Animation::new(SLOT_OPEN).with_easing(ease_out_quint()),
            Div::opacity,
        )
        .into_any_element()
}
impl Render for FolderDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = patchwork_ui::theme(cx);
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .max_w(px(GHOST_WIDTH))
            .rounded(px(radius_lg()))
            .bg(theme.bg_elevated)
            .shadow_lg()
            .text_color(theme.text)
            .text_size(px(fs_sm()))
            .child(patchwork_ui::icons::icon(IconName::Folder, fs_sm()))
            .child(div().min_w_0().truncate().child(self.group.clone()))
            .child(
                div()
                    .text_color(theme.text_muted)
                    .child(self.count.to_string()),
            )
    }
}
#[derive(Debug)]
struct TicketGhost {
    face: Face,
    width: Rc<Cell<Pixels>>,
}

impl Render for TicketGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.width.get();
        let start = idle_start("ghost", &self.face, cx);
        face(&self.face, start, actions_button("ghost"), cx)
            .w(if width > px(0.) {
                width
            } else {
                px(GHOST_WIDTH)
            })
            .bg(patchwork_ui::theme(cx).bg_elevated)
            .shadow_lg()
    }
}

fn start_button(key: &str, face: &Face, cx: &App) -> Button {
    use quilt::Disableable as _;
    patchwork_ui::button(SharedString::from(format!("ticket-start-{key}")))
        .custom(go(cx))
        .xsmall()
        .icon(IconName::Play)
        .label("Run")
        .disabled(face.draft)
        .accessibility_label(format!("Run {}", face.title))
        .rounded(px(radius_lg()))
}

fn idle_start(key: &str, face: &Face, cx: &App) -> Option<AnyElement> {
    (face.startable || face.draft).then(|| start_button(key, face, cx).into_any_element())
}

fn actions_button(key: &str) -> Button {
    patchwork_ui::button(SharedString::from(format!("task-actions-{key}")))
        .ghost()
        .xsmall()
        .icon(IconName::DotsThree)
        .accessibility_label("Task actions")
}
fn face(face: &Face, start: Option<AnyElement>, actions: impl IntoElement, cx: &App) -> Div {
    let agent = face.pick.agent;
    let mut assignment = agent.identity().name.to_owned();
    if let Some(effort) = &face.pick.effort {
        let _ = write!(assignment, " · {effort}");
    }
    let state = if face.blocked > 0 {
        Some(format!("Blocked · {}", face.blocked))
    } else {
        match face.standing {
            Some(Standing::Working) => Some("Working".to_owned()),
            Some(Standing::Waiting) => Some("Needs input".to_owned()),
            Some(Standing::Failed) => Some("Failed".to_owned()),
            Some(Standing::Done) | None => None,
        }
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(radius_lg()))
        .text_size(px(fs_sm()))
        .text_color(ink(0.6))
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(3)
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(ink(0.92))
                        .child(face.title.clone()),
                )
                .child(
                    div()
                        .id("task-menu-trigger")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(actions),
                ),
        )
        .children(
            face.preview
                .clone()
                .map(|line| div().w_full().line_clamp(2).child(line)),
        )
        .when(!face.label.is_empty(), |d| {
            d.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(fs_xs()))
                    .child(face.label.clone()),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pt_1()
                .text_size(px(fs_xs()))
                .child(patchwork_ui::logos::agent_logo(
                    agent,
                    face.pick.model.as_deref(),
                    fs_sm(),
                ))
                .child(
                    div()
                        .id("task-assignment")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(assignment),
                )
                .children(state.map(|label| {
                    div()
                        .flex_none()
                        .text_color(if face.standing == Some(Standing::Working) {
                            patchwork_ui::theme(cx).accent
                        } else {
                            ink(0.92)
                        })
                        .child(label)
                }))
                .children(start),
        )
}

fn slot_card(drag: &Dragging, status: Status, cx: &App) -> AnyElement {
    let tone = column_dot(status, cx);
    let slot = div()
        .when(drag.group_target.is_some(), Div::invisible)
        .w_full()
        .flex_none()
        .overflow_hidden()
        .rounded(px(radius_lg()))
        .border_1()
        .border_dashed()
        .border_color(tone.opacity(0.7))
        .bg(tone.opacity(0.08))
        .child(
            face(
                &drag.face,
                idle_start("slot", &drag.face, cx),
                actions_button("slot"),
                cx,
            )
            .border_0()
            .invisible(),
        );
    if drag.step == 0 {
        return slot.into_any_element();
    }
    slot.with_animation(
        ("ticket-slot", drag.step),
        Animation::new(SLOT_OPEN).with_easing(ease_out_quint()),
        |slot, t| slot.max_h(px(SLOT_ROOM * t)).opacity(t),
    )
    .into_any_element()
}

pub(super) fn status_name(status: Status) -> &'static str {
    COLUMNS
        .iter()
        .find(|(s, _)| *s == status)
        .map_or("", |(_, name)| name)
}

fn split(text: &str) -> (String, String) {
    let text = text.trim();
    match text.split_once('\n') {
        Some((title, rest)) => (title.trim().to_string(), rest.trim().to_string()),
        None => (text.to_string(), String::new()),
    }
}

fn ago(at: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let mins = now.saturating_sub(at) / 60_000;
    match mins {
        0 => "just now".into(),
        1..=59 => format!("{mins}m ago"),
        60..=1439 => format!("{}h ago", mins / 60),
        _ => format!("{}d ago", mins / 1440),
    }
}

fn standing_of(linked: &[&Chat]) -> Option<Standing> {
    [Standing::Waiting, Standing::Failed, Standing::Working]
        .into_iter()
        .find(|s| linked.iter().any(|c| c.standing() == *s))
}

fn quiet(cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .foreground(ink(0.6))
        .hover(ink(0.06))
        .active(ink(0.06))
}

fn go(cx: &App) -> ButtonCustomVariant {
    let clear = gpui::transparent_black();
    let green = patchwork_ui::theme(cx).success;
    let bright = gpui::Hsla {
        l: (green.l + 0.14).min(0.88),
        ..green
    };
    ButtonCustomVariant::new(cx)
        .color(clear)
        .foreground(green)
        .hover(clear)
        .active(clear)
        .hover_foreground(bright)
}

fn small_button(id: impl Into<gpui::ElementId>, label: &str, cx: &App) -> quilt::button::Button {
    patchwork_ui::button(id)
        .custom(quiet(cx))
        .accessibility_label(label.to_string())
        .h_auto()
        .px_2()
        .py_0p5()
        .rounded(px(radius_lg()))
        .child(div().text_size(px(fs_sm())).child(label.to_string()))
}

impl Orchestrator {
    pub(super) fn board_key(&self, cx: &App) -> String {
        self.board_project
            .clone()
            .or_else(|| self.project_id(cx))
            .unwrap_or_default()
    }

    fn board_name(&self, cx: &App) -> String {
        let key = self.board_key(cx);
        AppState::get(cx)
            .settings
            .projects
            .iter()
            .find(|p| p.id == key)
            .map_or_else(|| "No project".to_string(), |p| p.name.clone())
    }

    pub(super) fn import_old_ideas(&mut self, cx: &mut Context<Self>) {
        let project = self.board_key(cx);
        let core = Arc::clone(AppState::get(cx).core());
        let Some(json) = core.state(OLD_IDEAS_KEY) else {
            return;
        };
        let ideas: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap_or_default();
        if ideas.is_empty() {
            return;
        }
        let mut kept = Vec::new();
        for idea in ideas.iter().rev() {
            let (title, details) = split(idea["text"].as_str().unwrap_or_default());
            if title.is_empty() {
                continue;
            }
            if let Err(e) = core.ticket_add(&project, &title, &details, Status::Draft) {
                log::warn!(error:% = e; "could not move an idea to the board: {{error}}");
                kept.push(idea.clone());
            }
        }
        kept.reverse();
        let left = serde_json::Value::Array(kept).to_string();
        if let Err(e) = core.set_state(OLD_IDEAS_KEY, &left) {
            log::warn!(error:% = e; "could not clear old ideas: {{error}}");
        }
    }

    fn current_board_key(&self, cx: &App) -> (String, u64) {
        let project = self.board_key(cx);
        let version = AppState::get(cx).core().board_state_version();
        (project, version)
    }

    fn is_board_current(&self, key: &(String, u64)) -> bool {
        self.loaded_key.as_ref() == Some(key) || self.in_flight_key.as_ref() == Some(key)
    }

    /// Tracks whether the orchestrator page is on screen so background chat updates do not reload
    /// a hidden board.
    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if !visible {
            return;
        }
        if self.loaded_key.is_none() {
            self.reload_tickets(cx);
        } else {
            // Re-check disk worktree state once on show even if app_state versions match.
            self.reload_tickets_quietly_inner(true, cx);
            cx.notify();
        }
    }

    /// Re-reads the board off the UI thread even when `app_state` did not change, for external
    /// worktree changes detected when the window returns to focus.
    pub(crate) fn refresh_board(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            self.reload_tickets_quietly_inner(true, cx);
        }
    }

    pub(crate) fn reload_tickets(&mut self, cx: &mut Context<Self>) {
        let key = self.current_board_key(cx);
        let read = ReadBoard::read(AppState::get(cx).core(), &key.0);
        self.show_board(read);
        self.loaded_key = Some(key);
        self.in_flight_key = None;
        self.reloaded = Some(Instant::now());
        cx.notify();
    }

    /// Puts `read` on the page. Returns whether it shows anything new.
    fn show_board(&mut self, read: ReadBoard) -> bool {
        let (tickets, collapsed, error) = match read.layout {
            Ok((tickets, collapsed)) => (tickets, collapsed, None),
            Err(e) => (
                std::mem::take(&mut self.tickets),
                std::mem::take(&mut self.collapsed_groups),
                Some(e),
            ),
        };
        let changed = self.tickets != tickets
            || self.collapsed_groups != collapsed
            || self.board_error != error
            || self.branches != read.branches;
        self.tickets = tickets;
        self.collapsed_groups = collapsed;
        self.board_error = error;
        self.branches = read.branches;
        changed
    }

    /// Reads the board off the UI thread, and draws it again only when it changed.
    fn reload_tickets_quietly_inner(&mut self, force: bool, cx: &mut Context<Self>) {
        let key = self.current_board_key(cx);
        if !force && self.is_board_current(&key) {
            return;
        }
        let project = key.0.clone();
        let core = Arc::clone(AppState::get(cx).core());
        let started = Instant::now();
        self.reloaded = Some(started);
        self.in_flight_key = Some(key.clone());
        patchwork_ui::tasks::off_thread(
            cx,
            move || ReadBoard::read(&core, &project),
            move |this, read, cx| {
                // The board was read again since, after a change this read may have missed.
                if this.reloaded == Some(started) {
                    this.in_flight_key = None;
                    this.loaded_key = Some(key);
                    if this.show_board(read) {
                        cx.notify();
                    }
                }
            },
        );
    }

    pub(super) fn reload_tickets_soon(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        let key = self.current_board_key(cx);
        if self.is_board_current(&key) {
            return;
        }
        if self.reloaded.is_none_or(|at| at.elapsed() > RELOAD_GAP) {
            self.reload_tickets_quietly_inner(false, cx);
            return;
        }
        if self.reload_pending {
            return;
        }
        self.reload_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RELOAD_GAP).await;
            let _ = this.update(cx, |this, cx| {
                this.reload_pending = false;
                if this.visible {
                    this.reload_tickets_quietly_inner(false, cx);
                }
            });
        })
        .detach();
    }

    fn change_board<E: std::fmt::Display>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&patchwork_client::local::core::Core, &str) -> Result<(), E>,
    ) {
        let project = self.board_key(cx);
        let core = Arc::clone(AppState::get(cx).core());
        let failed = change(&core, &project).err().map(|e| e.to_string());
        self.reload_tickets(cx);
        if let Some(e) = failed {
            self.board_error = Some(e.into());
        }
    }

    fn move_ticket(
        &mut self,
        id: &str,
        status: Status,
        before: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if before == Some(id) {
            return;
        }
        self.change_board(cx, |core, p| core.ticket_move(p, id, status, before));
    }

    fn link_chats(&mut self, id: &str, chats: &[String], cx: &mut Context<Self>) {
        self.change_board(cx, |core, p| core.ticket_link(p, id, chats));
    }

    fn pick_board(&mut self, project: String, cx: &mut Context<Self>) {
        self.board_project = Some(project);
        self.reload_tickets(cx);
    }

    pub(super) fn start_ticket(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(ticket) = self.tickets.iter().find(|t| t.id == id) else {
            return;
        };
        let project = self.board_key(cx);
        if !self.can_start(ticket, cx) {
            return;
        }
        let text = task_prompt(ticket, &project);
        let pick = assignment(ticket, &project, cx);
        cx.emit(OrchestratorEvent::StartTask {
            project,
            task: ticket.id.clone(),
            pick,
            text,
        });
    }

    pub(super) fn open_ticket(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = id.map(str::to_string);
        let project = self.board_key(cx);
        let page = cx.entity().downgrade();
        let ticket = id
            .as_ref()
            .and_then(|id| self.tickets.iter().find(|t| &t.id == id).cloned());
        let editor =
            cx.new(|cx| TicketEditor::new(ticket.as_ref(), page, project, id.clone(), window, cx));
        let title = if id.is_some() { "Task" } else { "New task" };
        window.open_dialog(cx, move |dialog: Dialog, _, _| {
            let closing = editor.clone();
            dialog
                .on_close(move |_, _, cx| {
                    closing.update(cx, |editor, cx| {
                        editor.save(cx);
                    });
                })
                .title(patchwork_ui::dialog_title(title))
                .w(px(720.))
                .child(editor.clone())
        });
    }

    pub(super) fn board_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity();
        let current = self.board_key(cx);
        let projects: Vec<(String, String)> = AppState::get(cx)
            .settings
            .projects
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let switch = div().flex().flex_none().items_center().gap_1().children(
            [
                ("board-tasks", "Tasks", false),
                ("board-activity", "Timeline", true),
            ]
            .map(|(id, label, activity)| {
                let active = self.showing_activity == activity;
                let surface = patchwork_ui::mix_oklab(glass(1.), gpui::transparent_black(), 0.2);
                let text = if active { ink(0.92) } else { ink(0.6) };
                patchwork_ui::button(id)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(surface)
                            .hover(surface)
                            .active(surface)
                            .foreground(text)
                            .hover_foreground(ink(1.)),
                    )
                    .bg(surface)
                    .label(label)
                    .aria_selected(active)
                    .accessibility_label(format!("Show {label} view"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.showing_activity = activity;
                        cx.notify();
                    }))
            }),
        );
        let where_ = self.board_name(cx);
        let theme = patchwork_ui::theme(cx);
        let surface = patchwork_ui::mix_oklab(glass(1.), gpui::transparent_black(), 0.2);
        let project_icon = if current.is_empty() {
            IconName::ChatCircle
        } else {
            IconName::FolderOpen
        };
        let project_menu = patchwork_ui::button("board-project")
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(surface)
                    .hover(surface)
                    .active(surface)
                    .foreground(theme.text)
                    .hover_foreground(ink(1.)),
            )
            .accessibility_label(format!("Project {where_}. Choose project"))
            .bg(surface)
            .px_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap_2()
                    .child(
                        patchwork_ui::icons::icon(project_icon, patchwork_ui::fs_md())
                            .flex_none()
                            .text_color(theme.text_muted),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(where_),
                    )
                    .child(
                        div()
                            .flex_none()
                            .pl_1()
                            .text_color(theme.text_muted)
                            .child(patchwork_ui::icons::icon(IconName::CaretDown, fs_xs())),
                    ),
            )
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                let mut menu = menu
                    .min_w(px(GHOST_WIDTH))
                    .max_h(px(420.))
                    .scrollable(true)
                    .check_side(quilt::menu::Side::Right)
                    .label("Switch project");
                for (id, name) in projects
                    .iter()
                    .cloned()
                    .chain([(String::new(), "No project".to_string())])
                {
                    let page = page.clone();
                    let checked = id == current;
                    let glyph = if id.is_empty() {
                        IconName::ChatCircle
                    } else {
                        IconName::Folder
                    };
                    menu = menu.item(
                        PopupMenuItem::element({
                            let name = name.clone();
                            move |_, cx| {
                                let theme = patchwork_ui::theme(cx);
                                div()
                                    .flex()
                                    .items_center()
                                    .w_full()
                                    .cursor_pointer()
                                    .min_w_0()
                                    .gap_2p5()
                                    .py_1p5()
                                    .px_1()
                                    .child(
                                        patchwork_ui::icons::icon(glyph, patchwork_ui::fs_md())
                                            .flex_none()
                                            .text_color(theme.text_muted),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(patchwork_ui::fs_md()))
                                            .text_color(theme.text)
                                            .child(name.clone()),
                                    )
                            }
                        })
                        .accessibility_label(name)
                        .checked(checked)
                        .on_click(move |_, _, cx| {
                            let id = id.clone();
                            page.update(cx, |this, cx| this.pick_board(id, cx));
                        }),
                    );
                }
                menu
            });
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .pb_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .min_w_0()
                    .max_w_full()
                    .items_center()
                    .gap_x_5()
                    .gap_y_1p5()
                    .child(project_menu)
                    .child(switch),
            )
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .min_w_0()
                    .max_w_full()
                    .when(!self.showing_activity, |row| row.child(self.controls(cx)))
                    .when(!self.showing_activity, |row| {
                        row.child(
                            patchwork_ui::button("board-new-task")
                                .primary()
                                .label("New task")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_ticket(None, window, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn aim(&mut self, status: Status, before: Option<String>, cx: &mut Context<Self>) {
        let Some(drag) = self.dragging.as_mut() else {
            return;
        };
        if drag.group_target.take().is_none() && drag.status == status && drag.before == before {
            return;
        }
        drag.status = status;
        drag.before = before;
        drag.step += 1;
        cx.notify();
    }

    fn aim_folder(&mut self, status: Status, before: Option<String>, cx: &mut Context<Self>) {
        let Some(aim) = self.folder_aim.as_mut() else {
            return;
        };
        if aim.status != status || aim.before != before {
            aim.status = status;
            aim.before = before;
            cx.notify();
        }
    }

    fn aim_beside_folder(
        &mut self,
        group: &str,
        status: Status,
        before: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.dragging.as_mut() else {
            return;
        };
        if drag.source_group == group || (drag.status == status && drag.before == before) {
            return;
        }
        drag.status = status;
        drag.before = before;
        drag.step += 1;
        cx.notify();
    }

    fn drop_ticket(&mut self, folder: Option<&str>, cx: &mut Context<Self>) {
        let Some(drag) = self.dragging.take() else {
            return;
        };
        if let Some(target) = drag.group_target {
            self.change_board(cx, |core, p| core.group_task(p, &drag.id, Some(&target)));
            return;
        }
        if !drag.source_group.is_empty() && folder != Some(drag.source_group.as_str()) {
            self.change_board(cx, |core, p| {
                core.detach_and_move(p, &drag.id, drag.status, drag.before.as_deref())
            });
            return;
        }
        if (drag.status, &drag.before) == (drag.home.0, &drag.home.1) {
            cx.notify();
            return;
        }
        self.move_ticket(&drag.id, drag.status, drag.before.as_deref(), cx);
    }

    fn rename_folder(&self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        use quilt::overlay::DialogButtonProps;
        let project = self.board_key(cx);
        let old = name.to_owned();
        let field = cx.new(|cx| TextArea::input(cx).default_value(old.clone()));
        let input = field.clone();
        let page = cx.weak_entity();
        let error = Rc::new(std::cell::RefCell::new(None::<String>));
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let old = old.clone();
            let project = project.clone();
            let page = page.clone();
            let failure = Rc::clone(&error);
            dialog
                .title("Rename group")
                .child(Input::new(&input).aria_label("Group name"))
                .children(
                    error
                        .borrow()
                        .clone()
                        .map(|message| div().text_color(alarm()).child(message)),
                )
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("Rename")
                        .show_cancel(true),
                )
                .on_ok(move |_, window, cx| {
                    let value = input.read(cx).value();
                    if let Err(e) = AppState::get(cx)
                        .core()
                        .rename_task_folder(&project, &old, value)
                    {
                        *failure.borrow_mut() = Some(e.to_string());
                        window.refresh();
                        return false;
                    }
                    let _ = page.update(cx, Self::reload_tickets);
                    true
                })
        });
        field.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_everything(window, cx);
        });
    }
    fn group_folder(
        &self,
        status: Status,
        group: &str,
        span: (String, Option<String>),
        cards: Vec<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let project = self.board_key(cx);
        let tasks = self
            .tickets
            .iter()
            .filter(|t| t.group == group && t.status == Status::Open && self.can_start(t, cx))
            .cloned()
            .collect::<Vec<_>>();
        let count = tasks.len();
        let run = if count == 0 {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .cursor_default()
                .text_size(px(fs_xs()))
                .text_color(ink(0.35))
                .child(patchwork_ui::icons::icon(IconName::Play, fs_xs()))
                .child("Run all")
                .into_any_element()
        } else {
            patchwork_ui::button(SharedString::from(format!("run-folder-{group}")))
                .custom(go(cx))
                .xsmall()
                .icon(IconName::Play)
                .label(format!("Run all ({count})"))
                .on_click(cx.listener(move |this, _, _, cx| this.run_group(&project, &tasks, cx)))
                .into_any_element()
        };
        let collapsed = self.collapsed_groups.contains(group);
        let page = cx.weak_entity();
        let toggle = group.to_owned();
        let rename = group.to_owned();
        let folder_drag = FolderDrag {
            project: self.board_key(cx),
            group: group.to_owned(),
            source: status,
            count: cards.len(),
            after: span.1.clone(),
        };
        let title = div()
            .id("group-toggle")
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .flex_1()
            .cursor_grab()
            .on_drag(folder_drag, move |drag, _, _, cx| {
                let aim = FolderAim {
                    group: drag.group.clone(),
                    source: drag.source,
                    status: drag.source,
                    before: drag.after.clone(),
                };
                let _ = page.update(cx, |this, cx| {
                    this.folder_aim = Some(aim);
                    cx.notify();
                });
                let page = page.clone();
                cx.new(|cx| {
                    cx.on_release(move |_, cx| {
                        cx.defer(move |cx| {
                            let _ = page.update(cx, |this, cx| {
                                if this.folder_aim.take().is_some() {
                                    cx.notify();
                                }
                            });
                        });
                    })
                    .detach();
                    drag.clone()
                })
            })
            .role(Role::Button)
            .aria_label(format!(
                "{} {group}",
                if collapsed { "Expand" } else { "Collapse" }
            ))
            .child(patchwork_ui::icons::icon(
                if collapsed {
                    IconName::CaretRight
                } else {
                    IconName::CaretDown
                },
                fs_sm(),
            ))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(group.to_owned()),
            )
            .when(collapsed, |row| {
                row.child(div().text_color(ink(0.6)).child(cards.len().to_string()))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change_board(cx, |core, p| core.toggle_task_folder(p, &toggle));
            }));
        let edit = patchwork_ui::button("rename-group")
            .ghost()
            .xsmall()
            .icon(IconName::PencilSimple)
            .accessibility_label("Rename group")
            .on_click(
                cx.listener(move |this, _, window, cx| this.rename_folder(&rename, window, cx)),
            );
        let name = group.to_owned();
        let drop_name = name.clone();
        let folder_name = name.clone();
        let (first, after) = span;
        let (folder_first, folder_after) = (first.clone(), after.clone());
        div()
            .id(SharedString::from(format!("folder-{group}")))
            .on_drag_move(
                cx.listener(move |this, e: &DragMoveEvent<FolderDrag>, _, cx| {
                    let at = e.event.position;
                    if !e.bounds.contains(&at) || e.drag(cx).group == folder_name {
                        return;
                    }
                    let upper = at.y - e.bounds.origin.y < e.bounds.size.height / 2.;
                    let before = if upper {
                        Some(folder_first.clone())
                    } else {
                        folder_after.clone()
                    };
                    this.aim_folder(status, before, cx);
                }),
            )
            .on_drag_move(
                cx.listener(move |this, e: &DragMoveEvent<TicketDrag>, _, cx| {
                    let Some(drag) = this.dragging.as_mut() else {
                        return;
                    };
                    if drag.source_group != name {
                        let at = e.event.position;
                        if e.bounds.contains(&at) {
                            let upper = at.y - e.bounds.origin.y < e.bounds.size.height / 2.;
                            let before = if upper {
                                Some(first.clone())
                            } else {
                                after.clone()
                            };
                            this.aim_beside_folder(&name, status, before, cx);
                        }
                        return;
                    }
                    let inside = e.bounds.contains(&e.event.position);
                    if inside && drag.inside != Some(status) {
                        drag.inside = Some(status);
                        cx.notify();
                    } else if !inside && drag.inside == Some(status) {
                        drag.inside = None;
                        if drag.status == status {
                            drag.before = None;
                        }
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(move |this, _: &TicketDrag, _, cx| {
                cx.stop_propagation();
                this.drop_ticket(Some(&drop_name), cx);
            }))
            .flex_none()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .rounded(px(radius_lg()))
            .border_1()
            .border_dashed()
            .border_color(ink(0.3))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_color(ink(0.92))
                    .text_size(px(fs_sm()))
                    .child(title)
                    .child(edit)
                    .child(run),
            )
            .when(!collapsed, |folder| folder.children(cards))
            .into_any_element()
    }
    pub(super) fn tickets_board(&self, cx: &mut Context<Self>) -> AnyElement {
        let chats = Arc::clone(&AppState::get(cx).chats);
        let chats = chats.as_slice();
        let default = board_default(&self.board_key(cx), cx);
        let dragging = self.dragging.as_ref().filter(|_| cx.has_active_drag());
        let moving = self.folder_aim.as_ref().filter(|_| cx.has_active_drag());
        let moving_count = moving.map_or(0, |a| {
            self.tickets
                .iter()
                .filter(|t| t.group == a.group && t.status == a.source)
                .count()
        });
        let columns: Vec<AnyElement> = COLUMNS
            .iter()
            .enumerate()
            .map(|(ix, (status, name))| {
                let status = *status;
                let count = self.tickets.iter().filter(|t| t.status == status).count();
                let mut buckets: Vec<Vec<&Task>> = Vec::new();
                let mut folders = HashMap::new();
                for ticket in self.tickets.iter().filter(|t| {
                    t.status == status
                        && dragging.is_none_or(|d| d.id != t.id)
                        && moving.is_none_or(|a| a.source != status || a.group != t.group)
                }) {
                    let index = if ticket.group.is_empty() {
                        buckets.len()
                    } else {
                        *folders.entry(&ticket.group).or_insert(buckets.len())
                    };
                    if index == buckets.len() {
                        buckets.push(Vec::new());
                    }
                    buckets[index].push(ticket);
                }
                let slot = dragging.filter(|d| d.status == status);
                let mut cards = Vec::new();
                let mut placed = false;
                let folder_target = moving.filter(|a| a.status == status);
                for (i, bucket) in buckets.iter().enumerate() {
                    let group = &bucket[0].group;
                    if let Some(aim) = folder_target
                        .filter(|a| !placed && a.before.as_ref() == Some(&bucket[0].id))
                    {
                        cards.push(folder_slot(&aim.group, moving_count, status, cx));
                        placed = true;
                    }
                    let mut contents = Vec::new();
                    for (at, ticket) in bucket.iter().enumerate() {
                        if let Some(drag) =
                            slot.filter(|d| !placed && d.before.as_ref() == Some(&ticket.id))
                        {
                            if !group.is_empty() && drag.inside != Some(status) {
                                cards.push(slot_card(drag, status, cx));
                            } else {
                                contents.push(slot_card(drag, status, cx));
                            }
                            placed = true;
                        }
                        let next = bucket
                            .get(at + 1)
                            .or_else(|| buckets.get(i + 1).and_then(|b| b.first()))
                            .map(|t| t.id.clone());
                        contents.push(self.ticket_card(ticket, next, chats, &default, cx));
                    }
                    if let Some(drag) = slot
                        .filter(|d| !placed && d.inside == Some(status) && d.source_group == *group)
                    {
                        contents.push(slot_card(drag, status, cx));
                        placed = true;
                    }
                    if group.is_empty() {
                        cards.extend(contents);
                    } else {
                        let span = (
                            bucket[0].id.clone(),
                            buckets.get(i + 1).map(|b| b[0].id.clone()),
                        );
                        cards.push(self.group_folder(status, group, span, contents, cx));
                    }
                }
                if let Some(drag) = slot.filter(|_| !placed) {
                    cards.push(slot_card(drag, status, cx));
                }
                if let Some(aim) = folder_target.filter(|_| !placed) {
                    cards.push(folder_slot(&aim.group, moving_count, status, cx));
                }
                let width = Rc::clone(&self.card_width);
                div()
                    .id(("board-column", ix))
                    .on_drop(cx.listener(move |this, drag: &FolderDrag, _, cx| {
                        let Some(aim) = this.folder_aim.take() else {
                            return;
                        };
                        if this.board_key(cx) != drag.project {
                            return;
                        }
                        let before = if aim.status == status {
                            aim.before
                        } else {
                            None
                        };
                        if status == aim.source && before == drag.after {
                            cx.notify();
                            return;
                        }
                        this.change_board(cx, |core, project| {
                            core.move_task_folder(
                                project,
                                &aim.group,
                                aim.source,
                                status,
                                before.as_deref(),
                            )
                        });
                    }))
                    .on_drag_move(
                        cx.listener(move |this, e: &DragMoveEvent<FolderDrag>, _, cx| {
                            let elsewhere =
                                this.folder_aim.as_ref().is_some_and(|a| a.status != status);
                            if elsewhere && e.bounds.contains(&e.event.position) {
                                this.aim_folder(status, None, cx);
                            }
                        }),
                    )
                    .role(Role::List)
                    .aria_label(*name)
                    .relative()
                    .flex_1()
                    .min_w(px(200.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_drag_move(
                        cx.listener(move |this, e: &DragMoveEvent<TicketDrag>, _, cx| {
                            let elsewhere =
                                this.dragging.as_ref().is_some_and(|d| d.status != status);
                            if elsewhere && e.bounds.contains(&e.event.position) {
                                this.aim(status, None, cx);
                            }
                        }),
                    )
                    .when(ix == 0, |column| {
                        column.child(
                            div().absolute().top_0().left_0().w_full().h_0().child(
                                canvas(
                                    move |bounds, _, _| width.set(bounds.size.width),
                                    |_, (), _, _| {},
                                )
                                .w_full()
                                .h_0(),
                            ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_1()
                            .py_1()
                            .text_size(px(fs_sm()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_none()
                                            .size_2()
                                            .rounded_full()
                                            .bg(column_dot(status, cx)),
                                    )
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(ink(0.9))
                                            .child(*name),
                                    )
                                    .child(div().text_color(ink(0.45)).child(count.to_string())),
                            ),
                    )
                    .child(
                        div()
                            .id(("board-column-cards", ix))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(cards),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .id("board")
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(self.board_error.clone().map(|e| {
                div()
                    .px_1()
                    .pb_2()
                    .text_size(px(fs_sm()))
                    .text_color(alarm())
                    .child(e)
            }))
            .child(
                div()
                    .id("board-columns")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_x_scrollbar()
                    .flex()
                    .gap_5()
                    .on_drag_move(|_: &DragMoveEvent<TicketDrag>, window, cx| {
                        if cx.active_drag_cursor_style() != Some(CursorStyle::ClosedHand) {
                            cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
                        }
                    })
                    .on_drop(cx.listener(|this, _: &TicketDrag, _, cx| this.drop_ticket(None, cx)))
                    .children(columns),
            )
            .into_any_element()
    }

    fn card_actions(&self, ticket: &Task, cx: &Context<Self>) -> impl IntoElement + use<> {
        let page = cx.weak_entity();
        let project = self.board_key(cx);
        let id = ticket.id.clone();
        actions_button(&id).dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
            let Some(entity) = page.upgrade() else {
                return menu;
            };
            let board = entity.read(cx);
            let Some(task) = board.tickets.iter().find(|t| t.id == id) else {
                return menu;
            };
            if board.board_key(cx) != project {
                return menu;
            }
            if !task.group.is_empty() {
                let tasks = board
                    .tickets
                    .iter()
                    .filter(|t| {
                        t.group == task.group && t.status == Status::Open && board.can_start(t, cx)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                if !tasks.is_empty() {
                    let page = page.clone();
                    let project = project.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Run group · {} ready", tasks.len())).on_click(
                            move |_, _, cx| {
                                let _ = page
                                    .update(cx, |this, cx| this.run_group(&project, &tasks, cx));
                            },
                        ),
                    );
                }
                let page = page.clone();
                let project = project.clone();
                let id = id.clone();
                menu = menu.item(PopupMenuItem::new("Remove from group").on_click(
                    move |_, _, cx| {
                        let _ = page.update(cx, |this, cx| {
                            if this.board_key(cx) == project {
                                this.change_board(cx, |core, p| core.group_task(p, &id, None));
                            }
                        });
                    },
                ));
            }
            if let Some(chat) = task.chats.last() {
                let chat = chat.clone();
                let page = page.clone();
                menu = menu.item(PopupMenuItem::new("Open linked chat").on_click(
                    move |_, _, cx| {
                        let _ = page.update(cx, |_, cx| {
                            cx.emit(OrchestratorEvent::OpenChat(chat.clone()));
                        });
                    },
                ));
            }
            for (status, _) in COLUMNS {
                if status == task.status || (task.status == Status::Draft && status != Status::Open)
                {
                    continue;
                }
                let page = page.clone();
                let id = id.clone();
                let project = project.clone();
                menu = menu.item(
                    PopupMenuItem::new(format!("Move to {}", status_name(status))).on_click(
                        move |_, _, cx| {
                            let _ = page.update(cx, |this, cx| {
                                if this.board_key(cx) == project {
                                    this.move_ticket(&id, status, None, cx);
                                }
                            });
                        },
                    ),
                );
            }
            let text = format!("{}\n\n{}", task.title, task.details);
            let project = project.clone();
            let page = page.clone();
            let id = id.clone();
            menu.item(PopupMenuItem::new("Copy task").on_click(move |_, _, cx| {
                patchwork_clipboard::write_text(text.clone(), cx);
            }))
            .item(
                PopupMenuItem::new("Duplicate as draft").on_click(move |_, _, cx| {
                    let _ = page.update(cx, |this, cx| {
                        if this.board_key(cx) != project {
                            return;
                        }
                        let Some(t) = this.tickets.iter().find(|t| t.id == id).cloned() else {
                            return;
                        };
                        this.change_board(cx, |core, p| {
                            core.save_board_task(
                                p,
                                None,
                                (&t.title, &t.details),
                                Status::Draft,
                                &t.group,
                                t.pick.as_ref(),
                            )
                            .map(|_| ())
                        });
                    });
                }),
            )
        })
    }
    fn ticket_card(
        &self,
        ticket: &Task,
        next: Option<String>,
        chats: &[Arc<Chat>],
        default: &AgentPick,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let linked: Vec<&Chat> = ticket
            .chats
            .iter()
            .filter_map(|id| chats.iter().find(|c| &c.id == id).map(AsRef::as_ref))
            .collect();
        let mut meta: Vec<String> = Vec::new();
        let mut branches: Vec<&str> = ticket
            .chats
            .iter()
            .filter_map(|id| self.branches.get(id).map(String::as_str))
            .collect();
        branches.sort_unstable();
        branches.dedup();
        match branches.as_slice() {
            [] => {}
            [one] => meta.push((*one).to_string()),
            many => meta.push(format!("{} worktrees", many.len())),
        }
        if linked.len() > 1 {
            meta.push(format!("{} chats", linked.len()));
        }
        if !ticket.comments.is_empty() {
            let n = ticket.comments.len();
            meta.push(if n == 1 {
                "1 comment".into()
            } else {
                format!("{n} comments")
            });
        }

        let summary = if ticket.status == Status::Done && !ticket.result.trim().is_empty() {
            &ticket.result
        } else {
            &ticket.details
        };
        let preview = summary
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && *line != ticket.title)
            .map(|line| SharedString::from(line.chars().take(160).collect::<String>()));
        let id = ticket.id.clone();
        let status = ticket.status;
        let view = Face {
            title: ticket.title.clone().into(),
            label: meta.join(" · ").into(),
            preview,
            pick: ticket.pick.as_ref().unwrap_or(default).clone(),
            blocked: self
                .tickets
                .iter()
                .filter(|other| ticket.after.contains(&other.id) && other.status != Status::Done)
                .count(),
            standing: standing_of(&linked),
            startable: self.can_start(ticket, cx),
            draft: status == Status::Draft,
        };
        let drag = TicketDrag {
            id: id.clone(),
            face: view.clone(),
            status,
            next: next.clone(),
        };
        let (open_id, over_id, link_id, start_id) =
            (id.clone(), id.clone(), id.clone(), id.clone());
        let start = (view.startable || view.draft).then(|| {
            start_button(&id, &view, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.start_ticket(&start_id, cx);
                }))
                .into_any_element()
        });
        let page = cx.weak_entity();
        let grouping = self
            .dragging
            .as_ref()
            .filter(|d| d.group_target.as_ref() == Some(&id));
        let width = Rc::clone(&self.card_width);
        let source_group = ticket.group.clone();
        let over_group = source_group.clone();
        let (folder_over, folder_next) = (id.clone(), next.clone());
        face(&view, start, self.card_actions(ticket, cx), cx)
            .id(SharedString::from(format!("ticket-{id}")))
            .role(Role::Button)
            .aria_label(format!(
                "{}, {}. Open the task",
                view.title,
                status_name(status)
            ))
            .flex_none()
            .bg(card(false))
            .cursor_grab()
            .hover(|s| s.bg(card(true)))
            .when_some(grouping, |card, drag| {
                let theme = patchwork_ui::theme(cx);
                let accent = theme.accent;
                let target = if ticket.group.is_empty() {
                    &ticket.title
                } else {
                    &ticket.group
                };
                let action = if ticket.group.is_empty() {
                    "Create group"
                } else {
                    "Add to group"
                };
                card.relative().child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(radius_lg()))
                        .bg(theme.bg_elevated)
                        .overflow_hidden()
                        .child(
                            div()
                                .size_full()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .gap_1()
                                .px_3()
                                .child(
                                    div()
                                        .text_size(px(fs_xs()))
                                        .text_color(accent)
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .child(action),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_color(theme.text)
                                        .child(target.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_color(theme.text_muted)
                                        .child(format!("+ {}", drag.face.title)),
                                )
                                .with_animation(
                                    "group-preview",
                                    Animation::new(SLOT_OPEN).with_easing(ease_out_quint()),
                                    move |panel, t| panel.bg(accent.opacity(0.14 * t)),
                                ),
                        ),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_ticket(Some(&open_id), window, cx);
            }))
            .on_drag(drag, move |drag, _, _, cx| {
                let held = Dragging {
                    id: drag.id.clone(),
                    face: drag.face.clone(),
                    home: (drag.status, drag.next.clone()),
                    status: drag.status,
                    before: drag.next.clone(),
                    group_target: None,
                    source_group: source_group.clone(),
                    inside: (!source_group.is_empty()).then_some(drag.status),
                    step: 0,
                };
                let _ = page.update(cx, |this, cx| {
                    this.dragging = Some(held);
                    cx.notify();
                });
                let (page, face, width) = (page.clone(), drag.face.clone(), Rc::clone(&width));
                cx.new(|cx| {
                    cx.on_release(move |_, cx| {
                        cx.defer(move |cx| {
                            let _ = page.update(cx, |this, cx| {
                                if this.dragging.take().is_some() {
                                    cx.notify();
                                }
                            });
                        });
                    })
                    .detach();
                    TicketGhost { face, width }
                })
            })
            .on_drag_move(
                cx.listener(move |this, e: &DragMoveEvent<TicketDrag>, _, cx| {
                    let at = e.event.position;
                    if !e.bounds.contains(&at) {
                        if let Some(drag) = this.dragging.as_mut()
                            && drag.group_target.as_ref() == Some(&over_id)
                        {
                            drag.group_target = None;
                            cx.notify();
                        }
                        return;
                    }
                    let offset = at.y - e.bounds.origin.y;
                    let edge = e.bounds.size.height / 4.;
                    let same_group = !over_group.is_empty()
                        && this
                            .dragging
                            .as_ref()
                            .is_some_and(|d| d.source_group == over_group);
                    if !same_group && offset >= edge && offset < e.bounds.size.height - edge {
                        if let Some(drag) = this.dragging.as_mut()
                            && drag.group_target.as_ref() != Some(&over_id)
                        {
                            drag.group_target = Some(over_id.clone());
                            cx.notify();
                        }
                        return;
                    }
                    if !over_group.is_empty() && !same_group {
                        if let Some(drag) = this.dragging.as_mut()
                            && drag.group_target.as_ref() == Some(&over_id)
                        {
                            drag.group_target = None;
                            drag.step += 1;
                            cx.notify();
                        }
                        return;
                    }
                    let upper = offset < e.bounds.size.height / 2.;
                    let before = if upper {
                        Some(over_id.clone())
                    } else {
                        next.clone()
                    };
                    this.aim(status, before, cx);
                }),
            )
            .when(ticket.group.is_empty(), |card| {
                let (above, below) = (folder_over.clone(), folder_next.clone());
                card.on_drag_move(
                    cx.listener(move |this, e: &DragMoveEvent<FolderDrag>, _, cx| {
                        let at = e.event.position;
                        if !e.bounds.contains(&at) {
                            return;
                        }
                        let upper = at.y - e.bounds.origin.y < e.bounds.size.height / 2.;
                        let before = if upper {
                            Some(above.clone())
                        } else {
                            below.clone()
                        };
                        this.aim_folder(status, before, cx);
                    }),
                )
            })
            .drag_over::<ChatDrag>(move |s, _, _, cx| s.bg(column_dot(status, cx).opacity(0.16)))
            .on_drop(cx.listener(move |this, drag: &ChatDrag, _, cx| {
                this.link_chats(&link_id, std::slice::from_ref(&drag.chat), cx);
            }))
            .into_any_element()
    }
}

use patchwork_domain::provider::AgentKind;
use patchwork_client::local::core::chats::AgentPick;
fn task_prompt(ticket: &Task, project: &str) -> String {
    let mut text = ticket.title.clone();
    if !ticket.details.is_empty() {
        text.push_str("\n\n");
        text.push_str(&ticket.details);
    }
    if !project.is_empty() {
        let _ = write!(
            text,
            "\n\nThis is task {} on the project's Patchwork board. Read it and its comments with board_get, post questions and progress with board_comment, and finish it with board_finish.",
            ticket.id
        );
    }

    text
}
fn board_default(project: &str, cx: &App) -> AgentPick {
    let state = AppState::get(cx);
    let saved = state.core().state(&format!("board.agent.{project}"));
    if let Some(value) = saved {
        if let Ok(pick) = serde_json::from_str::<AgentPick>(&value)
            && state.settings.agents.contains(&pick.agent)
        {
            return pick;
        }
        if let Ok(agent) = serde_json::from_str::<AgentKind>(&value)
            && state.settings.agents.contains(&agent)
        {
            return default_pick(agent, cx);
        }
    }
    default_pick(state.settings.default_agent(), cx)
}
fn default_pick(agent: AgentKind, cx: &App) -> AgentPick {
    let tokens = &AppState::get(cx).settings.tokens;
    let model = tokens.default_models.get(&agent).cloned();
    let effort = tokens
        .default_effort(agent, model.as_deref())
        .map(str::to_owned);
    AgentPick {
        agent,
        model,
        effort,
    }
}
fn assignment(task: &Task, project: &str, cx: &App) -> AgentPick {
    task.pick
        .clone()
        .unwrap_or_else(|| board_default(project, cx))
}
impl Orchestrator {
    fn can_start(&self, t: &Task, cx: &App) -> bool {
        matches!(t.status, Status::Open | Status::Claimed)
            && !self
                .tickets
                .iter()
                .any(|other| t.after.contains(&other.id) && other.status != Status::Done)
            && !AppState::get(cx)
                .chats
                .iter()
                .any(|c| t.chats.contains(&c.id) && c.standing() == Standing::Working)
    }
    fn run_group(&self, project: &str, tasks: &[Task], cx: &mut Context<Self>) {
        if self.board_key(cx) != project {
            return;
        }
        let state = AppState::get(cx);
        let core = Arc::clone(state.core());
        let base = self.composer.read(cx).new_chat(
            (!project.is_empty()).then(|| project.to_owned()),
            &state.settings,
        );
        let jobs = tasks
            .iter()
            .filter(|t| self.can_start(t, cx))
            .map(|t| {
                let pick = assignment(t, project, cx);
                let mut new = base.clone().picked(&pick, &state.settings);
                new.model = pick.model;
                new.effort = pick.effort;
                (t.clone(), new, task_prompt(t, project))
            })
            .collect::<Vec<_>>();
        let project = project.to_owned();
        let work = cx.background_spawn(async move {
            let mut errors = Vec::new();
            for (task, new, text) in jobs {
                if let Err(e) = core.run_ready_task(&project, &task, new, text) {
                    errors.push(format!("{}: {e}", task.title));
                }
            }
            errors
        });
        cx.spawn(async move |page, cx| {
            let errors = work.await;
            let _ = page.update(cx, |this, cx| {
                this.reload_tickets(cx);
                if !errors.is_empty() {
                    AppState::set_error(cx, Some(errors.join("\n")));
                }
            });
        })
        .detach();
    }
    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let project = self.board_key(cx);
        let selected = board_default(&project, cx);
        let key = format!("board.agent.{project}");
        let owner = cx.entity();
        crate::chat::Composer::board_picker(
            &self.composer,
            selected,
            None,
            move |pick, cx| {
                if let Some(pick) = pick {
                    if let Err(e) = AppState::get(cx)
                        .core()
                        .set_state(&key, &serde_json::json!(pick).to_string())
                    {
                        AppState::set_error(cx, Some(e.to_string()));
                    }
                    owner.update(cx, |_, cx| cx.notify());
                }
            },
            cx,
        )
    }
}
struct TicketEditor {
    group: Entity<TextArea>,
    pick: Option<AgentPick>,
    page: WeakEntity<Orchestrator>,
    project: String,
    id: Option<String>,
    status: Status,
    known_title: String,
    title: Entity<TextArea>,
    details: Entity<TextArea>,
    comment: Entity<TextArea>,
    error: Option<SharedString>,
    edits: u64,
    saved: u64,
    deleted: bool,
    confirm_delete: bool,
    _subscriptions: Vec<Subscription>,
}

impl TicketEditor {
    fn new(
        ticket: Option<&Task>,
        page: WeakEntity<Orchestrator>,
        project: String,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            let mut field = TextArea::input(cx).placeholder("Title");
            if let Some(t) = &ticket {
                field.set_value(t.title.clone(), window, cx);
            }
            field
        });
        let details = cx.new(|cx| {
            let mut state = TextArea::multi_line(cx).auto_grow(8, 20);
            if let Some(t) = &ticket {
                state.set_value(&t.details, window, cx);
            }
            state
        });
        let group = cx.new(|cx| {
            let mut field = TextArea::input(cx).placeholder("Group name (optional)");
            if let Some(t) = ticket {
                field.set_value(t.group.clone(), window, cx);
            }
            field
        });
        let comment = cx.new(|cx| TextArea::input(cx).placeholder("Add a comment"));
        let mut subscriptions = vec![
            cx.subscribe(&group, |this: &mut Self, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.save_soon(cx);
                }
            }),
            cx.on_release(|this: &mut Self, cx| {
                if this.edits != this.saved && this.persist(cx).is_ok() {
                    let _ = this.page.update(cx, Orchestrator::reload_tickets);
                }
            }),
            cx.subscribe_in(&comment, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.post_comment(window, cx);
                }
            }),
            cx.subscribe_in(
                &title,
                window,
                |this, _, e: &InputEvent, window, cx| match e {
                    InputEvent::PressEnter { .. } => {
                        let focus = this.details.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    }
                    InputEvent::Change => this.save_soon(cx),
                },
            ),
            cx.subscribe_in(&details, window, |this, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) {
                    this.save_soon(cx);
                }
            }),
        ];
        if let Some(entity) = page.upgrade() {
            subscriptions.push(cx.observe(&entity, |_, _, cx| cx.notify()));
        }
        let focus = title.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        Self {
            page,
            project,
            status: ticket.as_ref().map_or(Status::Draft, |t| t.status),
            group,
            pick: ticket.and_then(|t| t.pick.clone()),
            known_title: ticket.map(|t| t.title.clone()).unwrap_or_default(),
            id,
            title,
            details,
            comment,
            error: None,
            edits: 0,
            saved: 0,
            deleted: false,
            confirm_delete: false,
            _subscriptions: subscriptions,
        }
    }

    fn core(cx: &App) -> Arc<patchwork_client::local::core::Core> {
        Arc::clone(AppState::get(cx).core())
    }

    fn reload(&self, cx: &mut Context<Self>) {
        let _ = self.page.update(cx, Orchestrator::reload_tickets);
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.edits += 1;
        let edit = self.edits;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_GAP).await;
            let _ = this.update(cx, |this, cx| {
                if this.edits == edit {
                    this.save(cx);
                }
            });
        })
        .detach();
    }

    fn persist(&mut self, cx: &mut App) -> Result<Option<String>, String> {
        if self.deleted {
            return Ok(None);
        }
        let mut title = self.title.read(cx).value().trim().to_string();
        let mut details = self.details.read(cx).value().trim().to_string();
        if title.is_empty() {
            if let Some(id) = &self.id {
                if self.known_title.is_empty() {
                    return Ok(Some(id.clone()));
                }
                title.clone_from(&self.known_title);
            } else if details.is_empty() {
                return Ok(None);
            } else {
                (title, details) = split(&details);
            }
        }
        let core = Self::core(cx);
        let saved = core.save_board_task(
            &self.project,
            self.id.as_deref(),
            (&title, &details),
            self.status,
            self.group.read(cx).value(),
            self.pick.as_ref(),
        );
        let id = saved.map_err(|e| e.to_string())?;
        self.id = Some(id.clone());
        self.saved = self.edits;
        Ok(Some(id))
    }

    fn save_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save(cx).is_some() || self.error.is_none() {
            window.close_dialog(cx);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) -> Option<String> {
        match self.persist(cx) {
            Ok(id) => {
                self.error = None;
                self.reload(cx);
                id
            }
            Err(e) => {
                self.error = Some(e.into());
                cx.notify();
                None
            }
        }
    }

    fn set_status(&mut self, status: Status, cx: &mut Context<Self>) {
        self.status = status;
        if let Some(id) = self.save(cx) {
            if let Err(e) = Self::core(cx).ticket_move(&self.project, &id, status, None) {
                self.error = Some(e.to_string().into());
            }
            self.reload(cx);
        }
        cx.notify();
    }

    fn post_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.comment.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(id) = self.save(cx) else {
            return;
        };
        match Self::core(cx).ticket_comment(&self.project, &id, &text) {
            Ok(()) => {
                self.comment
                    .update(cx, |field, cx| field.set_value("", window, cx));
                self.reload(cx);
            }
            Err(e) => self.error = Some(e.to_string().into()),
        }
        cx.notify();
    }

    fn unlink(&mut self, chat: &str, cx: &mut Context<Self>) {
        if let Some(id) = &self.id {
            if let Err(e) = Self::core(cx).ticket_unlink(&self.project, id, chat) {
                self.error = Some(e.to_string().into());
            }
            self.reload(cx);
        }
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.confirm_delete {
            self.confirm_delete = true;
            cx.notify();
            return;
        }
        if let Some(id) = &self.id
            && let Err(e) = Self::core(cx).ticket_delete(&self.project, id)
        {
            self.error = Some(e.to_string().into());
            cx.notify();
            return;
        }
        self.deleted = true;
        self.reload(cx);
        window.close_dialog(cx);
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.save(cx) else {
            return;
        };
        window.close_dialog(cx);
        let _ = self.page.update(cx, |page, cx| page.start_ticket(&id, cx));
    }

    fn open_chat(&self, chat: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        let chat = chat.to_string();
        let _ = self.page.update(cx, |_, cx| {
            cx.emit(OrchestratorEvent::PeekChat(chat.clone()));
        });
    }

    fn section(label: &str) -> gpui::Div {
        div()
            .pt_1()
            .text_size(px(fs_xs()))
            .text_color(ink(0.6))
            .child(label.to_string())
    }

    fn chats_section(&self, ticket: &Task, cx: &mut Context<Self>) -> AnyElement {
        let state = AppState::get(cx);
        let chats = Arc::clone(&state.chats);
        let wants_project = (!self.project.is_empty()).then(|| self.project.clone());
        let mut candidates: Vec<(u64, String, String)> = chats
            .iter()
            .filter(|c| c.archived_at.is_none() && c.parent.is_none())
            .filter(|c| c.project_id == wants_project)
            .filter(|c| !ticket.chats.contains(&c.id))
            .map(|c| {
                let at = c
                    .messages
                    .last()
                    .map_or(c.created_at, |m| m.finished_at.unwrap_or(m.created_at));
                (at, c.id.clone(), display_title(&c.title))
            })
            .collect();
        candidates.sort_by_key(|(at, _, _)| std::cmp::Reverse(*at));
        candidates.truncate(15);
        let page = self.page.clone();
        let ticket_id = ticket.id.clone();
        let link = small_button("ticket-link-chat", "Link chat", cx).dropdown_menu_with_anchor(
            Anchor::TopRight,
            move |menu, _, _| {
                let mut menu = menu.min_w(px(240.)).max_h(px(360.));
                for (_, chat, title) in candidates.iter().cloned() {
                    let page = page.clone();
                    let ticket_id = ticket_id.clone();
                    menu = menu.item(PopupMenuItem::new(title).on_click(move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| {
                            p.link_chats(&ticket_id, std::slice::from_ref(&chat), cx);
                        });
                    }));
                }
                menu
            },
        );
        let branches = self
            .page
            .upgrade()
            .map(|p| p.read(cx).branches.clone())
            .unwrap_or_default();
        let rows: Vec<AnyElement> = ticket
            .chats
            .iter()
            .enumerate()
            .map(|(ix, chat_id)| {
                let chat = chats.iter().find(|c| &c.id == chat_id);
                let name =
                    chat.map_or_else(|| "Deleted chat".to_string(), |c| display_title(&c.title));
                let mut note: Vec<String> = Vec::new();
                if let Some(c) = chat {
                    note.push(word(c.standing()).to_string());
                }
                if ticket.owner.as_deref() == Some(chat_id.as_str()) {
                    note.push("holds the task".into());
                }
                if let Some(branch) = branches.get(chat_id) {
                    note.push(branch.clone());
                }
                let (open_id, unlink_id) = (chat_id.clone(), chat_id.clone());
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_0p5()
                    .children(chat.map(|c| mark(c.standing())))
                    .child(div().min_w_0().truncate().child(name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_xs()))
                            .text_color(ink(0.6))
                            .child(note.join(" · ")),
                    )
                    .when(chat.is_some(), |row| {
                        row.child(small_button(("ticket-chat-open", ix), "Open", cx).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.open_chat(&open_id, window, cx);
                            }),
                        ))
                    })
                    .child(
                        small_button(("ticket-chat-unlink", ix), "Unlink", cx).on_click(
                            cx.listener(move |this, _, _, cx| this.unlink(&unlink_id, cx)),
                        ),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Self::section("Chats"))
                    .child(link),
            )
            .children(rows)
            .into_any_element()
    }

    fn comments_section(&self, ticket: &Task, cx: &mut Context<Self>) -> AnyElement {
        let chats = Arc::clone(&AppState::get(cx).chats);
        let rows: Vec<AnyElement> = ticket
            .comments
            .iter()
            .map(|c| {
                let author = if c.author == PERSON {
                    "You".to_string()
                } else {
                    chats
                        .iter()
                        .find(|chat| chat.id == c.author)
                        .map_or_else(|| "Agent".to_string(), |chat| display_title(&chat.title))
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .py_1()
                    .child(
                        div()
                            .text_size(px(fs_xs()))
                            .text_color(ink(0.6))
                            .child(format!("{author} · {}", ago(c.at))),
                    )
                    .child(div().text_size(px(fs_sm())).child(c.text.clone()))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(Self::section("Comments"))
            .children(rows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.comment)))
                    .child(
                        patchwork_ui::button("ticket-comment")
                            .ghost()
                            .label("Comment")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.post_comment(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for TicketEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor_max_h =
            (f32::from(quilt::window_inner_size(window).height) - 160.).clamp(200., 640.);
        let ticket = self.id.as_ref().and_then(|id| {
            self.page
                .upgrade()
                .and_then(|p| p.read(cx).tickets.iter().find(|t| &t.id == id).cloned())
        });
        if let Some(t) = &ticket {
            self.status = t.status;
            self.known_title.clone_from(&t.title);
        }
        let statuses = COLUMNS
            .iter()
            .map(|(status, name)| {
                let status = *status;
                patchwork_ui::button(SharedString::from(format!("ticket-status-{name}")))
                    .ghost()
                    .selected(self.status == status)
                    .label(if status == Status::Draft {
                        "Draft"
                    } else {
                        *name
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_status(status, cx)))
            })
            .collect::<Vec<_>>();
        let extra = ticket.as_ref().map(|t| {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.chats_section(t, cx))
                .child(self.comments_section(t, cx))
        });
        div()
            .id("ticket-editor")
            .capture_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                let keys = &e.keystroke;
                if keys.key == "enter" && (keys.modifiers.control || keys.modifiers.platform) {
                    cx.stop_propagation();
                    this.save_and_close(window, cx);
                }
            }))
            .max_h(px(editor_max_h))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_3()
            .child(Input::new(&self.title).aria_label("Title"))
            .child(self.assignment_row(cx))
            .child(Textarea::new(&self.details).aria_label("Details"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .pr_2()
                            .text_size(px(fs_xs()))
                            .text_color(ink(0.6))
                            .child("Status"),
                    )
                    .children(statuses),
            )
            .children(extra)
            .children(
                self.error
                    .clone()
                    .map(|e| div().text_size(px(fs_sm())).text_color(alarm()).child(e)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_1()
                    .child(div().when(self.id.is_some(), |d| {
                        d.child(
                            patchwork_ui::button("ticket-delete")
                                .ghost()
                                .label(if self.confirm_delete {
                                    "Delete for good"
                                } else {
                                    "Delete"
                                })
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.delete(window, cx)),
                                ),
                        )
                    }))
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .when(
                                ticket.as_ref().is_some_and(|t| {
                                    self.page
                                        .upgrade()
                                        .is_some_and(|p| p.read(cx).can_start(t, cx))
                                }),
                                |row| {
                                    row.child(
                                        patchwork_ui::button("ticket-start")
                                            .ghost()
                                            .label("Start with an agent")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.start(window, cx);
                                            })),
                                    )
                                },
                            )
                            .child(
                                patchwork_ui::button("ticket-save")
                                    .primary()
                                    .label("Save")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_and_close(window, cx);
                                    })),
                            ),
                    ),
            )
    }
}

impl TicketEditor {
    fn group_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let page = self.page.upgrade()?;
        let groups = page
            .read(cx)
            .tickets
            .iter()
            .filter(|t| !t.group.is_empty())
            .map(|t| t.group.clone())
            .collect::<std::collections::BTreeSet<_>>();
        if groups.is_empty() {
            return None;
        }
        let field = self.group.clone();
        Some(
            patchwork_ui::button("existing-groups")
                .ghost()
                .label("Groups")
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for name in &groups {
                        let name = name.clone();
                        let field = field.clone();
                        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                            move |_, window, cx| {
                                field.update(cx, |input, cx| {
                                    input.set_value(name.clone(), window, cx);
                                });
                            },
                        ));
                    }
                    menu
                })
                .into_any_element(),
        )
    }
    fn assignment_row(&self, cx: &Context<Self>) -> Div {
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .child(Input::new(&self.group).aria_label("Group")),
            )
            .children(self.group_menu(cx));
        let Some(page) = self.page.upgrade() else {
            return row;
        };
        let editor = cx.weak_entity();
        let pick = self
            .pick
            .clone()
            .unwrap_or_else(|| board_default(&self.project, cx));
        row.child(crate::chat::Composer::board_picker(
            &page.read(cx).composer,
            pick,
            Some(self.pick.is_none()),
            move |pick, cx| {
                let _ = editor.update(cx, |this, cx| {
                    this.pick = pick;
                    this.save_soon(cx);
                    cx.notify();
                });
            },
            cx,
        ))
    }
}
