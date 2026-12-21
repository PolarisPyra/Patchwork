//! Which agents' usage is shown, what is known of each, and opening, loading and closing the popover.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui::{EventEmitter, Hsla, prelude::*};
use patchwork_services::platform::now_ms;
use patchwork_client::AppState;
use patchwork_client::local::core::provider::{AgentKind, AgentStatus, detect_agent};
use patchwork_client::local::core::usage::{ProviderUsage, UsageCache};
use patchwork_services::core::projects::watch::FilesWatcher;
use patchwork_ui::Theme;

/// Every agent the popover can show: the ones with plan limits (Claude, Codex, Antigravity), then
/// OpenCode, when they are connected in Settings → Providers.
pub(super) const SHOWN_AGENTS: [AgentKind; 4] = [
    AgentKind::Claude,
    AgentKind::Codex,
    AgentKind::Antigravity,
    AgentKind::OpenCode,
];
/// How long "Up to date" stands in for the plan badge before the badge comes back.
pub(super) const UP_TO_DATE: Duration = Duration::from_millis(1200);
/// How long an agent's install and sign-in check is trusted before opening the popover runs the
/// CLI again. A sign-in change is followed sooner, by watching the CLI's sign-in files.
const STATUS_FRESH_FOR: Duration = Duration::from_secs(5 * 60);
/// How often the open popover redraws, so "5m ago" and "resets in" keep up with the clock.
pub(super) const CLOCK_TICK: Duration = Duration::from_secs(15);

/// What is known of one agent: whether it can be asked, and its numbers once read.
#[derive(Default)]
pub(super) struct Entry {
    pub(super) status: Option<AgentStatus>,
    pub(super) usage: Option<ProviderUsage>,
}

/// What the Usage popover asks of the window around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageEvent {
    /// The popover closed on a key or a press; the keys go back to the window.
    Closed,
}

/// The sidebar footer's Usage button and its popover, with what is known of each agent's limits.
pub struct Usage {
    pub(super) open: bool,
    pub(super) entries: HashMap<AgentKind, Entry>,
    /// Agents whose usage is still being read; each one finishes on its own.
    pub(super) pending: HashSet<AgentKind>,
    /// The agents the person asked to refresh, still being read; only these show "Refreshing…".
    /// A read the popover starts on opening runs quietly behind the numbers already known.
    pub(super) refreshing: HashSet<AgentKind>,
    /// When each agent's install and sign-in were last checked.
    probed: HashMap<AgentKind, Instant>,
    /// When the popover last opened, for its fade and rise into place. None until it first opens,
    /// and until then the button's caret rests without turning.
    pub(super) opened_at: Option<Instant>,
    /// The agent whose last refresh brought nothing new, while "Up to date" shows for it.
    pub(super) up_to_date: Option<AgentKind>,
    /// Whether an API provider is switched on and can run a task.
    pub(super) api_usable: bool,
    /// Whether a redraw in a second is already asked for, for a rate limit's wait.
    pub(super) ticking: bool,
    sign_ins: Option<FilesWatcher>,
}

impl std::fmt::Debug for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Usage")
            .field("open", &self.open)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<UsageEvent> for Usage {}

