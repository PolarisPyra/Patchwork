//! A tree in a reply, such as a folder layout drawn with `├──` and `└──`, drawn as gpui-kit's
//! tree: folders open and close, and each row shows its icon.

// Rust guideline compliant 2026-11-28

use std::collections::HashMap;
use std::sync::Arc;

use gpui::component::clipboard::Clipboard;
use gpui::component::list::ListItem;
use gpui::component::tree::{TreeItem, TreeState, tree};
use gpui::{AnyElement, App, ElementId, Pixels, Role, SharedString, Window, div, prelude::*, px};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{font_mono, fs_sm, radius, radius_sm, theme};

/// The height of one row.
const ROW_H: Pixels = px(26.);
/// The most rows shown before the tree scrolls.
const MAX_ROWS: usize = 20;
/// How far each level is indented.
const INDENT: Pixels = px(16.);

/// What sits before a name on a branch line, in the box-drawing and ASCII styles.
const CONNECTORS: [&str; 6] = ["├", "└", "|--", "`--", "+--", "\\--"];

/// One line of a tree: its name, the note after it, and its children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) name: String,
    pub(crate) note: Option<String>,
    pub(crate) folder: bool,
    pub(crate) children: Vec<Node>,
}

/// A parsed tree block and the text it came from.
#[derive(Debug)]
pub(crate) struct TreeBlock {
    pub(crate) roots: Vec<Node>,
    pub(crate) source: SharedString,
}

/// Whether a code block fenced with `lang` may hold a tree: one marked `tree`, or plain text.
pub(crate) fn may_be_tree(lang: Option<&str>) -> bool {
    matches!(
        lang.map(str::trim),
        None | Some("" | "tree" | "text" | "txt" | "plain" | "plaintext")
    )
}

/// `text` as a tree, if every line is a name or a branch and at least two are branches.
pub(crate) fn parse(text: &str) -> Option<Vec<Node>> {
    let mut lines = Vec::new();
    // The columns of the branches above, to tell a line's depth.
    let mut columns: Vec<usize> = Vec::new();
    let mut rooted = false;
    let mut branches = 0;
    for line in text.lines().map(str::trim_end) {
        if line.chars().all(|c| matches!(c, '│' | '|' | ' ' | '\t')) {
            continue;
        }
        let (depth, rest) = match branch(line) {
            Some((column, rest)) => {
                branches += 1;
                while columns.last().is_some_and(|&c| c >= column) {
                    columns.pop();
                }
                columns.push(column);
                (columns.len() - usize::from(!rooted), rest)
            }
            None if !line.starts_with(char::is_whitespace) => {
                rooted = true;
                columns.clear();
                (0, line)
            }
            None => return None,
        };
        let (name, note) = split_note(rest);
        if name.is_empty() {
            return None;
        }
        lines.push((depth, name, note));
    }
    (branches >= 2).then(|| build(&mut lines.into_iter().peekable(), 0))
}

/// The column of a branch line's connector and the text after it, or `None` for a line that is
/// not a branch.
fn branch(line: &str) -> Option<(usize, &str)> {
    let (at, connector) = CONNECTORS
        .iter()
        .filter_map(|c| line.find(c).map(|at| (at, *c)))
        .min_by_key(|(at, _)| *at)?;
    let prefix = &line[..at];
    if !prefix
        .chars()
        .all(|c| matches!(c, '│' | '|' | ' ' | '\t' | '┃'))
    {
        return None;
    }
    let rest = line[at + connector.len()..].trim_start_matches(['─', '━', '-', ' ']);
    Some((prefix.chars().count(), rest))
}

/// A name and the note after it, such as `main.rs  # the entry point`.
fn split_note(text: &str) -> (String, Option<String>) {
    let cut = [" #", " ←", " <-", " //"]
        .iter()
        .filter_map(|mark| text.find(mark).map(|at| (at, mark.len())))
        .min_by_key(|(at, _)| *at);
    match cut {
        Some((at, len)) => {
            let note = text[at + len..].trim();
            (
                text[..at].trim().to_owned(),
                (!note.is_empty()).then(|| note.to_owned()),
            )
        }
        None => (text.trim().to_owned(), None),
    }
}

/// The nodes at `depth` from `lines`, each with the deeper lines after it as children.
fn build(
    lines: &mut std::iter::Peekable<impl Iterator<Item = (usize, String, Option<String>)>>,
    depth: usize,
) -> Vec<Node> {
    let mut nodes = Vec::new();
    while let Some((d, name, note)) = lines.next_if(|(d, _, _)| *d >= depth) {
        let children = if lines.peek().is_some_and(|(next, _, _)| *next > d) {
            build(lines, d + 1)
        } else {
            Vec::new()
        };
        let folder = !children.is_empty() || name.ends_with('/');
        nodes.push(Node {
            name: name.trim_end_matches('/').to_owned(),
            note,
            folder,
            children,
        });
    }
    nodes
}

