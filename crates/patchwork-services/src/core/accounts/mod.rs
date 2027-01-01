//! Accounts across the providers Patchwork runs: which are signed in, which a chat or task runs
//! as, and what each provider officially allows.
//!
//! Each provider keeps its own authentication. Patchwork never reads, copies, stores or
//! reuses a provider credential:
//!
//! - **Claude Code**: accounts are config folders (`CLAUDE_CONFIG_DIR`) that the unmodified
//!   Claude Code CLI signed in to. Patchwork runs `claude auth login`, `claude auth status` and
//!   `claude auth logout` in them, and reads only the account metadata `.claude.json` holds.
//! - **Codex**: accounts are `CODEX_HOME` folders Codex itself signed in to. Patchwork uses the
//!   documented `codex app-server` account methods, and the profile's `codex login status`.
//! - **Antigravity**: its built-in sign-in is one unified keyring session, switched only through
//!   Antigravity's own `logout` and `acp --login`. Added accounts are Antigravity profile homes
//!   signed in through the CLI's own `acp --login`, keeping the CLI's file token storage inside
//!   each profile. Patchwork never touches the keyring or a token file.
//! - **Grok Build**: accounts are `GROK_HOME` folders Grok itself signed in to. Patchwork runs
//!   `grok login` (browser loopback or device code) and `grok logout`, asks its ACP server who is
//!   signed in and what the plan is, and reads no `auth.json`.
//!
//! Every operation is gated by [`AccountCapabilities`], which defaults to unsupported, and is
//! enforced here in the engine: desktop actions, chat apps, agent tools and subagents all pass
//! through these functions.

mod binding;
mod capabilities;
mod folders;
mod providers;
mod registry;
mod sign_in;
mod types;
mod usage;

use std::sync::{Mutex, MutexGuard};

pub use capabilities::{AccountCapabilities, capabilities};
pub use folders::FoundAccount;
pub use sign_in::{CodexSignIn, SignIn};
pub use types::{
    ACCOUNT_PROVIDERS, Account, AccountKind, AccountProbe, AccountStatus, AccountView,
    LegacyClaudeAccount, own_id, provider_id, supports_accounts,
};

pub(crate) use providers::invalidate as invalidate_probes;
pub(crate) use providers::{apply_command, check as check_account, command_args, mark as mark_probe};
pub(crate) use usage::AccountUsage;

/// What a shared chat calls the account of Claude Code's own folder.
pub const OWN_FOLDER_NAME: &str = "claude";

/// Serialises signing in, signing out, removing an account and starting a turn, so a turn can
/// never start on half-changed authentication state.
static AUTH_OPS: Mutex<()> = Mutex::new(());

/// Holds the account operations lock until dropped.
pub(crate) fn auth_guard() -> MutexGuard<'static, ()> {
    crate::core::system::Locked::locked(&AUTH_OPS)
}

/// Moves accounts saved by earlier versions into the unified registry, keeping their ids so the
/// chats already bound to them stay bound to the same accounts.
pub(crate) fn migrate_legacy(
    legacy: Vec<LegacyClaudeAccount>,
    legacy_default: Option<String>,
    accounts: &mut Vec<Account>,
    defaults: &mut std::collections::HashMap<String, String>,
) {
    for old in legacy {
        if accounts.iter().any(|account| account.id == old.id) {
            continue;
        }
        accounts.push(Account {
            id: old.id,
            provider: crate::core::provider::AgentKind::Claude,
            name: old.name,
            identity: None,
            kind: AccountKind::Unknown,
            plan: None,
            profile: Some(old.config_dir),
            built_in: false,
            provider_account: Some(old.account_id),
        });
    }
    if let Some(default) = legacy_default
        && accounts.iter().any(|account| {
            account.id == default && account.provider == crate::core::provider::AgentKind::Claude
        })
    {
        defaults
            .entry(provider_id(crate::core::provider::AgentKind::Claude).to_owned())
            .or_insert(default);
    }
}
