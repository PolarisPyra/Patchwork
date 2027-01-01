use std::collections::HashSet;

use quilt::button::ButtonVariants as _;
use patchwork_ui::editor::{Input, InputEvent, TextArea};
use quilt::ScrollableElement as _;
use gpui::{
    Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    ScrollHandle, SharedString, Window, div, prelude::*, px,
};
use patchwork_client::AppState;
use patchwork_services::core::chats::{Attachment, Role};
use patchwork_ui::text::display_title;
use patchwork_ui::{button, fs_md, fs_sm, fs_xs, radius, radius_sm, theme};

#[derive(Debug, Clone)]
pub(crate) struct HistoryEntry {
    pub(crate) text: String,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) chat_title: String,
    pub(crate) in_current_chat: bool,
    pub(crate) created_at: u64,
}

#[derive(Debug, Clone)]
pub(crate) enum PromptHistoryEvent {
    Replace(String, Vec<Attachment>),
    Append(String),
    Close,
}

pub(crate) struct PromptHistoryDialog {
    entries: Vec<HistoryEntry>,
    search: Entity<TextArea>,
    only_current: bool,
    selected: usize,
    scroll: ScrollHandle,
    preview_scroll: ScrollHandle,
    focus: FocusHandle,
}

impl std::fmt::Debug for PromptHistoryDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PromptHistoryDialog")
            .field("entries", &self.entries.len())
            .field("only_current", &self.only_current)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<PromptHistoryEvent> for PromptHistoryDialog {}

impl Focusable for PromptHistoryDialog {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PromptHistoryDialog {
    pub(crate) fn new(
        current_chat_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entries = collect_entries(current_chat_id, cx);
        let search = cx.new(|cx| TextArea::input(cx).placeholder("Search sent prompts…"));
        cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.confirm(false, cx),
            },
        )
        .detach();
        Self {
            entries,
            search,
            only_current: false,
            selected: 0,
            scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        }
    }

    pub(crate) fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    fn filtered(&self, cx: &gpui::App) -> Vec<usize> {
        let query = self.search.read(cx).value().trim().to_ascii_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| !self.only_current || entry.in_current_chat)
            .filter(|(_, entry)| {
                query.is_empty()
                    || entry.text.to_ascii_lowercase().contains(&query)
                    || entry.chat_title.to_ascii_lowercase().contains(&query)
            })
            .map(|(ix, _)| ix)
            .collect()
    }

    fn confirm(&mut self, append: bool, cx: &mut Context<Self>) {
        let indices = self.filtered(cx);
        let Some(&ix) = indices.get(self.selected).or_else(|| indices.first()) else {
            return;
        };
        let entry = &self.entries[ix];
        if append {
            cx.emit(PromptHistoryEvent::Append(entry.text.clone()));
        } else {
            cx.emit(PromptHistoryEvent::Replace(
                entry.text.clone(),
                entry.attachments.clone(),
            ));
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.filtered(cx).len();
        if count == 0 {
            self.selected = 0;
            return;
        }
        let next = self
            .selected
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
        if next != self.selected {
            self.selected = next;
            self.scroll.scroll_to_item(next);
            cx.notify();
        }
    }
}

