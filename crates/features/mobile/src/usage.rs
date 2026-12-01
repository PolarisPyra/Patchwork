//! Subscription usage popup over the mobile screens, mirroring desktop's Usage popover.
//!
//! Every connected agent is listed at once, each limit a slim bar with how much is used and when
//! it starts over, plus a per-agent refresh button and rate-limit countdown.

// Rust guideline compliant 2026-10-09

use std::time::{SystemTime, UNIX_EPOCH};

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::empty::{Empty, EmptyContent, EmptyHeader, EmptyTitle};
use gpui::component::progress::Progress;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::skeleton::Skeleton;
use gpui::component::{Sizable as _, h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use patchwork_client::{Session, UsageStore};
use patchwork_design_icons::{IconName, Spinner, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xs, radius, radius_lg, tabular_figures};
use patchwork_model::provider::AgentKind;
use patchwork_protocol::usage::{AgentUsage, UsageWindow};
use patchwork_views_logos::agent_logo;

use crate::TOUCH;
use crate::overlay::Overlay;

/// A limit counts as nearly spent at this share used, and as running low from the second: the
/// points where its bar and percentage turn to danger and warning colours.
const NEARLY_SPENT: f64 = 0.90;
const RUNNING_LOW: f64 = 0.70;
/// Minimum non-zero bar fill percentage so a small amount of use stays visible.
const MIN_FILL: f64 = 2.;
/// Corner radius of the popup card, matching the other mobile overlay sheets.
const CARD_RADIUS: f32 = 20.;
/// Padding around each agent's section.
const PAD: f32 = 14.;

/// Current wall-clock time in milliseconds since the Unix epoch.
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Whether any agent currently has an active rate-limit wait that needs a 1s countdown tick.
#[must_use]
pub(crate) fn has_rate_limit(store: &UsageStore, now: u64) -> bool {
    store
        .agents
        .iter()
        .any(|agent| limited_until(agent, now).is_some())
}

/// The Usage popup card drawn inside [`Overlay`].
pub(crate) fn card(
    usage: &UsageStore,
    now: u64,
    safe_top: f32,
    safe_bottom: f32,
    window: &Window,
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> gpui::Div {
    let viewport_h = f32::from(window.viewport_size().height);
    let max_body_h = (viewport_h - safe_top - safe_bottom - 148.).clamp(200., 520.);
    let body = body_elements(usage, now, t);

    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .px_4()
        .pt(px(safe_top + 16.))
        .pb(px(safe_bottom + 16.))
        .child(
            v_flex()
                .id("overlay.usage")
                .occlude()
                .w_full()
                .max_w(px(360.))
                .rounded(px(CARD_RADIUS))
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.border)
                .shadow_lg()
                .overflow_hidden()
                .text_color(t.text)
                .child(header_bar(t, cx))
                .child(
                    div()
                        .id("overlay.usage.scroll")
                        .flex()
                        .flex_col()
                        .max_h(px(max_body_h))
                        // Percentages, reset times and rate-limit countdowns update in place.
                        .font_features(tabular_figures())
                        .overflow_y_scrollbar()
                        .children(body),
                ),
        )
}

/// Top header of the popup: gauge icon, "Usage" title, and a close button.
fn header_bar(t: &Theme, cx: &mut Context<'_, Overlay>) -> AnyElement {
    h_flex()
        .flex_none()
        .h(px(52.))
        .pl_4()
        .pr_2()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(t.border)
        .child(icon(IconName::Gauge, 18.).text_color(t.text_muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child("Usage"),
        )
        .child(
            Button::new("overlay.usage.close")
                .ghost()
                .size(px(TOUCH))
                .p_0()
                .rounded_full()
                .accessibility_label("Close")
                .debug_selector(|| "overlay.usage.close".into())
                .child(icon(IconName::X, 18.).text_color(t.text_muted))
                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
        )
        .into_any_element()
}

/// The scrollable body: loading skeletons, empty/error state, or one section per connected agent.
fn body_elements(usage: &UsageStore, now: u64, t: &Theme) -> Vec<AnyElement> {
    if !usage.loaded && usage.loading {
        return vec![loading_skeleton().into_any_element()];
    }
    if usage.agents.is_empty() {
        let failed = usage.configured || usage.api_usable || usage.error.is_some();
        let title = if failed {
            "Unable to get usage stats"
        } else {
            "No agents connected"
        };
        let empty = Empty::new()
            .border_0()
            .p_5()
            .header(EmptyHeader::new().title(EmptyTitle::new().child(title)));
        let empty = if failed {
            empty.content(
                EmptyContent::new().child(
                    Button::new("usage-retry")
                        .small()
                        .outline()
                        .h(px(36.))
                        .px_4()
                        .rounded_full()
                        .label("Retry")
                        .debug_selector(|| "usage.retry".into())
                        .on_click(|_, _, cx| Session::load_usage(true, None, cx)),
                ),
            )
        } else {
            empty
        };
        return vec![empty.into_any_element()];
    }

    usage
        .agents
        .iter()
        .enumerate()
        .map(|(i, agent)| {
            let state = SectionState {
                first: i == 0,
                busy: usage.loading || usage.pending.contains(&agent.id),
                up_to_date: usage.up_to_date.as_deref() == Some(agent.id.as_str()),
            };
            agent_section(agent, state, now, t)
        })
        .collect()
}

/// Initial loading placeholder matching the shape of an agent section.
fn loading_skeleton() -> impl IntoElement {
    v_flex()
        .id("usage-loading")
        .aria_label("Loading")
        .p(px(PAD))
        .gap_3()
        .child(
            h_flex()
                .gap_2p5()
                .items_center()
                .child(Skeleton::new().size_8().rounded(px(radius_lg())))
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1p5()
                        .child(Skeleton::new().w_1_3().h_3())
                        .child(Skeleton::new().w_1_2().h_2p5()),
                ),
        )
        .child(
            v_flex()
                .gap_1p5()
                .child(Skeleton::new().w_1_2().h_3())
                .child(Skeleton::new().h_1p5().rounded_full()),
        )
        .child(
            v_flex()
                .gap_1p5()
                .child(Skeleton::new().w_2_5().h_3())
                .child(Skeleton::new().h_1p5().rounded_full()),
        )
}

/// Visual state flags for one agent's section.
#[derive(Clone, Copy)]
struct SectionState {
    /// The first section has no top divider.
    first: bool,
    /// Usage numbers are currently refreshing; the refresh button spins.
    busy: bool,
    /// A manual refresh returned identical percentages; briefly show "Up to date".
    up_to_date: bool,
}

/// One agent's section: logo, name, plan/status subline, refresh button, note, and limit rows.
fn agent_section(agent: &AgentUsage, state: SectionState, now: u64, t: &Theme) -> AnyElement {
    let ready = agent.installed && agent.signed_in;
    let limited = limited_until(agent, now);
    let refresh_label = limited.map_or_else(
        || format!("Refresh {}", agent.name),
        |at| format!("Rate limited, try again in {}", wait_left(at, now)),
    );

    let plan = agent.plan.as_deref().map(capitalized);
    let when = if state.busy {
        Some("Refreshing…".to_string())
    } else if state.up_to_date {
        Some("Up to date".to_string())
    } else {
        agent.updated_at.map(|at| ago(at, now))
    };
    let subline = if let Some(at) = limited {
        Some((format!("Rate limited · {}", wait_left(at, now)), t.danger))
    } else {
        let parts: Vec<String> = plan.into_iter().chain(when).collect();
        (!parts.is_empty()).then(|| (parts.join(" · "), t.text_subtle))
    };

    let agent_id = agent.id.clone();
    let busy = state.busy;
    let refresh = ready.then(|| {
        Button::new(SharedString::from(format!("usage-refresh-{}", agent.id)))
            .ghost()
            .accessibility_label(refresh_label)
            .size(px(36.))
            .p_0()
            .mr_neg_2()
            .flex_none()
            .rounded(px(radius()))
            .text_color(t.text_subtle)
            .child(if state.busy {
                Spinner::new()
                    .with_size(px(14.))
                    .color(t.text_subtle)
                    .into_any_element()
            } else {
                icon(IconName::ArrowsClockwise, 16.).into_any_element()
            })
            .on_click(move |_, _, cx| {
                if !busy {
                    Session::load_usage(true, Some(agent_id.clone()), cx);
                }
            })
    });

    let logo = match agent_kind(&agent.id) {
        Some(kind) => agent_logo(kind, None, 16.),
        None => icon(IconName::Sparkle, 16.)
            .text_color(t.text_muted)
            .into_any_element(),
    };

    let name_line = (fs_sm() * 1.4).round();
    let header = h_flex()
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
                .child(logo),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(
                    h_flex()
                        .h(px(name_line))
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(fs_sm()))
                                .line_height(px(name_line))
                                .font_weight(FontWeight::MEDIUM)
                                .child(agent.name.clone()),
                        )
                        .children(refresh),
                )
                .children(subline.map(|(text, colour)| {
                    div()
                        .id(SharedString::from(format!("usage-status-{}", agent.id)))
                        .role(Role::Status)
                        .truncate()
                        .text_size(px(fs_xs()))
                        .line_height(gpui::relative(1.3))
                        .text_color(colour)
                        .child(text)
                })),
        );

    let mut rows: Vec<AnyElement> = Vec::new();
    let mut family: Option<&str> = None;
    for window in &agent.windows {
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
        rows.push(limit_row(&agent.id, window, now, t));
    }

    v_flex()
        .id(SharedString::from(format!("usage-agent-{}", agent.id)))
        .role(Role::Group)
        .aria_label(agent.name.clone())
        .flex_none()
        .gap_3()
        .p(px(PAD))
        .when(!state.first, |s| s.border_t_1().border_color(t.border))
        .child(header)
        .children(note(agent).map(|(headline, detail)| {
            v_flex()
                .id(SharedString::from(format!("usage-note-{}", agent.id)))
                .gap_0p5()
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(headline),
                )
                .children(detail.map(|why| {
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(why)
                }))
        }))
        .when(!rows.is_empty(), |s| {
            s.child(
                v_flex()
                    .id(SharedString::from(format!("usage-limits-{}", agent.id)))
                    .role(Role::List)
                    .gap_2p5()
                    .children(rows),
            )
        })
        .into_any_element()
}

