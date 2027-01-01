//! Subscription usage per agent on the computer: each limit as a bar with how much is used and
//! when it starts over, as Patchwork for PC shows it.

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_client::{Session, UsageStore};
use patchwork_ui::{Theme, fs_md, fs_sm, radius_lg, theme};
use crate::shared::TOUCH;
use crate::shared::time::{ago_ms, now_ms};
use patchwork_protocol::usage::{AgentUsage, UsageWindow};

use crate::shell::Shell;
use crate::screens::chats::rows::empty_state;
use crate::ui::{Cx, Ui as _, col, icon_button, row, scroll, spacer, text, top_bar};

/// A limit counts as nearly spent at this share used, and as running low from the second.
const NEARLY_SPENT: f64 = 0.90;

/// The smallest share of a bar a limit with any use fills, so a little use still shows.
const MIN_FILL: f64 = 2.0;
/// How tall a limit's bar stands.
const BAR_H: f32 = 6.0;

/// Agents the usage screen can show, in the order the computer lists them.
const USAGE_ORDER: &[&str] = &[
    "claude",
    "codex",
    "antigravity",
    "grok",
    "opencode",
    "kimi",
    "qwen",
    "auggie",
];

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let usage = &Session::get(cx).usage;
    let now = now_ms();
    let mut shown: Vec<&AgentUsage> = usage
        .agents
        .iter()
        .filter(|agent| agent.installed)
        .collect();
    shown.sort_by_key(|agent| {
        USAGE_ORDER
            .iter()
            .position(|id| *id == agent.id)
            .unwrap_or(USAGE_ORDER.len())
    });
    // An agent that has answered is drawn then. The rest fill in as they answer, so one slow
    // sign-in check does not hold the numbers that are already here.
    let waiting = shown.is_empty()
        && usage.error.is_none()
        && (!usage.loaded || usage.loading || !usage.pending.is_empty());
    let mut body: Vec<Element> = if waiting {
        vec![empty_state("Loading usage", t)]
    } else if shown.is_empty() {
        empty(usage, t)
    } else {
        shown
            .into_iter()
            .map(|agent| section(agent, usage, now, t, cx))
            .collect()
    };
    body.insert(0, crate::screens::settings::usage_warning(cx, t));
    col()
        .bg(t.bg_app)
        .with_child(top_bar(shell, "Usage", Vec::new(), cx))
        .with_child(
            scroll().with_child(
                col()
                    .pad_h(16.0)
                    .pad_top(8.0)
                    .pad_bottom(24.0)
                    .gap(16.0)
                    .with_children(body),
            ),
        )
}

/// Why nothing is listed, with Retry when the computer could not say.
fn empty(usage: &UsageStore, t: &Theme) -> Vec<Element> {
    let failed = usage.configured || usage.api_usable || usage.error.is_some();
    if !failed {
        return vec![empty_state("No agents connected", t)];
    }
    vec![
        empty_state(
            "Couldn't get usage from your computer. Check it's on, then retry.",
            t,
        ),
        row().with_key("retry").justify("center").with_child(
            row()
                .h(TOUCH)
                .pad_h(14.0)
                .justify("center")
                .align("center")
                .radius(radius_lg())
                .bg(t.bg_hover)
                .press(t.bg_selected)
                .label("Retry")
                .with_child(text("Retry").size(fs_sm()).bold().fg(t.text))
                .tap(|_, cx| request(true, cx)),
        ),
    ]
}

