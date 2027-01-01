//! The account capabilities: what accounts exist, what their providers report, and which a new
//! task starts on. Never a credential, and never an automatic switch.

use serde_json::Value;

use super::types::Ctx;
use super::service::agent;
use crate::core::Error;
use crate::core::accounts::{ACCOUNT_PROVIDERS, Account};
use crate::core::orchestration::tasks::chats::text;
use crate::core::provider::AgentKind;

/// Every provider's accounts, capabilities and usage, as JSON.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every capability's handler has one signature"
)]
pub(super) fn accounts(ctx: &Ctx<'_>, _: &Value) -> Result<String, Error> {
    Ok(ctx.core.accounts_summary().to_string())
}

/// Chooses the account new tasks start on, for one provider or for one project's new tasks.
///
/// The provider must support per-task selection, and the person is asked before an account
/// choice changes which identity or organization new work belongs to.
pub(super) fn set_account(ctx: &Ctx<'_>, args: &Value) -> Result<String, Error> {
    let provider_name = text(args, "provider");
    let provider = agent(provider_name)?;
    if !ACCOUNT_PROVIDERS.contains(&provider) {
        return Err(format!(
            "{} does not keep accounts in Patchwork",
            provider.identity().title
        )
        .into());
    }
    let wanted = text(args, "account");
    let target = resolve(ctx, provider, wanted)?;
    let project_name = text(args, "project");
    let label = target.as_ref().map_or_else(
        || "its own sign-in".to_string(),
        |account| account.name.clone(),
    );
    let where_ = if project_name.is_empty() {
        format!("new {} tasks everywhere", provider.identity().title)
    } else {
        let project = super::service::project(ctx, args)?;
        format!(
            "new {} tasks in {}",
            provider.identity().title,
            project.name
        )
    };
    // Choosing an account changes whose identity and organization the work belongs to.
    ctx.confirm(
        "Patchwork: choose the account new tasks use",
        &format!("Use {label} for {where_}."),
    )?;
    let account_id = target.as_ref().map(|account| account.id.clone());
    if project_name.is_empty() {
        ctx.core
            .set_default_account(provider, account_id.as_deref())?;
    } else {
        let project = super::service::project(ctx, args)?;
        ctx.core
            .set_project_account(&project.id, provider, account_id.as_deref())?;
    }
    Ok(format!("{where_} now use {label}."))
}

/// The account `wanted` names for `provider`, or the provider's own for an empty name.
fn resolve(ctx: &Ctx<'_>, provider: AgentKind, wanted: &str) -> Result<Option<Account>, Error> {
    if wanted.is_empty() {
        return Ok(ctx
            .core
            .accounts_of(provider)
            .into_iter()
            .find(Account::is_own));
    }
    let accounts = ctx.core.accounts_of(provider);
    accounts
        .iter()
        .find(|account| {
            account.id.eq_ignore_ascii_case(wanted) || account.name.eq_ignore_ascii_case(wanted)
        })
        .cloned()
        .map(Some)
        .ok_or_else(|| {
            let names: Vec<String> = accounts
                .iter()
                .map(|account| account.name.clone())
                .collect();
            format!(
                "{} has no account called {wanted}. Its accounts are: {}",
                provider.identity().title,
                names.join(", ")
            )
            .into()
        })
}
