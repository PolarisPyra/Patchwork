//! The rows of the sidebar's tree: a chat's row and its indent guides.

use gpui::{
    AnyElement, App, ClickEvent, Div, DragMoveEvent, ElementId, FontWeight, Role, SharedString,
    Stateful, Window, div, prelude::*, px,
};
use patchwork_domain::chats::{ApprovalStatus, Chat, Standing};
use patchwork_client::local::core::gateway::{ChatApps, Platform, Presence};
use patchwork_client::local::core::worktree::WorktreeMark;
use patchwork_client::AppState;
use patchwork_services::platform::now_ms;
use patchwork_ui::chat::{chat_drag::ChatDrag, chat_drag::ChatGhost};
use quilt::button::{Button, ButtonVariants as _};
use quilt::ShimmerText;
use std::sync::Arc;
use std::time::Duration;
use patchwork_ui::text::{display_title, format_relative};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_sm, radius_sm, tabular_figures, theme};

use crate::sidebar::{Row, Sidebar};

/// The scrollbar's gutter at the tree's right edge, which its thumb sits in.
pub(crate) const TREE_GUTTER: f32 = 10.;
pub(crate) const TREE_ROW_H: f32 = 28.;

/// The line from a project's or folder's chevron down through its rows, shown while the tree is
/// hovered.
pub(crate) fn indent_guide(left: f32, t: &Theme) -> Div {
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(left))
        .w(px(1.))
        .invisible()
        .group_hover("tree", gpui::Styled::visible)
        .bg(t.border_strong)
}

/// A project or folder row.
pub(crate) fn tree_row(
    id: SharedString,
    name: String,
    level: usize,
    open: bool,
    picked: bool,
    t: &Theme,
) -> Stateful<Div> {
    let hover = if picked {
        t.tree_selected
    } else {
        t.tree_hover
    };
    plain_tree_row(id, name, level, open, picked, t).hover(move |s| s.bg(hover))
}

pub(crate) fn plain_tree_row(
    id: SharedString,
    name: String,
    level: usize,
    open: bool,
    picked: bool,
    t: &Theme,
) -> Stateful<Div> {
    let fill = if picked {
        t.bg_accent_soft
    } else {
        gpui::transparent_black()
    };
    div()
        .id(id)
        .role(Role::TreeItem)
        .aria_level(level)
        .aria_label(name)
        .aria_expanded(open)
        .aria_selected(picked)
        .relative()
        .mx_2()
        .mb_0p5()
        .h(px(patchwork_ui::roomy(TREE_ROW_H)))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(radius_sm()))
        .pr_1p5()
        .text_color(t.text)
        .bg(fill)
        .cursor_pointer()
}

/// The small + a project or folder row starts a task with.
pub(crate) fn plus_button(id: &str, label: String) -> Button {
    patchwork_ui::button(SharedString::from(format!("reveal:{id}")))
        .ghost()
        .size_6()
        .p_0()
        .icon(IconName::Plus)
        .accessibility_label(label)
        .flex_none()
        .tab_stop(false)
}

/// A 24px icon button a row shows while hovered.
pub(crate) fn reveal_button(id: &str, label: String, name: IconName, t: &Theme) -> Button {
    patchwork_ui::button(SharedString::from(format!("reveal:{id}")))
        .ghost()
        .accessibility_label(label)
        .size_6()
        .p_0()
        .flex_none()
        .rounded(px(radius_sm()))
        .text_color(t.text_muted)
        .tab_stop(false)
        .child(icon(name, 17.))
}

/// The sidebar's mark on a task's worktree, and what it says. None for a worktree with nothing
/// to do.
fn worktree_mark(mark: WorktreeMark, t: &Theme) -> Option<(AnyElement, &'static str)> {
    let (label, color, name) = match mark {
        WorktreeMark::Unmerged => ("Unmerged changes", t.accent_text, IconName::GitPullRequest),
        WorktreeMark::OffBranch => ("Worktree on another branch", t.warning, IconName::Warning),
        WorktreeMark::Clean => return None,
    };
    let element = div()
        .id("worktree-mark")
        .role(Role::Image)
        .aria_label(label)
        .flex_none()
        .flex()
        .items_center()
        .text_color(color)
        .child(icon(name, 13.))
        .into_any_element();
    Some((element, label))
}

/// Whether the chat's last reply waits on the user to allow or deny a call.
pub(crate) fn waits_for_approval(th: &Chat) -> bool {
    th.messages.last().is_some_and(|m| {
        m.approvals
            .iter()
            .any(|a| a.status == ApprovalStatus::Pending)
    })
}

