//! Moving through the task tree with the keyboard. The tree is one Tab stop; the arrows move a
//! cursor along its rows, fold and unfold projects and folders, and Enter opens the row.

use std::rc::Rc;

use gpui::{AnyElement, KeyDownEvent, Window, canvas, div, point, prelude::*};
use patchwork_client::AppState;

use crate::sidebar::{Row, Sidebar};

impl Sidebar {
    /// Moves the cursor, folds, or opens a row for a key pressed in the task tree.
    pub(crate) fn tree_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = &e.keystroke.modifiers;
        if self.renaming.is_some() || m.control || m.alt || m.platform || m.shift {
            return;
        }
        let key = e.keystroke.key.as_str();
        if key == "/" {
            self.open_filter(window, cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape" && (self.filter_open || !self.filter_query.is_empty()) {
            self.close_filter(window, cx);
            cx.stop_propagation();
            return;
        }
        let last = self.picking.tree.len().saturating_sub(1);
        if self.picking.tree.is_empty() {
            return;
        }
        let at = self
            .picking
            .clicked
            .as_ref()
            .and_then(|c| self.picking.tree.iter().position(|r| r == c));
        let row = at.and_then(|i| self.picking.tree.get(i).cloned());
        if let Some(ix) = moved(key, at, last) {
            self.move_cursor(ix, cx);
            cx.stop_propagation();
            return;
        }
        match key {
            "right" => match (row, at) {
                (Some(row), Some(i)) => match fold_key(&row) {
                    Some(key) if self.collapsed.contains(&key) => self.toggle_collapsed(&key, cx),
                    Some(_) => self.move_cursor((i + 1).min(last), cx),
                    None => {}
                },
                _ => self.move_cursor(0, cx),
            },
            "left" => {
                let Some(row) = row else {
                    return self.move_cursor(0, cx);
                };
                match fold_key(&row) {
                    Some(key) if !self.collapsed.contains(&key) => {
                        self.toggle_collapsed(&key, cx);
                    }
                    _ => {
                        if let Some(up) = self.parent_row(&row, cx)
                            && let Some(i) = self.picking.tree.iter().position(|r| *r == up)
                        {
                            self.move_cursor(i, cx);
                        }
                    }
                }
            }
            "enter" | "space" => match row {
                Some(Row::Chat(id)) => self.open_chat(&id, cx),
                Some(row) => {
                    if let Some(key) = fold_key(&row) {
                        self.toggle_collapsed(&key, cx);
                    }
                }
                None => return,
            },
            _ => return,
        }
        cx.stop_propagation();
    }

    fn move_cursor(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.picking.tree.get(ix).cloned() else {
            return;
        };
        self.picking.cursor = Some(row.clone());
        self.picking.clicked = Some(row);
        self.keyboard_cursor = true;
        self.reveal_cursor.set(true);
        cx.notify();
    }

    /// The project or folder row `row` is drawn under.
    fn parent_row(&self, row: &Row, cx: &gpui::App) -> Option<Row> {
        match row {
            Row::Chat(id) => {
                let chat = self.chat_by_id(id, cx)?;
                let folder = chat
                    .folder_id
                    .clone()
                    .map(Row::Folder)
                    .filter(|f| self.picking.tree.contains(f));
                folder.or_else(|| chat.project_id.clone().map(Row::Project))
            }
            Row::Folder(id) => AppState::get(cx)
                .projects
                .iter()
                .find(|f| f.id == *id)
                .map(|f| Row::Project(f.project_id.clone())),
            _ => None,
        }
    }

    /// Whether `row` holds the keyboard's cursor.
    pub(crate) fn is_cursor(&self, row: &Row) -> bool {
        self.keyboard_cursor && self.picking.clicked.as_ref() == Some(row)
    }

    /// On the cursor's row after the cursor moved: scrolls the tree just enough to show it.
    pub(crate) fn cursor_probe(&self, row: &Row) -> Option<AnyElement> {
        if !self.is_cursor(row) || !self.reveal_cursor.get() {
            return None;
        }
        let (pending, scroll) = (Rc::clone(&self.reveal_cursor), self.tree_scroll.clone());
        let probe = canvas(
            move |bounds, window, _| {
                if !pending.replace(false) {
                    return;
                }
                let view = scroll.bounds();
                let offset = scroll.offset();
                let shift = if bounds.top() < view.top() {
                    view.top() - bounds.top()
                } else if bounds.bottom() > view.bottom() {
                    view.bottom() - bounds.bottom()
                } else {
                    return;
                };
                scroll.set_offset(point(offset.x, offset.y + shift));
                window.refresh();
            },
            |_, (), _, _| {},
        );
        Some(
            div()
                .absolute()
                .inset_0()
                .child(probe.size_full())
                .into_any_element(),
        )
    }
}

/// Where an arrow, Home or End moves the cursor from row `at` among rows `0..=last`.
fn moved(key: &str, at: Option<usize>, last: usize) -> Option<usize> {
    match key {
        "down" => Some(at.map_or(0, |i| (i + 1).min(last))),
        "up" => Some(at.map_or(last, |i| i.saturating_sub(1))),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

/// The key a project or folder row folds under; none for a chat.
fn fold_key(row: &Row) -> Option<String> {
    match row {
        Row::Project(id) => Some(id.clone()),
        Row::Folder(id) => Some(format!("folder:{id}")),
        _ => None,
    }
}
