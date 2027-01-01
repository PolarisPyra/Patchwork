//! Antigravity accounts.
//!
//! Antigravity's own sign-in keeps one unified session in the operating system's keyring for its
//! App, CLI and IDE extensions. Added accounts each use their own Antigravity CLI profile home,
//! with the CLI's own file token storage in that profile folder, and sign in through the
//! unmodified `agy acp --login` flow. Patchwork never reads or copies a token or keyring entry.

use std::process::Command;

use crate::core::Error;
use crate::providers::antigravity::{
    self, cli::FORCE_FILE_TOKEN_STORAGE, cli::profile_gemini_dir, probe,
};

use super::super::types::{Account, AccountProbe, AccountStatus};
use super::AccountAdapter;

/// Antigravity behind its account adapter.
pub(super) struct Antigravity;

impl AccountAdapter for Antigravity {
    fn probe(&self, account: &Account) -> AccountProbe {
        if antigravity::antigravity_bin().is_none() {
            return AccountProbe {
                status: AccountStatus::Unavailable,
                detail: Some("The Antigravity CLI is not installed".into()),
                ..AccountProbe::default()
            };
        }
        let profile = account.profile();
        match probe::probe_acp_in(profile) {
            probe::AcpProbe::SignedIn { tier, .. } => AccountProbe {
                status: AccountStatus::Active,
                identity: match profile {
                    Some(profile) => probe::identity_in(profile),
                    None => probe::identity(),
                }
                .or_else(|| account.identity.clone()),
                plan: tier.or_else(|| account.plan.clone()),
                kind: account.kind,
                detail: Some("Signed in with Google".into()),
            },
            probe::AcpProbe::AuthRequired => AccountProbe {
                status: AccountStatus::SignedOut,
                identity: None,
                plan: None,
                kind: account.kind,
                detail: Some(match profile {
                    Some(_) => format!("Sign in with Google to use {}", account.name),
                    None => "Sign in with Google to use Antigravity".into(),
                }),
            },
            probe::AcpProbe::Unavailable(reason) => AccountProbe {
                status: AccountStatus::Unavailable,
                identity: account.identity.clone(),
                plan: account.plan.clone(),
                kind: account.kind,
                detail: Some(reason),
            },
        }
    }

    fn check(&self, account: &Account) -> Result<(), Error> {
        let Some(profile) = account.profile() else {
            return if probe::signed_in() {
                Ok(())
            } else {
                Err(
                    "Antigravity isn't signed in. Sign in with Google under Settings → Accounts"
                        .into(),
                )
            };
        };
        if !probe::profile_signed_in(profile) {
            return Err(format!(
                "{} isn't signed in. Sign in with Google under Settings → Accounts",
                account.name
            )
            .into());
        }
        if let Some(expected) = account.provider_account.as_deref()
            && let Some(current) = probe::identity_in(profile)
            && current != expected
        {
            return Err(format!(
                "{} is now signed in to a different Google account than the one added, so nothing \
                 was sent. Sign it back in, or remove it and add it again in Settings → Accounts",
                account.name
            )
            .into());
        }
        Ok(())
    }

    fn apply(&self, account: &Account, cmd: &mut Command) {
        if account.profile().is_some() {
            cmd.env(FORCE_FILE_TOKEN_STORAGE, "1");
        }
    }

    fn args(&self, account: &Account) -> Vec<String> {
        account
            .profile()
            .map(|profile| format!("--gemini-dir={}", profile_gemini_dir(profile).display()))
            .into_iter()
            .collect()
    }

    fn sign_out(&self, account: &Account) -> Result<(), Error> {
        antigravity::sign_out_in(account.profile())
    }
}