/// One limit row: label, reset countdown, percentage used, and coloured progress bar.
fn limit_row(agent_id: &str, window: &UsageWindow, now: u64, t: &Theme) -> AnyElement {
    let used = window.used_percent.clamp(0., 100.);
    let share = used / 100.;
    let colour = fill_colour(share, t);
    let resets = window.resets_at.map(|at| duration(at.saturating_sub(now)));
    let name = match &window.group {
        Some(group) => format!("{group} · {}", window.label),
        None => window.label.clone(),
    };
    let aria = match &resets {
        Some(resets) => format!("{name}: {}% used, resets in {resets}", used.round()),
        None => format!("{name}: {}% used", used.round()),
    };
    let fill = if used > 0. { used.max(MIN_FILL) } else { 0. };

    v_flex()
        .id(SharedString::from(format!(
            "usage-window-{agent_id}-{name}"
        )))
        .role(Role::ListItem)
        .aria_label(aria)
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .text_size(px(fs_sm()))
                .line_height(gpui::relative(1.33))
                .child(div().min_w_0().truncate().child(window.label.clone()))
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
                        .text_color(if share >= RUNNING_LOW {
                            colour
                        } else {
                            t.text_muted
                        })
                        .child(format!("{}%", used.round())),
                ),
        )
        .child(
            Progress::new(SharedString::from(format!("usage-bar-{agent_id}-{name}")))
                .xsmall()
                .color(colour)
                .value(fill as f32),
        )
        .into_any_element()
}