fn collect_entries(current_chat_id: Option<&str>, cx: &gpui::App) -> Vec<HistoryEntry> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let state = AppState::get(cx);
    let mut chats: Vec<_> = state.chats.iter().collect();
    chats.sort_by(|a, b| {
        let a_cur = current_chat_id == Some(a.id.as_str());
        let b_cur = current_chat_id == Some(b.id.as_str());
        b_cur
            .cmp(&a_cur)
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    'chats: for chat in chats {
        let in_current = current_chat_id == Some(chat.id.as_str());
        let title = display_title(chat.title.trim());
        for message in chat.messages.iter().rev() {
            if message.role != Role::User {
                continue;
            }
            // The files the app names in the text for the agent show as the entry's attachments.
            let (said, named) = crate::chat::transcript::user_message::attached_for_agent(message);
            let text = patchwork_ui::chat::image_markdown::without_image_markdown(&said)
                .trim()
                .to_string();
            if text.is_empty() {
                continue;
            }
            if !seen.insert(text.clone()) {
                continue;
            }
            entries.push(HistoryEntry {
                text,
                attachments: message.attachments.iter().cloned().chain(named).collect(),
                chat_title: title.clone(),
                in_current_chat: in_current,
                created_at: message.created_at,
            });
            if entries.len() >= 200 {
                break 'chats;
            }
        }
    }
    entries.sort_by(|a, b| {
        b.in_current_chat
            .cmp(&a.in_current_chat)
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    entries
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or(text)
        .to_string()
}

impl Render for PromptHistoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let pane_h = (f32::from(quilt::window_inner_size(window).height) * 0.45).clamp(140., 320.);
        let indices = self.filtered(cx);
        let active_pos = self.selected.min(indices.len().saturating_sub(1));
        let active_entry = indices.get(active_pos).map(|&ix| self.entries[ix].clone());

        let scope_btn =
            |id: &'static str, label: &'static str, active: bool, only_current: bool| {
                button(id)
                    .ghost()
                    .h_7()
                    .px_2p5()
                    .rounded(px(radius_sm()))
                    .when(active, |b| b.bg(t.bg_hover))
                    .text_size(px(fs_sm()))
                    .text_color(if active { t.text } else { t.text_muted })
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.only_current = only_current;
                        this.selected = 0;
                        cx.notify();
                    }))
            };

        let mut list = div()
            .id("prompt-history-list")
            .flex_1()
            .min_w_0()
            .h(px(pane_h))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap_0p5()
            .pr_2();

        if indices.is_empty() {
            list = list.child(
                div()
                    .py_8()
                    .text_center()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child("No matching prompts"),
            );
        } else {
            for (pos, &ix) in indices.iter().enumerate() {
                let entry = &self.entries[ix];
                let selected = pos == active_pos;
                let preview = first_line(&entry.text);
                let meta = if entry.in_current_chat {
                    "This chat".to_string()
                } else {
                    entry.chat_title.clone()
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("history-row-{ix}")))
                        .px_2p5()
                        .py_2()
                        .rounded(px(radius()))
                        .cursor_pointer()
                        .when(selected, |d| d.bg(t.bg_hover))
                        .hover(|d| d.bg(t.bg_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                this.selected = pos;
                                if event.click_count >= 2 {
                                    this.confirm(false, cx);
                                } else {
                                    cx.notify();
                                }
                            }),
                        )
                        .child(
                            div()
                                .text_size(px(fs_sm()))
                                .text_color(t.text)
                                .truncate()
                                .child(preview),
                        )
                        .child(
                            div()
                                .mt_0p5()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_muted)
                                .truncate()
                                .child(meta),
                        ),
                );
            }
        }

        let preview = div()
            .id("prompt-history-preview")
            .flex_1()
            .min_w(px(180.))
            .max_w(px(300.))
            .h(px(pane_h))
            .rounded(px(radius()))
            .bg(t.bg_panel)
            .p_3()
            .overflow_y_scroll()
            .track_scroll(&self.preview_scroll)
            .child(match &active_entry {
                Some(entry) => div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text)
                    .whitespace_normal()
                    .child(entry.text.clone()),
                None => div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child("Select a prompt to preview"),
            });

        let has_selection = active_entry.is_some();
        let copy_text = active_entry.as_ref().map(|e| e.text.clone());

        div()
            .id("prompt-history-dialog")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "up" => {
                        this.step(-1, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.step(1, cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        cx.emit(PromptHistoryEvent::Close);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text)
                            .child("Prompt history"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(scope_btn(
                                "history-scope-all",
                                "All",
                                !self.only_current,
                                false,
                            ))
                            .child(scope_btn(
                                "history-scope-chat",
                                "This chat",
                                self.only_current,
                                true,
                            )),
                    ),
            )
            .child(Input::new(&self.search))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w(px(180.))
                            .child(list)
                            .vertical_scrollbar(&self.scroll),
                    )
                    .child(preview),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .when_some(copy_text, |row, text| {
                        row.child(button("history-copy").ghost().label("Copy").on_click(
                            move |_, _, cx| {
                                patchwork_clipboard::write_text(text.clone(), cx);
                            },
                        ))
                    })
                    .when(has_selection, |row| {
                        row.child(
                            button("history-append")
                                .ghost()
                                .label("Append")
                                .on_click(cx.listener(|this, _, _, cx| this.confirm(true, cx))),
                        )
                        .child(
                            button("history-use")
                                .primary()
                                .label("Use prompt")
                                .on_click(cx.listener(|this, _, _, cx| this.confirm(false, cx))),
                        )
                    }),
            )
    }
}
