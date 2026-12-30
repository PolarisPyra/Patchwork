//! Fetching each agent's usage, and the cache that throttles it.

use crate::core::system::Locked;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::core::provider::AgentKind;
use crate::core::system::now_ms;

use super::{ProviderUsage, UsageWindow, antigravity, claude, codex, kimi, opencode};
use super::types::SESSION_LABEL;

const FRESH_FOR: Duration = Duration::from_secs(60);
const MIN_REFRESH: Duration = Duration::from_secs(60);
pub(super) const RATE_LIMIT_BACKOFF: Duration = Duration::from_secs(5 * 60);

/// Why usage couldn't be read.
#[derive(Debug)]
pub(super) struct Failure {
    pub(super) message: String,
    /// Set when the provider asked us to slow down.
    pub(super) retry_after: Option<Duration>,
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

impl From<crate::core::Error> for Failure {
    fn from(error: crate::core::Error) -> Self {
        error.to_string().into()
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            retry_after: None,
        }
    }
}

fn empty(kind: AgentKind) -> ProviderUsage {
    ProviderUsage {
        kind,
        plan: None,
        windows: vec![],
        error: None,
        updated_at: None,
        retry_at: None,
    }
}

fn fetch(kind: AgentKind, since: Option<u64>) -> Result<ProviderUsage, Failure> {
    match kind {
        AgentKind::Claude => claude::usage(empty(kind)),
        AgentKind::Codex => codex::usage(empty(kind), since).map_err(Failure::from),
        AgentKind::Antigravity => antigravity::usage(empty(kind)).map_err(Failure::from),
        AgentKind::OpenCode => opencode::usage(empty(kind)).map_err(Failure::from),
        AgentKind::Kimi => kimi::usage(empty(kind)).map_err(Failure::from),
        _ => Ok(empty(kind)),
    }
}

fn has_expired_window(usage: &ProviderUsage, now_epoch_ms: u64) -> bool {
    usage
        .windows
        .iter()
        .any(|w| !w.disabled && w.resets_at.is_some_and(|at| at <= now_epoch_ms))
}

#[derive(Debug)]
struct Entry {
    fetched: Instant,
    reported: bool,
    usage: ProviderUsage,
    asked: Option<Instant>,
    complete: bool,
    blocked_until: Option<Instant>,
}

#[derive(Debug)]
struct Account {
    id: Option<String>,
    since: Option<u64>,
}

const FOLLOWED: [AgentKind; 4] = [
    AgentKind::Claude,
    AgentKind::Codex,
    AgentKind::Antigravity,
    AgentKind::Kimi,
];

#[derive(Debug, Default)]
pub struct UsageCache {
    entries: Mutex<HashMap<AgentKind, Entry>>,
    in_flight: Mutex<HashSet<AgentKind>>,
    accounts: Mutex<HashMap<AgentKind, Account>>,
}

impl UsageCache {
    pub fn invalidate(&self, kind: AgentKind) {
        self.entries.locked().remove(&kind);
    }

    #[must_use]
    pub fn known(&self, kind: AgentKind) -> Option<ProviderUsage> {
        let entries = self.entries.locked();
        entries.get(&kind).map(|e| e.usage.clone())
    }

    pub fn get(&self, kind: AgentKind, refresh: bool) -> ProviderUsage {
        self.follow_sign_in(kind);
        let since = self.accounts.locked().get(&kind).and_then(|a| a.since);
        self.get_with(kind, refresh, Instant::now(), || fetch(kind, since))
    }

    pub fn follow_sign_ins(&self) -> Vec<AgentKind> {
        FOLLOWED
            .into_iter()
            .filter(|&kind| self.follow_sign_in(kind))
            .collect()
    }

    #[must_use]
    pub fn sign_in_files() -> Vec<String> {
        [
            claude::account_files(),
            codex::account_files(),
            antigravity::account_files(),
            kimi::account_files(),
        ]
        .into_iter()
        .flatten()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
    }

    fn follow_sign_in(&self, kind: AgentKind) -> bool {
        let id = match kind {
            AgentKind::Claude => claude::account(),
            AgentKind::Codex => codex::account(),
            AgentKind::Antigravity => antigravity::account(),
            AgentKind::Kimi => kimi::account(),
            _ => return false,
        };
        let mut accounts = self.accounts.locked();
        let changed = accounts.get(&kind).is_some_and(|known| known.id != id);
        if changed || !accounts.contains_key(&kind) {
            let since = changed.then(now_ms);
            accounts.insert(kind, Account { id, since });
        }
        drop(accounts);
        if changed {
            self.invalidate(kind);
            match kind {
                AgentKind::Claude => claude::forget_plan(),
                AgentKind::Codex => {
                    crate::core::provider::invalidate_models(Some(AgentKind::Codex));
                }
                AgentKind::Antigravity => antigravity::forget_sign_in(),
                AgentKind::Kimi => {
                    crate::core::provider::invalidate_models(Some(AgentKind::Kimi));
                }
                _ => {}
            }
        }
        changed
    }

