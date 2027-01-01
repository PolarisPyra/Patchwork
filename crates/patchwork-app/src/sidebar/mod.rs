//! Patchwork's sidebar: the search button, its views (the task tree, Source Control's changes, and
//! what was archived), the usage button, and the edge that resizes it.
//!
//! The sidebar reads the chats and projects from [`AppState`], and what the window shows
//! through a [`SidebarHost`]. What needs the window, such as opening a chat, it asks for with a
//! [`SidebarEvent`]; a row's right-click menu gets the window's items from
//! [`SidebarHost::row_menu`].

mod account;
mod archived_list;
mod chat_row;
pub(crate) use chat_row::RowStatus;
mod chats_section;
mod collapsed;
mod frame;
mod host;
mod keys;
mod motion;
mod provider_folders;
mod rename_field;
mod reorder;
mod row_menu;
mod rows;
mod split;
mod task_list;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Empty, Entity, FocusHandle, Focusable as _, ScrollHandle, Subscription, Task, Window,
    prelude::*,
};
use patchwork_client::local::core::Core;
use patchwork_domain::chats::Chat;
use patchwork_domain::projects::ProjectSort;
use patchwork_client::AppState;
use patchwork_ui::editor::{InputEvent, TextArea};

pub use account::AccountSwitcher;
pub use host::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH, SidebarEvent, SidebarHost, View};
pub use rows::Row;
pub use split::sidebar_split;

use provider_folders::SortUndo;
use rename_field::Renaming;
use rows::Picking;

/// How often the rows' ages, which count minutes, are drawn again.
const AGES_AGAIN: Duration = Duration::from_secs(60);

/// The sidebar: the views the activity bar switches between, and what they keep between frames.
pub struct Sidebar {
    core: Arc<Core>,
    host: Rc<dyn SidebarHost>,
    /// The projects and folders folded away, saved between launches. A folder is `folder:{id}`.
    collapsed: HashSet<String>,
    /// The Archived view's groups folded away, for this launch.
    archived_collapsed: HashSet<String>,
    picking: Picking,
    renaming: Option<Renaming>,
    /// Where each sorted project's tasks were before it was sorted by provider.
    sort_undo: HashMap<String, SortUndo>,
    /// The chat row under the pointer, which trades its time for its archive button.
    hovered_row: Option<String>,
    /// The chat row whose actions menu is open, which keeps its button drawn after the pointer
    /// leaves the row.
    menu_row: Option<String>,
    /// Whether the task tree shows only chats that need attention.
    attention_only: bool,
    /// Whether the inline project filter input is shown under the Projects heading.
    filter_open: bool,
    /// Text field for the inline project filter.
    filter_field: Option<Entity<TextArea>>,
    /// Live query typed in the inline project filter.
    filter_query: String,
    /// Cached filtered and sorted task-tree projection, rebuilt only when inputs change.
    tasks_cache: Option<Arc<task_list::TasksProjection>>,
    /// Smooth expand/collapse, reorder glide, and exit transitions for the tree.
    motion: motion::SidebarMotion,
    /// Target task and whether the dragged task lands below it.
    task_drop: Option<(String, bool)>,
    project_drop: Option<(String, bool)>,
    /// The task tree's one Tab stop.
    tree_focus: FocusHandle,
    tree_scroll: ScrollHandle,
    /// The arrow keys last moved the cursor, so its row shows it.
    keyboard_cursor: bool,
    /// The cursor moved, so its row is scrolled into view once drawn.
    reveal_cursor: Rc<Cell<bool>>,
    _state: Subscription,
    /// Draws the rows again as their ages pass, since nothing else may.
    _ages: Task<()>,
}

impl fmt::Debug for Sidebar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sidebar")
            .field("collapsed", &self.collapsed)
            .field("archived_collapsed", &self.archived_collapsed)
            .field("picking", &self.picking)
            .field("hovered_row", &self.hovered_row)
            .field("attention_only", &self.attention_only)
            .field("task_drop", &self.task_drop)
            .finish_non_exhaustive()
    }
}

impl Sidebar {
    /// A sidebar that reads what the window shows through `host`, and redraws when the app's
    /// state changes.
    pub fn new(host: Rc<dyn SidebarHost>, cx: &mut Context<Self>) -> Self {
        let core = Arc::clone(AppState::get(cx).core());
        let collapsed = core.collapsed_sections().into_iter().collect();
        Self {
            core,
            host,
            collapsed,
            archived_collapsed: HashSet::new(),
            picking: Picking::default(),
            renaming: None,
            sort_undo: HashMap::new(),
            hovered_row: None,
            menu_row: None,
            attention_only: false,
            filter_open: false,
            filter_field: None,
            filter_query: String::new(),
            tasks_cache: None,
            motion: motion::SidebarMotion::default(),
            task_drop: None,
            project_drop: None,
            tree_focus: cx.focus_handle().tab_stop(true),
            tree_scroll: ScrollHandle::new(),
            keyboard_cursor: false,
            reveal_cursor: Rc::new(Cell::new(false)),
            _state: AppState::observe(cx, |_, cx| cx.notify()),
            _ages: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(AGES_AGAIN).await;
                    if this
                        .update(cx, |this, cx| {
                            if this
                                .host
                                .view(cx)
                                .is_some_and(|v| matches!(v, View::Tasks | View::Archived))
                                && cx.active_window().is_some()
                            {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }),
        }
    }

    /// Makes a change to what is stored off the UI thread, which a write to the database would
    /// hold up, then has the window read it. `what` names the change in the log if it fails.
    fn change(
        &mut self,
        what: &'static str,
        change: impl FnOnce(&Arc<Core>) -> Result<(), patchwork_client::local::core::Error>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || change(&core),
            move |this, done, cx| {
                if let Err(e) = done {
                    log::warn!(what, error:% = e; "could not {{what}}: {{error}}");
                    // Said where the app says its other errors, or the change looks taken.
                    AppState::set_error(cx, Some(format!("Couldn't {what}. {e}")));
                }
                // A project's name is in the settings.
                AppState::update(cx, AppState::reload_settings);
                this.reload(cx);
            },
        );
    }

