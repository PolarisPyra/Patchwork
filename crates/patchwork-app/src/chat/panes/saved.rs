use crate::window::Workspace;
use gpui::Context;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

use super::tree::Split;
use super::{Axis, Layout, Node, Pane, PaneId};

/// Where the layouts are kept in the app state.
const LAYOUTS_KEY: &str = "workspace_pane_layouts";
const LEGACY_KEY: &str = "chat_pane_layouts";

/// In-memory snapshot of one persisted project layout entry, used to detect unchanged frames
/// without sorting or building JSON.
#[derive(Debug, Clone)]
pub(crate) struct SavedProjectLayout {
    project: Option<String>,
    root: SavedNode,
    panes: Vec<SavedPane>,
    focused: PaneId,
}

#[derive(Debug, Clone)]
enum SavedNode {
    Pane(PaneId),
    Split {
        axis: Axis,
        parts: Vec<SavedNode>,
        sizes: Vec<f32>,
    },
}

#[derive(Debug, Clone)]
struct SavedPane {
    id: PaneId,
    tabs: Vec<String>,
    pinned: Vec<String>,
    shown: Option<String>,
}

impl Workspace {
    /// Reads the layouts kept at the last launch, before any chat opens.
    pub(crate) fn restore_layouts(&mut self) {
        self.restore_named_layouts();
        let current = self.core.state(LAYOUTS_KEY);
        let Some(saved) = current.clone().or_else(|| self.core.state(LEGACY_KEY)) else {
            return;
        };
        let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&saved) else {
            log::warn!("could not read the kept pane layouts");
            return;
        };
        let active = self.core.settings().window.active_project_id;
        let mut layouts: Vec<_> = entries
            .iter()
            .filter_map(|entry| {
                let layout = layout_from(entry)?;
                let mut ids = Vec::new();
                layout.root.pane_ids(&mut ids);
                self.pane_seq = ids.into_iter().fold(self.pane_seq, PaneId::max);
                Some((entry["project"].as_str().map(str::to_owned), layout))
            })
            .collect();
        if layouts.is_empty() {
            return;
        }
        let first = layouts.iter().position(|(p, _)| *p == active).unwrap_or(0);
        let (_, mut layout) = layouts.remove(first);
        let mut seen: HashSet<String> = layout
            .panes
            .iter()
            .flat_map(|p| p.tabs.iter().cloned())
            .collect();
        let tabs = layouts
            .into_iter()
            .flat_map(|(_, l)| l.panes)
            .flat_map(|p| p.tabs);
        for tab in tabs {
            if seen.insert(tab.clone()) {
                layout.focused_pane().tabs.push(tab);
            }
        }
        self.layouts.insert(None, layout);
        self.saved_layouts = current.unwrap_or_default();
        self.saved_layouts_state = None;
    }

    /// Keeps the layouts when they changed since they were last kept, unless a line between
    /// panes is still being dragged.
    pub(crate) fn keep_layouts(&mut self, dragging: bool, cx: &mut Context<Self>) {
        if dragging {
            return;
        }
        if self
            .saved_layouts_state
            .as_deref()
            .is_some_and(|saved| layouts_match_saved(&self.layouts, saved))
        {
            return;
        }
        let mut entries: Vec<_> = self.layouts.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        let snapshot: Vec<SavedProjectLayout> = entries
            .iter()
            .map(|(project, layout)| snapshot_layout(project.as_deref(), layout))
            .collect();
        let saved: Vec<Value> = entries
            .into_iter()
            .map(|(project, layout)| layout_to(project.as_deref(), layout))
            .collect();
        let saved = Value::Array(saved).to_string();
        self.saved_layouts_state = Some(snapshot);
        if saved == self.saved_layouts {
            return;
        }
        self.saved_layouts.clone_from(&saved);
        self.queue_state(LAYOUTS_KEY, saved, cx);
    }
}

fn snapshot_layout(project: Option<&str>, layout: &Layout) -> SavedProjectLayout {
    SavedProjectLayout {
        project: project.map(str::to_owned),
        root: snapshot_node(&layout.root),
        panes: layout
            .panes
            .iter()
            .map(|p| SavedPane {
                id: p.id,
                tabs: p.tabs.clone(),
                pinned: p.pinned.iter().cloned().collect(),
                shown: p.shown.clone(),
            })
            .collect(),
        focused: layout.focused,
    }
}

fn snapshot_node(node: &Node) -> SavedNode {
    match node {
        Node::Pane(id) => SavedNode::Pane(*id),
        Node::Split(s) => SavedNode::Split {
            axis: s.axis,
            parts: s.parts.iter().map(snapshot_node).collect(),
            sizes: s.sizes.clone(),
        },
    }
}

