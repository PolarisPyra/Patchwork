//! Asking an agent CLI about itself: running it briefly with a time limit, and reading its
//! version, sign-in, and models.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::accounts::Account;
use crate::platform::Locked;
use super::{AgentKind, AgentStatus, ModelOption, ProviderKind, agent_binary, agent_command, located};

#[doc(inline)]
pub use crate::providers::core::Probe;
pub(super) use crate::providers::core::PROBE_TIMEOUT;
use crate::providers::core::{probe_command, version_in, version_output};

/// Runs the agent CLI with `args`. Returns None if it cannot start or exceeds
/// `PROBE_TIMEOUT` (the process group is killed in that case).
#[must_use]
pub fn probe(kind: AgentKind, args: &[&str]) -> Option<Probe> {
    probe_until(kind, args, |_| false)
}

/// Runs a CLI probe and stops it early once `done` accepts the output.
///
/// Like `probe`, but also ends the process once `done` accepts the stdout so far, and returns
/// that output as a success. Some CLIs print their answer and then keep running, so waiting
/// for them to exit would only ever reach the timeout.
pub fn probe_until(kind: AgentKind, args: &[&str], done: impl Fn(&str) -> bool) -> Option<Probe> {
    let cmd = agent_command(kind).ok()?;
    probe_command(cmd, args, PROBE_TIMEOUT, done)
}

/// Like `probe`, but runs in `dir` and allows `timeout`.
#[must_use]
pub fn probe_in(kind: AgentKind, args: &[&str], dir: &Path, timeout: Duration) -> Option<Probe> {
    let mut cmd = agent_command(kind).ok()?;
    cmd.current_dir(dir);
    probe_command(cmd, args, timeout, |_| false)
}

/// Like `probe_in`, on the account `account` of `agent`, or on its own sign-in with None.
///
/// The account is checked first, so a one-off call never runs on another identity than the one
/// asked for.
#[must_use]
pub fn probe_account(
    agent: AgentKind,
    account: Option<&Account>,
    args: &[&str],
    dir: &Path,
    timeout: Duration,
) -> Option<Probe> {
    let mut cmd = agent_command(agent).ok()?;
    cmd.current_dir(dir);
    if let Some(account) = account {
        if account.provider != agent {
            return None;
        }
        crate::core::accounts::check_account(account).ok()?;
        crate::core::accounts::apply_command(account, &mut cmd);
    }
    probe_command(cmd, args, timeout, |_| false)
}

/// Like `probe_account`, for Claude.
#[must_use]
pub fn probe_claude(
    account: Option<&Account>,
    args: &[&str],
    dir: &Path,
    timeout: Duration,
) -> Option<Probe> {
    probe_account(AgentKind::Claude, account, args, dir, timeout)
}

/// Checks whether `kind`'s CLI is installed, reads its version, and fills in sign-in status.
#[must_use]
pub fn detect_agent(kind: AgentKind) -> AgentStatus {
    let mut status = AgentStatus {
        kind,
        installed: false,
        version: None,
        signed_in: false,
        detail: "Not installed".into(),
    };
    // API providers run in Patchwork itself, so there is no CLI to probe.
    if kind.identity().cli.is_none() {
        kind.provider().sign_in(&mut status);
        return status;
    }
    let Some(version) = version_text(kind) else {
        if let Some(path) = located(kind) {
            status.detail = if path.is_file() {
                format!("Could not run {}", path.display())
            } else {
                format!("No file at {}", path.display())
            };
        }
        return status;
    };
    status.installed = true;
    status.version = version_in(&version);
    kind.provider().sign_in(&mut status);
    status
}

/// The CLI's version, as `--version` prints it.
#[must_use]
pub fn cli_version(kind: AgentKind) -> Option<String> {
    version_in(&version_text(kind)?)
}

/// What `kind`'s CLI prints for `--version`, shared with every other caller until it changes.
fn version_text(kind: AgentKind) -> Option<String> {
    let bin = agent_binary(kind).ok()?;
    version_output(&bin, || probe(kind, &["--version"]))
}

/// How long a slow CLI model listing is reused before asking the CLI again.
const MODEL_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// Shorter TTL when the CLI returned only the default entry, so signing in or starting a local
/// server recovers promptly without repeatedly hammering a failing CLI.
const MODEL_CACHE_FAILED_TTL: Duration = Duration::from_secs(5);

/// A model listing under way, which callers asking for the same agent meanwhile wait for.
type Listing = Arc<Mutex<Option<Vec<ModelOption>>>>;

struct CachedModels {
    fetched: Instant,
    models: Vec<ModelOption>,
}

struct ModelState {
    generations: Vec<(AgentKind, u64)>,
    cache: Vec<(AgentKind, CachedModels)>,
    in_flight: Vec<(AgentKind, Listing)>,
}

impl ModelState {
    fn generation(&self, kind: AgentKind) -> u64 {
        self.generations
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or(0, |(_, g)| *g)
    }

    fn bump(&mut self, kind: AgentKind) {
        if let Some((_, g)) = self.generations.iter_mut().find(|(k, _)| *k == kind) {
            *g = g.wrapping_add(1);
        } else {
            self.generations.push((kind, 1));
        }
    }
}

static MODELS: Mutex<ModelState> = Mutex::new(ModelState {
    generations: Vec::new(),
    cache: Vec::new(),
    in_flight: Vec::new(),
});

