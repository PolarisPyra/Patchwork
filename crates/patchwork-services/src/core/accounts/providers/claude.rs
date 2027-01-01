//! Claude Code accounts: each one a `CLAUDE_CONFIG_DIR` that the unmodified CLI signed in to.
//!
//! Patchwork never signs in, signs out, reads a token, or stores a credential. It runs Claude
//! Code's own `auth login`, `auth status` and `auth logout` in the account's folder, and reads
//! the account metadata `.claude.json` holds to notice a folder signed in to another account.

use std::process::Command;

use crate::core::system::now_ms;
use crate::core::system::time::parse_rfc3339_ms;
use crate::core::Error;
use crate::providers::claude::{auth_status, identity, sign_out};

use super::super::types::{Account, AccountKind, AccountProbe, AccountStatus};
use super::AccountAdapter;

/// The variables that would make Claude Code run on another sign-in or another provider. An
/// added account's process is started without them, so only its own folder signs it in.
pub(crate) const KEY_VARS: [&str; 7] = [
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

/// Claude Code behind its account adapter.
pub(super) struct Claude;

impl AccountAdapter for Claude {
    fn probe(&self, account: &Account) -> AccountProbe {
        if crate::providers::claude::cli::binary().is_none() {
            return AccountProbe {
                status: AccountStatus::Unavailable,
                identity: account.identity.clone(),
                plan: account.plan.clone(),
                kind: account.kind,
                detail: Some("Claude Code is not installed".into()),
            };
        }
        let dir = account.profile();
        let status = auth_status(dir);
        let who = identity(dir);
        let identity = who
            .email
            .or_else(|| status.email.clone())
            .or_else(|| account.identity.clone());
        let plan = status.plan.clone().or_else(|| account.plan.clone());
        let kind = kind_of(who.organization_kind.as_deref());
        let expired = status
            .login_expires_at
            .as_deref()
            .and_then(parse_rfc3339_ms)
            .is_some_and(|at| at <= now_ms());
        let signed_in = status.logged_in || who.account_id.is_some();
        let (status, detail) = match (signed_in, expired) {
            (false, _) => (AccountStatus::SignedOut, "Not signed in".to_string()),
            (true, true) => (
                AccountStatus::Expired,
                "Sign-in expired. Sign in again to renew it".to_string(),
            ),
            (true, false) => (
                AccountStatus::Active,
                match status.auth_method.as_deref() {
                    Some("claude.ai") => "Signed in with claude.ai".to_string(),
                    Some("api_key") => "Signed in with an API key".to_string(),
                    Some("oauth_token") => "Signed in with a token".to_string(),
                    Some("third_party") => "Signed in through a cloud provider".to_string(),
                    Some(other) => format!("Signed in ({other})"),
                    None => "Signed in".to_string(),
                },
            ),
        };
        AccountProbe {
            status,
            identity,
            plan,
            kind,
            detail: Some(detail),
        }
    }

    fn check(&self, account: &Account) -> Result<(), Error> {
        let Some(dir) = account.profile() else {
            return Ok(());
        };
        let who = identity(Some(dir));
        match (
            who.account_id.as_deref(),
            account.provider_account.as_deref(),
        ) {
            (Some(current), Some(expected)) if current == expected => Ok(()),
            (Some(_), Some(_)) => Err(format!(
                "{} is now signed in to a different Claude account than the one added, so nothing \
                 was sent. Sign it back in, or remove it and add it again in Settings → Accounts",
                account.name
            )
            .into()),
            (Some(_), None) => Ok(()),
            (None, _) => Err(format!(
                "{} isn't signed in. Sign in to Claude Code in {}",
                account.name,
                dir.display()
            )
            .into()),
        }
    }

    fn apply(&self, account: &Account, cmd: &mut Command) {
        let Some(dir) = account.profile() else {
            return;
        };
        cmd.env("CLAUDE_CONFIG_DIR", dir);
        for key in KEY_VARS {
            cmd.env_remove(key);
        }
    }

    fn sign_out(&self, account: &Account) -> Result<(), Error> {
        sign_out(account.profile())
    }
}

/// The kind of account Claude Code's organization names, Unknown when it names nothing.
fn kind_of(name: Option<&str>) -> AccountKind {
    match name
        .map(str::trim)
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "personal" | "individual" | "free" | "pro" | "max" => AccountKind::Personal,
        "team" | "business" | "workspace" | "claude_team" => AccountKind::Business,
        "enterprise" | "claude_enterprise" => AccountKind::Enterprise,
        _ => AccountKind::Unknown,
    }
}
