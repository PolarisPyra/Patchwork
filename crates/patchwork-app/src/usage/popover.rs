//! The sidebar footer's Usage button and its popover.
//!
//! Every connected agent is listed at once, each limit a slim bar with how much is used and when
//! it starts over, so one glance answers "how close am I" for all of them without switching tabs.

use quilt::Sizable as _;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use quilt::{Empty, EmptyContent, EmptyHeader, EmptyTitle};
use quilt::overlay::Popover;
use quilt::Progress;
use quilt::ScrollableElement as _;
use quilt::Skeleton;
use patchwork_ui::icons::Spinner;
use gpui::{Anchor, AnyElement, FontWeight, Role, SharedString, Window, div, prelude::*, px};
use patchwork_client::AppState;
use patchwork_client::local::core::usage::UsageWindow;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_sm, fs_xs, radius, radius_lg, tabular_figures, theme};
use patchwork_domain::provider::AgentKind;
use patchwork_services::platform::now_ms;
use patchwork_ui::logos::{agent_label, agent_logo};

use super::limits::{
    CLOCK_TICK, Entry, RUNNING_LOW, ago, describe_agent, duration, fill_colour, limited_until,
    wait_left,
};
use super::limits::Usage;

/// The popover's width, fixed so text that changes as numbers load never moves its edge, and
/// wide enough that a narrow sidebar does not squeeze the limits' names away.
const WIDTH: f32 = 300.;
/// How long the popover takes to fade and rise into place.
const ENTER: Duration = Duration::from_millis(150);
/// How far below its place the popover starts its rise.
const RISE: f32 = 6.;
/// The padding around each agent's section.
const PAD: f32 = 12.;
/// The height of an agent's name line, which grows with the text size.
fn name_line() -> f32 {
    (fs_sm() * 1.4).round()
}
/// The popover's greatest height; more agents than fit scroll inside it.
const MAX_H: f32 = 520.;
/// The height of the button in the footer.
const ROW_H: f32 = 28.;
/// The space between the button and the popover above it.
const GAP: f32 = 10.;
use std::time::{Duration, Instant};

/// The width a used limit's bar keeps at the least, so a sliver of use still shows.
const MIN_FILL: f64 = 2.;

impl Render for Usage {
    /// The footer: the Usage button, with its popover above it while open.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        footer(self, &t, window, cx)
    }
}

/// The footer: the Usage button, which opens the Quilt popover above it.
fn footer(w: &mut Usage, t: &Theme, window: &mut Window, cx: &mut Context<Usage>) -> AnyElement {
    let open = w.open;
    let entered = entrance(w.opened_at, cx.reduce_motion());
    if open && entered < 1. {
        // Only this footer draws again for each frame of the entrance.
        window.request_animation_frame();
    }
    let body = open.then(|| popover_body(w, t, cx));
    let usage = cx.entity().downgrade();
    div()
        .flex_none()
        // A line sets the sidebar's foot apart from the lists above it, as on the phone.
        .border_t_1()
        .border_color(t.border)
        .flex()
        .py_1p5()
        .px_2()
        .child(
            // The button is only as wide as its label, so only it takes the hover and the click;
            // the popover opens from its left edge.
            Popover::new("usage-popover")
                .anchor(Anchor::BottomLeft)
                .offset(px(GAP - RISE * (1. - entered)))
                .open(open)
                .on_open_change(move |&open, _, cx| {
                    _ = usage.update(cx, |w, cx| w.set_open(open, cx));
                })
                .trigger(
                    patchwork_ui::button("usage")
                        .custom({
                            // Text alone, muted at rest and full while hovered or open.
                            let clear = gpui::transparent_black();
                            let rest = if open { t.text } else { t.text_muted };
                            ButtonCustomVariant::new(cx)
                                .color(clear)
                                .hover(clear)
                                .active(clear)
                                .foreground(rest)
                                .hover_foreground(t.text)
                        })
                        .accessibility_label("Usage")
                        .h(px(ROW_H))
                        .px_2()
                        .rounded(px(radius()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(fs_sm()))
                                .child(div().flex_none().child(icon(IconName::ChartBar, 15.)))
                                .child("Usage"),
                        ),
                )
                .w(px(WIDTH))
                .opacity(entered)
                .p_0()
                .overflow_hidden()
                .text_color(t.text)
                .children(body),
        )
        .into_any_element()
}