/// Whether `kind` spawns a CLI subprocess to discover models and benefits from short-term caching.
///
/// API and Claude read fast local files; Antigravity and listed ACP agents maintain their own
/// caches.
const fn caches_models(kind: AgentKind) -> bool {
    matches!(kind, AgentKind::Codex | AgentKind::OpenCode)
}

pub fn invalidate_models(kind: Option<AgentKind>) {
    let mut state = MODELS.locked();
    match kind {
        Some(target) if caches_models(target) => {
            state.bump(target);
            state.cache.retain(|(k, _)| *k != target);
            state.in_flight.retain(|(k, _)| *k != target);
        }
        Some(AgentKind::Antigravity) => {
            drop(state);
            crate::providers::antigravity::probe::invalidate_probe_cache();
        }
        Some(AgentKind::Grok) => {
            drop(state);
            crate::providers::grok::invalidate_probe_cache();
        }
        Some(target) if target.is_listed_acp() => {
            drop(state);
            crate::providers::acp::invalidate_models(Some(target));
        }
        Some(_) => {}
        None => {
            for cached in [AgentKind::Codex, AgentKind::OpenCode] {
                state.bump(cached);
            }
            state.cache.clear();
            state.in_flight.retain(|(k, _)| !caches_models(*k));
            drop(state);
            crate::providers::antigravity::probe::invalidate_probe_cache();
            crate::providers::grok::invalidate_probe_cache();
            crate::providers::acp::invalidate_models(None);
        }
    }
}

/// Drops any cached models for `kind` and reads them fresh from the provider.
#[must_use]
pub fn refresh_models(kind: AgentKind) -> Vec<ModelOption> {
    invalidate_models(Some(kind));
    list_models(kind)
}

/// Models offered for `kind`, starting with the CLI default.
///
/// Callers asking for the same agent while a listing runs (the composer, Settings and the startup
/// refresh often do) share that run instead of each starting the CLI. Slow CLI-spawning providers
/// (`Codex` and `OpenCode`) reuse recent results until the cache expires or [`invalidate_models`]
/// clears them.
#[must_use]
pub fn list_models(kind: AgentKind) -> Vec<ModelOption> {
    let mut state = MODELS.locked();
    if caches_models(kind)
        && let Some((_, entry)) = state.cache.iter().find(|(k, _)| *k == kind)
    {
        let ttl = if entry.models.len() > 1 {
            MODEL_CACHE_TTL
        } else {
            MODEL_CACHE_FAILED_TTL
        };
        if entry.fetched.elapsed() < ttl {
            return entry.models.clone();
        }
    }
    if let Some((_, running)) = state.in_flight.iter().find(|(k, _)| *k == kind) {
        let running = Arc::clone(running);
        drop(state);
        if let Some(models) = running.locked().as_ref() {
            return models.clone();
        }
        return read_models(kind);
    }
    let start_gen = state.generation(kind);
    let running = Listing::default();
    let mut result = running.locked();
    state.in_flight.push((kind, Arc::clone(&running)));
    drop(state);

    let models = read_models(kind);
    *result = Some(models.clone());
    let mut state = MODELS.locked();
    if caches_models(kind) && state.generation(kind) == start_gen {
        state.cache.retain(|(k, _)| *k != kind);
        state.cache.push((
            kind,
            CachedModels {
                fetched: Instant::now(),
                models: models.clone(),
            },
        ));
    }
    state
        .in_flight
        .retain(|(_, listing)| !Arc::ptr_eq(listing, &running));
    drop(state);
    drop(result);
    models
}

fn read_models(kind: AgentKind) -> Vec<ModelOption> {
    let (default_model, models) = kind.provider().models();
    let default_model = default_model.filter(|m| !m.trim().is_empty());
    // The default inherits the official context window and efforts of the model it resolves to.
    let resolved_default = default_model
        .as_deref()
        .and_then(|id| {
            models
                .iter()
                .find(|m| m.id.as_deref() == Some(id))
                .or_else(|| {
                    let lower = id.to_ascii_lowercase();
                    models.iter().find(|m| {
                        !m.is_legacy
                            && m.id
                                .as_deref()
                                .is_some_and(|mid| mid.to_ascii_lowercase().contains(&lower))
                    })
                })
        })
        .or_else(|| models.iter().find(|m| !m.is_legacy));
    let context_window = resolved_default.and_then(|m| m.context_window);
    let efforts = resolved_default.and_then(|m| m.efforts.clone());
    let mut out = vec![ModelOption {
        id: None,
        label: "Default".into(),
        default_model,
        is_legacy: false,
        efforts,
        context_window,
        needs_cli: None,
    }];
    out.extend(models);
    super::cli_update::mark_models_needing_update(kind, &mut out);
    out
}

/// Use a catalog already in memory. Starting a turn must never spawn another
/// provider process just to estimate the space for a handoff.
pub(crate) fn known_window(kind: AgentKind, model: Option<&str>) -> Option<u64> {
    let window = |models: &[ModelOption]| {
        models
            .iter()
            .find(|m| m.id.as_deref() == model)?
            .context_window
    };
    if kind == AgentKind::Api {
        return window(&super::api::models());
    }
    let state = MODELS.locked();
    let (_, entry) = state.cache.iter().find(|(k, _)| *k == kind)?;
    window(&entry.models)
}
