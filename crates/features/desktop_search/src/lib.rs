//! Search: actions, then every chat and task by project, then the projects, filtered by what is
//! typed. gpui-kit's command palette draws it: Up and Down move through the rows, Enter runs one,
//! Escape clears what is typed and then closes it, and a press outside closes it.

// Rust guideline compliant 2026-10-09

use gpui::component::IndexPath;
use gpui::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::kbd::Kbd;
use gpui::{
    Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Keystroke, MouseButton, Role,
    WeakEntity, Window, div, prelude::*, px,
};

use patchwork_design_theme::{Theme, font_mono, fs_md, fs_xs, radius_lg, theme};

/// What a row does when run.
#[derive(Debug, Clone)]
pub enum Action {
    NewChat,
    NewTask(String),
    NewWorktreeTask(String),
    /// Runs the checks for the reply, by its id.
    RunChecks(String),
    ChatBackground(String),
    ToggleTheme,
    OpenSettings,
    OpenFolder,
    OpenChat(String),
    OpenProject(String),
    /// Runs a command that has a key, by its id.
    Command(&'static str),
    /// Lays the panes out as a ready-made layout, by its place in the list.
    Preset(usize),
    /// Lays the panes out as a layout the user named, by its name.
    Layout(String),
    /// Keeps the panes' layout under a name; picking it asks for the name before saving.
    SaveLayout(String),
    /// Forgets a named layout.
    RemoveLayout(String),
}

const SEARCH_PLACEHOLDER: &str = "Search actions, tasks and projects…";
const NAME_LAYOUT_PLACEHOLDER: &str = "Name this layout…";

/// A row: what it is called, the group it is listed under, a hint at its right, such as its
/// shortcut, and what it does.
#[derive(Debug)]
pub struct Item {
    pub group: String,
    pub label: String,
    pub hint: Option<String>,
    pub action: Action,
}

/// The palette closed: with the row picked, or with none.
#[derive(Debug)]
pub struct Closed(pub Option<Action>);

/// The search field over the rows it filters.
pub struct Palette {
    items: Vec<Item>,
    /// The items' indexes by group, the groups in first-seen order, as the palette lists them.
    groups: Vec<(String, Vec<usize>)>,
    state: Entity<CommandState>,
    /// The user picked "Save layout…" and is typing the name for it.
    naming_layout: bool,
}

impl std::fmt::Debug for Palette {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Palette")
            .field("items", &self.items.len())
            .field("naming_layout", &self.naming_layout)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<Closed> for Palette {}

impl Palette {
    pub fn new(items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.focus_handle(cx);
        window.focus(&field, cx);
        Self {
            groups: group_rows(&items),
            items,
            state,
            naming_layout: false,
        }
    }

    /// Runs the item at `path` in the palette's groups, or asks for a name when saving the
    /// current layout.
    fn confirm(&mut self, path: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = item_at(&self.groups, path) else {
            return;
        };
        match &self.items[i].action {
            Action::SaveLayout(_) => self.set_naming_layout(true, window, cx),
            action => cx.emit(Closed(Some(action.clone()))),
        }
    }

