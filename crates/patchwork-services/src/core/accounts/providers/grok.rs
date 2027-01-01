//! Grok Build accounts, each one a `GROK_HOME` folder Grok itself signed in to.
//!
//! Patchwork asks Grok's ACP server who is signed in (`initialize` and `x.ai/auth/info`), reads
//! the plan and billing through `x.ai/billing`, signs in through `grok login` (browser loopback or
//! device code) and out through `grok logout`. It never reads Grok's `auth.json` and stores no
//! token or key.

use std::process::Command;

use crate::core::Error;
use crate::providers::grok::{self, probe};

use super::super::types::{Account, AccountKind, AccountProbe, AccountStatus};
use super::AccountAdapter;

/// Grok Build behind its account adapter.
pub(super) struct Grok;

impl AccountAdapter for Grok {
    fn probe(&self, account: &Account) -> AccountProbe {
        if grok::grok_bin().is_none() {
            return AccountProbe {
                status: AccountStatus::Unavailable,
                detail: Some("The Grok CLI is not installed".into()),
                ..AccountProbe::default()
            };
        }
        let profile = account.profile();
        match probe::probe_in(profile) {
            probe::AcpProbe::SignedIn { .. } => {
                let details = probe::account_details(profile);
                AccountProbe {
                    status: AccountStatus::Active,
                    identity: details
                        .as_ref()
                        .and_then(|details| details.email.clone())
                        .or_else(|| account.identity.clone()),
                    plan: details
                        .as_ref()
                        .and_then(|details| details.plan.clone())
                        .or_else(|| account.plan.clone()),
                    kind: details.as_ref().map_or(account.kind, |details| {
                        if details.team {
                            AccountKind::Business
                        } else {
                            AccountKind::Personal
                        }
                    }),
                    detail: Some("Signed in with Grok".into()),
                }
            }
            probe::AcpProbe::AuthRequired => AccountProbe {
                status: AccountStatus::SignedOut,
                identity: None,
                plan: None,
                kind: account.kind,
                detail: Some("Sign in with Grok to use it".into()),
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
            return Ok(());
        };
        if probe::profile_signed_in(profile) {
            Ok(())
        } else {
            Err(format!(
                "{} isn't signed in. Sign in to Grok again under Settings → Accounts",
                account.name
            )
            .into())
        }
    }

    fn apply(&self, account: &Account, cmd: &mut Command) {
        if let Some(profile) = account.profile() {
            cmd.env("GROK_HOME", profile);
        }
    }

    fn sign_out(&self, account: &Account) -> Result<(), Error> {
        grok::sign_out(account.profile())
    }
}
