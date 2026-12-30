use std::cmp::Reverse;
use std::collections::HashMap;

use patchwork_ui::editor::{Input, InputEvent, TextArea, Down, Up};
use gpui::{
    App, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, MouseButton, ScrollHandle,
    Window, div, prelude::*, px,
};
use patchwork_client::AppState;
use patchwork_domain::chats::{ApprovalStatus, Standing};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::text::display_title;
use patchwork_ui::{fs_sm, fs_xs, radius, radius_sm, roomy, theme};

pub(crate) const WIDTH: f32 = 620.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttentionKind {
    Permission,
    Question,
    Failed,
    Ready,
}

impl AttentionKind {
    fn rank(self) -> u8 {
        match self {
            Self::Permission => 0,
            Self::Question => 1,
            Self::Failed => 2,
            Self::Ready => 3,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Permission => "Approval",
            Self::Question => "Question",
            Self::Failed => "Failed",
            Self::Ready => "Ready",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterTab {
    All,
    Permission,
    Question,
    Failed,
    Ready,
}

impl FilterTab {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Permission,
        Self::Question,
        Self::Failed,
        Self::Ready,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Permission => "Approvals",
            Self::Question => "Questions",
            Self::Failed => "Failed",
            Self::Ready => "Ready",
        }
    }

    fn matches(self, kind: AttentionKind) -> bool {
        match self {
            Self::All => true,
            Self::Permission => kind == AttentionKind::Permission,
            Self::Question => kind == AttentionKind::Question,
            Self::Failed => kind == AttentionKind::Failed,
            Self::Ready => kind == AttentionKind::Ready,
        }
    }
}

#[derive(Clone)]
struct AttentionItem {
    chat_id: String,
    title: String,
    project: Option<String>,
    summary: String,
    kind: AttentionKind,
    approval_id: Option<String>,
    at: u64,
}

pub(crate) enum AttentionInboxEvent {
    OpenChat(String),
    RespondApproval {
        chat_id: String,
        approval_id: String,
        allow: bool,
    },
}

pub(crate) struct AttentionInboxDialog {
    items: Vec<AttentionItem>,
    filtered: Vec<usize>,
    filter: FilterTab,
    selected: usize,
    search: Entity<TextArea>,
    scroll: ScrollHandle,
}

impl EventEmitter<AttentionInboxEvent> for AttentionInboxDialog {}

impl Focusable for AttentionInboxDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }
}

impl AttentionInboxDialog {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextArea::input(cx).placeholder("Filter attention items"));
        cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.rebuild_filter(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_selected(cx);
                }
            },
        )
        .detach();
        let items = collect_items(cx);
        let mut dialog = Self {
            items,
            filtered: Vec::new(),
            filter: FilterTab::All,
            selected: 0,
            search,
            scroll: ScrollHandle::new(),
        };
        dialog.rebuild_filter(cx);
        dialog
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.items = collect_items(cx);
        self.rebuild_filter(cx);
        cx.notify();
    }

    fn count_for(&self, tab: FilterTab) -> usize {
        self.items
            .iter()
            .filter(|item| tab.matches(item.kind))
            .count()
    }

    fn rebuild_filter(&mut self, cx: &App) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        self.filtered = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.filter.matches(item.kind))
            .filter(|(_, item)| {
                if terms.is_empty() {
                    return true;
                }
                let haystack = format!(
                    "{} {} {} {}",
                    item.title,
                    item.project.as_deref().unwrap_or_default(),
                    item.summary,
                    item.kind.label()
                )
                .to_lowercase();
                terms.iter().all(|term| haystack.contains(term))
            })
            .map(|(idx, _)| idx)
            .collect();
        if self.filtered.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.filtered.len() {
            self.selected = self.filtered.len() - 1;
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn confirm_selected(&mut self, cx: &mut Context<Self>) {
        let Some(&idx) = self.filtered.get(self.selected) else {
            return;
        };
        cx.emit(AttentionInboxEvent::OpenChat(
            self.items[idx].chat_id.clone(),
        ));
    }
}

fn collect_items(cx: &App) -> Vec<AttentionItem> {
    let state = AppState::get(cx);
    let projects: HashMap<&str, &str> = state
        .settings
        .projects
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();
    let mut items = Vec::new();
    for chat in state.chats.iter() {
        if chat.archived_at.is_some() {
            continue;
        }
        let pending_approval = chat.messages.iter().find_map(|m| {
            let streaming = m.is_streaming();
            m.approvals
                .iter()
                .find(|a| a.status == ApprovalStatus::Pending && (streaming || a.by_message))
        });
        if pending_approval.is_none() && chat.parent.is_some() {
            continue;
        }
        let project = chat
            .project_id
            .as_deref()
            .and_then(|id| projects.get(id).copied())
            .map(str::to_string);
        let title = display_title(&chat.title);
        let at = chat
            .messages
            .last()
            .map_or(chat.created_at, |m| m.created_at);

        if let Some(approval) = pending_approval {
            if !approval.questions.is_empty() || approval.secret.is_some() {
                let summary = approval.questions.first().map_or_else(
                    || approval.title.clone(),
                    |q| {
                        if q.header.is_empty() {
                            approval.title.clone()
                        } else {
                            format!("Question: {}", q.header)
                        }
                    },
                );
                items.push(AttentionItem {
                    chat_id: chat.id.clone(),
                    title,
                    project,
                    summary,
                    kind: AttentionKind::Question,
                    approval_id: None,
                    at,
                });
            } else {
                let summary = if approval.detail.trim().is_empty() {
                    approval.title.clone()
                } else {
                    format!(
                        "{}: {}",
                        approval.title,
                        approval.detail.lines().next().unwrap_or_default()
                    )
                };
                items.push(AttentionItem {
                    chat_id: chat.id.clone(),
                    title,
                    project,
                    summary,
                    kind: AttentionKind::Permission,
                    approval_id: Some(approval.id.clone()),
                    at,
                });
            }
        } else if chat.standing() == Standing::Failed {
            items.push(AttentionItem {
                chat_id: chat.id.clone(),
                title,
                project,
                summary: "Last turn failed".to_string(),
                kind: AttentionKind::Failed,
                approval_id: None,
                at,
            });
        } else if chat.unread {
            items.push(AttentionItem {
                chat_id: chat.id.clone(),
                title,
                project,
                summary: "Unread response ready for review".to_string(),
                kind: AttentionKind::Ready,
                approval_id: None,
                at,
            });
        }
    }
    items.sort_by_key(|item| (item.kind.rank(), Reverse(item.at)));
    items
}