    /// Switches the field between asking for the layout's name and searching the palette.
    fn set_naming_layout(&mut self, naming: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.naming_layout = naming;
        self.state.update(cx, |state, cx| {
            state.set_query("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// Saves the layout under the name typed, if non-empty.
    fn submit_layout_name(&self, cx: &mut Context<Self>) {
        let name = self.typed(cx);
        if !name.is_empty() {
            cx.emit(Closed(Some(Action::SaveLayout(name))));
        }
    }

    /// Escape with nothing typed: back to searching from naming a layout, else closed.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming_layout {
            self.set_naming_layout(false, window, cx);
        } else {
            cx.emit(Closed(None));
        }
    }

    /// What is typed in the search field, trimmed.
    fn typed(&self, cx: &gpui::App) -> String {
        self.state.read(cx).query(cx).trim().to_owned()
    }

    /// The palette's groups as gpui-kit's, each row its label over the hint at its right.
    fn command_groups(&self, t: &Theme) -> Vec<CommandGroup> {
        self.groups
            .iter()
            .map(|(name, rows)| {
                CommandGroup::new()
                    .label(name.clone())
                    .items(rows.iter().map(|&i| {
                        let item = &self.items[i];
                        let (label, hint) = (item.label.clone(), item.hint.clone());
                        let subtle = t.text_subtle;
                        CommandItem::new()
                            .label(label.clone())
                            .child(move |_, _| row(label.clone(), hint.clone(), subtle))
                    }))
            })
            .collect()
    }

    /// The one row while naming a layout: saving it under what is typed.
    fn save_row(&self, cx: &gpui::App) -> Option<CommandItem> {
        let name = self.typed(cx);
        (!name.is_empty())
            .then(|| CommandItem::new().label(format!("Save layout as \u{201c}{name}\u{201d}")))
    }
}

/// A row's label, with its hint, such as its shortcut, at its right.
fn row(label: String, hint: Option<String>, subtle: gpui::Hsla) -> impl IntoElement {
    div()
        .flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_3()
        .text_size(px(fs_md()))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .children(hint.map(|hint| {
            div()
                .flex_none()
                .max_w_56()
                .truncate()
                .font_family(font_mono())
                .text_size(px(fs_xs()))
                .text_color(subtle)
                .child(hint)
        }))
}

/// The items' indexes by group, the groups in first-seen order and each group's items in theirs.
fn group_rows(items: &[Item]) -> Vec<(String, Vec<usize>)> {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match groups.iter_mut().find(|(name, _)| *name == item.group) {
            Some((_, rows)) => rows.push(i),
            None => groups.push((item.group.clone(), vec![i])),
        }
    }
    groups
}

/// The item a palette path points at: its group, then its place in that group.
fn item_at(groups: &[(String, Vec<usize>)], path: IndexPath) -> Option<usize> {
    groups.get(path.section)?.1.get(path.row).copied()
}

/// A key and what it does, in the palette's footer.
fn key_hint(key: &'static str, what: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(Kbd::new(Keystroke::parse(key).unwrap_or_default()))
        .child(what)
}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let naming = self.naming_layout;
        let this: WeakEntity<Self> = cx.entity().downgrade();
        let command = if naming {
            let then = this.clone();
            Command::new(&self.state)
                .filterable(false)
                .placeholder(NAME_LAYOUT_PLACEHOLDER)
                .items(self.save_row(cx))
                .on_confirm(move |_, _, cx| {
                    let _ = then.update(cx, |this, cx| this.submit_layout_name(cx));
                })
                .empty(|_, _, cx| empty("Type a name for this layout", theme(cx)))
        } else {
            let then = this.clone();
            self.command_groups(&t)
                .into_iter()
                .fold(Command::new(&self.state), Command::group)
                .placeholder(SEARCH_PLACEHOLDER)
                .on_confirm(move |path, window, cx| {
                    let _ = then.update(cx, |this, cx| this.confirm(path, window, cx));
                })
                .empty(|_, _, cx| empty("No matches", theme(cx)))
        };
        let viewport = window.viewport_size();
        let command = command
            .on_cancel(move |window, cx| {
                let _ = this.update(cx, |this, cx| this.cancel(window, cx));
            })
            .bordered(false)
            // The field and the footer take about this much of the palette's height.
            .max_h(viewport.height * 0.6 - px(96.))
            .bg(t.bg_elevated)
            .footer(move |_, _, _| {
                div()
                    .flex()
                    .flex_none()
                    .h_9()
                    .items_center()
                    .gap_4()
                    .px_5()
                    .border_t_1()
                    .border_color(t.border)
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .map(|bar| {
                        if naming {
                            bar.child(key_hint("enter", "Save"))
                                .child(key_hint("escape", "Back"))
                        } else {
                            bar.child(key_hint("up", "Previous"))
                                .child(key_hint("down", "Next"))
                                .child(key_hint("enter", "Run"))
                                .child(key_hint("escape", "Close"))
                        }
                    })
            });
        div()
            .id("palette-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .pt(viewport.height * 0.15)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(Closed(None))),
            )
            .child(
                div()
                    .id("palette")
                    .role(Role::Dialog)
                    .aria_label("Command palette")
                    .w(px(600.))
                    .max_w(viewport.width - px(32.))
                    .overflow_hidden()
                    .rounded(px(radius_lg()))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.bg_elevated)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(command),
            )
    }
}

/// What the list says when it has no rows.
fn empty(what: &'static str, t: &Theme) -> impl IntoElement + use<> {
    Empty::new().py_6().header(
        EmptyHeader::new().title(
            EmptyTitle::new()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::NORMAL)
                .text_color(t.text_muted)
                .child(what),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::{Action, IndexPath, Item, group_rows, item_at};

    fn item(group: &str, label: &str) -> Item {
        Item {
            group: group.to_owned(),
            label: label.to_owned(),
            hint: None,
            action: Action::NewChat,
        }
    }

    #[test]
    fn groups_keep_first_seen_order_and_their_items_order() {
        let items = [
            item("Actions", "New chat"),
            item("Chats", "Fix the build"),
            item("Actions", "Open settings"),
            item("Projects", "Patchwork"),
            item("Chats", "Write docs"),
        ];
        let groups = group_rows(&items);
        let names: Vec<_> = groups.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Actions", "Chats", "Projects"]);
        assert_eq!(groups[0].1, [0, 2]);
        assert_eq!(groups[1].1, [1, 4]);
        assert_eq!(groups[2].1, [3]);
    }

    #[test]
    fn a_palette_path_points_at_its_item() {
        let items = [
            item("Actions", "New chat"),
            item("Chats", "Fix the build"),
            item("Actions", "Open settings"),
        ];
        let groups = group_rows(&items);
        assert_eq!(item_at(&groups, IndexPath::new(1).section(0)), Some(2));
        assert_eq!(item_at(&groups, IndexPath::new(0).section(1)), Some(1));
        assert_eq!(item_at(&groups, IndexPath::new(5).section(0)), None);
        assert_eq!(item_at(&groups, IndexPath::new(0).section(9)), None);
    }

    #[test]
    fn no_items_make_no_groups() {
        assert!(group_rows(&[]).is_empty());
    }
}
