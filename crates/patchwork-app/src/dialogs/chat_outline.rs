use gpui::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui::{
    Entity, EventEmitter, FocusHandle, Focusable, FontWeight, SharedString, Subscription, Window,
    div, prelude::*, px,
};
use patchwork_services::core::chats::{Chat, Message, Role};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::text::display_title;
use patchwork_ui::{fs_md, fs_sm, fs_xs, radius, radius_sm, roomy, theme};

pub(crate) const WIDTH: f32 = 600.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Prompts,
    Changes,
    Errors,
}

impl Filter {
    const ALL: [Self; 4] = [Self::All, Self::Prompts, Self::Changes, Self::Errors];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Prompts => "Prompts",
            Self::Changes => "Changes",
            Self::Errors => "Errors",
        }
    }
}

#[derive(Debug, Clone)]
struct OutlineItem {
    row: usize,
    is_user: bool,
    has_changes: bool,
    has_error: bool,
    title: String,
    meta: String,
    search_blob: String,
}

#[derive(Debug, Clone)]
pub(crate) enum OutlineEvent {
    Jump(usize),
    Close,
}

pub(crate) struct ChatOutlineDialog {
    chat_title: String,
    items: Vec<OutlineItem>,
    filter: Filter,
    selected: usize,
    search: Entity<InputState>,
    _search_sub: Subscription,
    focus: FocusHandle,
}

impl EventEmitter<OutlineEvent> for ChatOutlineDialog {}

impl Focusable for ChatOutlineDialog {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl ChatOutlineDialog {
    pub(crate) fn new(chat: &Chat, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter turns…"));
        let search_sub =
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        this.selected = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.confirm(cx);
                    }
                    _ => {}
                },
            );
        Self {
            chat_title: display_title(&chat.title),
            items: collect_items(chat),
            filter: Filter::All,
            selected: 0,
            search,
            _search_sub: search_sub,
            focus: cx.focus_handle(),
        }
    }

    pub(crate) fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.search.focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn visible_indices(&self, cx: &gpui::App) -> Vec<usize> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let kind_ok = match self.filter {
                    Filter::All => true,
                    Filter::Prompts => item.is_user,
                    Filter::Changes => item.has_changes,
                    Filter::Errors => item.has_error,
                };
                if !kind_ok {
                    return false;
                }
                query.is_empty() || item.search_blob.contains(&query)
            })
            .map(|(ix, _)| ix)
            .collect()
    }

    fn count_for(&self, filter: Filter) -> usize {
        self.items
            .iter()
            .filter(|item| match filter {
                Filter::All => true,
                Filter::Prompts => item.is_user,
                Filter::Changes => item.has_changes,
                Filter::Errors => item.has_error,
            })
            .count()
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.visible_indices(cx).len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = if delta < 0 {
            self.selected.checked_sub(1).unwrap_or(len - 1)
        } else {
            (self.selected + 1) % len
        };
        self.selected = next;
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible_indices(cx);
        let Some(&ix) = visible.get(self.selected).or_else(|| visible.first()) else {
            return;
        };
        if let Some(item) = self.items.get(ix) {
            cx.emit(OutlineEvent::Jump(item.row));
        }
    }
}

fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut chars = line.chars();
    let preview: String = chars.by_ref().take(120).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

fn files_summary(files: &[String]) -> String {
    match files.len() {
        0 => String::new(),
        1 => files[0].clone(),
        2 => format!("{}, {}", files[0], files[1]),
        n => format!("{}, {} +{} more", files[0], files[1], n - 2),
    }
}

fn build_item(row: usize, turn: usize, msg: &Message) -> Option<OutlineItem> {
    let is_user = msg.role == Role::User;
    let has_changes = !msg.files.is_empty();
    let error = msg
        .error
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty());
    let has_error = error.is_some();

    if !is_user && !has_changes && !has_error {
        return None;
    }

    let title = if is_user {
        let line = first_line(&msg.text);
        if line.is_empty() {
            if msg.attachments.is_empty() {
                format!("Turn {turn}")
            } else {
                let names = msg
                    .attachments
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Attached {names}")
            }
        } else {
            line
        }
    } else if let Some(err) = error {
        first_line(err)
    } else {
        files_summary(&msg.files)
    };

    let mut meta_parts = Vec::new();
    meta_parts.push(format!("Turn {turn}"));
    if is_user {
        meta_parts.push("Prompt".into());
        if !msg.attachments.is_empty() {
            let count = msg.attachments.len();
            meta_parts.push(if count == 1 {
                "1 attachment".into()
            } else {
                format!("{count} attachments")
            });
        }
    } else {
        if has_changes {
            let count = msg.files.len();
            meta_parts.push(if count == 1 {
                "1 file changed".into()
            } else {
                format!("{count} files changed")
            });
        }
        if has_error {
            meta_parts.push("Error".into());
        }
    }

    let meta = meta_parts.join(" · ");
    let search_blob = format!(
        "{} {} {} {}",
        title,
        meta,
        msg.files.join(" "),
        error.unwrap_or_default()
    )
    .to_lowercase();

    Some(OutlineItem {
        row,
        is_user,
        has_changes,
        has_error,
        title,
        meta,
        search_blob,
    })
}

