//! Panes: the chat area cut into side-by-side and stacked panes, each with tabs of its own.
//!
//! `tree.rs` is the layout's shape, `docking.rs` what a dragged tab does, `commands.rs` what the
//! pane keys do, `draw.rs` the panes drawn, `presets.rs` the ready-made layouts, `named.rs` those
//! the user named, and `saved.rs` the layouts kept across launches.

pub mod commands;
pub mod docking;
pub mod draw;
pub mod named;
pub mod presets;
pub mod saved;
pub mod tree;

use crate::chat::window::ChatUi;
use crate::window::Workspace;
use patchwork_client::AppState;
use std::collections::HashSet;

use gpui::{App, Context};
use patchwork_client::local::core::chats::Chat;

use crate::chat::transcript::view_state::TranscriptView;

pub use commands::Dir;
pub use docking::{TabDrag, Zone};
pub use draw::panes;
pub use presets::Preset;
pub use tree::{Axis, Node};

/// A pane's number, unique in the window.
pub type PaneId = u64;

/// One pane: its tabs and the chat it shows.
pub struct Pane {
    pub id: PaneId,
    /// Chat ids, in order; a chat has a tab in one pane at most.
    pub tabs: Vec<String>,
    pub pinned: HashSet<String>,
    /// The chat the pane shows. The focused pane's is the open chat, once there is one.
    pub shown: Option<String>,
    /// The chat and its transcript while the pane is out of focus. The focused pane has none: the
    /// workspace holds its state.
    pub view: Option<PaneChat>,
}

pub struct Layout {
    pub root: Node,
    pub panes: Vec<Pane>,
    pub focused: PaneId,
    /// The pane shown alone, filling the chat area, until it is shown with the rest again.
    pub maximized: Option<PaneId>,
}

impl Layout {
    /// A layout of one empty pane.
    fn new(id: PaneId) -> Self {
        Self {
            root: Node::Pane(id),
            panes: vec![Pane {
                id,
                tabs: Vec::new(),
                pinned: HashSet::new(),
                shown: None,
                view: None,
            }],
            focused: id,
            maximized: None,
        }
    }

    #[must_use]
    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    /// The focused pane, which a layout always has.
    pub fn focused_pane(&mut self) -> &mut Pane {
        let id = self.focused;
        let at = self.panes.iter().position(|p| p.id == id).unwrap_or(0);
        &mut self.panes[at]
    }

    /// The pane with a tab for chat `id`.
    #[must_use]
    pub fn pane_of(&self, id: &str) -> Option<PaneId> {
        self.panes
            .iter()
            .find(|p| p.tabs.iter().any(|t| t == id))
            .map(|p| p.id)
    }

    /// Takes pane `id` out of the layout, and the split it leaves with one pane with it.
    pub fn remove(&mut self, id: PaneId) {
        if self.panes.len() < 2 {
            return;
        }
        self.panes.retain(|p| p.id != id);
        self.root.remove(id);
        if self.focused == id {
            self.focused = self.root.first();
        }
        if self.maximized == Some(id) {
            self.maximized = None;
        }
    }
}

/// A chat drawn out of focus, and its transcript's state: what the workspace holds for the open
/// chat, swapped in while the pane draws.
pub struct PaneChat {
    chat: Option<Chat>,
    /// The worktree the chat works in, where its replies' files are read; `None` for its
    /// project's own folder.
    folder: Option<String>,
    transcript: TranscriptView,
}

impl PaneChat {
    /// `chat` with its transcript at the end, not yet laid out.
    fn new(chat: Option<Chat>, cx: &mut App) -> Self {
        // A new transcript follows its end from the start.
        let transcript = TranscriptView::new(cx);
        Self {
            chat,
            folder: None,
            transcript,
        }
    }

    /// The id of the chat it holds.
    #[must_use]
    pub fn chat_id(&self) -> Option<&str> {
        self.chat.as_ref().map(|c| c.id.as_str())
    }

    pub(crate) fn chat_mut(&mut self) -> Option<&mut Chat> {
        self.chat.as_mut()
    }
}