pub(crate) fn needs_attention(th: &Chat) -> bool {
    th.unread
        || waits_for_approval(th)
        || matches!(th.standing(), Standing::Waiting | Standing::Failed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowStatus {
    Waiting,
    Working,
    Failed,
    Unread,
    Idle,
}

impl RowStatus {
    pub(crate) fn of(th: &Chat, picked: bool) -> Self {
        if waits_for_approval(th) {
            Self::Waiting
        } else if th.is_replying() {
            Self::Working
        } else if th.unread && !picked && th.standing() == Standing::Failed {
            Self::Failed
        } else if th.unread && !picked {
            Self::Unread
        } else {
            Self::Idle
        }
    }

    pub(crate) fn highest(statuses: impl IntoIterator<Item = Self>) -> Self {
        let mut best = Self::Idle;
        for status in statuses {
            if status.rank() < best.rank() {
                best = status;
            }
        }
        best
    }

    const fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Working => 1,
            Self::Failed => 2,
            Self::Unread => 3,
            Self::Idle => 4,
        }
    }
}

pub(crate) fn working_shimmer(
    id: SharedString,
    title: String,
    base_color: gpui::Hsla,
    bold: bool,
    t: &Theme,
    cx: &gpui::App,
) -> ShimmerText {
    let color = if cx.reduce_motion() {
        t.accent_text
    } else if base_color == t.text {
        base_color.opacity(0.5)
    } else {
        base_color
    };
    ShimmerText::new(title)
        .id(id)
        .duration(Duration::from_millis(2500))
        .highlight_color(t.text)
        .spread(px(60.))
        .on_overlay()
        .min_w_0()
        .truncate()
        .text_color(color)
        .when(bold, |s| s.font_weight(FontWeight::BOLD))
}

/// A chat or task with its time, or what it is waiting on, and its agent's mark.
///
/// A row scrolled out of view is not built, unless the tree is about to scroll to it or its name
/// is being typed.
pub(crate) fn chat_row(
    w: &Sidebar,
    th: &Arc<Chat>,
    depth: usize,
    selected: Option<&str>,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let open = selected == Some(th.id.as_str());
    let target = Row::Chat(th.id.clone());
    if w.cursor_probe(&target).is_some() || w.renaming.as_ref().is_some_and(|r| r.row == target) {
        return built_chat_row(w, th, depth, open, cx).into_any_element();
    }
    let (sidebar, th) = (cx.weak_entity(), Arc::clone(th));
    patchwork_ui::row_in_view(move |_, cx| {
        sidebar
            .update(cx, |w, cx| {
                built_chat_row(w, &th, depth, open, cx).into_any_element()
            })
            .unwrap_or_else(|_| gpui::Empty.into_any_element())
    })
    .h(px(patchwork_ui::roomy(TREE_ROW_H)))
    .mb_0p5()
    .into_any_element()
}

