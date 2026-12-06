//! The rows of the sidebar's tree: a chat's row and its indent guides.

// Rust guideline compliant 2026-11-28

use patchwork_design_theme::text_tooltip;
use gpui::component::Sizable as _;
use patchwork_design_theme::icons::Spinner;
use gpui::{
    AnyElement, ClickEvent, DragMoveEvent, Div, FontWeight, Role, SharedString, Stateful, div,
    prelude::*, px,
};
use patchwork_model::chats::{ApprovalStatus, Chat};
use patchwork_client::local::core::gateway::{ChatApps, Platform, Presence};
use patchwork_client::local::core::worktree::WorktreeMark;
use patchwork_client::AppState;
use patchwork_services::platform::now_ms;
use patchwork_design_theme::chat::{chat_drag::ChatDrag, chat_drag::ChatGhost};
use gpui::component::button::{Button, ButtonVariants as _};
use patchwork_design_theme::text::{display_title, format_relative};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_sm, radius_sm, tabular_figures, theme};

use crate::{Row, Sidebar};

/// The scrollbar's gutter at the tree's right edge, which its thumb sits in.
pub(crate) const TREE_GUTTER: f32 = 10.;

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
        .mx_1()
        .mb_0p5()
        .h(px(patchwork_design_theme::roomy(28.)))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(radius_sm()))
        .pr_1p5()
        .text_color(t.text)
        .bg(fill)
        .cursor_pointer()
}

