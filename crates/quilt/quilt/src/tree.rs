//! A virtual tree. Visible indices map to stable positions in a pre-order traversal.
use gpui::{
    AnyElement, App, Entity, KeyDownEvent, Role, ScrollStrategy, SharedString,
    UniformListScrollHandle, div, prelude::*, uniform_list,
};

use crate::{ScrollWheel, ScrollableElement as _};

#[derive(Debug)]
pub struct TreeItem {
    pub id: SharedString,
    pub label: SharedString,
    pub children: Vec<Self>,
    pub expanded: bool,
}

#[derive(Debug)]
pub struct Entry {
    item: TreeItem,
    depth: usize,
    folder: bool,
}
impl Entry {
    #[must_use]
    pub fn item(&self) -> &TreeItem {
        &self.item
    }
    #[must_use]
    pub fn is_expanded(&self) -> bool {
        self.item.expanded
    }
    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.folder
    }
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth
    }
}

#[derive(Debug)]
pub struct TreeState {
    entries: Vec<Entry>,
    visible: Vec<usize>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl TreeState {
    #[must_use]
    pub fn new(items: Vec<TreeItem>) -> Self {
        let mut entries = Vec::new();
        let mut stack: Vec<_> = items.into_iter().rev().map(|item| (item, 0)).collect();
        while let Some((mut item, depth)) = stack.pop() {
            let folder = !item.children.is_empty();
            stack.extend(
                std::mem::take(&mut item.children)
                    .into_iter()
                    .rev()
                    .map(|child| (child, depth + 1)),
            );
            entries.push(Entry {
                item,
                depth,
                folder,
            });
        }
        let mut state = Self {
            entries,
            visible: Vec::new(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
        };
        state.refresh();
        state
    }

    fn refresh(&mut self) {
        let mut limit = usize::MAX;
        self.visible.clear();
        for (i, entry) in self.entries.iter().enumerate() {
            if entry.depth > limit {
                continue;
            }
            self.visible.push(i);
            limit = if entry.item.expanded {
                usize::MAX
            } else {
                entry.depth
            };
        }
    }

    #[must_use]
    pub fn entry(&self, index: usize) -> Option<&Entry> {
        self.entries.get(*self.visible.get(index)?)
    }
    #[must_use]
    pub fn selected_entry(&self) -> Option<&Entry> {
        self.entry(self.selected?)
    }

    pub fn set_selected_index(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.selected = index;
        if let Some(i) = index {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(&i) = self.visible.get(index) {
            let entry = &mut self.entries[i];
            if entry.folder {
                entry.item.expanded = !entry.item.expanded;
                self.refresh();
            }
            self.set_selected_index(Some(index), cx);
        }
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.visible.is_empty() {
            return;
        }
        let i = self.selected.unwrap_or_default();
        let entry = &self.entries[self.visible[i]];
        let last = self.visible.len() - 1;
        let next = match key {
            "down" => self.selected.map_or(0, |i| (i + 1).min(last)),
            "up" => i.saturating_sub(1),
            "home" => 0,
            "end" => last,
            "left" if !entry.folder || !entry.item.expanded => (0..i)
                .rev()
                .find(|&j| self.entries[self.visible[j]].depth < entry.depth)
                .unwrap_or(i),
            "right" if !entry.folder => i,
            "right" if entry.item.expanded => (i + 1).min(last),
            "enter" | "space" | "left" | "right" => {
                self.activate(i, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        self.set_selected_index(Some(next), cx);
        cx.stop_propagation();
    }
}

pub fn tree(
    state: &Entity<TreeState>,
    cx: &App,
    render: impl Fn(usize, &Entry, bool) -> AnyElement + 'static,
) -> gpui::Stateful<gpui::Div> {
    let id = state.entity_id();
    let model = state.read(cx);
    let keys = state.clone();
    let rows = state.clone();
    let scroll = model.scroll.clone();
    let list = uniform_list(
        ("branches", id),
        model.visible.len(),
        move |range, _, cx| {
            let model = rows.read(cx);
            range
                .filter_map(|i| {
                    let entry = model.entry(i)?;
                    let state = rows.clone();
                    let selected = model.selected == Some(i);
                    Some(
                        div()
                            .id(i)
                            .role(Role::TreeItem)
                            .aria_selected(selected)
                            .when(entry.folder, |el| el.aria_expanded(entry.item.expanded))
                            .cursor_pointer()
                            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.activate(i, cx)))
                            .child(render(i, entry, selected)),
                    )
                })
                .collect::<Vec<_>>()
        },
    )
    .track_scroll(&scroll)
    .size_full();
    div()
        .id(("tree-list", id))
        .relative()
        .tab_index(0)
        .w_full()
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            keys.update(cx, |s, cx| s.key(event.keystroke.key.as_str(), cx));
        })
        .child(ScrollWheel::new(("tree-wheel", id), &scroll, list))
        .vertical_scrollbar(&scroll)
}