fn collect_items(chat: &Chat) -> Vec<OutlineItem> {
    let mut items = Vec::new();
    let mut turn = 0usize;
    for (row, msg) in chat.messages.iter().filter(|m| !m.queued).enumerate() {
        if msg.role == Role::User {
            turn += 1;
        }
        let current_turn = turn.max(1);
        if let Some(item) = build_item(row, current_turn, msg) {
            items.push(item);
        }
    }
    items
}

impl Render for ChatOutlineDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let visible = self.visible_indices(cx);
        let selected = if visible.is_empty() {
            0
        } else {
            self.selected.min(visible.len() - 1)
        };

        let tabs = div()
            .flex()
            .items_center()
            .gap_1()
            .children(Filter::ALL.into_iter().map(|filter| {
                let active = self.filter == filter;
                let count = self.count_for(filter);
                let label = format!("{} {count}", filter.label());
                div()
                    .id(SharedString::from(format!(
                        "outline-filter-{}",
                        filter.label()
                    )))
                    .px_2p5()
                    .py_1()
                    .rounded(px(radius_sm()))
                    .cursor_pointer()
                    .text_size(px(fs_xs()))
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active { t.text } else { t.text_muted })
                    .when(active, |d| d.bg(t.bg_hover))
                    .hover(|s| s.bg(t.bg_hover).text_color(t.text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = filter;
                        this.selected = 0;
                        cx.notify();
                    }))
                    .child(label)
            }));

        let list = if visible.is_empty() {
            div()
                .px_4()
                .py_8()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("No matching turns in this conversation")
                .into_any_element()
        } else {
            div()
                .id("chat-outline-list")
                .flex_1()
                .min_h_0()
                .max_h(px(360.))
                .overflow_y_scroll()
                .px_2()
                .pb_2()
                .flex()
                .flex_col()
                .gap_0p5()
                .children(visible.iter().enumerate().map(|(pos, &ix)| {
                    let item = &self.items[ix];
                    let row = item.row;
                    let is_selected = pos == selected;
                    let kind_icon = if item.has_error {
                        IconName::WarningFill
                    } else if item.has_changes {
                        IconName::FileText
                    } else {
                        IconName::Chats
                    };
                    let icon_color = if item.has_error {
                        t.danger
                    } else {
                        t.text_muted
                    };
                    div()
                        .id(SharedString::from(format!("outline-row-{row}")))
                        .px_3()
                        .py_2()
                        .rounded(px(radius_sm()))
                        .cursor_pointer()
                        .flex()
                        .items_start()
                        .gap_2p5()
                        .when(is_selected, |d| d.bg(t.bg_hover))
                        .hover(|s| s.bg(t.bg_hover))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(OutlineEvent::Jump(row));
                        }))
                        .child(
                            div()
                                .pt(px(2.))
                                .text_color(icon_color)
                                .child(icon(kind_icon, 14.)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_size(px(fs_sm()))
                                        .text_color(t.text)
                                        .font_weight(if item.is_user {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .truncate()
                                        .child(item.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(fs_xs()))
                                        .text_color(if item.has_error {
                                            t.danger
                                        } else {
                                            t.text_muted
                                        })
                                        .truncate()
                                        .child(item.meta.clone()),
                                ),
                        )
                }))
                .into_any_element()
        };

        div()
            .track_focus(&self.focus)
            .w(px(WIDTH))
            .bg(t.bg_elevated)
            .rounded(px(radius()))
            .overflow_hidden()
            .flex()
            .flex_col()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|_, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    cx.emit(OutlineEvent::Close);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .px(px(roomy(16.)))
                    .pt(px(roomy(14.)))
                    .pb_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text)
                            .truncate()
                            .child(format!("Outline: {}", self.chat_title)),
                    ),
            )
            .child(
                div().px(px(roomy(16.))).pb_2().child(
                    Input::new(&self.search)
                        .prefix(
                            div()
                                .text_color(t.text_subtle)
                                .child(icon(IconName::MagnifyingGlass, 14.)),
                        )
                        .aria_label("Filter conversation outline"),
                ),
            )
            .child(div().px(px(roomy(16.))).pb_2().child(tabs))
            .child(list)
    }
}
