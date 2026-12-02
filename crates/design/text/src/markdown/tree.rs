//! A tree in a reply, such as a folder layout drawn with `├──` and `└──`, drawn as gpui-kit's
//! tree: folders open and close, and each row shows its icon.

// Rust guideline compliant 2026-11-28

use std::collections::HashMap;
use std::sync::Arc;

use gpui::component::button::ButtonVariants as _;
use gpui::component::clipboard::Clipboard;
use gpui::component::list::ListItem;
use gpui::component::menu::PopupMenuItem;
use gpui::component::tree::{TreeItem, TreeState, tree};
use gpui::component::{Sizable as _, h_flex, v_flex};
use gpui::{
    AnyElement, App, ClipboardItem, ElementId, Entity, FontWeight, Pixels, Role, SharedString,
    Subscription, Window, div, prelude::*, px,
};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{
    Theme, button, font_mono, fs_sm, fs_xs, radius, radius_sm, tabular_figures, theme,
};

/// The height of one row.
const ROW_H: Pixels = px(26.);
/// The most rows shown before the tree scrolls.
const MAX_ROWS: usize = 20;
/// How far each level is indented.
const INDENT: Pixels = px(16.);

/// What sits before a name on a branch line, in the box-drawing and ASCII styles.
const CONNECTORS: [&str; 6] = ["├", "└", "|--", "`--", "+--", "\\--"];
const NOTE_MARKERS: [&str; 4] = ["#", "←", "<-", "//"];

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
    let mut lines: Vec<(usize, String, Option<String>)> = Vec::new();
    let mut columns: Vec<usize> = Vec::new();
    let mut rooted = false;
    let mut branches = 0;
    for line in text.lines().map(str::trim_end) {
        if line
            .chars()
            .all(|c| matches!(c, '│' | '|' | '┃' | ' ' | '\t'))
        {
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
            None if !lines.is_empty() && continuation_note(line).is_some() => {
                if let Some(extra) = continuation_note(line)
                    && !extra.is_empty()
                    && let Some((_, _, note)) = lines.last_mut()
                {
                    match note {
                        Some(existing) => {
                            existing.push(' ');
                            existing.push_str(extra);
                        }
                        None => *note = Some(extra.to_owned()),
                    }
                }
                continue;
            }
            None if !line.starts_with(char::is_whitespace)
                && !line.starts_with(['│', '|', '┃']) =>
            {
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

fn continuation_note(line: &str) -> Option<&str> {
    let trimmed = line.trim_start_matches(['│', '|', '┃', ' ', '\t']);
    for marker in NOTE_MARKERS {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some(rest.trim());
        }
    }
    None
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

fn file_icon(name: &str) -> IconName {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    if matches!(
        base,
        "dockerfile" | "makefile" | "justfile" | ".gitignore" | ".editorconfig" | ".env"
    ) || base.starts_with(".env.")
    {
        return IconName::GearSix;
    }
    if matches!(base, "readme" | "license" | "changelog" | "contributing") {
        return IconName::FileText;
    }
    let Some((_, ext)) = base.rsplit_once('.') else {
        return IconName::File;
    };
    match ext {
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "java" | "kt"
        | "kts" | "c" | "cc" | "cpp" | "h" | "hpp" | "cs" | "swift" | "rb" | "php" | "lua"
        | "zig" | "sql" | "css" | "scss" | "html" | "vue" | "svelte" | "proto" | "graphql" => {
            IconName::Code
        }
        "toml" | "json" | "jsonc" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "lock" | "xml"
        | "plist" => IconName::GearSix,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => IconName::Terminal,
        "md" | "markdown" | "txt" | "rst" | "adoc" | "org" => IconName::FileText,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "ico" | "bmp" | "avif" => IconName::Image,
        _ => IconName::File,
    }
}

fn join_path(parent: &str, name: &str) -> String {
    let parent = parent.trim_end_matches('/');
    let name = name.trim_start_matches('/').trim_end_matches('/');
    if parent.is_empty() {
        name.to_owned()
    } else if name.is_empty() {
        parent.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

#[derive(Debug, Clone)]
struct Row {
    note: Option<SharedString>,
    folder: bool,
    child_count: usize,
    path: SharedString,
    file_icon: IconName,
}

#[derive(Debug, Clone)]
struct TreeSummary {
    root_label: Option<SharedString>,
    folders: usize,
    files: usize,
    has_collapsible: bool,
}

fn summarize(roots: &[Node]) -> TreeSummary {
    fn visit(nodes: &[Node], folders: &mut usize, files: &mut usize, has_collapsible: &mut bool) {
        for node in nodes {
            if node.folder {
                *folders += 1;
                if !node.children.is_empty() {
                    *has_collapsible = true;
                }
            } else {
                *files += 1;
            }
            visit(&node.children, folders, files, has_collapsible);
        }
    }
    let mut folders = 0;
    let mut files = 0;
    let mut has_collapsible = false;
    visit(roots, &mut folders, &mut files, &mut has_collapsible);
    let root_label =
        (roots.len() == 1 && roots[0].folder).then(|| SharedString::from(roots[0].name.clone()));
    TreeSummary {
        root_label,
        folders,
        files,
        has_collapsible,
    }
}

fn count_label(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn summary_counts(summary: &TreeSummary) -> String {
    match (summary.folders, summary.files) {
        (0, f) => count_label(f, "file", "files"),
        (d, 0) => count_label(d, "folder", "folders"),
        (d, f) => format!(
            "{} · {}",
            count_label(d, "folder", "folders"),
            count_label(f, "file", "files")
        ),
    }
}

fn build_items(
    nodes: &[Node],
    parent_id: &str,
    parent_path: &str,
    expanded: bool,
    rows: &mut HashMap<SharedString, Row>,
) -> Vec<TreeItem> {
    nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let id = SharedString::from(format!("{parent_id}/{i}"));
            let path = join_path(parent_path, &node.name);
            rows.insert(
                id.clone(),
                Row {
                    note: node.note.clone().map(SharedString::from),
                    folder: node.folder,
                    child_count: node.children.len(),
                    path: SharedString::from(path.clone()),
                    file_icon: file_icon(&node.name),
                },
            );
            let children = build_items(&node.children, &id, &path, expanded, rows);
            TreeItem::new(id, node.name.clone())
                .expanded(expanded)
                .children(children)
        })
        .collect()
}

fn has_any_expanded(state: &TreeState) -> bool {
    let mut ix = 0;
    while let Some(entry) = state.entry(ix) {
        if entry.is_folder() && entry.is_expanded() {
            return true;
        }
        ix += 1;
    }
    false
}

struct TreeView {
    key: usize,
    roots: Vec<Node>,
    source: SharedString,
    rows: Arc<HashMap<SharedString, Row>>,
    summary: TreeSummary,
    state: Entity<TreeState>,
    _observe: Subscription,
}

impl TreeView {
    fn new(block: &TreeBlock, key: usize, cx: &mut Context<'_, Self>) -> Self {
        let mut rows = HashMap::new();
        let items = build_items(&block.roots, "", "", true, &mut rows);
        let state = cx.new(|cx| TreeState::new(cx).items(items));
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            key,
            roots: block.roots.clone(),
            source: block.source.clone(),
            rows: Arc::new(rows),
            summary: summarize(&block.roots),
            state,
            _observe: observe,
        }
    }

    fn set_all_expanded(&mut self, expanded: bool, cx: &mut Context<'_, Self>) {
        let mut rows = HashMap::new();
        let items = build_items(&self.roots, "", "", expanded, &mut rows);
        self.rows = Arc::new(rows);
        self.state
            .update(cx, |state, cx| state.set_items(items, cx));
        cx.notify();
    }

    fn render_header(
        &self,
        any_expanded: bool,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let toggle = self.summary.has_collapsible.then(|| {
            let (glyph, label) = if any_expanded {
                (IconName::ArrowsInSimple, "Collapse all")
            } else {
                (IconName::ArrowsOutSimple, "Expand all")
            };
            button(("tree-toggle", self.key))
                .ghost()
                .xsmall()
                .compact()
                .icon(glyph)
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_all_expanded(!any_expanded, cx);
                }))
        });
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2p5()
            .py_1()
            .border_b_1()
            .border_color(t.border)
            .bg(t.bg_editor.opacity(0.45))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(icon(IconName::Folders, 13.).text_color(t.accent_text))
                    .children(self.summary.root_label.clone().map(|label| {
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(font_mono())
                            .text_size(px(fs_xs()))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(label)
                    }))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_subtle)
                            .font_features(tabular_figures())
                            .child(summary_counts(&self.summary)),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap_0p5()
                    .children(toggle)
                    .child(
                        Clipboard::new(ElementId::from(("copy-tree", self.key)))
                            .value(self.source.clone())
                            .accessibility_label("Copy tree"),
                    ),
            )
    }

    fn render_footer(&self, row: &Row, t: &Theme, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let path = row.path.clone();
        v_flex()
            .w_full()
            .gap_0p5()
            .px_2p5()
            .py_1p5()
            .border_t_1()
            .border_color(t.border)
            .bg(t.bg_editor.opacity(0.35))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(font_mono())
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .child(path.clone()),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap_0p5()
                            .child(
                                button(("tree-copy-path", self.key))
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .icon(IconName::Copy)
                                    .accessibility_label("Copy path")
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            path.to_string(),
                                        ));
                                    }),
                            )
                            .child(
                                button(("tree-clear-selection", self.key))
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .icon(IconName::X)
                                    .accessibility_label("Clear selection")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.update(cx, |s, cx| {
                                            s.set_selected_index(None, cx);
                                        });
                                    })),
                            ),
                    ),
            )
            .children(row.note.clone().map(|note| {
                div()
                    .w_full()
                    .text_size(px(fs_xs()))
                    .text_color(t.text)
                    .child(note)
            }))
    }
}