impl Workspace {
    pub(crate) fn layout_mut(&mut self) -> &mut Layout {
        let ChatUi {
            layouts, pane_seq, ..
        } = &mut self.ui;
        match layouts.entry(None) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                *pane_seq += 1;
                entry.insert(Layout::new(*pane_seq))
            }
        }
    }

    /// A pane number not used before.
    pub(crate) fn next_pane(&mut self) -> PaneId {
        self.pane_seq += 1;
        self.pane_seq
    }

    /// Whether chat `id` has a tab in any pane.
    pub(crate) fn has_tab(&self, id: &str) -> bool {
        self.layouts
            .values()
            .any(|l| l.panes.iter().any(|p| p.tabs.iter().any(|t| t == id)))
    }

    /// Swaps the open chat and its transcript's state with `slot`'s.
    pub(crate) fn swap_view(&mut self, slot: &mut PaneChat) {
        std::mem::swap(&mut self.chat, &mut slot.chat);
        std::mem::swap(&mut self.transcript, &mut slot.transcript);
    }

    /// Takes the open chat and its transcript's state out of the workspace, leaving none open.
    pub(crate) fn take_open(&mut self, cx: &mut App) -> Option<PaneChat> {
        self.chat.as_ref()?;
        let mut slot = PaneChat::new(None, cx);
        slot.folder = self.chat_folder();
        self.swap_view(&mut slot);
        Some(slot)
    }

    /// Puts `slot`'s transcript state back under the open chat when it is the same chat, so a pane
    /// given the focus keeps where it was scrolled and what was open.
    pub(crate) fn restore_view(&mut self, mut slot: PaneChat) {
        let same = self.chat.as_ref().map(|c| c.id.as_str()) == slot.chat_id();
        if !same {
            return;
        }
        // The chat just read is newer than the one the pane held.
        slot.chat = self.chat.take();
        self.swap_view(&mut slot);
    }

    pub(crate) fn enter_pane_of(&mut self, id: &str, cx: &mut App) -> Option<PaneChat> {
        let pane = self.layout_mut().pane_of(id)?;
        let focused = self.layout_mut().focused;
        if pane == focused {
            return None;
        }
        let kept = self.take_open(cx);
        let layout = self.layout_mut();
        layout.focused_pane().view = kept;
        layout.focused = pane;
        layout.pane_mut(pane).and_then(|p| p.view.take())
    }

    /// Gives pane `id` of the shown layout the focus, opening its chat.
    pub(crate) fn focus_pane(&mut self, id: PaneId, cx: &mut Context<Self>) {
        let layout = self.layout_mut();
        if layout.focused == id {
            return;
        }
        let Some(pane) = layout.pane(id) else {
            return;
        };
        if let Some(shown) = pane.shown.clone() {
            self.open_chat(&shown, cx);
        } else {
            let kept = self.take_open(cx);
            let layout = self.layout_mut();
            layout.focused_pane().view = kept;
            layout.focused = id;
            self.close_chat(cx);
            cx.notify();
        }
    }

    /// Reads each pane's chat out of focus from the store again, as the open chat is on a reload.
    /// Returns whether one changed.
    pub(crate) fn reload_pane_chats(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let mut to_load = Vec::new();
        let core = std::sync::Arc::clone(&self.core);
        for layout in self.layouts.values_mut() {
            for pane in &mut layout.panes {
                let Some(id) = pane
                    .view
                    .as_ref()
                    .and_then(PaneChat::chat_id)
                    .map(str::to_owned)
                else {
                    continue;
                };
                match core.chat_as_held(&id) {
                    Some((chat, true)) => {
                        if let Some(view) = pane.view.as_mut() {
                            changed |= crate::chat::session::put(&mut view.chat, chat);
                        }
                    }
                    Some((_chat, false)) => to_load.push(id),
                    None => {
                        pane.view = None;
                        changed = true;
                    }
                }
            }
        }
        for id in to_load {
            self.read_outputs(&id, cx);
        }
        changed
    }

    /// The chat `id` held by a pane out of focus, for an agent's event to stream into.
    pub(crate) fn pane_chat_mut(&mut self, id: &str) -> Option<&mut Chat> {
        self.layouts
            .values_mut()
            .flat_map(|l| l.panes.iter_mut())
            .filter_map(|p| p.view.as_mut())
            .filter_map(|v| v.chat.as_mut())
            .find(|c| c.id == id)
    }

    /// The chat `id` held by a pane out of focus, and its transcript's state.
    pub(crate) fn pane_chat(&self, id: &str) -> Option<(&Chat, &TranscriptView)> {
        self.layouts
            .values()
            .flat_map(|l| &l.panes)
            .filter_map(|p| p.view.as_ref())
            .find_map(|v| Some((v.chat.as_ref().filter(|c| c.id == id)?, &v.transcript)))
    }

    /// Gives each pane of the shown layout out of focus its chat to draw, read from the store
    /// when it has none or holds one whose tab it no longer has, or that left the task list.
    pub(crate) fn load_pane_views(&mut self, cx: &mut Context<Self>) {
        let core = std::sync::Arc::clone(&self.core);
        // Only a chat still in the task list is read, so a deleted one is not asked for each frame.
        let listed = |id: &str, cx: &App| {
            AppState::get(cx)
                .chats
                .iter()
                .any(|c| c.id == id && c.archived_at.is_none())
        };
        let mut to_load = Vec::new();
        let layout = self.layout_mut();
        let focused = layout.focused;
        for pane in layout.panes.iter_mut().filter(|p| p.id != focused) {
            if pane
                .shown
                .as_ref()
                .is_none_or(|s| !pane.tabs.contains(s) || !listed(s, cx))
            {
                pane.shown = pane.tabs.iter().find(|t| listed(t, cx)).cloned();
            }
            let Some(shown) = pane.shown.clone() else {
                pane.view = None;
                continue;
            };
            if pane.view.as_ref().and_then(PaneChat::chat_id) == Some(shown.as_str()) {
                continue;
            }
            pane.view = if let Some((chat, whole)) = core.chat_as_held(&shown) {
                if !whole {
                    to_load.push(shown.clone());
                }
                let mut view = PaneChat::new(Some(chat), cx);
                view.folder = core.chat_worktree(&shown).map(|w| w.root);
                Some(view)
            } else {
                log::warn!(chat:% = shown; "could not read chat {{chat}}: no such chat");
                None
            };
        }
        for id in to_load {
            self.read_outputs(&id, cx);
        }
    }

    /// The keyboard handle of the line after part `at` of the split at `path`, made the first
    /// time it is asked for.
    pub(crate) fn line_focus(
        &mut self,
        path: &[usize],
        at: usize,
        cx: &mut App,
    ) -> gpui::FocusHandle {
        let key = (path.to_vec(), at);
        self.line_focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Runs `f` with the chat of pane `id`, out of focus, standing in for the open chat.
    pub(crate) fn in_pane<R>(&mut self, id: PaneId, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let mut slot = self.take_pane_view(id)?;
        self.swap_view(&mut slot);
        let out = f(self);
        self.swap_view(&mut slot);
        self.put_pane_view(id, slot);
        Some(out)
    }

    /// The messages of the chats every pane shows, the one drawn now included.
    pub(crate) fn shown_message_ids(&self) -> HashSet<&str> {
        let panes = self.layouts.values().flat_map(|l| &l.panes);
        let chats = panes.filter_map(|p| p.view.as_ref()?.chat.as_ref());
        chats
            .chain(self.chat.as_ref())
            .flat_map(|c| c.messages.iter().map(|m| m.id.as_str()))
            .collect()
    }

    /// The worktree pane `id`'s chat works in, as [`PaneChat::folder`].
    pub(crate) fn pane_folder(&self, id: PaneId) -> Option<String> {
        self.layouts
            .values()
            .find_map(|l| l.pane(id))
            .and_then(|p| p.view.as_ref())
            .and_then(|v| v.folder.clone())
    }

    pub(crate) fn take_pane_view(&mut self, id: PaneId) -> Option<PaneChat> {
        self.layouts
            .values_mut()
            .find_map(|l| l.pane_mut(id))
            .and_then(|p| p.view.take())
    }

    pub(crate) fn put_pane_view(&mut self, id: PaneId, slot: PaneChat) {
        if let Some(pane) = self.layouts.values_mut().find_map(|l| l.pane_mut(id)) {
            pane.view = Some(slot);
        }
    }
}
