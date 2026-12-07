//! Opening a place in the window: a chat, a chat looked in on or the orchestrator.

// Rust guideline compliant 2026-10-09

use std::cmp::Reverse;

use patchwork_desktop_chat::prelude::*;
use gpui::prelude::*;
use patchwork_client::AppState;
use patchwork_model::chats::{ApprovalStatus, Standing};

use crate::nav::{Page, Place};
use crate::window::Workspace;

impl Workspace {
    /// Opens chat `id`, recording what the window showed for the back button.
    pub fn open_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        self.go_to(&Place::Chat(id.to_string()), cx);
    }

    pub(crate) fn open_next_attention(&mut self, cx: &mut Context<Self>) {
        let mut candidates: Vec<(u8, Reverse<u64>, String)> = AppState::get(cx)
            .chats
            .iter()
            .filter(|c| c.archived_at.is_none() && c.parent.is_none())
            .filter_map(|c| {
                let waiting = c.messages.last().is_some_and(|m| {
                    m.approvals
                        .iter()
                        .any(|a| a.status == ApprovalStatus::Pending)
                });
                let rank = if waiting {
                    0
                } else if c.unread && c.standing() == Standing::Failed {
                    1
                } else if c.unread {
                    2
                } else {
                    return None;
                };
                let at = c.messages.last().map_or(c.created_at, |m| m.created_at);
                Some((rank, Reverse(at), c.id.clone()))
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        candidates.sort_by_key(|(rank, at, _)| (*rank, *at));
        let current = (self.page == Page::Chats)
            .then(|| self.chat.as_ref().map(|c| c.id.as_str()))
            .flatten();
        let next = current
            .and_then(|id| candidates.iter().position(|(_, _, cid)| cid == id))
            .map_or(0, |ix| (ix + 1) % candidates.len());
        let id = candidates[next].2.clone();
        if current != Some(id.as_str()) {
            self.open_chat(&id, cx);
        }
    }

    /// Opens chat `id` read-only with the sidebar closed, as a subagent shows, for looking in on
    /// it from the orchestrator page.
    pub fn peek_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        self.go_to(&Place::Peek(id.to_string()), cx);
    }

    /// Shows `to`, and records what the window showed before for the back button.
    pub(crate) fn go_to(&mut self, to: &Place, cx: &mut Context<Self>) {
        let from = self.place();
        if self.show(to, cx) {
            self.went_from(from);
        }
    }

    /// Shows `place`, and whether it could be shown.
    pub(crate) fn show(&mut self, place: &Place, cx: &mut Context<Self>) -> bool {
        match place {
            Place::Orchestrator => {
                self.page = Page::Orchestrator;
                cx.notify();
                true
            }
            Place::Chat(id) => {
                // The open chat's tab, or else the one left to start a new chat, shows it.
                // A chat with a tab in another pane shows there, as that pane left it.
                let kept = self.enter_pane_of(id, cx);
                let left = self.left_tab.take();
                let beside = self.chat.as_ref().map(|c| c.id.clone()).or(left);
                let new = std::mem::take(&mut self.new_tab)
                    || AppState::get(cx).settings.tasks_in_new_tab;
                let shown = self.show_chat(id, cx);
                if shown {
                    self.keep_tab(beside.as_deref(), new);
                    if let Some(kept) = kept {
                        self.restore_view(kept);
                    }
                }
                shown
            }
            Place::Peek(id) => {
                let shown = self.show_chat(id, cx);
                self.peeking |= shown;
                shown
            }
        }
    }
}