impl Render for TreeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let (shown, any_expanded, selected_row) = {
            let state = self.state.read(cx);
            let shown = (0..MAX_ROWS)
                .take_while(|&ix| state.entry(ix).is_some())
                .count()
                .max(1);
            let any_expanded = has_any_expanded(state);
            let selected_row = state
                .selected_entry()
                .and_then(|entry| self.rows.get(&entry.item().id))
                .cloned();
            (shown, any_expanded, selected_row)
        };
        let rows = Arc::clone(&self.rows);
        let menu_rows = Arc::clone(&self.rows);
        let source = self.source.clone();
        let guide_color = t.border.opacity(0.65);
        let list = tree(&self.state, move |ix, entry, selected, _, _| {
            let row = rows.get(&entry.item().id);
            let folder = row.is_some_and(|r| r.folder);
            let has_children = entry.is_folder();
            let expanded = entry.is_expanded();
            let glyph = if folder {
                if expanded && has_children {
                    IconName::FolderOpen
                } else {
                    IconName::Folder
                }
            } else {
                row.map_or(IconName::File, |r| r.file_icon)
            };
            let glyph_color = if folder {
                t.accent_text
            } else if selected {
                t.text
            } else {
                t.text_muted
            };
            let collapsed_count = (has_children && !expanded)
                .then(|| row.map(|r| r.child_count).filter(|&n| n > 0))
                .flatten();
            let guides = (0..entry.depth()).map(|_| {
                div()
                    .flex_none()
                    .w(INDENT)
                    .h_full()
                    .flex()
                    .justify_center()
                    .child(div().w(px(1.)).h_full().bg(guide_color))
            });
            let chevron = div()
                .flex_none()
                .w(px(16.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .when(has_children, |d| {
                    d.child(
                        icon(
                            if expanded {
                                IconName::CaretDown
                            } else {
                                IconName::CaretRight
                            },
                            11.,
                        )
                        .text_color(t.text_subtle),
                    )
                });
            ListItem::new(ix)
                .h(ROW_H)
                .px_1p5()
                .rounded(px(radius_sm()))
                .accessibility_label(entry.item().label.clone())
                .child(
                    h_flex()
                        .size_full()
                        .items_center()
                        .min_w_0()
                        .children(guides)
                        .child(chevron)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex_none()
                                        .child(icon(glyph, 14.).text_color(glyph_color)),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(font_mono())
                                        .text_size(px(fs_sm()))
                                        .when(folder, |d| d.font_weight(FontWeight::MEDIUM))
                                        .text_color(t.text)
                                        .child(entry.item().label.clone()),
                                )
                                .children(collapsed_count.map(|count| {
                                    div()
                                        .flex_none()
                                        .px_1p5()
                                        .rounded_full()
                                        .bg(t.bg_hover)
                                        .text_size(px(fs_xs()))
                                        .text_color(t.text_subtle)
                                        .font_features(tabular_figures())
                                        .child(count.to_string())
                                }))
                                .children(row.and_then(|r| r.note.clone()).map(|note| {
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .ml_1p5()
                                        .truncate()
                                        .text_size(px(fs_xs()))
                                        .text_color(t.text_muted)
                                        .child(note)
                                })),
                        ),
                )
        })
        .context_menu(move |_, entry, menu, _, _| {
            let path = menu_rows
                .get(&entry.item().id)
                .map_or_else(|| entry.item().label.clone(), |r| r.path.clone());
            let name = entry.item().label.clone();
            let tree_source = source.clone();
            menu.item(
                PopupMenuItem::new("Copy path")
                    .icon(IconName::Copy)
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()));
                    }),
            )
            .item(
                PopupMenuItem::new("Copy name")
                    .icon(IconName::File)
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(name.to_string()));
                    }),
            )
            .separator()
            .item(
                PopupMenuItem::new("Copy tree")
                    .icon(IconName::Code)
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(tree_source.to_string()));
                    }),
            )
        })
        .h(ROW_H * shown as f32);
        v_flex()
            .id(ElementId::from(("tree", self.key)))
            .role(Role::Tree)
            .aria_label("Tree")
            .w_full()
            .my_1()
            .overflow_hidden()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .text_color(t.text)
            .child(self.render_header(any_expanded, &t, cx))
            .child(div().w_full().p_1().child(list))
            .children(
                selected_row
                    .as_ref()
                    .map(|row| self.render_footer(row, &t, cx)),
            )
    }
}

