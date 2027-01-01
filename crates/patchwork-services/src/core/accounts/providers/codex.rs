//! Codex accounts, each one a `CODEX_HOME` folder Codex itself signed in to.
//!
//! Patchwork asks Codex's app-server who is signed in, starts sign-ins through
//! `account/login/start`, signs out through `account/logout`, reads limits through
//! `account/rateLimits/read` and checks a profile through `codex login status`. It reads no
//! `auth.json`, and stores no token or key.

use std::process::Command;

use crate::core::Error;
use crate::providers::codex::account;

use super::super::types::{Account, AccountKind, AccountProbe, AccountStatus};
use super::AccountAdapter;

/// Codex behind its account adapter.
pub(super) struct Codex;

impl AccountAdapter for Codex {
    fn probe(&self, account: &Account) -> AccountProbe {
        let home = account.profile();
        match account::probe(home) {
            Ok(probe) => AccountProbe {
                identity: probe.identity.or_else(|| account.identity.clone()),
                plan: probe.plan.or_else(|| account.plan.clone()),
                kind: probe.kind,
                detail: probe.detail,
                ..probe
            },
            Err(error) => AccountProbe {
                status: AccountStatus::Unavailable,
                identity: account.identity.clone(),
                plan: account.plan.clone(),
                kind: AccountKind::Unknown,
                detail: Some(error.to_string()),
            },
        }
    }

    fn check(&self, account: &Account) -> Result<(), Error> {
        let home = account.profile();
        let (signed_in, said) = account::login_status(home);
        if signed_in {
            Ok(())
        } else if let Some(dir) = home {
            Err(format!(
                "{} isn't signed in. Sign in to Codex in {} ({said})",
                account.name,
                dir.display()
            )
            .into())
        } else {
            Err("Codex isn't signed in. Sign in under Settings → Accounts".into())
        }
    }

    fn apply(&self, account: &Account, cmd: &mut Command) {
        account::apply_profile(account.profile(), cmd);
    }

    fn sign_out(&self, account: &Account) -> Result<(), Error> {
        account::logout(account.profile())
    }
}