/// How far the popover is into its entrance, 0 to 1, eased so it settles gently.
fn entrance(opened_at: Option<Instant>, reduce_motion: bool) -> f32 {
    let Some(at) = opened_at.filter(|_| !reduce_motion) else {
        return 1.;
    };
    let p = (at.elapsed().as_secs_f32() / ENTER.as_secs_f32()).min(1.);
    1. - (1. - p).powi(3)
}

/// The popover's body: a section per connected agent, or why there are none.
fn popover_body(w: &mut Usage, t: &Theme, cx: &mut Context<Usage>) -> AnyElement {
    let now = now_ms();
    let shown = w.shown_agents(cx);
    let agents: Vec<AgentKind> = shown
        .iter()
        .copied()
        .filter(|kind| {
            w.entries
                .get(kind)
                .and_then(|e| e.status.as_ref())
                .is_none_or(|s| s.installed)
        })
        .collect();
    let expired: Vec<AgentKind> = agents
        .iter()
        .copied()
        .filter(|kind| !w.pending.contains(kind))
        .filter(|kind| {
            w.entries
                .get(kind)
                .and_then(|e| e.usage.as_ref())
                .is_some_and(|u| {
                    u.windows
                        .iter()
                        .any(|win| !win.disabled && win.resets_at.is_some_and(|at| at <= now))
                })
        })
        .collect();
    if !expired.is_empty() {
        w.load(false, &expired, cx);
    }
    let limited = agents
        .iter()
        .any(|&kind| limited_until(w.entries.get(&kind), now).is_some());
    w.tick_after(
        if limited {
            Duration::from_secs(1)
        } else {
            CLOCK_TICK
        },
        cx,
    );
    let body: Vec<AnyElement> = if agents.is_empty() {
        let connected_api =
            w.api_usable && AppState::get(cx).settings.agents.contains(&AgentKind::Api);
        let failed = !shown.is_empty() || connected_api;
        let title = if failed {
            "Unable to get usage stats"
        } else {
            "No agents connected"
        };
        let retry = failed.then(|| {
            let kinds = shown.clone();
            EmptyContent::new().child(
                patchwork_ui::button("usage-retry")
                    .small()
                    .outline()
                    .label("Retry")
                    .on_click(cx.listener(move |w, _, _, cx| w.load(true, &kinds, cx))),
            )
        });
        let empty = Empty::new()
            .border_0()
            .p_3()
            .header(EmptyHeader::new().title(EmptyTitle::new().child(title)));
        vec![
            match retry {
                Some(retry) => empty.content(retry),
                None => empty,
            }
            .into_any_element(),
        ]
    } else {
        agents
            .iter()
            .enumerate()
            .map(|(i, &kind)| {
                let state = SectionState {
                    first: i == 0,
                    busy: w.refreshing.contains(&kind),
                    up_to_date: w.up_to_date == Some(kind),
                };
                agent_section(kind, w.entries.get(&kind), state, now, t, cx)
            })
            .collect()
    };
    div()
        .id("usage-scroll")
        .flex()
        .flex_col()
        .max_h(px(MAX_H))
        // Percentages, reset times and the rate limit's countdown change in place; equal-width
        // digits keep them from jittering.
        .font_features(tabular_figures())
        .overflow_y_scrollbar()
        .children(body)
        .into_any_element()
}

/// What an agent's section shows besides its numbers.
#[derive(Clone, Copy)]
struct SectionState {
    /// The first section has no line above it.
    first: bool,
    /// Its numbers are being read; the refresh button spins.
    busy: bool,
    /// Its last refresh brought nothing new; "Up to date" stands in for when it reported.
    up_to_date: bool,
}

