//! Subscription usage limits per connected agent, loaded on demand from the host.

use std::collections::HashSet;

use patchwork_protocol::usage::{AgentUsage, UsageSnapshot};

/// Subscription usage limits for connected agents, plus in-flight refresh state.
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent usage snapshot and load flags"
)]
#[derive(Debug, Clone, Default)]
pub struct UsageStore {
    /// Connected agents' usage limits, in host display order.
    pub agents: Vec<AgentUsage>,
    /// Whether at least one usage-capable agent is configured on the host.
    pub configured: bool,
    /// Whether an API provider is enabled and usable on the host.
    pub api_usable: bool,
    /// Whether an initial snapshot has arrived at least once.
    pub loaded: bool,
    pub loaded_at: Option<std::time::Instant>,
    /// Whether a full usage load is currently in flight.
    pub loading: bool,
    /// Wire IDs of agents whose individual refresh is currently in flight.
    pub pending: HashSet<String>,
    /// Agent whose manual refresh returned identical numbers, while "Up to date" shows for it.
    pub up_to_date: Option<String>,
    /// Why the last usage request failed, if any.
    pub error: Option<String>,
}

impl UsageStore {
    /// Drops transient in-flight refresh markers while keeping cached usage data.
    pub fn clear_loading(&mut self) {
        self.loading = false;
        self.pending.clear();
        self.up_to_date = None;
    }

    /// Applies a `usage.list` answer. When `agent` is `Some`, updates that agent in place and
    /// returns `true` if `refresh` was set and its rounded remaining percentages did not change
    /// (and it is not currently rate-limited).
    pub fn apply(
        &mut self,
        snapshot: UsageSnapshot,
        agent: Option<&str>,
        refresh: bool,
        now_ms: u64,
    ) -> bool {
        self.error = None;
        self.configured = snapshot.configured;
        self.api_usable = snapshot.api_usable;
        if let Some(id) = agent {
            self.pending.remove(id);
            let before = self.agents.iter().find(|entry| entry.id == id).map(numbers);
            if let Some(updated) = snapshot.agents.into_iter().find(|entry| entry.id == id) {
                let limited = updated.retry_at.is_some_and(|at| at > now_ms);
                let after = numbers(&updated);
                let unchanged = refresh && !limited && before.as_ref() == Some(&after);
                if let Some(slot) = self.agents.iter_mut().find(|entry| entry.id == id) {
                    *slot = updated;
                } else {
                    self.agents.push(updated);
                }
                self.loaded = true;
                return unchanged;
            }
            self.loaded = true;
            return false;
        }
        self.loading = false;
        self.loaded_at = Some(std::time::Instant::now());
        self.loaded = true;
        self.agents = snapshot.agents;
        false
    }
}

fn numbers(usage: &AgentUsage) -> Vec<(Option<String>, String, bool, i64)> {
    let mut out: Vec<(Option<String>, String, bool, i64)> = usage
        .windows
        .iter()
        .map(|w| {
            (
                w.group.clone(),
                w.label.clone(),
                w.disabled,
                w.remaining_percent().round() as i64,
            )
        })
        .collect();
    out.sort();
    out
}