/// `block` drawn as gpui-kit's tree, with a button that copies its text.
pub(crate) fn draw(block: &TreeBlock, key: usize, window: &mut Window, cx: &mut App) -> AnyElement {
    let view = window.use_keyed_state(ElementId::from(("tree-view", key)), cx, |_, cx| {
        TreeView::new(block, key, cx)
    });
    view.into_any_element()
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

    #[test]
    fn wrapped_comment_continuations_merge_into_previous_node_note() {
        let text = "\
crates/patchwork_core/src/
└── mcp/                    # Top-level MCP subsystem
    ├── naming.rs           # Single source of truth for server/tool IDs,
    │                       #   OWN_SERVER, CLI name codecs, & default-trust check
    └── client/             # Patchwork as an MCP client
        └── pool.rs         # Persistent server lifecycle
";
        let roots = parse(text).expect("a tree");
        assert_eq!(roots.len(), 1);
        let mcp = &roots[0].children[0];
        assert_eq!(mcp.name, "mcp");
        assert_eq!(mcp.children.len(), 2);
        assert_eq!(mcp.children[0].name, "naming.rs");
        assert!(!mcp.children[0].folder);
        assert_eq!(
            mcp.children[0].note.as_deref(),
            Some(
                "Single source of truth for server/tool IDs, OWN_SERVER, CLI name codecs, & default-trust check"
            )
        );
        assert_eq!(mcp.children[1].name, "client");
        assert!(mcp.children[1].folder);
        assert_eq!(mcp.children[1].children[0].name, "pool.rs");
    }

    #[test]
    fn bar_prefixed_non_branch_lines_are_not_roots() {
        let table = "| col | val |\n├── a\n└── b";
        assert_eq!(parse(table), None);
    }

    #[test]
    fn file_icons_classify_common_file_kinds() {
        assert_eq!(file_icon("naming.rs"), IconName::Code);
        assert_eq!(file_icon("Cargo.toml"), IconName::GearSix);
        assert_eq!(file_icon("Dockerfile"), IconName::GearSix);
        assert_eq!(file_icon("deploy.sh"), IconName::Terminal);
        assert_eq!(file_icon("README.md"), IconName::FileText);
        assert_eq!(file_icon("diagram.svg"), IconName::Image);
        assert_eq!(file_icon("unknown.bin"), IconName::File);
    }

    #[test]
    fn build_items_tracks_full_paths_and_child_counts() {
        let text = "crates/core/\n└── mcp/\n    ├── naming.rs\n    └── pool.rs\n";
        let roots = parse(text).expect("a tree");
        let mut rows = HashMap::new();
        let built = build_items(&roots, "", "", true, &mut rows);
        assert_eq!(built.len(), 1);
        assert_eq!(rows["/0"].path.as_ref(), "crates/core");
        assert_eq!(rows["/0/0"].path.as_ref(), "crates/core/mcp");
        assert_eq!(rows["/0/0"].child_count, 2);
        assert_eq!(rows["/0/0/0"].path.as_ref(), "crates/core/mcp/naming.rs");
        assert_eq!(rows["/0/0/1"].path.as_ref(), "crates/core/mcp/pool.rs");
    }

    #[gpui::test]
    fn tree_view_renders_and_toggles_collapse_and_expand(cx: &mut gpui::TestAppContext) {
        let text =
            "app/\n├── src/\n│   ├── main.rs   # entry point\n│   └── lib.rs\n└── Cargo.toml\n";
        let block = TreeBlock {
            roots: parse(text).expect("a tree"),
            source: SharedString::from(text),
        };
        let (window, view) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let options = gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds {
                    origin: gpui::Point::default(),
                    size: gpui::size(px(500.), px(400.)),
                })),
                ..gpui::WindowOptions::default()
            };
            gpui::open_window(options, cx, |_, cx| {
                cx.new(|cx| TreeView::new(&block, 1, cx))
            })
            .expect("a test window")
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("draws expanded");
        assert!(view.read_with(cx, |v, cx| has_any_expanded(v.state.read(cx))));
        let expanded_count = view.read_with(cx, |v, cx| {
            let s = v.state.read(cx);
            (0..20).take_while(|&i| s.entry(i).is_some()).count()
        });
        assert_eq!(expanded_count, 5);

        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.set_all_expanded(false, cx));
            window.draw(cx).clear(cx);
        })
        .expect("draws collapsed");
        assert!(!view.read_with(cx, |v, cx| has_any_expanded(v.state.read(cx))));
        let collapsed_count = view.read_with(cx, |v, cx| {
            let s = v.state.read(cx);
            (0..20).take_while(|&i| s.entry(i).is_some()).count()
        });
        assert_eq!(collapsed_count, 1);
    }
}