/// One agent's section: its logo, its name over its plan and when it last reported, its refresh
/// button, then its limits, a family heading above each family of them.
fn agent_section(
    kind: AgentKind,
    entry: Option<&Entry>,
    state: SectionState,
    now: u64,
    t: &Theme,
    cx: &mut Context<Usage>,
) -> AnyElement {
    let name = agent_label(kind);
    let usage = entry.and_then(|e| e.usage.as_ref());
    let status = entry.and_then(|e| e.status.as_ref());
    // A status that has not been read yet says nothing against the numbers already known.
    let ready = status.is_none_or(|s| s.installed && s.signed_in);
    let limited = limited_until(entry, now);
    let refresh_label = limited.map_or_else(
        || "Refresh".to_string(),
        |at| format!("Rate limited, try again in {}", wait_left(at, now)),
    );

    // The line under the name: the plan, then when the numbers were read, or the rate limit.
    let plan = usage.and_then(|u| u.plan.as_deref()).map(capitalized);
    let when = if state.busy {
        Some("Refreshing…".to_string())
    } else if state.up_to_date {
        Some("Up to date".to_string())
    } else {
        usage.and_then(|u| u.updated_at).map(|at| ago(at, now))
    };
    let subline = if let Some(at) = limited {
        Some((format!("Rate limited · {}", wait_left(at, now)), t.danger))
    } else {
        let parts: Vec<String> = plan.into_iter().chain(when).collect();
        (!parts.is_empty()).then(|| (parts.join(" · "), t.text_subtle))
    };

    let refresh = ready.then(|| {
        patchwork_ui::button(SharedString::from(format!("usage-refresh-{name}")))
            .ghost()
            .accessibility_label(refresh_label.clone())
            .size_6()
            .p_0()
            // Pulled into the padding, so the icon sits near the right edge.
            .mr_neg_2()
            .flex_none()
            .rounded(px(radius()))
            .text_color(t.text_subtle)
            .map(|b| {
                if state.busy {
                    b.child(Spinner::new().with_size(gpui::px(12.)).color(t.text_subtle))
                } else {
                    b.child(icon(IconName::ArrowsClockwise, 13.))
                }
            })
            .on_click(cx.listener(move |w, _, _, cx| {
                if !w.refreshing.contains(&kind) {
                    w.load(true, &[kind], cx);
                }
            }))
    });
    let header = div()
        .flex()
        .items_center()
        .gap_2p5()
        .child(
            div()
                .flex_none()
                .size_8()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius_lg()))
                .bg(t.bg_tint())
                .child(agent_logo(kind, None, 16.)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                // The refresh button shares the name's line, so it centres on the name and not
                // on the name and the line under it.
                .child(
                    div()
                        .flex()
                        .h(px(name_line()))
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(fs_sm()))
                                .line_height(px(name_line()))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .children(refresh),
                )
                .children(subline.map(|(text, colour)| {
                    div()
                        .id(SharedString::from(format!("usage-status-{name}")))
                        .role(Role::Status)
                        .truncate()
                        .text_size(px(fs_xs()))
                        .line_height(gpui::relative(1.3))
                        .text_color(colour)
                        .child(text)
                })),
        );

    // A provider that splits its quota by model family names the family once, as agy does,
    // rather than on every window under it.
    let mut rows: Vec<AnyElement> = Vec::new();
    let mut family: Option<&str> = None;
    for window in usage.into_iter().flat_map(|u| &u.windows) {
        if let Some(group) = window.group.as_deref().filter(|g| family != Some(*g)) {
            rows.push(
                div()
                    .truncate()
                    .when(family.is_some(), gpui::Styled::pt_1)
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .child(group.to_string())
                    .into_any_element(),
            );
            family = Some(group);
        }
        rows.push(limit_row(window, now, t));
    }

    div()
        .id(SharedString::from(format!("usage-agent-{name}")))
        .role(Role::Group)
        .aria_label(name)
        .flex_none()
        .flex()
        .flex_col()
        .gap_3()
        .p(px(PAD))
        .when(!state.first, |s| s.border_t_1().border_color(t.border))
        .child(header)
        .children(note(entry).map(|(note, why)| {
            div()
                .id(SharedString::from(format!("usage-note-{name}")))
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .when_some(why, |row, why| row.aria_label(format!("{note}: {why}")))
                .child(note)
        }))
        // Not read yet: a limit's shape stands in for it.
        .when(entry.is_none(), |s| {
            s.child(
                div()
                    .id("usage-loading")
                    .aria_label("Loading")
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(Skeleton::new().w_1_2().h_3())
                    .child(Skeleton::new().h_1().rounded_full()),
            )
        })
        .when(!rows.is_empty(), |s| {
            s.child(
                div()
                    .id("usage-limits")
                    .role(Role::List)
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .children(rows),
            )
        })
        .into_any_element()
}