    /// Has the window read the chats and the settings again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.emit(SidebarEvent::Changed);
        cx.notify();
    }

    /// Chat `id` as the app state holds it.
    fn chat_by_id(&self, id: &str, cx: &gpui::App) -> Option<Arc<Chat>> {
        AppState::get(cx).chats.iter().find(|c| c.id == id).cloned()
    }

    fn open_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        cx.emit(SidebarEvent::OpenChat(id.to_owned()));
    }

    fn new_chat_in(
        &mut self,
        project: Option<String>,
        folder: Option<String>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SidebarEvent::NewChat { project, folder });
    }

    /// Opens the project and folder chat `id` is in, so its row shows in the task tree.
    pub fn expand_to(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat_by_id(id, cx) else {
            return;
        };
        let mut opened = false;
        if chat.project_id.is_none() && !chat.favorite {
            opened |= self.collapsed.remove(chats_section::CHATS_SECTION);
        }
        if let Some(project) = &chat.project_id {
            opened |= self.collapsed.remove(task_list::PROJECTS_SECTION);
            opened |= self.collapsed.remove(project);
        }
        if let Some(folder) = &chat.folder_id {
            opened |= self.collapsed.remove(&format!("folder:{folder}"));
        }
        if opened {
            self.save_collapsed(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_project_sort(&mut self, sort: ProjectSort, cx: &mut Context<Self>) {
        if AppState::get(cx).settings.project_sort == sort {
            return;
        }
        self.change(
            "sort the projects",
            move |core| core.update_settings(|s| s.project_sort = sort),
            cx,
        );
    }

    pub(crate) fn toggle_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter_open {
            self.close_filter(window, cx);
        } else {
            self.open_filter(window, cx);
        }
    }

    pub(crate) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.filter_field.get_or_insert_with(|| {
            let field = cx.new(|cx| TextArea::input(cx).placeholder("Filter projects…"));
            cx.subscribe_in(&field, window, |this, field, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) {
                    this.filter_query = field.read(cx).value().to_string();
                    cx.notify();
                }
            })
            .detach();
            field
        });
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        if !self.filter_open {
            self.filter_open = true;
            self.motion
                .toggle_disclosure("filter-bar", true, cx.reduce_motion());
        }
        if self.collapsed.remove(task_list::PROJECTS_SECTION) {
            self.motion
                .toggle_disclosure(task_list::PROJECTS_SECTION, true, cx.reduce_motion());
            self.save_collapsed(cx);
        }
        cx.notify();
    }

    pub(crate) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_query.clear();
        if let Some(field) = &self.filter_field {
            field.update(cx, |f, cx| f.set_value(String::new(), window, cx));
        }
        cx.notify();
    }

    pub(crate) fn close_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.filter_open && self.filter_query.is_empty() {
            return;
        }
        self.filter_open = false;
        self.filter_query.clear();
        if let Some(field) = &self.filter_field {
            let focused = field.read(cx).focus_handle(cx).is_focused(window);
            field.update(cx, |f, cx| f.set_value(String::new(), window, cx));
            if focused {
                window.focus(&self.tree_focus, cx);
            }
        }
        self.motion
            .toggle_disclosure("filter-bar", false, cx.reduce_motion());
        cx.notify();
    }

    /// A project was added: it starts closed like the rest of the list. Call it before the
    /// settings are read again, so a project already listed keeps its state.
    pub fn project_added(&mut self, id: &str, cx: &mut Context<Self>) {
        let listed = AppState::get(cx)
            .settings
            .projects
            .iter()
            .any(|p| p.id == id);
        if !listed {
            self.collapsed.remove(task_list::PROJECTS_SECTION);
            self.collapsed.insert(id.to_owned());
            self.save_collapsed(cx);
        }
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.keyboard_cursor && !self.tree_focus.contains_focused(window, cx) {
            self.keyboard_cursor = false;
        }
        match self.host.view(cx) {
            Some(view) => frame::render(self, view, window, cx).into_any_element(),
            None => Empty.into_any_element(),
        }
    }
}
