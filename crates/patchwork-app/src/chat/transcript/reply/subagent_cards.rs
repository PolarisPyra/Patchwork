//! The subagents a turn started: one as a card, several under
//! a summary row that opens to list them. They are their own step rather than rows in a work
//! group, since each has a chat of its own behind it.

use crate::window::Workspace;
use patchwork_ui::logos::agent_logo;
use patchwork_services::platform::now_ms;
use gpui::{AnyElement, Div, FontWeight, Hsla, SharedString, div, prelude::*, px};
use patchwork_client::local::core::provider::AgentKind;
use patchwork_client::local::core::chats::{Message, StepStatus, ToolCall};

use crate::chat::top_right::subagent_list::{is_active, status_label, title_of};
use patchwork_ui::chat::turn_contents::tool_label;
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_xs, radius, radius_sm, Theme};
use quilt::Collapsible;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::text::full_elapsed;
use patchwork_ui::icons::icon;

/// The span the subagents ran in, or none while one is still going.
fn span_of(subagents: &[&ToolCall]) -> Option<u64> {
    let start = subagents.iter().filter_map(|t| t.started_at).min()?;
    let ends: Vec<u64> = subagents.iter().filter_map(|t| t.ended_at).collect();
    (ends.len() == subagents.len()).then(|| {
        ends.iter()
            .max()
            .copied()
            .unwrap_or(start)
            .saturating_sub(start)
    })
}

/// Most avatars a row of subagents shows before it counts the rest.
const AVATARS_SHOWN: usize = 3;

/// How far an avatar in a row sits over the one before it; its ring keeps the two apart.
const AVATAR_OVERLAP: f32 = -6.;

fn dot_of(status: StepStatus, t: &Theme) -> Hsla {
    match status {
        StepStatus::Pending => t.text_subtle,
        StepStatus::Running => t.accent,
        StepStatus::Done => t.success,
        StepStatus::Error => t.danger,
    }
}

/// The ringed disc of an avatar, holding `content` in its middle.
///
/// The ring is the editor's color, so overlapping avatars stay apart.
fn disc(content: gpui::Div, t: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .rounded_full()
        .bg(t.bg_editor)
        .p_0p5()
        .child(
            content
                .h_6()
                .min_w_6()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(t.bg_panel),
        )
}

/// The agent's logo as a round avatar.
fn avatar(agent: AgentKind, t: &Theme) -> gpui::Div {
    disc(
        div()
            .border_1()
            .border_color(t.border)
            .child(agent_logo(agent, None, 13.)),
        t,
    )
}

/// The agent's avatar with a dot at its corner in the color of its subagent's status.
fn status_avatar(agent: AgentKind, dot: Hsla, t: &Theme) -> gpui::Div {
    div().relative().child(avatar(agent, t)).child(
        div()
            .absolute()
            .right_0()
            .top_0()
            .size(px(8.))
            .rounded_full()
            .bg(dot)
            .border_1()
            .border_color(t.bg_editor),
    )
}

/// The avatar that closes a row of them, saying how many more there are.
fn more_avatar(more: usize, t: &Theme) -> gpui::Div {
    disc(
        div()
            .px_1()
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(format!("+{more}")),
        t,
    )
}

/// One subagent: what it was asked to do, what it is doing or found, and for how long. It opens
/// its own thread when it has one.
fn card(
    tool: &ToolCall,
    calls: &[std::sync::Arc<ToolCall>],
    agent: AgentKind,
    now: u64,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let active = is_active(tool);
    let title = title_of(tool);
    // While it works, what it is doing; once done, the first line of what it reported.
    let busy = calls
        .iter()
        .rev()
        .find(|c| c.parent.as_deref() == Some(tool.id.as_str()) && is_active(c));
    let reported = tool.output.as_deref().and_then(|o| {
        o.lines()
            .map(|l| l.replace(['`', '*', '_', '#', '>'], "").trim().to_string())
            .find(|l| !l.is_empty())
    });
    let detail = if active {
        busy.map(|call| tool_label(call))
    } else {
        reported
    };
    let elapsed = tool
        .started_at
        .map(|s| tool.ended_at.unwrap_or(now).saturating_sub(s));
    let label = status_label(tool.status);
    // The card's row, inside whatever box holds it.
    let body = |d: Div| {
        d.w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2p5()
            .child(status_avatar(agent, dot_of(tool.status, t), t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_baseline()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(fs_xs()))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(title.clone()),
                            )
                            .when(
                                detail.is_some() && (active || tool.status != StepStatus::Done),
                                |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .text_size(px(patchwork_ui::fs_xs()))
                                            .text_color(if tool.status == StepStatus::Error {
                                                t.danger
                                            } else {
                                                t.text_subtle
                                            })
                                            .child(label),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(patchwork_ui::fs_xs()))
                            .text_color(t.text_muted)
                            .child(detail.clone().unwrap_or_else(|| label.to_string())),
                    ),
            )
            .children(elapsed.map(|e| {
                div()
                    .flex_none()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .child(full_elapsed(e))
            }))
    };
    match tool.child_chat_id.clone() {
        Some(child) => {
            let hover = t.bg_hover;
            patchwork_ui::button(SharedString::from(format!("subagent-card-{}", tool.id)))
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(t.text)
                        .hover(hover)
                        .active(hover),
                )
                .accessibility_label(format!("Open {title} in a new tab"))
                .w_full()
                .min_w_0()
                .h_auto()
                .rounded(px(radius_sm()))
                .px_2()
                .py_1p5()
                .child(
                    body(div()).child(
                        icon(IconName::CaretRight, 14.)
                            .flex_none()
                            .text_color(t.text_subtle),
                    ),
                )
                .on_click(cx.listener(move |w, _, _, cx| w.open_in_new_tab(&child, cx)))
                .into_any_element()
        }
        None => body(div())
            .id(SharedString::from(format!("subagent-card-{}", tool.id)))
            .rounded(px(radius_sm()))
            .px_2()
            .py_1p5()
            .into_any_element(),
    }
}

