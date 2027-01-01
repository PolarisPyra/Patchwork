//! Signed-in profile folders beside the ones already added, found the way each provider names
//! its own profile folders.
//!
//! Claude Code accounts live in `~/.claude-*` config folders; Codex accounts in `~/.codex-*`
//! `CODEX_HOME` folders; Grok Build accounts in `~/.grok-*` `GROK_HOME` folders; Antigravity
//! accounts in `~/.antigravity-*` profile homes that hold the CLI's `.gemini` folder. Patchwork
//! only asks each CLI whether a folder is signed in; it reads no credential file.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::core::provider::AgentKind;
use crate::platform::Locked;
use crate::platform::files::paths::home_dir;

/// What the folders' names start with, per provider.
const CLAUDE_PREFIX: &str = ".claude-";
const CODEX_PREFIX: &str = ".codex-";
const GROK_PREFIX: &str = ".grok-";
const ANTIGRAVITY_PREFIX: &str = ".antigravity-";

/// How long a look through the home folder is reused, since Settings asks each time it is drawn.
const FRESH_FOR: Duration = Duration::from_secs(5);

/// The last look through the home folder, and when it was.
static FOUND: Mutex<Option<(Instant, Vec<FoundAccount>)>> = Mutex::new(None);

/// A signed-in profile folder that was not added yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundAccount {
    pub provider: AgentKind,
    /// The name the picker offers it under: the folder's name after the provider's prefix.
    pub name: String,
    pub profile: PathBuf,
    /// The provider's own account id, when it reports one.
    pub provider_account: Option<String>,
}

/// Drops the cached look through the home folder, so the next look finds a new sign-in.
pub(super) fn invalidate() {
    *FOUND.locked() = None;
}

/// The profile folders that are signed in and not in `added` yet.
#[must_use]
pub fn found(added: &[crate::core::accounts::Account]) -> Vec<FoundAccount> {
    let mut last = FOUND.locked();
    let found = match last.as_ref() {
        Some((at, found)) if at.elapsed() < FRESH_FOR => found.clone(),
        _ => {
            let found = home_dir().map(|home| found_in(&home)).unwrap_or_default();
            *last = Some((Instant::now(), found.clone()));
            found
        }
    };
    drop(last);
    found
        .into_iter()
        .filter(|folder| {
            // A profile folder already added is not offered again.
            !added
                .iter()
                .any(|account| account.profile.as_deref() == Some(folder.profile.as_path()))
        })
        .collect()
}

fn found_in(home: &Path) -> Vec<FoundAccount> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(home) else {
        return found;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let profile = entry.path();
        if !profile.is_dir() {
            continue;
        }
        if let Some(rest) = name.strip_prefix(CLAUDE_PREFIX) {
            let who = crate::providers::claude::identity(Some(&profile));
            if let Some(account_id) = who.account_id {
                found.push(FoundAccount {
                    provider: AgentKind::Claude,
                    name: if rest.is_empty() {
                        name.clone()
                    } else {
                        rest.to_owned()
                    },
                    profile,
                    provider_account: Some(account_id),
                });
            }
        } else if let Some(rest) = name.strip_prefix(CODEX_PREFIX)
            && crate::providers::codex::account::login_status(Some(&profile)).0
        {
            found.push(FoundAccount {
                provider: AgentKind::Codex,
                name: if rest.is_empty() {
                    name.clone()
                } else {
                    rest.to_owned()
                },
                profile,
                provider_account: None,
            });
        } else if let Some(rest) = name.strip_prefix(GROK_PREFIX)
            && crate::providers::grok::probe::profile_signed_in(&profile)
        {
            found.push(FoundAccount {
                provider: AgentKind::Grok,
                name: if rest.is_empty() {
                    name.clone()
                } else {
                    rest.to_owned()
                },
                provider_account: crate::providers::grok::probe::account_details(Some(&profile))
                    .and_then(|details| details.principal_id),
                profile,
            });
        } else if let Some(rest) = name.strip_prefix(ANTIGRAVITY_PREFIX)
            && profile.join(".gemini").is_dir()
            && crate::providers::antigravity::probe::profile_signed_in(&profile)
        {
            found.push(FoundAccount {
                provider: AgentKind::Antigravity,
                name: if rest.is_empty() {
                    name.clone()
                } else {
                    rest.to_owned()
                },
                provider_account: crate::providers::antigravity::probe::identity_in(&profile),
                profile,
            });
        }
    }
    found.sort_by(|a, b| {
        (a.provider.identity().id, &a.profile).cmp(&(b.provider.identity().id, &b.profile))
    });
    found
}

/// The profile folder name for a new account of `provider` in `home`: the first unused
/// `.claude-account<n>`, `.codex-account<n>`, `.grok-account<n>` or `.antigravity-account<n>`
/// from 2, since each provider's own folder is first.
#[must_use]
pub(crate) fn next_profile(provider: AgentKind, home: &Path) -> PathBuf {
    let prefix = match provider {
        AgentKind::Claude => CLAUDE_PREFIX,
        AgentKind::Grok => GROK_PREFIX,
        AgentKind::Antigravity => ANTIGRAVITY_PREFIX,
        _ => CODEX_PREFIX,
    };
    (2..1000)
        .map(|n| home.join(format!("{prefix}account{n}")))
        .find(|dir| !dir.exists())
        .unwrap_or_else(|| home.join(format!("{prefix}account")))
}