impl Usage {
    /// The closed popover, which starts reading every shown agent's usage at once, so it opens
    /// on numbers already known rather than on agy's seconds-long `/usage` probe.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::follow_sign_ins(cx);
        Self {
            open: false,
            entries: HashMap::new(),
            pending: HashSet::new(),
            refreshing: HashSet::new(),
            probed: HashMap::new(),
            opened_at: None,
            up_to_date: None,
            api_usable: false,
            ticking: false,
            sign_ins: None,
        }
    }

    /// Reads an agent's usage again once its CLI signs in to another account or signs out.
    fn follow_sign_ins(cx: &mut Context<Self>) {
        let (sender, mut received) = futures::channel::mpsc::unbounded::<Vec<AgentKind>>();
        let core = Arc::clone(AppState::get(cx).core());
        // Register before reading usage so a sign-in during the initial probes
        // is queued. Filesystem setup must not block workspace construction.
        let registration = cx.background_spawn(async move {
            FilesWatcher::start(&UsageCache::sign_in_files(), move |_| {
                let changed = core.usage.follow_sign_ins();
                if !changed.is_empty() {
                    let _ = sender.unbounded_send(changed);
                }
            })
            .inspect_err(|e| log::warn!("couldn't watch CLI sign-ins: {e}"))
            .ok()
        });
        cx.spawn(async move |this, cx| {
            let watcher = registration.await;
            if this
                .update(cx, |this, cx| {
                    this.sign_ins = watcher;
                    let shown = this.shown_agents(cx);
                    this.load(false, &shown, cx);
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            while let Some(changed) = received.next().await {
                let reloaded = this.update(cx, |this, cx| {
                    let shown = this.shown_agents(cx);
                    let kinds: Vec<AgentKind> =
                        changed.into_iter().filter(|k| shown.contains(k)).collect();
                    for kind in &kinds {
                        this.entries.remove(kind);
                    }
                    this.load(false, &kinds, cx);
                });
                if reloaded.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

/// When the provider allows the next usage check, while it is rate-limiting them.
pub(super) fn limited_until(entry: Option<&Entry>, now: u64) -> Option<u64> {
    entry
        .and_then(|e| e.usage.as_ref()?.retry_at)
        .filter(|&at| at > now)
}

/// A limit counts as nearly spent at this much used, and as running low from the second: the
/// points where its bar and number turn to the danger and the warning colour.
const NEARLY_SPENT: f64 = 0.90;
pub(super) const RUNNING_LOW: f64 = 0.70;

/// The fill for a share of a limit already used, 0 to 1 (the web app's `ringColour`).
pub(super) fn fill_colour(share: f64, t: &Theme) -> Hsla {
    if share >= NEARLY_SPENT {
        t.danger
    } else if share >= RUNNING_LOW {
        t.warning
    } else {
        t.accent
    }
}

/// What "Up to date" compares: each limit's name and how much of it is left, to the whole
/// percent the rows show.
fn numbers(usage: &ProviderUsage) -> Vec<(String, i64)> {
    let mut numbers: Vec<(String, i64)> = usage
        .windows
        .iter()
        .map(|w| (w.label.clone(), w.remaining_percent().round() as i64))
        .collect();
    numbers.sort();
    numbers
}

/// "4m", "1h 5m": the wait left, rounded up so it never reads 0m.
pub(super) fn wait_left(at: u64, now: u64) -> String {
    let mins = at.saturating_sub(now).div_ceil(60000).max(1);
    if mins >= 60 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else {
        format!("{mins}m")
    }
}

/// "3h 12m", "2d 4h", "8m".
pub(super) fn duration(ms: u64) -> String {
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
pub(super) fn ago(at: u64, now: u64) -> String {
    let ms = now.saturating_sub(at);
    if ms < 60_000 {
        "now".into()
    } else {
        format!("{} ago", duration(ms))
    }
}

/// Why the agent cannot be asked (`describeAgent`).
pub(super) fn describe_agent(status: Option<&AgentStatus>) -> String {
    match status {
        None => "Unavailable".into(),
        Some(s) if !s.installed => {
            if s.detail.is_empty() {
                "Not installed".into()
            } else {
                s.detail.clone()
            }
        }
        Some(s) if !s.signed_in => "Sign in to see limits".into(),
        Some(_) => "Ready".into(),
    }
}

impl Usage {
    /// Opens or closes the popover as its trigger, a press outside it or Escape asks.
    ///
    /// Opening reads every shown agent's usage again; closing gives the keys back to the window.
    pub(super) fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open == self.open {
            return;
        }
        if !open {
            self.close(cx);
            return;
        }
        self.open = true;
        self.opened_at = Some(Instant::now());
        let shown = self.shown_agents(cx);
        self.load(false, &shown, cx);
        let task = cx.background_spawn(async {
            patchwork_client::local::core::provider::api::providers()
                .iter()
                .any(|p| p.enabled && !p.models.is_empty())
        });
        cx.spawn(async move |this, cx| {
            let usable = task.await;
            this.update(cx, |this, cx| {
                this.api_usable = usable;
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    /// Closes the popover without taking the keys, for when they are going somewhere else.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        }
    }

    /// Closes the popover and gives the keys back to the window.
    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.emit(UsageEvent::Closed);
        cx.notify();
    }

    /// Draws the open popover again after `delay`: each second to count a rate limit's wait
    /// down, else every `CLOCK_TICK` so the times it shows stay current.
    pub(super) fn tick_after(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        patchwork_ui::tasks::after(cx, delay, |this, cx| {
            this.ticking = false;
            cx.notify();
        });
    }

    /// The agents connected in Settings that the popover can show.
    pub(super) fn shown_agents(&self, cx: &gpui::App) -> Vec<AgentKind> {
        SHOWN_AGENTS
            .into_iter()
            .filter(|kind| AppState::get(cx).settings.agents.contains(kind))
            .collect()
    }

    /// Reads each agent's status and, when it is signed in, its numbers. An agent still being
    /// read is skipped, so a slow one is not asked twice.
    pub(super) fn load(&mut self, refresh: bool, kinds: &[AgentKind], cx: &mut Context<Self>) {
        for &kind in kinds {
            // What the core already knows shows at once, so the popover never opens empty
            // while a probe runs: the numbers it brings back replace these. The core's copy can
            // be newer than the popover's, from a turn's report while it was closed.
            if !refresh && let Some(known) = AppState::get(cx).core().usage.known(kind) {
                let entry = self.entries.entry(kind).or_default();
                let newer = entry
                    .usage
                    .as_ref()
                    .is_none_or(|shown| known.updated_at >= shown.updated_at);
                if newer {
                    entry.usage = Some(known);
                }
            }
            if refresh {
                self.refreshing.insert(kind);
            }
            if !self.pending.insert(kind) {
                continue;
            }
            // Running the CLI to check its install and sign-in takes a while; a recent answer
            // stands, so opening the popover asks only for the numbers.
            let known_status = (!refresh)
                .then(|| self.entries.get(&kind).and_then(|e| e.status.clone()))
                .flatten()
                .filter(|_| {
                    self.probed
                        .get(&kind)
                        .is_some_and(|at| at.elapsed() < STATUS_FRESH_FOR)
                });
            let probing = known_status.is_none();
            let core = Arc::clone(AppState::get(cx).core());
            patchwork_ui::tasks::off_thread(
                cx,
                move || {
                    // agy's `/usage` reports a missing sign-in itself, so it runs beside agy's
                    // slow sign-in handshake rather than after it.
                    if kind == AgentKind::Antigravity {
                        let (status, usage) = std::thread::scope(|s| {
                            let usage = s.spawn(|| core.usage.get(kind, refresh));
                            (
                                known_status.unwrap_or_else(|| detect_agent(kind)),
                                usage.join(),
                            )
                        });
                        return Entry {
                            usage: usage.ok().filter(|_| status.installed && status.signed_in),
                            status: Some(status),
                        };
                    }
                    let status = known_status.unwrap_or_else(|| detect_agent(kind));
                    let usage = (status.installed && status.signed_in)
                        .then(|| core.usage.get(kind, refresh));
                    Entry {
                        status: Some(status),
                        usage,
                    }
                },
                move |this, entry, cx| {
                    // A refresh asks the provider again, so "Up to date" says it answered with
                    // the same numbers rather than that nothing was asked.
                    let before = this
                        .entries
                        .get(&kind)
                        .and_then(|e| e.usage.as_ref())
                        .map(numbers);
                    let after = entry.usage.as_ref().map(numbers);
                    let limited = limited_until(Some(&entry), now_ms()).is_some();
                    if refresh && !limited && before.is_some() && before == after {
                        this.up_to_date = Some(kind);
                        patchwork_ui::tasks::after(cx, UP_TO_DATE, move |this, cx| {
                            if this.up_to_date == Some(kind) {
                                this.up_to_date = None;
                                cx.notify();
                            }
                        });
                    }
                    if probing {
                        this.probed.insert(kind, Instant::now());
                    }
                    this.entries.insert(kind, entry);
                    this.pending.remove(&kind);
                    // Refresh was pressed while the quiet read from opening ran: ask again now.
                    if !refresh && this.refreshing.contains(&kind) {
                        this.load(true, &[kind], cx);
                        return;
                    }
                    this.refreshing.remove(&kind);
                    cx.notify();
                },
            );
        }
        cx.notify();
    }
}
