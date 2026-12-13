//! Search: actions, then every chat and task by project, then the projects, filtered by what is
//! typed. gpui-kit's command palette draws it inside a gpui-kit dialog, which the window opens:
//! Up and Down move through the rows, Enter runs one, Escape clears what is typed and then closes
//! it, and a press outside closes it.

use gpui::component::ActiveTheme as _;
use gpui::component::IndexPath;
use gpui::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::kbd::Kbd;
use gpui::{
    Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Keystroke, WeakEntity, Window, div,
    prelude::*, px,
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

impl EventEmitter<Picked> for Palette {}

impl Palette {
    /// The palette over `items`. The window focuses it once its dialog is open, so the dialog
    /// keeps what had focus before to give back.
    pub fn new(items: Vec<Item>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        Self {
            files: None,
            matches: Vec::new(),
            groups: group_rows(&items),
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
        if let Some(index) = &self.files {
            self.matches = index.matching(query);
            cx.notify();
        }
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
        self.matches.clear();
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
                        let muted = t.text_muted;
                        CommandItem::new()
                            .label(label.clone())
                            .keywords(std::iter::once(name.clone()).chain(hint.clone()))
                            .child(move |_, _| row(label.clone(), hint.clone(), muted))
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
            let filter = this.clone();
            let mut groups = self.command_groups(&t);
            if let Some(index) = &self.files
                && !self.matches.is_empty()
            {
                groups.push(
                    CommandGroup::new()
                        .label("Files")
                        .items(self.matches.iter().map(|&i| {
                            let path = &index.paths[i].0;
                            let name = patchwork_ui::text::base_name(path).to_owned();
                            let dir = patchwork_ui::text::dir_name(path).to_owned();
                            CommandItem::new().label(path.clone()).child(move |_, _| {
                                row(name.clone(), Some(dir.clone()), t.text_muted)
                            })
                        })),
                );
            }
            groups
                .into_iter()
                .fold(Command::new(&self.state), Command::group)
                .placeholder(SEARCH_PLACEHOLDER)
                .on_query(move |query, _, cx| {
                    let _ = filter.update(cx, |this, cx| this.filter_files(query, cx));
                })
                .on_confirm(move |path, window, cx| {
                    let _ = then.update(cx, |this, cx| this.confirm(path, window, cx));
                })
                .empty(|_, _, cx| empty("No matches", theme(cx)))
        };
        let viewport = window.viewport_size();
        let command = command
            .bordered(false)
            // The dialog rounds its corners but clips to a rectangle, so the palette rounds its own
            // fill to match; its rows round concentric with it.
            .rounded(cx.theme().radius_lg)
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