/// One agent: its name, plan and when it last reported, a refresh button, then its limits.
fn section(agent: &AgentUsage, usage: &UsageStore, now: u64, t: &Theme, cx: &App) -> Element {
    let busy = usage.loading || usage.pending.contains(&agent.id);
    let limited = agent.retry_at.filter(|&at| at > now);
    let subline = if let Some(at) = limited {
        Some((
            format!("Rate limited \u{b7} {}", wait_left(at, now)),
            t.danger,
        ))
    } else {
        let when = if busy {
            Some("Refreshing".to_string())
        } else if usage.up_to_date.as_deref() == Some(agent.id.as_str()) {
            Some("Up to date".to_string())
        } else {
            agent.updated_at.map(|at| match ago_ms(at, now).as_str() {
                "now" => "Updated now".to_string(),
                ago => format!("Updated {ago} ago"),
            })
        };
        let parts: Vec<String> = agent
            .plan
            .as_deref()
            .map(capitalized)
            .into_iter()
            .chain(when)
            .collect();
        (!parts.is_empty()).then(|| (parts.join(" \u{b7} "), t.text_muted))
    };
    let mut header = row().gap(8.0).with_child(
        col()
            .grow(1.0)
            .gap(2.0)
            .with_child(
                text(agent.name.clone())
                    .size(fs_md())
                    .bold()
                    .fg(t.text)
                    .lines(1),
            )
            .with_children(subline.map(|(line, ink)| text(line).size(fs_sm()).fg(ink).lines(1))),
    );
    if agent.installed && agent.signed_in {
        let id = agent.id.clone();
        let ink = if busy { t.text_subtle } else { t.text_muted };
        header = header.with_child(icon_button(
            "arrows-clockwise",
            &format!("Refresh {}", agent.name),
            ink,
            cx,
            move |_, cx| {
                let session = Session::get(cx);
                if !session.usage.loading && !session.usage.pending.contains(&id) {
                    Session::load_usage(true, Some(id.clone()), cx);
                }
            },
        ));
    }
    let mut body = col()
        .with_key(format!("agent:{}", agent.id))
        .bg(t.bg_panel)
        .radius(radius_lg())
        .pad_left(14.0)
        .pad_right(4.0)
        .pad_v(10.0)
        .gap(12.0)
        .with_child(header);
    if let Some((headline, detail)) = note(agent) {
        body = body.with_child(
            col()
                .pad_right(10.0)
                .gap(2.0)
                .with_child(text(headline).size(fs_sm()).fg(t.text_muted))
                .with_children(
                    detail.map(|why| text(why).size(fs_sm()).fg(t.text_subtle).lines(3)),
                ),
        );
    }
    let mut family: Option<&str> = None;
    let mut limits = col().pad_right(10.0).gap(12.0);
    for window in &agent.windows {
        if let Some(group) = window.group.as_deref().filter(|g| family != Some(*g)) {
            limits = limits.with_child(text(group).size(fs_sm()).bold().fg(t.text_muted).lines(1));
            family = Some(group);
        }
        limits = limits.with_child(limit(window, now, t, cx));
    }
    if !agent.windows.is_empty() {
        body = body.with_child(limits);
    }
    body
}

fn limit(window: &UsageWindow, now: u64, t: &Theme, cx: &App) -> Element {
    let key = format!(
        "limit:{}:{}",
        window.group.as_deref().unwrap_or_default(),
        window.label
    );
    if window.disabled {
        let words = format!("{}: paused", window.label);
        let line = row()
            .gap(8.0)
            .with_child(
                text(window.label.clone())
                    .size(fs_sm())
                    .fg(t.text_muted)
                    .lines(1),
            )
            .with_child(spacer())
            .with_child(text("Paused").size(fs_sm()).fg(t.text_subtle));
        let bar = row()
            .h(BAR_H)
            .radius(BAR_H / 2.0)
            .bg(t.bg_hover)
            .clip()
            .with_child(col().fill_h().grow(100.0));
        return col()
            .with_key(key)
            .gap(6.0)
            .label(&words)
            .with_child(line)
            .with_child(bar);
    }
    let expired = window.resets_at.is_some_and(|at| at <= now);
    let used = if expired {
        0.0
    } else {
        window.used_percent.clamp(0.0, 100.0)
    };
    let share = used / 100.0;
    let threshold = f64::from(crate::shared::prefs::MobilePrefs::get(cx).usage_warning) / 100.;
    let ink = fill(share, threshold, t);
    let resets = window
        .resets_at
        .filter(|&at| at > now)
        .map(|at| duration(at - now));
    let words = match &resets {
        Some(resets) => format!(
            "{}: {}% used, resets in {resets}",
            window.label,
            used.round()
        ),
        None => format!("{}: {}% used", window.label, used.round()),
    };
    let mut line = row()
        .gap(8.0)
        .with_child(text(window.label.clone()).size(fs_sm()).fg(t.text).lines(1));
    if let Some(resets) = resets {
        line = line.with_child(
            text(format!("resets in {resets}"))
                .size(fs_sm())
                .fg(t.text_subtle)
                .lines(1),
        );
    }
    line = line.with_child(spacer()).with_child(
        text(format!("{}% used", used.round()))
            .size(fs_sm())
            .bold()
            .fg(if share >= threshold {
                ink
            } else {
                t.text_muted
            }),
    );
    let filled = if used > 0.0 { used.max(MIN_FILL) } else { 0.0 };
    let mut bar = row().h(BAR_H).radius(BAR_H / 2.0).bg(t.bg_hover).clip();
    if filled > 0.0 {
        bar = bar.with_child(col().fill_h().grow(share_of(filled)).bg(ink));
    }
    if filled < 100.0 {
        bar = bar.with_child(col().fill_h().grow(share_of(100.0 - filled)));
    }
    col()
        .with_key(key)
        .gap(6.0)
        .label(&words)
        .with_child(line)
        .with_child(bar)
}

