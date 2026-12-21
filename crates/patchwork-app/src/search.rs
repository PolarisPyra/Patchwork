//! Search: actions, then every chat and task by project, then the projects, filtered by what is
//! typed. The editor retains focus as the user moves through the results.
use patchwork_ui::editor::{Input, InputEvent, TextArea, Up, Down};
use gpui::{ListState, ListAlignment, list, AnyElement};

#[derive(Clone, Copy)]
struct IndexPath {
    section: usize,
    row: usize,
}

use quilt::{Empty, EmptyHeader, EmptyTitle};
use quilt::Kbd;
use gpui::{
    Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Keystroke, Window, div, prelude::*,
    px,
};

use patchwork_ui::{Theme, fs_md, fs_xs, theme};

/// What a row does when run.
#[derive(Debug, Clone)]
pub enum Action {
    NewChat,
    NewTask(String),
    NewWorktreeTask(String),
    /// Runs the checks for the reply, by its id.
    RunChecks(String),
    PrepareHandoff,
    ActivityReplay,
    Workflows,
    ChatBackground(String),
    SwitchBranch,
    ChatOutline,
    ToggleCompactTools,
    ExportChatMarkdown(String),
    CopyChatMarkdown(String),
    ToggleTheme,
    AttentionInbox,
    SwitchModel,
    OpenSettings,
    PromptHistory,
    Setting(crate::settings::Hit),
    OpenFolder,
    PromptTemplates,
    OpenChat(String),
    OpenProject(String),
    /// Runs a command that has a key, by its id.
    Command(&'static str),
    /// Lays the panes out as a ready-made layout, by its place in the list.
    Preset(usize),
    OpenFile {
        project: String,
        chat: Option<String>,
        root: String,
        path: String,
    },
    /// Lays the panes out as a layout the user named, by its name.
    Layout(String),
    /// Keeps the panes' layout under a name; picking it asks for the name before saving.
    SaveLayout(String),
    /// Forgets a named layout.
    RemoveLayout(String),
}

const SEARCH_PLACEHOLDER: &str = "Search actions, tasks, projects and settings…";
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

/// A row was run. The window closes the palette and does what the row does.
#[derive(Debug)]
pub struct Picked(pub Action);

/// The palette's width.
pub const WIDTH: f32 = 600.;

struct FileIndex {
    project: String,
    chat: Option<String>,
    root: String,
    paths: Vec<(String, String)>,
}

impl FileIndex {
    fn matching(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let matching = self
            .paths
            .iter()
            .enumerate()
            .filter(|(_, (_, key))| key.contains(&query));
        let names = matching
            .clone()
            .filter(|(_, (_, key))| patchwork_ui::text::base_name(key).contains(&query));
        let others =
            matching.filter(|(_, (_, key))| !patchwork_ui::text::base_name(key).contains(&query));
        names.chain(others).take(60).map(|(i, _)| i).collect()
    }
}

/// The search field over the rows it filters.
pub struct Palette {
    files: Option<FileIndex>,
    matches: Vec<usize>,
    items: Vec<Item>,
    /// The items' indexes by group, the groups in first-seen order, as the palette lists them.
    groups: Vec<(String, Vec<usize>)>,
    state: Entity<TextArea>,
    visible: Vec<IndexPath>,
    selected: usize,
    results: ListState,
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

impl EventEmitter<Picked> for Palette {}

impl Palette {
    /// The palette over `items`. The window focuses it once its dialog is open, so the dialog
    /// keeps what had focus before to give back.
    pub fn new(items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| TextArea::input(cx).placeholder(SEARCH_PLACEHOLDER));
        cx.subscribe_in(
            &state,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.filter_files(&this.typed(cx), cx),
                InputEvent::PressEnter { .. } => this.run_selected(window, cx),
            },
        )
        .detach();
        let groups = group_rows(&items);
        let visible = filtered(&groups, &items, "");
        Self {
            files: None,
            matches: Vec::new(),
            groups,
            results: ListState::new(visible.len(), ListAlignment::Top, px(80.)),
            visible,
            selected: 0,
            items,
            state,
            naming_layout: false,
        }
    }