/// A 24px icon button a row shows while hovered.
pub(crate) fn reveal_button(id: &str, label: String, name: IconName, t: &Theme) -> Button {
    patchwork_design_theme::button(SharedString::from(format!("reveal:{id}")))
        .ghost()
        .tooltip(label.clone())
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
        .tooltip(text_tooltip(label))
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

/// A shield while a chat waits for approval, else a spinner while it works, in a 20px box.
pub(crate) fn work_mark(needs_approval: bool, busy: bool, t: &Theme) -> Option<AnyElement> {
    let mark = if needs_approval {
        icon(IconName::ShieldWarning, 15.)
            .text_color(t.warning)
            .into_any_element()
    } else if busy {
        Spinner::new()
            .with_size(gpui::px(12.))
            .color(t.accent_text)
            .into_any_element()
    } else {
        return None;
    };
    Some(
        div()
            .size_5()
            .flex()
            .items_center()
            .justify_center()
            .child(mark)
            .into_any_element(),
    )
}

/// A chat or task with its time, or what it is waiting on, and its agent's mark.
pub(crate) fn chat_row(
    w: &Sidebar,
    th: &Chat,
    depth: usize,
    selected: Option<&str>,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement {
    let t = *theme(cx);
    let target = Row::Chat(th.id.clone());
    let picked = selected == Some(th.id.as_str()) || w.is_picked(&target);
    let needs_approval = waits_for_approval(th);
    let busy = th.is_busy();
    let title = display_title(&th.title);
    let (ml, mr, pl, pr) = match depth {
        0 => (-2., -4., 8., 8.),
        1 => (4., -6., 6., 18.),
        _ => (8., -6., 10., 18.),
    };
    let group = SharedString::from(format!("row:{}", th.id));
    let id = th.id.clone();
    let archive_id = th.id.clone();
    let (hovered, hover_id) = (
        w.hovered_row.as_deref() == Some(th.id.as_str()),
        th.id.clone(),
    );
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
                .text_color(t.text_muted)
                .into_any_element(),
        )
    } else if th.pinned {
        Some(
            icon(IconName::PushPinFill, 13.)
                .text_color(t.text_muted)
                .into_any_element(),
        )
    } else {
        None
    };
    // The spinner and shield sit in the archive button's 20px box, so hovering swaps one for the
    // other in place. The spinner shows a task working in a project whose tabs are not open.
    let state: AnyElement = work_mark(needs_approval, busy, &t).unwrap_or_else(|| {
        let at = th.messages.last().map_or(th.created_at, |m| m.created_at);
        div()
            .h_5()
            .flex()
            .items_center()
            .text_size(px(fs_sm()))
            .line_height(px(fs_sm()))
            .text_color(if picked { t.text_muted } else { t.text_subtle })
            .font_features(tabular_figures())
            .child(format_relative(at))
            .into_any_element()
    });
    let unread = th.unread && !picked;
    let name_color = if picked || busy || needs_approval || unread {
        t.text
    } else {
        t.text_muted
    };
    let pick = target.clone();
    let renaming = w.rename_field(&target, cx);
    let drag = renaming.is_none().then(|| ChatDrag {
        chat: th.id.clone(),
        title: title.clone().into(),
    });
    let name = renaming.unwrap_or_else(|| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(name_color)
            .when(unread, |s| s.font_weight(FontWeight::BOLD))
            .group_hover(group.clone(), |s| s.text_color(t.text))
            .child(title.clone())
            .into_any_element()
    });
    let drop_here = cx.has_active_drag() && w.task_drop_before.as_deref() == Some(th.id.as_str());
    let (drop_onto, line_id) = (th.id.clone(), th.id.clone());
    let worktree = w
        .host
        .worktree_mark(&th.id, cx)
        .and_then(|mark| worktree_mark(mark, &t));
    let app_mark = chat_app_mark(AppState::get(cx).chat_apps.get(&th.id), &t, cx);
    let label = match &worktree {
        Some((_, says)) => format!("{title}, {}", says.to_lowercase()),
        None => title.clone(),
    };
    let label: SharedString = if unread {
        format!("{label}, unread").into()
    } else {
        label.into()
    };
    let row = div()
        .id(SharedString::from(format!("chat:{}", th.id)))
        .group(group.clone())
        .role(Role::TreeItem)
        .aria_level(depth + 1)
        .aria_selected(picked)
        .aria_label(label)
        .h(px(patchwork_design_theme::roomy(28.)))
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .ml(px(ml))
        .mr(px(mr))
        .mb_0p5()
        .pl(px(pl))
        .pr(px(pr))
        .rounded(px(radius_sm()))
        .text_color(t.text)
        .bg(fill)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .relative()
        // Where a task dragged in the tree lands: a straight line in the gap above this row.
        .when(drop_here, |row| {
            row.child(
                div()
                    .absolute()
                    .top(px(-2.))
                    .left_0()
                    .right_0()
                    .h_0p5()
                    .bg(t.accent),
            )
        })
        .on_drop(cx.listener(move |w, drag: &ChatDrag, _, cx| {
            w.drop_task_before(&drag.chat, &drop_onto, cx);
        }))
        .on_drag_move::<ChatDrag>(cx.listener(move |w, e: &DragMoveEvent<ChatDrag>, _, cx| {
            let over = e.bounds.contains(&e.event.position);
            let fits = over
                && AppState::get(cx)
                    .chats
                    .iter()
                    .find(|c| c.id == line_id)
                    .is_some_and(|c| w.can_drop_task(&e.drag(cx).chat, c, cx));
            let here = w.task_drop_before.as_deref() == Some(line_id.as_str());
            if fits && !here {
                w.task_drop_before = Some(line_id.clone());
                cx.notify();
            } else if !fits && here {
                w.task_drop_before = None;
                cx.notify();
            }
        }))
        .children(probe)
        .children(mark)
        .children(worktree.map(|(mark, _)| div().w(px(13.)).flex_none().child(mark)))
        .children(app_mark)
        .child(name)
        .child(
            // The time, spinner and archive button share one centre, so they line up down the
            // list, close to the agent's logo.
            div()
                .relative()
                .w_7()
                .h_5()
                .mr(px(-9.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(!hovered, |s| {
                    s.child(div().flex().items_center().child(state))
                })
                // Over the time or spinner, centred whatever height the kit gives it.
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            patchwork_design_theme::button(SharedString::from(format!(
                                "archive:{}",
                                th.id
                            )))
                            .ghost()
                            .accessibility_label(format!("Archive {title}"))
                            .tooltip("Archive")
                            .flex_none()
                            .size_5()
                            .p_0()
                            .rounded(px(radius_sm()))
                            .text_color(t.text_muted)
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .focus({
                                let focus_bg = t.tree_hover;
                                move |s| s.opacity(1.).bg(focus_bg)
                            })
                            .child(icon(IconName::Archive, 15.))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.archive(&archive_id, cx);
                                },
                            )),
                        ),
                ),
        )
        // Dragged onto a pane, the task opens there as a tab, or in a new pane at its edge.
        .when_some(drag, |row, drag| {
            row.on_drag(drag, |drag, _, _, cx| {
                let title = drag.title.clone();
                cx.new(|_| ChatGhost(title))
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
        .aria_label(label.clone())
        .tooltip(text_tooltip(label))
        .size_4()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .text_color(colour)
        .child(icon(IconName::DeviceMobile, 14.))
        .into_any_element()
}
