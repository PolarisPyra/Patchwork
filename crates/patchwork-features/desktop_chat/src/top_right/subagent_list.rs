//! Subagents of the current turn, over the transcript's top right: running ones, then previous ones, with a
//! menu to disconnect the agent session or close the card.

// Rust guideline compliant 2026-11-28

use gpui::component::collapsible::Collapsible;
use gpui::component::Sizable as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_theme::icons::Spinner;
use gpui::component::menu::DropdownMenu as _;
use patchwork_design_theme::{Choice, fill_menu};
use crate::prelude::*;
use patchwork_design_theme::logos::agent_logo;
use patchwork_services::platform::now_ms;
use std::collections::HashMap;
use std::time::Duration;

use gpui::{
    Anchor, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
    px, relative,
};
use patchwork_client::local::core::chats::{Role as MessageRole, StepStatus, Chat, ToolCall};

use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{font_mono, fs_sm, fs_xs, radius, radius_lg, Theme};
use gpui::component::ThemeStyled as _;
use patchwork_design_theme::text::{compact_elapsed, full_elapsed};
use patchwork_design_theme::icons::icon;
use crate::window::{is_working};

/// How long a row is hovered before its details card opens.
const HOVER_DELAY_MS: u64 = 200;

/// The card's state: the newest subagent per chat when it was closed, as it reopens once
/// another starts, and what is open in it.
#[derive(Default)]
pub struct Lineage {
    closed_at: HashMap<String, String>,
    previous_open: bool,
    /// The row whose details show, and the one waiting out the hover delay.
    details: Option<String>,
    hovering: Option<String>,
    focus: HashMap<String, FocusHandle>,
}

/// Tool calls of the current turn: every assistant message since the last non-steer user message.
fn current_turn_tools(chat: &Chat) -> Vec<&ToolCall> {
    let start = chat
        .messages
        .iter()
        .rposition(|m| m.role == MessageRole::User && !m.steer)
        .map_or(0, |i| i + 1);
    chat.messages[start..]
        .iter()
        .filter(|m| m.role == MessageRole::Assistant)
        .flat_map(|m| &m.tools)
        .collect()
}

/// Running or about to run. Finished calls are done or failed.
#[must_use]
pub fn is_active(tool: &ToolCall) -> bool {
    matches!(tool.status, StepStatus::Running | StepStatus::Pending)
}

/// What a call is called in a row: a subagent's own description, else its kind, else the tool's.
#[must_use]
pub fn title_of(tool: &ToolCall) -> String {
    tool.subagent
        .as_ref()
        .and_then(|s| {
            [&s.description, &s.kind]
                .into_iter()
                .find(|v| !v.is_empty())
                .cloned()
        })
        .unwrap_or_else(|| tool.name.clone())
}

/// Time a call has run, or none when its start is unknown.
fn elapsed_ms(tool: &ToolCall, now: u64) -> Option<u64> {
    let started = tool.started_at?;
    Some(tool.ended_at.unwrap_or(now).saturating_sub(started))
}

#[must_use]
pub fn status_label(status: StepStatus) -> &'static str {
    match status {
        StepStatus::Pending => "Queued",
        StepStatus::Running => "Running",
        StepStatus::Done => "Completed",
        StepStatus::Error => "Failed",
    }
}

/// The window's subagent list methods, for any [`ChatWindow`].
pub trait SubagentListExt: ChatWindow {
    fn hover_subagent(&mut self, id: String, hovered: bool, cx: &mut Context<Self>) {
        if !hovered {
            if self.lineage.hovering.as_ref() == Some(&id) {
                self.lineage.hovering = None;
            }
            if self.lineage.details.as_ref() == Some(&id) {
                self.lineage.details = None;
                cx.notify();
            }
            return;
        }
        self.lineage.hovering = Some(id.clone());
        patchwork_design_theme::tasks::after(
            cx,
            Duration::from_millis(HOVER_DELAY_MS),
            |this, cx| {
                if this.lineage.hovering.as_ref() == Some(&id) {
                    this.lineage.details = Some(id);
                    cx.notify();
                }
            },
        );
    }
}

impl<W: ChatWindow> SubagentListExt for W {}