    pub(crate) fn load_files(
        &mut self,
        core: std::sync::Arc<patchwork_services::core::Core>,
        project: String,
        chat: Option<String>,
        cx: &mut Context<Self>,
    ) {
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                let root = core.source_root(&project, chat.as_deref()).ok()?;
                let files = patchwork_services::core::source_control::list_files(&root).ok()?;
                let paths = files
                    .into_iter()
                    .map(|path| {
                        let key = path.to_lowercase();
                        (path, key)
                    })
                    .collect();
                Some(FileIndex {
                    project,
                    chat,
                    root,
                    paths,
                })
            },
            |this, index, cx| {
                this.files = index;
                this.filter_files(&this.typed(cx), cx);
            },
        );
    }

    fn filter_files(&mut self, query: &str, cx: &mut Context<Self>) {
        self.visible.clear();
        self.matches.clear();
        if self.naming_layout {
            if !query.is_empty() {
                self.visible.push(IndexPath { section: 0, row: 0 });
            }
        } else {
            self.visible = filtered(&self.groups, &self.items, query);
            if let Some(index) = &self.files {
                self.matches = index.matching(query);
                self.visible
                    .extend((0..self.matches.len()).map(|row| IndexPath {
                        section: self.groups.len(),
                        row,
                    }));
            }
        }
        self.selected = 0;
        self.results.reset(self.visible.len());
        if !self.visible.is_empty() {
            self.results.scroll_to_reveal_item(0);
        }
        cx.notify();
    }

    fn run_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming_layout {
            self.submit_layout_name(cx);
        } else if let Some(&path) = self.visible.get(self.selected) {
            self.confirm(path, window, cx);
        }
    }
    fn step(&mut self, backward: bool, cx: &mut Context<Self>) {
        let count = self.visible.len();
        if count > 0 {
            self.selected = (self.selected + if backward { count - 1 } else { 1 }) % count;
            self.results.scroll_to_reveal_item(self.selected);
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// Runs the item at `path` in the palette's groups, or asks for a name when saving the
    /// current layout.
    fn confirm(&mut self, path: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        if path.section == self.groups.len() {
            if let Some(index) = &self.files
                && let Some(&i) = self.matches.get(path.row)
            {
                cx.emit(Picked(Action::OpenFile {
                    project: index.project.clone(),
                    chat: index.chat.clone(),
                    root: index.root.clone(),
                    path: index.paths[i].0.clone(),
                }));
            }
            return;
        }
        let Some(i) = item_at(&self.groups, path) else {
            return;
        };
        match &self.items[i].action {
            Action::SaveLayout(_) => self.set_naming_layout(true, window, cx),
            action => cx.emit(Picked(action.clone())),
        }
    }

    /// Switches the field between asking for the layout's name and searching the palette.
    fn set_naming_layout(&mut self, naming: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.naming_layout = naming;
        self.filter_files("", cx);
        self.state.update(cx, |state, cx| {
            state.set_placeholder(
                if naming {
                    NAME_LAYOUT_PLACEHOLDER
                } else {
                    SEARCH_PLACEHOLDER
                },
                window,
                cx,
            );
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// Saves the layout under the name typed, if non-empty.
    fn submit_layout_name(&self, cx: &mut Context<Self>) {
        let name = self.typed(cx);
        if !name.is_empty() {
            cx.emit(Picked(Action::SaveLayout(name)));
        }
    }

    /// Escape with nothing typed, or a press outside: from naming a layout it goes back to
    /// searching and the palette stays. Returns whether the palette closes.
    pub fn back_out(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.naming_layout {
            self.set_naming_layout(false, window, cx);
            return false;
        }
        true
    }

    /// What is typed in the search field, trimmed.
    fn typed(&self, cx: &gpui::App) -> String {
        self.state.read(cx).value().trim().to_owned()
    }

    fn result(&self, i: usize, cx: &Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let Some(&path) = self.visible.get(i) else {
            return div().into_any_element();
        };
        let (group, label, hint) = if self.naming_layout {
            ("", format!("Save layout as “{}”", self.typed(cx)), None)
        } else if let Some(index) = item_at(&self.groups, path) {
            let item = &self.items[index];
            (
                self.groups[path.section].0.as_str(),
                item.label.clone(),
                item.hint.clone(),
            )
        } else if let Some(files) = &self.files {
            let file = &files.paths[self.matches[path.row]].0;
            (
                "Files",
                patchwork_ui::text::base_name(file).to_owned(),
                Some(patchwork_ui::text::dir_name(file).to_owned()),
            )
        } else {
            return div().into_any_element();
        };
        let header = !group.is_empty() && (i == 0 || self.visible[i - 1].section != path.section);
        div()
            .px_2()
            .when(header, |el| {
                el.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(group.to_owned()),
                )
            })
            .child(
                div()
                    .id(i)
                    .px_2()
                    .h_8()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .cursor_pointer()
                    .text_color(t.text)
                    .when(i == self.selected, |el| el.bg(t.accent.opacity(0.18)))
                    .hover(move |el| el.bg(t.accent.opacity(0.24)))
                    .child(row(label, hint, t.text_muted))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = i;
                        this.run_selected(window, cx);
                    })),
            )
            .into_any_element()
    }
}