#[expect(clippy::cast_possible_truncation, reason = "a percentage fits an f32")]
fn share_of(percent: f64) -> f32 {
    percent as f32
}

/// The bar's color for a share of a limit used, from 0 to 1.
fn fill(share: f64, threshold: f64, t: &Theme) -> Hsla {
    if share >= NEARLY_SPENT {
        t.danger
    } else if share >= threshold {
        t.warning
    } else {
        t.accent
    }
}

/// What stands under an agent's name instead of or beside its limits.
fn note(agent: &AgentUsage) -> Option<(String, Option<String>)> {
    if !agent.installed {
        let why = agent
            .status_detail
            .clone()
            .unwrap_or_else(|| "Not installed".to_string());
        return Some((why, None));
    }
    if !agent.signed_in {
        return Some(("Sign in to see limits".to_string(), None));
    }
    if agent.retry_at.is_some() && !agent.windows.is_empty() {
        return None;
    }
    match &agent.error {
        Some(error) => Some(("Can't read limits".to_string(), Some(error.clone()))),
        None => agent
            .windows
            .is_empty()
            .then(|| ("No limits reported".to_string(), None)),
    }
}

/// A plan's name with its first letter capitalized: "max" becomes "Max".
fn capitalized(plan: &str) -> String {
    let mut chars = plan.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// "4m", "1h 5m": the wait left, rounded up so it never reads 0m.
fn wait_left(at: u64, now: u64) -> String {
    let mins = at.saturating_sub(now).div_ceil(60_000).max(1);
    if mins >= 60 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else {
        format!("{mins}m")
    }
}

/// "3h 12m", "2d 4h", "8m".
fn duration(ms: u64) -> String {
    let mins = (ms + 30_000) / 60_000;
    let (days, hours, minutes) = (mins / 1440, mins % 1440 / 60, mins % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// Takes the back gesture for something of the screen's own. Returns whether it did.
pub(crate) fn back(_shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    false
}

/// Whether the screen has something of its own the back gesture would close.
pub(crate) fn has_back(_shell: &Shell) -> bool {
    false
}

/// The screen just came up: it asks the computer for the latest numbers.
pub(crate) fn shown(_shell: &mut Shell, cx: &mut Cx<'_>) {
    if fresh(cx) {
        return;
    }
    request(false, cx);
}

/// Starts the read as soon as the phone is connected, so opening Usage often finds the numbers
/// already here. A reconnect while the screen is up asks again when the last read is old or failed.
pub(crate) fn warm(on_screen: bool, reconnected: bool, cx: &mut Cx<'_>) {
    let (loaded, failed, loading, pending) = {
        let usage = &Session::get(cx).usage;
        (
            usage.loaded,
            usage.error.is_some(),
            usage.loading,
            !usage.pending.is_empty(),
        )
    };
    if !loaded && !failed && !loading && !pending && (on_screen || !usage_ids(cx).is_empty()) {
        // Each agent is asked on its own, so the first answer can show before the slowest one.
        request(false, cx);
        return;
    }
    if on_screen && reconnected && !loading && !pending && (failed || !fresh(cx)) {
        request(false, cx);
    }
}

/// Asks for every usage agent on its own, so a fast one can show before a slow one finishes.
/// One request covering all of them is the fallback before the agent list has arrived.
fn request(refresh: bool, cx: &mut Cx<'_>) {
    let ids = usage_ids(cx);
    let loading = Session::get(cx).usage.loading;
    if !ids.is_empty() && !loading {
        for id in ids {
            Session::load_usage(refresh, Some(id), cx);
        }
        return;
    }
    Session::load_usage(refresh, None, cx);
}

/// Enabled agents the usage screen knows how to show, in list order.
fn usage_ids(cx: &App) -> Vec<String> {
    Session::get(cx)
        .agents
        .list
        .iter()
        .filter(|agent| USAGE_ORDER.contains(&agent.id.as_str()))
        .map(|agent| agent.id.clone())
        .collect()
}

/// Whether the numbers on screen are new enough to keep.
fn fresh(cx: &App) -> bool {
    let usage = &Session::get(cx).usage;
    !usage.agents.is_empty()
        && usage.error.is_none()
        && usage
            .loaded_at
            .is_some_and(|at| at.elapsed().as_secs() < 60)
}