/// The kit's items for `nodes`, each folder open, and each row's note and kind by its id.
fn items(nodes: &[Node], parent: &str, rows: &mut HashMap<SharedString, Row>) -> Vec<TreeItem> {
    nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let id = SharedString::from(format!("{parent}/{i}"));
            rows.insert(
                id.clone(),
                Row {
                    note: node.note.clone().map(SharedString::from),
                    folder: node.folder,
                },
            );
            TreeItem::new(id.clone(), node.name.clone())
                .expanded(true)
                .children(items(&node.children, &id, rows))
        })
        .collect()
}

/// What a row shows beside its name.
struct Row {
    note: Option<SharedString>,
    folder: bool,
}

/// `block` drawn as gpui-kit's tree, with a button that copies its text.
pub(crate) fn draw(block: &TreeBlock, key: usize, window: &mut Window, cx: &mut App) -> AnyElement {
    let mut rows = HashMap::new();
    let roots = items(&block.roots, "", &mut rows);
    let rows = Arc::new(rows);
    let state = window.use_keyed_state(ElementId::from(("tree-state", key)), cx, |_, cx| {
        TreeState::new(cx).items(roots)
    });
    let shown = {
        let state = state.read(cx);
        (0..MAX_ROWS)
            .take_while(|&ix| state.entry(ix).is_some())
            .count()
    };
    let t = *theme(cx);
    let list = tree(&state, move |ix, entry, _, _, _| {
        let row = rows.get(&entry.item().id);
        let folder = row.is_some_and(|r| r.folder);
        let name = if folder {
            if entry.is_expanded() && entry.is_folder() {
                IconName::FolderOpen
            } else {
                IconName::Folder
            }
        } else {
            IconName::File
        };
        ListItem::new(ix)
            .h(ROW_H)
            .pl(px(8.) + INDENT * entry.depth() as f32)
            .rounded(px(radius_sm()))
            .accessibility_label(entry.item().label.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .flex_1()
                    .child(icon(name, 14.).text_color(if folder {
                        t.accent_text
                    } else {
                        t.text_muted
                    }))
                    .child(div().flex_none().child(entry.item().label.clone()))
                    .children(row.and_then(|r| r.note.clone()).map(|note| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(t.text_muted)
                            .child(note)
                    })),
            )
    })
    .h(ROW_H * shown as f32);
    div()
        .id(ElementId::from(("tree", key)))
        .role(Role::Tree)
        .aria_label("Tree")
        .relative()
        .w_full()
        .my_1()
        .p_1()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .font_family(font_mono())
        .text_size(px(fs_sm()))
        .text_color(t.text)
        .child(list)
        .child(
            div().absolute().top_1().right_1().child(
                Clipboard::new(ElementId::from(("copy-tree", key)))
                    .value(block.source.clone())
                    .accessibility_label("Copy tree"),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, children: Vec<Node>) -> Node {
        Node {
            name: name.to_owned(),
            note: None,
            folder: !children.is_empty(),
            children,
        }
    }

    #[test]
    fn a_box_drawn_tree_nests_by_column() {
        let text = "project/\n├── src/\n│   ├── main.rs\n│   └── lib.rs\n└── Cargo.toml\n";
        let roots = parse(text).expect("a tree");
        assert_eq!(
            roots,
            vec![node(
                "project",
                vec![
                    node("src", vec![node("main.rs", vec![]), node("lib.rs", vec![])]),
                    node("Cargo.toml", vec![]),
                ]
            )]
        );
    }

    #[test]
    fn a_tree_without_a_root_starts_at_its_branches() {
        let roots = parse("|-- a\n|   `-- b\n`-- c").expect("a tree");
        assert_eq!(
            roots,
            vec![node("a", vec![node("b", vec![])]), node("c", vec![])]
        );
    }

    #[test]
    fn notes_after_a_name_are_kept_apart() {
        let roots = parse("app\n├── main.rs   # entry point\n└── empty/").expect("a tree");
        let app = &roots[0];
        assert_eq!(app.children[0].name, "main.rs");
        assert_eq!(app.children[0].note.as_deref(), Some("entry point"));
        assert!(app.children[1].folder, "a name ending in / is a folder");
        assert_eq!(app.children[1].name, "empty");
    }

    #[test]
    fn plain_text_is_not_a_tree() {
        assert_eq!(parse("fn main() {\n    println!(\"hi\");\n}"), None);
        assert_eq!(parse("one line\n└── only one branch"), None);
        assert_eq!(parse("a\n├── b\n  stray indented text\n└── c"), None);
    }

    #[test]
    fn only_plain_or_tree_blocks_are_read() {
        assert!(may_be_tree(None));
        assert!(may_be_tree(Some("tree")));
        assert!(may_be_tree(Some("text")));
        assert!(!may_be_tree(Some("rust")));
    }
}