fn layouts_match_saved(
    layouts: &HashMap<Option<String>, Layout>,
    saved: &[SavedProjectLayout],
) -> bool {
    layouts.len() == saved.len()
        && saved.iter().all(|entry| {
            layouts
                .get(&entry.project)
                .is_some_and(|layout| layout_matches_saved(layout, entry))
        })
}

fn layout_matches_saved(layout: &Layout, saved: &SavedProjectLayout) -> bool {
    layout.focused == saved.focused
        && node_matches_saved(&layout.root, &saved.root)
        && layout.panes.len() == saved.panes.len()
        && layout.panes.iter().zip(&saved.panes).all(|(pane, sp)| {
            pane.id == sp.id
                && pane.shown == sp.shown
                && pane.tabs == sp.tabs
                && pane.pinned.len() == sp.pinned.len()
                && sp.pinned.iter().all(|t| pane.pinned.contains(t))
        })
}

fn node_matches_saved(node: &Node, saved: &SavedNode) -> bool {
    match (node, saved) {
        (Node::Pane(a), SavedNode::Pane(b)) => a == b,
        (Node::Split(a), SavedNode::Split { axis, parts, sizes }) => {
            a.axis == *axis
                && a.parts.len() == parts.len()
                && a.sizes.len() == sizes.len()
                && a.sizes
                    .iter()
                    .zip(sizes)
                    .all(|(x, y)| x.to_bits() == y.to_bits())
                && a.parts
                    .iter()
                    .zip(parts)
                    .all(|(x, y)| node_matches_saved(x, y))
        }
        _ => false,
    }
}

/// `layout` of `project`, as kept.
fn layout_to(project: Option<&str>, layout: &Layout) -> Value {
    let panes: Vec<Value> = layout
        .panes
        .iter()
        .map(|p| {
            let mut pinned: Vec<&str> = p.pinned.iter().map(String::as_str).collect();
            pinned.sort_unstable();
            json!({ "id": p.id, "tabs": p.tabs, "pinned": pinned, "shown": p.shown })
        })
        .collect();
    json!({
        "project": project,
        "root": node_to(&layout.root),
        "panes": panes,
        "focused": layout.focused,
    })
}

/// `node`, as kept.
pub(super) fn node_to(node: &Node) -> Value {
    match node {
        Node::Pane(id) => json!({ "pane": id }),
        Node::Split(s) => json!({
            "axis": if s.axis == Axis::Row { "row" } else { "column" },
            "parts": s.parts.iter().map(node_to).collect::<Vec<_>>(),
            "sizes": s.sizes,
        }),
    }
}

/// The layout kept in `entry`, when it reads whole and its panes match its splits.
fn layout_from(entry: &Value) -> Option<Layout> {
    let root = node_from(&entry["root"])?;
    let panes: Vec<Pane> = entry["panes"]
        .as_array()?
        .iter()
        .filter_map(|p| {
            let tabs: Vec<String> = p["tabs"]
                .as_array()?
                .iter()
                .filter_map(|t| t.as_str().map(str::to_owned))
                .collect();
            let pinned: HashSet<String> = p["pinned"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|t| t.as_str())
                        .filter(|id| tabs.iter().any(|t| t == id))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            Some(Pane {
                id: p["id"].as_u64()?,
                tabs,
                pinned,
                shown: p["shown"].as_str().map(str::to_owned),
                view: None,
            })
        })
        .collect();
    let mut ids = Vec::new();
    root.pane_ids(&mut ids);
    let matched =
        ids.len() == panes.len() && ids.iter().all(|id| panes.iter().any(|p| p.id == *id));
    if !matched {
        return None;
    }
    let focused = entry["focused"]
        .as_u64()
        .filter(|f| ids.contains(f))
        .unwrap_or_else(|| root.first());
    Some(Layout {
        root,
        panes,
        focused,
        maximized: None,
    })
}

/// The node kept in `value`, when it reads whole.
pub(super) fn node_from(value: &Value) -> Option<Node> {
    if let Some(id) = value["pane"].as_u64() {
        return Some(Node::Pane(id));
    }
    let axis = match value["axis"].as_str()? {
        "row" => Axis::Row,
        "column" => Axis::Column,
        _ => return None,
    };
    let parts: Vec<Node> = value["parts"]
        .as_array()?
        .iter()
        .map(node_from)
        .collect::<Option<_>>()?;
    if parts.len() < 2 {
        return None;
    }
    let sizes: Vec<f32> = value["sizes"]
        .as_array()
        .map(|s| {
            s.iter()
                .filter_map(Value::as_f64)
                .map(|s| s as f32)
                .collect()
        })
        .unwrap_or_default();
    let mut split = Split::even(axis, parts);
    if sizes.len() == split.parts.len() && sizes.iter().all(|s| s.is_finite() && *s > 0.) {
        split.sizes = sizes;
        split.normalize();
    }
    Some(Node::Split(split))
}