/// Floating card to the left of a row: what the subagent is and what it did last.
fn details_card(
    tool: &ToolCall,
    tools: &[&ToolCall],
    elapsed: Option<u64>,
    t: &Theme,
    cx: &gpui::App,
) -> Div {
    let last = tools
        .iter()
        .rfind(|c| c.parent.as_deref() == Some(tool.id.as_str()) && c.subagent.is_none());
    let model = tool
        .subagent
        .as_ref()
        .and_then(|s| s.model.clone())
        .unwrap_or_else(|| "inherits model".into());
    let kind = tool
        .subagent
        .as_ref()
        .map(|s| s.kind.clone())
        .unwrap_or_default();
    let (status_icon, color) = match tool.status {
        StepStatus::Running => (
            Some(
                Spinner::new()
                    .with_size(gpui::px(12.))
                    .color(t.accent)
                    .into_any_element(),
            ),
            t.accent,
        ),
        StepStatus::Done => (
            Some(
                icon(IconName::Check, 12.)
                    .text_color(t.success)
                    .into_any_element(),
            ),
            t.success,
        ),
        StepStatus::Error => (
            Some(
                icon(IconName::XCircle, 12.)
                    .text_color(t.danger)
                    .into_any_element(),
            ),
            t.danger,
        ),
        StepStatus::Pending => (None, t.text_subtle),
    };
    div()
        .absolute()
        .top_0()
        .right(relative(1.))
        .mr_2()
        .w_64()
        .flex()
        .flex_col()
        .gap_1p5()
        .popover_style(cx)
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .px_4()
        .py_3()
        .text_size(px(fs_sm()))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child(title_of(tool)),
        )
        .child(
            div()
                .text_color(t.text_muted)
                .child(format!("{model} · {kind}")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .children(status_icon)
                .child(div().text_color(color).child(status_label(tool.status)))
                .children(elapsed.map(|ms| {
                    div()
                        .ml_auto()
                        .text_color(t.text_muted)
                        .child(full_elapsed(ms))
                })),
        )
        .children(last.map(|last| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .font_family(font_mono())
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .child(icon(IconName::Terminal, 12.).flex_none())
                .child(
                    div()
                        .truncate()
                        .child(format!("{} {}", last.name, last.summary)),
                )
        }))
}

/// One subagent: provider avatar with a status dot, title, and elapsed time.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is a separate piece of what it draws"
)]
fn subagent_row<W: ChatWindow>(
    lineage: &mut Lineage,
    chat: &Chat,
    tool: &ToolCall,
    tools: &[&ToolCall],
    now: u64,
    t: &Theme,
    window: &Window,
    cx: &mut Context<W>,
) -> Stateful<Div> {
    let focus = lineage
        .focus
        .entry(tool.id.clone())
        .or_insert_with(|| cx.focus_handle())
        .clone();
    let elapsed = elapsed_ms(tool, now);
    let title = title_of(tool);
    let dot = match tool.status {
        StepStatus::Pending => t.text_subtle,
        StepStatus::Running => t.accent,
        StepStatus::Done => t.success,
        StepStatus::Error => t.danger,
    };
    let hover = t.bg_hover;
    let trailing = if tool.status == StepStatus::Error {
        div()
            .text_size(px(fs_xs()))
            .text_color(t.danger)
            .child(status_label(StepStatus::Error))
            .into_any_element()
    } else {
        div()
            .text_size(px(fs_xs()))
            .text_color(t.text_subtle)
            .children(elapsed.map(compact_elapsed))
            .into_any_element()
    };
    // Focus shows the details too, so the keyboard reaches what hovering shows.
    let shown = lineage.details.as_deref() == Some(tool.id.as_str()) || focus.is_focused(window);
    let hover_id = tool.id.clone();
    div()
        .id(SharedString::from(format!("subagent-row-{}", tool.id)))
        .role(Role::ListItem)
        .aria_label(title.clone())
        .tab_index(0)
        .relative()
        .flex()
        .min_w_0()
        .items_center()
        .gap_2()
        .rounded(px(radius()))
        .px_1p5()
        .py_1()
        .hover(move |s| s.bg(hover))
        // The keyboard lands on the row as the pointer does.
        .focus_visible(move |s| s.bg(hover))
        .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
            w.hover_subagent(hover_id.clone(), *hovered, cx);
        }))
        .track_focus(&focus)
        // Opens the subagent's own thread, as its card in the chat does.
        .when_some(tool.child_chat_id.clone(), |d, child| {
            d.role(Role::Button)
                .aria_label(format!("Open {title}"))
                .on_click(cx.listener(move |w, _, _, cx| w.open_chat(&child, cx)))
        })
        .child(
            div()
                .relative()
                .flex_none()
                .size_5()
                .flex()
                .items_center()
                .justify_center()
                .child(agent_logo(chat.agent, chat.model.as_deref(), 16.))
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .size_2()
                        .rounded_full()
                        .border_2()
                        .border_color(t.bg_panel)
                        .bg(dot),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text)
                .child(title),
        )
        .child(
            div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_end()
                .min_w_5()
                .child(trailing),
        )
        .when(shown, |d| {
            d.child(details_card(tool, tools, elapsed, t, cx))
        })
}

/// The subagents the card lists as running, while it is open. The background strip leaves these
/// to the card, so a running subagent is listed once.
pub fn running_ids<W: ChatWindow>(w: &W) -> Vec<String> {
    let Some(chat) = w.chat.as_ref() else {
        return Vec::new();
    };
    let subagents: Vec<&ToolCall> = current_turn_tools(chat)
        .into_iter()
        .filter(|c| c.subagent.is_some())
        .collect();
    let closed = subagents
        .last()
        .is_none_or(|newest| w.lineage.closed_at.get(&chat.id) == Some(&newest.id));
    if closed {
        return Vec::new();
    }
    subagents
        .into_iter()
        .filter(|c| is_active(c))
        .map(|c| c.id.clone())
        .collect()
}