/// "Max", "Plus": a plan as the provider names it, capitalized.
fn capitalized(plan: &str) -> String {
    let mut chars = plan.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// What stands below an agent's name instead of or beside its limits: why the agent
/// cannot be asked, or that its last check failed, with the reason it gave.
fn note(entry: Option<&Entry>) -> Option<(String, Option<String>)> {
    let usage = entry.and_then(|e| e.usage.as_ref());
    let status = entry.and_then(|e| e.status.as_ref());
    let ready = status.is_none_or(|s| s.installed && s.signed_in);
    // A rate limit's error reads "trying again in about N min", which the status line counts
    // down instead, and which is out of date once the wait is over.
    let rate_limited = usage.is_some_and(|u| u.retry_at.is_some() && !u.windows.is_empty());
    match entry {
        // Still loading: the section shows a skeleton of a limit instead.
        None => None,
        Some(_) if !ready => Some((describe_agent(status), None)),
        Some(_) if rate_limited => None,
        Some(_) => usage.and_then(|u| match &u.error {
            Some(error) => Some(("Can't read limits".to_string(), Some(error.clone()))),
            None => u
                .windows
                .is_empty()
                .then(|| ("No limits reported".to_string(), None)),
        }),
    }
}

fn limit_row(window: &UsageWindow, now: u64, t: &Theme) -> AnyElement {
    let name = match &window.group {
        Some(group) => format!("{group} · {}", window.label),
        None => window.label.clone(),
    };
    if window.disabled {
        return div()
            .id(SharedString::from(format!("usage-window-{name}")))
            .role(Role::ListItem)
            .aria_label(format!("{name}: paused"))
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .text_size(px(fs_sm()))
                    .line_height(gpui::relative(1.33))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(t.text_muted)
                            .child(window.label.clone()),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex_none()
                            .text_color(t.text_subtle)
                            .child("Paused"),
                    ),
            )
            .child(
                Progress::new(SharedString::from(format!("usage-bar-{name}")))
                    .xsmall()
                    .color(t.accent)
                    .value(0.),
            )
            .into_any_element();
    }
    let expired = window.resets_at.is_some_and(|at| at <= now);
    let used = if expired {
        0.
    } else {
        window.used_percent.clamp(0., 100.)
    };
    let share = used / 100.;
    let colour = fill_colour(share, t);
    let resets = window
        .resets_at
        .filter(|&at| at > now)
        .map(|at| duration(at - now));
    let label = match &resets {
        Some(resets) => format!("{name}: {}% used, resets in {resets}", used.round()),
        None => format!("{name}: {}% used", used.round()),
    };
    let fill = if used > 0. { used.max(MIN_FILL) } else { 0. };
    div()
        .id(SharedString::from(format!("usage-window-{name}")))
        .role(Role::ListItem)
        .aria_label(label)
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .text_size(px(fs_sm()))
                .line_height(gpui::relative(1.33))
                .child(div().flex_shrink_0().child(window.label.clone()))
                .children(resets.map(|resets| {
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(format!("resets in {resets}"))
                }))
                .child(
                    div()
                        .ml_auto()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .map(|n| {
                            if share >= RUNNING_LOW {
                                n.text_color(colour)
                            } else {
                                n.text_color(t.text_muted)
                            }
                        })
                        .child(format!("{}% used", used.round())),
                ),
        )
        .child(
            Progress::new(SharedString::from(format!("usage-bar-{name}")))
                .xsmall()
                .color(colour)
                .value(fill as f32),
        )
        .into_any_element()
}
