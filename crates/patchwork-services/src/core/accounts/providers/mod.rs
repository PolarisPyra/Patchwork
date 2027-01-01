//! One adapter per provider over its own official account interface.
//!
//! An adapter never reads a credential file, never talks to an undocumented endpoint, and never
//! keeps another provider's logic: each one knows only its provider's commands and protocol.

mod antigravity;
mod claude;
mod codex;
mod grok;

pub(crate) use claude::KEY_VARS;

use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::core::provider::AgentKind;
use crate::core::Error;
use crate::platform::Locked;

use super::types::{Account, AccountProbe, AccountStatus};

/// How long a provider's account probe is reused, so drawing the pages asks no CLI again.
const PROBE_FRESH_FOR: Duration = Duration::from_secs(60);

/// What a provider's official interface says and allows about one account.
pub(crate) trait AccountAdapter: Send + Sync {
    /// The provider's account facts and what it reports for `account`.
    fn probe(&self, account: &Account) -> AccountProbe;

    /// Checks that `account` can run a task now, before anything of the agent's starts.
    ///
    /// # Errors
    ///
    /// Returns an error when the account is signed out, was signed in to another account, or
    /// its provider cannot run it.
    fn check(&self, account: &Account) -> Result<(), Error>;

    /// Applies `account`'s profile to the agent's launch, last, so nothing above can sign the
    /// process in as another account.
    fn apply(&self, account: &Account, cmd: &mut Command);

    /// Arguments the provider's CLI needs for running as `account`, added to its turn arguments.
    fn args(&self, _account: &Account) -> Vec<String> {
        Vec::new()
    }

    /// Signs `account` out through the provider's own sign-out.
    ///
    /// # Errors
    ///
    /// Returns an error when the provider refuses or is unavailable.
    fn sign_out(&self, account: &Account) -> Result<(), Error>;
}

/// The adapter for `provider`, None when Patchwork manages no accounts for it.
pub(crate) fn adapter(provider: AgentKind) -> Option<&'static dyn AccountAdapter> {
    static CLAUDE: claude::Claude = claude::Claude;
    static CODEX: codex::Codex = codex::Codex;
    static ANTIGRAVITY: antigravity::Antigravity = antigravity::Antigravity;
    static GROK: grok::Grok = grok::Grok;
    match provider {
        AgentKind::Claude => Some(&CLAUDE),
        AgentKind::Codex => Some(&CODEX),
        AgentKind::Antigravity => Some(&ANTIGRAVITY),
        AgentKind::Grok => Some(&GROK),
        _ => None,
    }
}

/// What `account`'s provider reports, from a cache that lasts a minute.
///
/// Callers that change an account (sign in, sign out, remove) call [`invalidate`] so the next
/// look asks the provider again.
#[must_use]
pub(crate) fn probe(account: &Account) -> AccountProbe {
    let Some(adapter) = adapter(account.provider) else {
        return AccountProbe {
            status: AccountStatus::Unavailable,
            detail: Some("Patchwork manages no accounts for this provider".into()),
            ..AccountProbe::default()
        };
    };
    let key = format!("{}:{}", account.provider.identity().id, account.id);
    if let Some(probe) = cached(&key) {
        return probe;
    }
    let probed = adapter.probe(account);
    PROBES
        .locked()
        .insert(key, (Instant::now(), probed.clone()));
    probed
}

static PROBES: std::sync::LazyLock<Mutex<HashMap<String, (Instant, AccountProbe)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn cached(key: &str) -> Option<AccountProbe> {
    let mut cache = PROBES.locked();
    cache.retain(|_, (at, _)| at.elapsed() < PROBE_FRESH_FOR);
    cache.get(key).map(|(_, probe)| probe.clone())
}

/// Drops every cached account probe, so the next look asks each provider again.
pub(crate) fn invalidate() {
    PROBES.locked().clear();
}

/// Checks that `account` can run now. A provider's own sign-in is left for the CLI to report on,
/// except Antigravity, whose cached ACP probe already knows.
pub(crate) fn check(account: &Account) -> Result<(), Error> {
    let Some(adapter) = adapter(account.provider) else {
        return Ok(());
    };
    if account.is_own() && account.provider != AgentKind::Antigravity {
        return Ok(());
    }
    adapter.check(account)
}

/// Applies `account`'s profile to `cmd`, last, so nothing above it can sign the process in as
/// another account.
pub(crate) fn apply_command(account: &Account, cmd: &mut Command) {
    if let Some(adapter) = adapter(account.provider) {
        adapter.apply(account, cmd);
    }
}

/// Arguments the provider's CLI needs for running as `account`, added to its turn arguments.
pub(crate) fn command_args(account: &Account) -> Vec<String> {
    adapter(account.provider).map_or_else(Vec::new, |adapter| adapter.args(account))
}

/// Records `probe` as what `account`'s provider reports, replacing a stale cached reading, and
/// stops the provider being asked again for the rest of the cache's minute.
pub(crate) fn mark(account: &Account, probe: AccountProbe) {
    let key = format!("{}:{}", account.provider.identity().id, account.id);
    PROBES.locked().insert(key, (Instant::now(), probe));
}
