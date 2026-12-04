//! The rows a menu acts on, and the open menu itself.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::{Action, SharedString, Subscription, WeakEntity};
use gpui::component::menu::PopupMenu;
use patchwork_services::core::gateway::Platform;
use patchwork_desktop_sidebar::Row;
use patchwork_design_theme::icons::IconName;

/// A row the menu acts on.
#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    Chat(String),
    Project(String),
    Folder(String),
    Agent(String),
    /// An archived view header: the archived chats or tasks under it.
    Archived(Vec<String>),
    /// The archived view's Agents header: the archived agents under it.
    ArchivedAgents(Vec<String>),
    /// Rows picked together with Ctrl or Shift.
    Many(Vec<Target>),
    /// The chat tabs' add button, for the project (or none) whose tabs show.
    Tabs(Option<String>),
    /// The layout button over the panes of the project (or none) whose tabs show.
    Layouts,
    /// A pane's tab strip, away from its tabs.
    Pane(patchwork_desktop_chat::panes::PaneId),
}

/// The open menu: which row it is for, and the kit's menu, which the Delete key closes.
pub struct OpenMenu {
    pub(super) target: Target,
    pub(super) menu: WeakEntity<PopupMenu>,
    pub(super) _closed: Subscription,
}

#[derive(Clone)]
pub(super) enum Act {
    Rename,
    /// Put the chat in a tab beside the open chat's.
    OpenInNewTab,
    /// Take the chat out of the tabs.
    CloseTab,
    /// Show the chat in a new pane at this edge of the focused one.
    Split(patchwork_desktop_chat::panes::Zone),
    /// Close the chat's other tabs in its pane.
    CloseOthers,
    /// Close the tabs after the chat's in its pane.
    CloseRight,
    /// Split the pane at this edge.
    SplitPane(patchwork_desktop_chat::panes::Zone),
    /// Show the pane alone, or every pane again.
    Maximize,
    /// Trade places with this pane.
    SwapPane(patchwork_desktop_chat::panes::PaneId),
    /// Close the pane and its tabs.
    ClosePane,
    /// Send each message to every pane, or stop.
    Broadcast,
    /// Open the picked chats each in a pane, side by side.
    SideBySide,
    /// Lay the panes out as this.
    Preset(patchwork_desktop_chat::panes::Preset),
    /// Lay the panes out as the layout the user named this.
    Layout(String),
    /// Start a task in a new tab.
    NewTaskTab,
    /// Open this task in a new tab.
    OpenTab(String),
    Favorite(bool),
    Pin(bool),
    Background,
    Granular,
    Export,
    OpenLogs,
    WorktreeTask,
    /// New tasks in the project edit its folder (true) or get a worktree each (false).
    EditInPlace(bool),
    ChangeFolder,
    OpenFolder,
    Remove,
    /// Move an agent to the Archived view, as its row's archive button does.
    Archive,
    Restore,
    /// Show an agent's page: its instructions, files, tools and runs.
    Details,
    /// Stop continuing the chat in this conversation on a chat app.
    StopOn(Platform, String),
}

pub(super) struct Item {
    pub(super) label: SharedString,
    pub(super) icon: IconName,
    pub(super) danger: bool,
    pub(super) act: Act,
    /// A line above it, setting it apart from the items before.
    pub(super) separated: bool,
    /// The action whose keys show beside it.
    pub(super) keys: Option<Rc<dyn Action>>,
    /// The items of the menu it opens beside it, in place of acting.
    pub(super) submenu: Option<Vec<Item>>,
}

impl Item {
    pub(super) fn new(label: impl Into<SharedString>, icon: IconName, act: Act) -> Self {
        Self {
            label: label.into(),
            icon,
            danger: false,
            act,
            separated: false,
            keys: None,
            submenu: None,
        }
    }

    /// An item that opens a menu of `items` beside it.
    pub(super) fn submenu(
        label: impl Into<SharedString>,
        icon: IconName,
        items: Vec<Item>,
    ) -> Self {
        Self {
            submenu: Some(items),
            ..Self::new(label, icon, Act::Rename)
        }
    }

    #[must_use]
    pub(super) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    #[must_use]
    pub(super) fn keys(mut self, action: impl Action) -> Self {
        self.keys = Some(Rc::new(action));
        self
    }
}

/// The items of each group in turn, with a line between one group and the next.
pub(super) fn grouped(groups: impl IntoIterator<Item = Vec<Item>>) -> Vec<Item> {
    let mut items = Vec::new();
    for mut group in groups.into_iter().filter(|g| !g.is_empty()) {
        if !items.is_empty() {
            group[0].separated = true;
        }
        items.append(&mut group);
    }
    items
}

impl From<patchwork_desktop_chat::MenuTarget> for Target {
    fn from(target: patchwork_desktop_chat::MenuTarget) -> Self {
        use patchwork_desktop_chat::MenuTarget;
        match target {
            MenuTarget::Pane(pane) => Self::Pane(pane),
            MenuTarget::Tabs(project) => Self::Tabs(project),
            MenuTarget::Layouts => Self::Layouts,
            MenuTarget::Chat(id) => Self::Chat(id),
        }
    }
}

impl From<Row> for Target {
    fn from(row: Row) -> Self {
        match row {
            Row::Chat(id) => Self::Chat(id),
            Row::Project(id) => Self::Project(id),
            Row::Folder(id) => Self::Folder(id),
            Row::Agent(id) => Self::Agent(id),
            Row::Archived(ids) => Self::Archived(ids),
            Row::ArchivedAgents(ids) => Self::ArchivedAgents(ids),
            Row::Many(rows) => Self::Many(rows.into_iter().map(Self::from).collect()),
        }
    }
}

impl Target {
    /// The sidebar's row this is, or None for a tab strip's or a pane's.
    pub(super) fn row(&self) -> Option<Row> {
        Some(match self {
            Self::Chat(id) => Row::Chat(id.clone()),
            Self::Project(id) => Row::Project(id.clone()),
            Self::Folder(id) => Row::Folder(id.clone()),
            Self::Agent(id) => Row::Agent(id.clone()),
            Self::Archived(ids) => Row::Archived(ids.clone()),
            Self::ArchivedAgents(ids) => Row::ArchivedAgents(ids.clone()),
            Self::Many(targets) => Row::Many(targets.iter().filter_map(Self::row).collect()),
            Self::Tabs(_) | Self::Layouts | Self::Pane(_) => return None,
        })
    }
}