/// Maps a wire agent ID to the desktop [`AgentKind`] logo key.
fn agent_kind(id: &str) -> Option<AgentKind> {
    match id {
        "claude" => Some(AgentKind::Claude),
        "codex" => Some(AgentKind::Codex),
        "antigravity" => Some(AgentKind::Antigravity),
        "opencode" => Some(AgentKind::OpenCode),
        "api" => Some(AgentKind::Api),
        _ => None,
    }
}

/// When the provider allows the next usage check, while it is rate-limiting them.
fn limited_until(agent: &AgentUsage, now: u64) -> Option<u64> {
    agent.retry_at.filter(|&at| at > now)
}

/// The bar fill colour for a share of a limit used (0..=1).
fn fill_colour(share: f64, t: &Theme) -> Hsla {
    if share >= NEARLY_SPENT {
        t.danger
    } else if share >= RUNNING_LOW {
        t.warning
    } else {
        t.accent
    }
}

/// Capitalizes the first character of a plan name (`"max"` -> `"Max"`).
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
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "reset durations are bounded non-negative millisecond spans"
)]
fn duration(ms: u64) -> String {
    let mins = (ms as f64 / 60_000.).round() as u64;
    let (days, hours, minutes) = (mins / 1440, mins % 1440 / 60, mins % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// "now", "5m ago": how long since the provider last reported.
fn ago(at: u64, now: u64) -> String {
    let ms = now.saturating_sub(at);
    if ms < 60_000 {
        "now".into()
    } else {
        format!("{} ago", duration(ms))
    }
}

/// What stands below an agent's header instead of or beside its limits.
fn note(agent: &AgentUsage) -> Option<(String, Option<String>)> {
    if !agent.installed {
        let msg = agent
            .status_detail
            .clone()
            .unwrap_or_else(|| "Not installed".to_string());
        return Some((msg, None));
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

#[cfg(test)]
mod tests {
    use patchwork_design_theme::Theme;
    use patchwork_protocol::usage::{AgentUsage, UsageWindow};

    use super::{ago, capitalized, duration, fill_colour, limited_until, note, wait_left};

    fn sample_agent() -> AgentUsage {
        AgentUsage {
            id: "claude".into(),
            name: "Claude".into(),
            installed: true,
            signed_in: true,
            status_detail: None,
            plan: Some("max".into()),
            windows: vec![UsageWindow {
                label: "Session (5h)".into(),
                group: None,
                used_percent: 45.,
                resets_at: Some(1_000_000),
            }],
            error: None,
            updated_at: Some(900_000),
            retry_at: None,
        }
    }

    #[test]
    fn formatting_helpers_match_desktop_copy() {
        assert_eq!(capitalized("max"), "Max");
        assert_eq!(capitalized(""), "");
        assert_eq!(duration(8 * 60_000), "8m");
        assert_eq!(duration((3 * 60 + 12) * 60_000), "3h 12m");
        assert_eq!(duration((2 * 24 + 4) * 3_600_000), "2d 4h");
        assert_eq!(ago(100_000, 145_000), "now");
        assert_eq!(ago(100_000, 400_000), "5m ago");
        assert_eq!(wait_left(101_000, 100_000), "1m");
        assert_eq!(wait_left(100_000 + 65 * 60_000, 100_000), "1h 5m");
    }

    #[test]
    fn fill_colour_transitions_at_warning_and_danger_thresholds() {
        let t = Theme::dark();
        assert_eq!(fill_colour(0.25, &t), t.accent);
        assert_eq!(fill_colour(0.70, &t), t.warning);
        assert_eq!(fill_colour(0.90, &t), t.danger);
    }

    #[test]
    fn note_and_rate_limit_cover_status_error_and_empty_states() {
        let mut agent = sample_agent();
        assert_eq!(note(&agent), None);

        agent.retry_at = Some(2_000);
        assert_eq!(limited_until(&agent, 1_000), Some(2_000));
        assert_eq!(limited_until(&agent, 2_000), None);
        agent.error = Some("rate limited".into());
        assert_eq!(note(&agent), None);

        agent.retry_at = None;
        assert_eq!(
            note(&agent),
            Some(("Can't read limits".into(), Some("rate limited".into())))
        );

        agent.error = None;
        agent.windows.clear();
        assert_eq!(note(&agent), Some(("No limits reported".into(), None)));

        agent.signed_in = false;
        assert_eq!(note(&agent), Some(("Sign in to see limits".into(), None)));

        agent.installed = false;
        assert_eq!(note(&agent), Some(("Not installed".into(), None)));
    }

    #[gpui::test]
    fn drawer_usage_button_opens_and_closes_usage_popup(cx: &mut gpui::TestAppContext) {
        use std::path::PathBuf;

        use gpui::{
            AppContext as _, BorrowAppContext as _, Bounds, Entity, IntoElement,
            ParentElement as _, Point, Render, Styled as _, VisualTestContext, Window,
            WindowBounds, WindowOptions, div, px, size,
        };
        use patchwork_client::{Capabilities, Features, Session};
        use patchwork_design_theme::Theme;
        use patchwork_protocol::app::ServerInfo;

        use crate::drawer::DrawerScreen;
        use crate::overlay::{self, Overlay};

        struct Shell {
            drawer: Entity<DrawerScreen>,
            overlay: Entity<Overlay>,
        }

        impl Render for Shell {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui::Context<'_, Self>,
            ) -> impl IntoElement {
                div()
                    .relative()
                    .size_full()
                    .child(self.drawer.clone())
                    .child(self.overlay.clone())
            }
        }

        let (window, _) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            cx.update_global::<Session, _>(|session, _| {
                session.server = Some(ServerInfo {
                    version: "26.12.7".into(),
                    platform: "linux".into(),
                    home_dir: None,
                    data_dir: PathBuf::new(),
                    capabilities: Capabilities::current(),
                });
                session.usage.loaded = true;
                session.usage.configured = true;
                session.usage.agents = vec![sample_agent()];
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(360.), px(760.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                let drawer = cx.new(|cx| DrawerScreen::new(window, cx));
                let overlay = cx.new(Overlay::new);
                cx.new(|_| Shell { drawer, overlay })
            })
            .expect("a test window")
        });

        let mut vcx = VisualTestContext::from_window(window, cx);
        vcx.run_until_parked();

        let settings = vcx
            .debug_bounds("drawer.settings")
            .expect("drawer.settings laid out");
        let usage = vcx
            .debug_bounds("drawer.usage")
            .expect("drawer.usage laid out");
        assert!(
            usage.left() > settings.right(),
            "usage button should sit to the right of settings: settings={settings:?}, usage={usage:?}"
        );
        assert!(
            (f32::from(usage.top()) - f32::from(settings.top())).abs() < 2.,
            "usage and settings should share the footer row"
        );
        assert!(!vcx.read(overlay::is_open));

        // Tap the Usage circle icon to open the usage popup.
        vcx.simulate_click(usage.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        assert!(vcx.read(overlay::is_open));
        let close = vcx
            .debug_bounds("overlay.usage.close")
            .expect("usage popup close button laid out");

        // Tap close to dismiss the popup.
        vcx.simulate_click(close.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        assert!(!vcx.read(overlay::is_open));

        // When the paired desktop doesn't advertise Features::USAGE (release builds), gating opens
        // the warning dialog instead of the usage popup.
        if !crate::DEV_BUILD {
            vcx.update(|_, cx| {
                cx.update_global::<Session, _>(|session, _| {
                    if let Some(server) = session.server.as_mut() {
                        server.capabilities.features = Features::BASELINE;
                    }
                });
            });
            vcx.simulate_click(usage.center(), gpui::Modifiers::none());
            vcx.run_until_parked();
            assert!(vcx.debug_bounds("overlay.confirm.cancel").is_some());
            assert!(vcx.debug_bounds("overlay.usage.close").is_none());
        }
    }
}
