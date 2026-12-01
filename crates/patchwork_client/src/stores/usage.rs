//! Subscription usage limits per connected agent, loaded on demand from the host.

// Rust guideline compliant 2026-10-09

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
        self.loaded = true;
        self.agents = snapshot.agents;
        false
    }
}

/// What "Up to date" compares: each limit's name and rounded remaining percentage.
fn numbers(usage: &AgentUsage) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = usage
        .windows
        .iter()
        .map(|w| (w.label.clone(), w.remaining_percent().round() as i64))
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::usage::{AgentUsage, UsageSnapshot, UsageWindow};

    use super::UsageStore;

    fn claude(used: f64) -> AgentUsage {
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
                used_percent: used,
                resets_at: Some(10_000),
            }],
            error: None,
            updated_at: Some(1_000),
            retry_at: None,
        }
    }

    #[test]
    fn full_load_replaces_agents_and_single_refresh_reports_unchanged() {
        let mut store = UsageStore {
            loading: true,
            ..UsageStore::default()
        };
        let initial = UsageSnapshot {
            agents: vec![claude(25.0)],
            configured: true,
            api_usable: false,
        };
        assert!(!store.apply(initial, None, false, 2_000));
        assert!(store.loaded);
        assert!(!store.loading);
        assert_eq!(store.agents.len(), 1);

        // Single-agent refresh with identical numbers returns unchanged = true.
        store.pending.insert("claude".into());
        let same = UsageSnapshot {
            agents: vec![claude(25.0)],
            configured: true,
            api_usable: false,
        };
        assert!(store.apply(same, Some("claude"), true, 3_000));
        assert!(!store.pending.contains("claude"));

        // Single-agent refresh with new numbers updates in place and returns unchanged = false.
        let changed = UsageSnapshot {
            agents: vec![claude(40.0)],
            configured: true,
            api_usable: false,
        };
        assert!(!store.apply(changed, Some("claude"), true, 4_000));
        assert_eq!(store.agents[0].windows[0].used_percent, 40.0);
    }
}