fn schedule_tick(w: &Workspace, cx: &mut Context<Workspace>) {
    if w.ticking {
        return;
    }
    let this = cx.weak_entity();
    cx.defer(move |cx| {
        if let Some(entity) = this.upgrade() {
            entity.update(cx, Workspace::tick_each_second);
        }
    });
}

pub fn subagents(
    w: &Workspace,
    m: &Message,
    subagents: &[&ToolCall],
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let agent = w.chat.as_ref().map_or(AgentKind::Claude, |t| t.agent);
    let now = now_ms();
    let out = div().pb_2();
    if let [only] = subagents {
        if is_active(only) {
            schedule_tick(w, cx);
        }
        return out.child(card(only, &m.tools, agent, now, t, cx));
    }
    let Some(first) = subagents.first() else {
        return out;
    };
    let key = first.id.clone();
    let open = w.transcript.open_agents.contains(&key);
    let working = subagents.iter().filter(|t| is_active(t)).count();
    let done = subagents
        .iter()
        .filter(|t| t.status == StepStatus::Done)
        .count();
    let failed = subagents
        .iter()
        .filter(|t| t.status == StepStatus::Error)
        .count();
    let summary = [(working, "working"), (done, "done"), (failed, "failed")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let active = working > 0;
    if active {
        schedule_tick(w, cx);
    }
    let elapsed = if active {
        let start = subagents
            .iter()
            .map(|t| t.started_at.unwrap_or(now))
            .min()
            .unwrap_or(now);
        Some(now.saturating_sub(start))
    } else {
        span_of(subagents)
    };
    let count = subagents.len();
    let hover = t.bg_hover;
    let avatars = div()
        .flex()
        .flex_none()
        .items_center()
        .children(
            subagents
                .iter()
                .take(AVATARS_SHOWN)
                .enumerate()
                .map(|(i, _)| avatar(agent, t).when(i > 0, |d| d.ml(px(AVATAR_OVERLAP)))),
        )
        .when(count > AVATARS_SHOWN, |d| {
            d.child(more_avatar(count - AVATARS_SHOWN, t).ml(px(AVATAR_OVERLAP)))
        });
    let ink = if open || active { t.text } else { t.text_muted };
    let row = patchwork_ui::button(SharedString::from(format!("subagents-{key}")))
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(ink)
                .hover(hover)
                .active(hover),
        )
        .accessibility_label(format!("{count} subagents"))
        .aria_expanded(open)
        .w_full()
        .min_w_0()
        .h_auto()
        .rounded(px(radius_sm()))
        .px_2()
        .py_1p5()
        .text_color(ink)
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2p5()
                .child(avatars)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(fs_xs()))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{count} subagents")),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_color(if failed > 0 {
                                    t.danger
                                } else if active {
                                    t.accent_text
                                } else {
                                    t.text_subtle
                                })
                                .child(summary),
                        ),
                )
                .children(elapsed.map(|e| {
                    div()
                        .flex_none()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(full_elapsed(e))
                }))
                .child(
                    icon(
                        if open {
                            IconName::CaretUp
                        } else {
                            IconName::CaretDown
                        },
                        14.,
                    )
                    .flex_none()
                    .text_color(t.text_muted),
                ),
        )
        .on_click(cx.listener(move |w, _, _, cx| {
            if !w.transcript.open_agents.remove(&key) {
                w.transcript.open_agents.insert(key.clone());
            }
            cx.notify();
        }));
    out.child(Collapsible::new().open(open).child(row).when(open, |c| {
        c.content(
            div()
                .mt_1()
                .flex()
                .flex_col()
                .gap(px(1.))
                .rounded(px(radius()))
                .border_1()
                .border_color(t.border)
                .bg(t.bg_panel)
                .p_1()
                .children(
                    subagents
                        .iter()
                        .map(|tool| card(tool, &m.tools, agent, now, t, cx)),
                ),
        )
    }))
}
