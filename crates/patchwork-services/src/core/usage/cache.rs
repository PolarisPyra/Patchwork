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
    ProviderUsage::empty(kind)
}

/// The added profile a cache reads for, when it is not the provider's own sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Scope {
    provider: AgentKind,
    home: std::path::PathBuf,
}

fn fetch(
    kind: AgentKind,
    since: Option<u64>,
    scope: Option<&Scope>,
) -> Result<ProviderUsage, Failure> {
    match kind {
        AgentKind::Claude => Ok(claude::usage(empty(kind))),
        AgentKind::Codex => {
            codex::usage_for(scope.map(|scope| scope.home.as_path()), empty(kind), since)
                .map_err(Failure::from)
        }
        AgentKind::Antigravity => {
            antigravity::usage_in(scope.map(|scope| scope.home.as_path()), empty(kind))
                .map_err(Failure::from)
        }
        AgentKind::OpenCode => opencode::usage(empty(kind)).map_err(Failure::from),
        AgentKind::Kimi => kimi::usage(empty(kind)).map_err(Failure::from),
        AgentKind::Grok => crate::providers::grok::usage::usage(
            scope.map(|scope| scope.home.as_path()),
            empty(kind),
        )
        .map_err(Failure::from),
        _ => Ok(empty(kind)),
    }
}

/// Whether `entry` can be shown without asking the provider again.
fn reusable(entry: &Entry, refresh: bool, now: Instant) -> bool {
    let age = now.saturating_duration_since(entry.fetched);
    let blocked = entry.blocked_until.is_some_and(|until| now < until);
    let expired = has_expired_window(&entry.usage, now_ms());
    let keep = if entry.complete {
        !refresh && !expired && age < FRESH_FOR
    } else {
        entry
            .asked
            .is_some_and(|at| now.saturating_duration_since(at) < MIN_REFRESH)
    };
    blocked || keep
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
    /// The added profile this cache reads for; None for the provider's own sign-in.
    scope: Option<Scope>,
}

impl UsageCache {
    /// A cache for an added profile of `provider`, whose live reads use `home` (its
    /// `CODEX_HOME` or `CLAUDE_CONFIG_DIR`).
    #[must_use]
    pub fn for_profile(provider: AgentKind, home: std::path::PathBuf) -> Self {
        Self {
            scope: Some(Scope { provider, home }),
            ..Self::default()
        }
    }

    pub fn invalidate(&self, kind: AgentKind) {
        self.entries.locked().remove(&kind);
    }

    #[must_use]
    pub fn known(&self, kind: AgentKind) -> Option<ProviderUsage> {
        let entries = self.entries.locked();
        entries.get(&kind).map(|e| e.usage.clone())
    }

    /// A reading [`Self::get`] would return without asking the provider. Sign-in changes drop it,
    /// the same way a live read does.
    #[must_use]
    pub fn fresh(&self, kind: AgentKind) -> Option<ProviderUsage> {
        if self.scope.is_none() {
            self.follow_sign_in(kind);
        }
        let entries = self.entries.locked();
        let entry = entries.get(&kind)?;
        reusable(entry, false, Instant::now()).then(|| entry.usage.clone())
    }

    pub fn get(&self, kind: AgentKind, refresh: bool) -> ProviderUsage {
        if self.scope.is_none() {
            self.follow_sign_in(kind);
        }
        let since = self.accounts.locked().get(&kind).and_then(|a| a.since);
        let scope = self.scope.clone();
        self.get_with(kind, refresh, Instant::now(), || {
            fetch(kind, since, scope.as_ref())
        })
    }

    pub fn follow_sign_ins(&self) -> Vec<AgentKind> {
        if self.scope.is_some() {
            return Vec::new();
        }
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
        if let Some(e) = entries.get(&kind)
            && reusable(e, refresh, now)
        {
            return e.usage.clone();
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
        let previous = entries.get(&kind).map(|e| e.usage.clone());
        let entry = match result {
            Ok(mut usage) => {
                if let Some(previous) = previous {
                    if usage.plan.is_none() {
                        usage.plan.clone_from(&previous.plan);
                    }
                    // A provider with no live read (Claude) keeps the windows its own events
                    // reported, instead of replacing them with "not reported yet".
                    if usage.windows.is_empty()
                        && usage.error.is_some()
                        && !previous.windows.is_empty()
                    {
                        let mut kept = previous;
                        kept.error = None;
                        usage = kept;
                    }
                }
                Entry {
                    fetched: now,
                    reported: false,
                    usage,
                    asked: Some(now),
                    complete: true,
                    blocked_until: None,
                }
            }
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
        let mut usage = previous
            .as_ref()
            .map_or_else(|| empty(kind), |e| e.usage.clone());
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