fn built_chat_row(
    w: &Sidebar,
    th: &Chat,
    depth: usize,
    open: bool,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let t = *theme(cx);
    let target = Row::Chat(th.id.clone());
    let picked = open || w.is_picked(&target);
    let status = RowStatus::of(th, picked);
    let title = display_title(&th.title);
    let pl = match depth {
        0 => 10.,
        1 => 34.,
        _ => 50.,
    };
    let group = SharedString::from(format!("row:{}", th.id));
    let id = th.id.clone();
    let archive_id = th.id.clone();
    let (hovered, hover_id) = (
        w.hovered_row.as_deref() == Some(th.id.as_str()),
        th.id.clone(),
    );
    let show_actions =
        hovered || w.is_cursor(&target) || w.menu_row.as_deref() == Some(th.id.as_str());
    let (fill, hover) = if picked {
        (t.bg_accent_soft, t.tree_selected)
    } else if w.is_cursor(&target) {
        (t.tree_hover, t.tree_hover)
    } else {
        (gpui::transparent_black(), t.tree_hover)
    };
    let probe = w.cursor_probe(&target);
    let mark: Option<AnyElement> = if th.favorite {
        Some(
            icon(IconName::StarFill, 13.)
                .flex_none()
                .text_color(t.text_muted)
                .into_any_element(),
        )
    } else if th.pinned {
        Some(
            icon(IconName::PushPinFill, 13.)
                .flex_none()
                .text_color(t.text_muted)
                .into_any_element(),
        )
    } else {
        None
    };
    let at = th.messages.last().map_or(th.created_at, |m| m.created_at);
    let state = div()
        .h_5()
        .min_w_5()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(fs_sm()))
        .line_height(px(fs_sm()))
        .text_color(if hovered {
            t.text
        } else if picked {
            t.text_muted
        } else {
            t.text_subtle
        })
        .font_features(tabular_figures())
        .flex_none()
        .child(format_relative(at));
    let pick = target.clone();
    let renaming = w.rename_field(&target, cx);
    let drag = renaming.is_none().then(|| ChatDrag {
        chat: th.id.clone(),
        title: title.clone().into(),
    });
    let name = renaming.unwrap_or_else(|| match status {
        RowStatus::Working => working_shimmer(
            SharedString::from(format!("sidebar-working:{}", th.id)),
            title.clone(),
            if picked || hovered {
                t.text
            } else {
                t.text_muted
            },
            false,
            &t,
            cx,
        )
        .flex_1()
        .into_any_element(),
        RowStatus::Waiting => div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(t.warning)
            .font_weight(FontWeight::BOLD)
            .child(title.clone())
            .into_any_element(),
        RowStatus::Failed => div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(t.danger)
            .font_weight(FontWeight::BOLD)
            .child(title.clone())
            .into_any_element(),
        RowStatus::Unread => div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(t.success)
            .font_weight(FontWeight::BOLD)
            .child(title.clone())
            .into_any_element(),
        RowStatus::Idle => div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(if picked || hovered {
                t.text
            } else {
                t.text_muted
            })
            .child(title.clone())
            .into_any_element(),
    });
    let drop_here = w
        .task_drop
        .as_ref()
        .filter(|(id, _)| cx.has_active_drag() && *id == th.id)
        .map(|(_, after)| *after);
    let (drop_onto, line_id) = (th.id.clone(), th.id.clone());
    let worktree = w
        .host
        .worktree_mark(&th.id, cx)
        .and_then(|mark| worktree_mark(mark, &t));
    let has_draft = w.host.has_draft(&th.id, cx);
    let app_mark = chat_app_mark(AppState::get(cx).chat_apps.get(&th.id), &t, cx);
    // Built in one string: every row on screen says this each frame.
    let mut label = String::with_capacity(title.len() + 40);
    label.push_str(&title);
    if let Some((_, says)) = &worktree {
        label.push_str(", ");
        label.push_str(&says.to_lowercase());
    }
    if has_draft {
        label.push_str(", draft");
    }
    label.push_str(match status {
        RowStatus::Waiting => ", waiting for input",
        RowStatus::Working => ", working",
        RowStatus::Failed => ", failed",
        RowStatus::Unread => ", unread",
        RowStatus::Idle => "",
    });
    let label = SharedString::from(label);
    let archive = ArchiveButton {
        id: SharedString::from(format!("archive:{}", th.id)).into(),
        label: format!("Archive {title}").into(),
        row: group.clone(),
        resting: !show_actions,
        on_click: Box::new(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.archive(&archive_id, cx);
        })),
    };
    let row = div()
        .id(SharedString::from(format!("chat:{}", th.id)))
        .group(group)
        .role(Role::TreeItem)
        .aria_level(depth + 1)
        .aria_selected(picked)
        .aria_label(label)
        .h(px(patchwork_ui::roomy(TREE_ROW_H)))
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .mx_2()
        .mb_0p5()
        .pl(px(pl))
        .pr_1p5()
        .rounded(px(radius_sm()))
        .text_color(t.text)
        .bg(fill)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .relative()
        // Where a task dragged in the tree lands: the edge nearest the pointer.
        .when_some(drop_here, |row, after| {
            row.child(
                div()
                    .absolute()
                    .map(|line| {
                        if after {
                            line.bottom(px(-2.))
                        } else {
                            line.top(px(-2.))
                        }
                    })
                    .left_0()
                    .right_0()
                    .h_0p5()
                    .bg(t.accent),
            )
        })
        .on_drop(cx.listener(move |w, drag: &ChatDrag, window, cx| {
            window.refresh();
            w.drop_task_beside(&drag.chat, &drop_onto, cx);
        }))
        .on_drag_move::<ChatDrag>(
            cx.listener(move |w, e: &DragMoveEvent<ChatDrag>, window, cx| {
                let over = e.bounds.contains(&e.event.position);
                let fits = over
                    && AppState::get(cx)
                        .chats
                        .iter()
                        .find(|c| c.id == line_id)
                        .is_some_and(|c| w.can_drop_task(&e.drag(cx).chat, c, cx));
                let after = e.event.position.y >= e.bounds.center().y;
                let here = w.task_drop.as_ref().filter(|(id, _)| *id == line_id);
                if fits && here.is_none_or(|(_, side)| *side != after) {
                    w.task_drop = Some((line_id.clone(), after));
                    window.refresh();
                } else if !fits && here.is_some() {
                    w.task_drop = None;
                    window.refresh();
                }
            }),
        )
        .children(probe)
        .children(mark)
        .children(worktree.map(|(mark, _)| div().w(px(13.)).flex_none().child(mark)))
        .children(app_mark)
        .child(name)
        .child(
            div()
                .relative()
                .min_w_12()
                .h_5()
                .flex_none()
                .flex()
                .items_center()
                .justify_end()
                .when(!show_actions, |s| {
                    s.gap_1p5()
                        .when(has_draft, |s| {
                            s.child(
                                div()
                                    .flex_none()
                                    .text_size(px(patchwork_ui::fs_xs()))
                                    .text_color(t.accent_text)
                                    .child("Draft"),
                            )
                        })
                        .child(state)
                })
                .map(|s| {
                    if !show_actions {
                        return s.child(archive);
                    }
                    s.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .justify_end()
                            .child(w.menu_button(
                                &th.id,
                                target.clone(),
                                format!("Actions for {title}"),
                                &t,
                                cx,
                            ))
                            .child(archive),
                    )
                }),
        )
        // Dragged onto a pane, the task opens there as a tab, or in a new pane at its edge.
        .when_some(drag, |row, drag| {
            row.on_drag(drag, |drag, _, _, cx| {
                let title = drag.title.clone();
                cx.new(|_| ChatGhost::new(title))
            })
        })
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            let now = over.then(|| hover_id.clone());
            if *over || this.hovered_row.as_ref() == Some(&hover_id) {
                this.hovered_row = now;
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
            if !this.pick_row(&pick, e.modifiers(), cx) {
                this.open_chat(&id, cx);
            }
        }));
    w.with_menu(row, target, true, cx)
}