    fn get_with(
        &self,
        kind: AgentKind,
        refresh: bool,
        now: Instant,
        fetch: impl FnOnce() -> Result<ProviderUsage, Failure>,
    ) -> ProviderUsage {
        let lock = || self.entries.locked();
        let flying = || self.in_flight.locked();
        let entries = lock();
        if let Some(e) = entries.get(&kind) {
            let age = now.saturating_duration_since(e.fetched);
            let blocked = e.blocked_until.is_some_and(|until| now < until);
            let expired = has_expired_window(&e.usage, now_ms());
            let keep = if e.complete {
                !refresh && !expired && age < FRESH_FOR
            } else {
                e.asked
                    .is_some_and(|at| now.saturating_duration_since(at) < MIN_REFRESH)
            };
            if blocked || keep {
                return e.usage.clone();
            }
        }
        if !flying().insert(kind) {
            return entries
                .get(&kind)
                .map_or_else(|| empty(kind), |e| e.usage.clone());
        }
        drop(entries);
        let result = fetch();
        let mut entries = lock();
        flying().remove(&kind);
        if let Some(e) = entries
            .get_mut(&kind)
            .filter(|e| e.reported && e.fetched > now)
        {
            if let Ok(fetched) = result {
                if !fetched.windows.is_empty() {
                    e.usage
                        .windows
                        .retain(|w| !(w.group.is_none() && w.label == "Quota reached"));
                }
                if e.usage.plan.is_none() {
                    e.usage.plan = fetched.plan;
                }
                for window in fetched.windows {
                    if !e.usage.windows.iter().any(|w| w.same_slot(&window)) {
                        e.usage.windows.push(window);
                    }
                }
                e.complete = true;
            }
            e.asked = Some(now);
            return e.usage.clone();
        }
        let complete = entries.get(&kind).is_some_and(|e| e.complete);
        let entry = match result {
            Ok(usage) => Entry {
                fetched: now,
                reported: false,
                usage,
                asked: Some(now),
                complete: true,
                blocked_until: None,
            },
            Err(failure) => {
                log::warn!(agent:? = kind, error:% = failure.message; "could not read {{agent}} usage: {{error}}");
                let mut usage = entries
                    .get(&kind)
                    .map(|e| e.usage.clone())
                    .filter(|u| !u.windows.is_empty())
                    .unwrap_or_else(|| empty(kind));
                usage.error = Some(failure.message);
                let wait = failure.retry_after.map(|d| d.max(MIN_REFRESH));
                usage.retry_at = wait.map(|d| now_ms() + d.as_millis() as u64);
                let keep_complete = complete && !usage.windows.is_empty();
                Entry {
                    fetched: now,
                    reported: false,
                    usage,
                    asked: Some(now),
                    complete: keep_complete,
                    blocked_until: wait.map(|d| now + d),
                }
            }
        };
        let usage = entry.usage.clone();
        entries.insert(kind, entry);
        usage
    }
}

impl UsageCache {
    pub fn record(&self, kind: AgentKind, windows: Vec<UsageWindow>) {
        let mut entries = self.entries.locked();
        let previous = entries.remove(&kind);
        let mut usage = previous.as_ref().map_or_else(
            || ProviderUsage {
                plan: (kind == AgentKind::Claude)
                    .then(claude::stored_plan)
                    .flatten(),
                ..empty(kind)
            },
            |e| e.usage.clone(),
        );
        for window in windows {
            match usage.windows.iter_mut().find(|w| w.same_slot(&window)) {
                Some(w) => *w = window,
                None => usage.windows.push(window),
            }
        }
        usage.error = None;
        usage.updated_at = Some(now_ms());
        entries.insert(
            kind,
            Entry {
                fetched: Instant::now(),
                reported: true,
                usage,
                asked: previous.as_ref().and_then(|e| e.asked),
                complete: previous.as_ref().is_some_and(|e| e.complete),
                blocked_until: previous.and_then(|e| e.blocked_until),
            },
        );
    }
}

/// "Session (5h)" for a 300-minute window, "Weekly" for 10080, and so on.
pub(super) fn window_label(minutes: u64) -> String {
    match minutes {
        300 => SESSION_LABEL.into(),
        10_080 => "Weekly".into(),
        m if m % 1440 == 0 => format!("{}-day", m / 1440),
        m => format!("{}h", (m as f64 / 60.0).round()),
    }
}