fn filtered(groups: &[(String, Vec<usize>)], items: &[Item], query: &str) -> Vec<IndexPath> {
    let query = query.to_lowercase();
    let mut out = Vec::new();
    for (section, (name, indices)) in groups.iter().enumerate() {
        for (row, &index) in indices.iter().enumerate() {
            let item = &items[index];
            if !query.is_empty() {
                let text = format!(
                    "{name} {} {}",
                    item.label,
                    item.hint.as_deref().unwrap_or_default()
                )
                .to_lowercase();
                if !query.split_whitespace().all(|term| text.contains(term)) {
                    continue;
                }
            }
            out.push(IndexPath { section, row });
        }
    }
    out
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
                .min_w_0()
                .flex_shrink(1.)
                .max_w(gpui::relative(0.45))
                .truncate()
                .text_size(px(fs_xs()))
                .text_color(subtle)
                .child(hint)
        }))
}

/// The items' indexes by group, the groups in first-seen order and each group's items in theirs.
fn group_rows(items: &[Item]) -> Vec<(String, Vec<usize>)> {
    let mut groups = indexmap::IndexMap::<&str, Vec<usize>>::new();
    for (i, item) in items.iter().enumerate() {
        groups.entry(&item.group).or_default().push(i);
    }
    groups
        .into_iter()
        .map(|(name, rows)| (name.to_owned(), rows))
        .collect()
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
        let results = if self.visible.is_empty() {
            empty(
                if naming {
                    "Type a name for this layout"
                } else {
                    "No matches"
                },
                &t,
            )
            .into_any_element()
        } else {
            let height = (self.visible.len() as f32 * 48.)
                .min(f32::from(quilt::window_inner_size(window).height) * 0.6 - 96.)
                .max(48.);
            list(
                self.results.clone(),
                cx.processor(|this, i, _, cx| this.result(i, cx)),
            )
            .w_full()
            .h(px(height))
            .into_any_element()
        };
        let command = div()
            .flex()
            .flex_col()
            .rounded(px(patchwork_ui::radius_lg()))
            .bg(t.bg_elevated)
            .capture_action(cx.listener(|this, _: &Up, _, cx| this.step(true, cx)))
            .capture_action(cx.listener(|this, _: &Down, _, cx| this.step(false, cx)))
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && !this.typed(cx).is_empty() {
                    this.state.update(cx, |s, cx| s.set_value("", window, cx));
                    cx.stop_propagation();
                }
            }))
            .child(
                div().p_2().child(
                    Input::new(&self.state)
                        .appearance(false)
                        .bg(t.bg_input)
                        .rounded(px(patchwork_ui::radius())),
                ),
            )
            .child(results)
            .child({
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .min_h_9()
                    .py_1p5()
                    .items_center()
                    .gap_x_4()
                    .gap_y_1()
                    .px_5()
                    .border_t_1()
                    .border_color(t.border)
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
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
            .id("palette")
            .aria_label("Command palette")
            .child(command)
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