impl Render for AttentionInboxDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let pad = roomy(12.);
        let list_max_h =
            (f32::from(quilt::window_inner_size(window).height) * 0.5).clamp(140., 380.);

        let tabs = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .px(px(pad))
            .pb(px(8.))
            .children(FilterTab::ALL.into_iter().map(|tab| {
                let active = self.filter == tab;
                let count = self.count_for(tab);
                let label = if count > 0 {
                    format!("{} ({count})", tab.label())
                } else {
                    tab.label().to_string()
                };
                div()
                    .id(("attention-tab", tab as usize))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(radius_sm()))
                    .cursor_pointer()
                    .text_size(px(fs_xs()))
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .when(active, |d| d.bg(t.bg_hover).text_color(t.text))
                    .when(!active, |d| {
                        d.text_color(t.text_muted)
                            .hover(move |s| s.text_color(t.text))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = tab;
                        this.rebuild_filter(cx);
                        cx.notify();
                    }))
                    .child(label)
            }));

        let list_body = if self.filtered.is_empty() {
            div()
                .px(px(pad + 6.))
                .py(px(pad * 2.))
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("Nothing needs attention right now")
                .into_any_element()
        } else {
            let mut list = div()
                .id("attention-inbox-list")
                .flex()
                .flex_col()
                .gap(px(4.))
                .max_h(px(list_max_h))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .px(px(pad - 2.))
                .pb(px(pad - 2.));

            for (pos, &idx) in self.filtered.iter().enumerate() {
                let item = &self.items[idx];
                let highlighted = pos == self.selected;
                let chat_id = item.chat_id.clone();
                let open_id = item.chat_id.clone();
                let status_color = match item.kind {
                    AttentionKind::Permission => t.warning,
                    AttentionKind::Question => t.accent_text,
                    AttentionKind::Failed => t.danger,
                    AttentionKind::Ready => t.text_muted,
                };
                let status_icon = match item.kind {
                    AttentionKind::Permission => IconName::Warning,
                    AttentionKind::Question => IconName::ChatCircle,
                    AttentionKind::Failed => IconName::WarningFill,
                    AttentionKind::Ready => IconName::Check,
                };
                let meta = match &item.project {
                    Some(project) => format!("{project} · {}", item.kind.label()),
                    None => item.kind.label().to_string(),
                };
                let inline_actions = item.approval_id.clone().map(|approval_id| {
                    let allow_chat = chat_id.clone();
                    let allow_id = approval_id.clone();
                    let deny_chat = chat_id.clone();
                    let deny_id = approval_id;
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_none()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            patchwork_ui::action_button(("attention-deny", idx))
                                .label("Deny")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(AttentionInboxEvent::RespondApproval {
                                        chat_id: deny_chat.clone(),
                                        approval_id: deny_id.clone(),
                                        allow: false,
                                    });
                                })),
                        )
                        .child(
                            patchwork_ui::action_button(("attention-allow", idx))
                                .label("Allow")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(AttentionInboxEvent::RespondApproval {
                                        chat_id: allow_chat.clone(),
                                        approval_id: allow_id.clone(),
                                        allow: true,
                                    });
                                })),
                        )
                });

                list = list.child(
                    div()
                        .id(("attention-inbox-row", idx))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x(px(10.))
                        .gap_y(px(6.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(radius()))
                        .cursor_pointer()
                        .when(highlighted, |d| d.bg(t.bg_hover))
                        .hover(move |s| s.bg(t.bg_hover))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(AttentionInboxEvent::OpenChat(open_id.clone()));
                        }))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .pt(px(2.))
                                        .flex_none()
                                        .text_color(status_color)
                                        .child(icon(status_icon, 14.)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .text_size(px(fs_sm()))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(t.text)
                                                        .truncate()
                                                        .child(item.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_shrink(1.)
                                                        .truncate()
                                                        .text_size(px(fs_xs()))
                                                        .text_color(t.text_muted)
                                                        .child(meta),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(fs_xs()))
                                                .text_color(t.text_muted)
                                                .truncate()
                                                .child(item.summary.clone()),
                                        ),
                                ),
                        )
                        .children(inline_actions),
                );
            }
            list.into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .w_full()
            .bg(t.bg_elevated)
            .capture_action(cx.listener(|this, _: &Up, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Down, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .child(
                div().p(px(pad)).child(
                    Input::new(&self.search)
                        .prefix(
                            div()
                                .text_color(t.text_subtle)
                                .child(icon(IconName::MagnifyingGlass, 14.)),
                        )
                        .aria_label("Filter attention items"),
                ),
            )
            .child(tabs)
            .child(list_body)
    }
}