/// What archives a chat, shown while the pointer is over its row or it has the focus.
///
/// Every row has one, so that Tab and a screen reader reach it, but a row at rest shows nothing
/// there. It is a bare target until there is a button to see.
#[derive(IntoElement)]
struct ArchiveButton {
    id: ElementId,
    label: SharedString,
    /// The group of the row it is in.
    row: SharedString,
    /// Whether the row is at rest, with no other actions showing beside this one.
    resting: bool,
    on_click: OnClick,
}

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

impl RenderOnce for ArchiveButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        if self.resting && !focus.is_focused(window) {
            return div()
                .id(self.id)
                .role(Role::Button)
                .aria_label(self.label)
                .track_focus(&focus)
                .tab_index(0)
                .absolute()
                .top_0()
                .right_0()
                .size_5()
                .on_click(self.on_click)
                .into_any_element();
        }
        patchwork_ui::button(self.id)
            .text()
            .accessibility_label(self.label)
            .track_focus(&focus)
            .flex_none()
            .size_5()
            .p_0()
            .rounded(px(radius_sm()))
            .text_color(theme(cx).text_muted)
            .opacity(0.)
            .group_hover(self.row, |s| s.opacity(1.))
            .focus(|s| s.opacity(1.))
            .when(self.resting, |s| s.absolute().top_0().right_0())
            .child(icon(IconName::Archive, 15.))
            .on_click(self.on_click)
            .into_any_element()
    }
}

/// The logo of the chat app that is on a chat now, dimmed once it has gone unused a while.
fn chat_app_mark(apps: Option<&ChatApps>, t: &Theme, cx: &gpui::App) -> Option<AnyElement> {
    let apps = apps?;
    let platform = apps.conversations.first()?.platform;
    let mut names: Vec<&str> = apps
        .conversations
        .iter()
        .map(|b| b.platform.label())
        .collect();
    names.dedup();
    let presence = chat_app_presence(platform, apps.in_use(now_ms()), cx);
    let label = format!(
        "{} is on this chat, {}",
        names.join(", "),
        presence_word(presence)
    );
    Some(phone_mark("chat-app", label, presence, t))
}

/// How chat app `platform` shows: its connection, and whether a conversation used it lately.
pub(crate) fn chat_app_presence(platform: Platform, in_use: bool, cx: &gpui::App) -> Presence {
    AppState::get(cx)
        .chat_apps
        .status
        .iter()
        .find(|(p, _)| *p == platform)
        .map_or(Presence::Offline, |(_, status)| status.presence(in_use))
}

/// The word a screen reader says for `presence`.
pub(crate) fn presence_word(presence: Presence) -> &'static str {
    match presence {
        Presence::Online => "online",
        Presence::Away => "away",
        Presence::Offline => "offline",
    }
}

/// A mobile device in green when online, yellow when away and red when offline, named `label`.
pub(crate) fn phone_mark(
    id: &'static str,
    label: String,
    presence: Presence,
    t: &Theme,
) -> AnyElement {
    let colour = match presence {
        Presence::Online => t.success,
        Presence::Away => t.warning,
        Presence::Offline => t.danger,
    };
    div()
        .id(id)
        .role(Role::Image)
        .aria_label(label)
        .size_4()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .text_color(colour)
        .child(icon(IconName::DeviceMobile, 14.))
        .into_any_element()
}