/// The card, while the current turn has subagents and it was not closed since the newest started.
pub fn lineage_card<W: ChatWindow>(
    w: &mut W,
    t: &Theme,
    window: &Window,
    cx: &mut Context<W>,
) -> Option<Stateful<Div>> {
    let crate::ChatUi { chat, lineage, .. } = &mut **w;
    let chat = chat.as_ref()?;
    let tools = current_turn_tools(chat);
    let subagents: Vec<&ToolCall> = tools
        .iter()
        .copied()
        .filter(|c| c.subagent.is_some())
        .collect();
    let newest = subagents.last()?.id.clone();
    if lineage.closed_at.get(&chat.id) == Some(&newest) {
        return None;
    }
    let ticking = subagents.iter().any(|c| is_active(c));
    let now = now_ms();
    let working = is_working(chat);
    let (active, previous): (Vec<&ToolCall>, Vec<&ToolCall>) =
        subagents.iter().partition(|c| is_active(c));
    let running = subagents
        .iter()
        .filter(|c| c.status == StepStatus::Running)
        .count();
    let rows =
        |list: &[&ToolCall], label: &'static str, lineage: &mut Lineage, cx: &mut Context<W>| {
            let rows: Vec<_> = list
                .iter()
                .map(|tool| subagent_row(lineage, chat, tool, &tools, now, t, window, cx))
                .collect();
            div()
                .id(label)
                .role(Role::List)
                .aria_label(label)
                .flex()
                .flex_col()
                .gap(px(1.))
                .px_1p5()
                .pb_1p5()
                .children(rows)
        };
    let (fg, subtle, hover) = (t.text, t.text_subtle, t.bg_hover);
    let items = {
        let this = cx.entity().downgrade();
        let (chat_id, stop) = (chat.id.clone(), this.clone());
        vec![
            Choice::new("Disconnect agent session", move |_, cx| {
                let _ = stop.update(cx, W::stop);
            })
            .icon(IconName::Plugs)
            .disabled(!working),
            Choice::new("Close lineage", move |_, cx| {
                let _ = this.update(cx, |w, cx| {
                    w.lineage.closed_at.insert(chat_id.clone(), newest.clone());
                    cx.notify();
                });
            })
            .icon(IconName::X),
        ]
    };
    let active_rows = (!active.is_empty()).then(|| rows(&active, "Running agents", lineage, cx));
    let previous_open = lineage.previous_open;
    let previous_list = (previous_open && !previous.is_empty())
        .then(|| rows(&previous, "Previous agents", lineage, cx));
    let prev_look = ButtonCustomVariant::new(cx).foreground(fg);
    let card = div()
        .id("lineage")
        .role(Role::Region)
        .aria_label("Lineage")
        .block_mouse_except_scroll()
        .w(px(280.))
        .popover_style(cx)
        .rounded(px(radius_lg()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .text_size(px(fs_sm()))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(if running > 0 {
                            format!("Lineage · {running} running")
                        } else {
                            "Lineage".into()
                        }),
                )
                .child(
                    div().child(
                        patchwork_design_theme::button("lineage-actions")
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .foreground(fg)
                                    .hover(hover)
                                    .active(hover),
                            )
                            .accessibility_label("Lineage actions")
                            .tooltip("Lineage actions")
                            .size_6()
                            .px_0()
                            .rounded(px(radius()))
                            .text_color(subtle)
                            .child(icon(IconName::DotsThree, 14.))
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |m, window, cx| {
                                fill_menu(m.min_w(px(200.)), &items, window, cx)
                            }),
                    ),
                ),
        )
        .children(active_rows)
        .when(!previous.is_empty(), |d| {
            d.child(
                Collapsible::new()
                    .open(previous_open)
                    .border_t_1()
                    .border_color(t.border)
                    .child(
                        patchwork_design_theme::button("lineage-previous")
                            .custom(prev_look)
                            .accessibility_label("Previous agents")
                            .aria_expanded(previous_open)
                            .w_full()
                            .h_auto()
                            .px_3()
                            .py_1p5()
                            .rounded(px(0.))
                            .text_color(t.text_muted)
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_size(px(fs_xs()))
                                    .child(
                                        icon(
                                            if previous_open {
                                                IconName::CaretDown
                                            } else {
                                                IconName::CaretRight
                                            },
                                            10.,
                                        )
                                        .flex_none(),
                                    )
                                    .child(if previous_open {
                                        "Previous agents".to_string()
                                    } else {
                                        format!("Previous agents ({})", previous.len())
                                    }),
                            )
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.lineage.previous_open = !w.lineage.previous_open;
                                cx.notify();
                            })),
                    )
                    .when_some(previous_list, Collapsible::content),
            )
        });
    // Ticks the elapsed times once a second, only while a subagent is still going.
    if ticking {
        w.tick_each_second(cx);
    }
    Some(card)
}
