//! Per-account usage, kept apart from the provider-wide cache of each provider's own sign-in.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::core::provider::AgentKind;
use crate::core::system::Locked;
use crate::core::usage::{ProviderUsage, UsageCache, UsageWindow};
use crate::core::Core;

use super::types::Account;

/// The limits each added account's provider last reported, by account id.
#[derive(Debug, Default)]
pub struct AccountUsage(Mutex<HashMap<String, Arc<UsageCache>>>);

impl AccountUsage {
    /// The cache of an added profile's account, made on first use with its own profile folder.
    pub(crate) fn cache(&self, account: &Account) -> Arc<UsageCache> {
        let home = account
            .profile()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let mut map = self.0.locked();
        Arc::clone(
            map.entry(account.id.clone())
                .or_insert_with(|| Arc::new(UsageCache::for_profile(account.provider, home))),
        )
    }

    /// Drops what was kept for account `id`, as its removal does.
    pub(crate) fn forget(&self, id: &str) {
        self.0.locked().remove(id);
    }
}

impl Core {
    /// The usage cache that belongs to `account`: the provider-wide one for its own sign-in,
    /// the account's own for an added profile.
    fn account_usage_cache(&self, account: &Account) -> Option<Arc<UsageCache>> {
        if account.is_own() {
            None
        } else {
            Some(self.account_usage.cache(account))
        }
    }

    /// The limits last known for `account`, asking its provider when the cache has none.
    pub(crate) fn account_usage_get(&self, account: &Account, refresh: bool) -> ProviderUsage {
        match self.account_usage_cache(account) {
            Some(cache) => cache.get(account.provider, refresh),
            None => self.usage.get(account.provider, refresh),
        }
    }

    /// The limits last known for account `id`, without asking its provider.
    #[must_use]
    pub fn account_usage(&self, id: &str) -> Option<ProviderUsage> {
        let account = self.account(id)?;
        match self.account_usage_cache(&account) {
            Some(cache) => cache.known(account.provider),
            None => self.usage.known(account.provider),
        }
    }

    /// Reads account `id`'s usage now (or from its short cache when `refresh` is false).
    #[must_use]
    pub fn account_usage_now(&self, id: &str, refresh: bool) -> Option<ProviderUsage> {
        let account = self.account(id)?;
        Some(self.account_usage_get(&account, refresh))
    }

    /// Records the limits `agent` reported in chat `chat_id`, for the account the chat runs on.
    pub(crate) fn record_usage(&self, chat_id: &str, agent: AgentKind, windows: Vec<UsageWindow>) {
        match super::binding::bound_account(self, chat_id, agent) {
            Ok(Some(account)) if !account.is_own() => {
                self.account_usage.cache(&account).record(agent, windows);
            }
            Ok(_) => self.usage.record(agent, windows),
            // The chat's account was removed: its numbers belong to no account Patchwork shows.
            Err(_) => {}
        }
    }

    /// Reads the limits of the account `chat_id` runs on, from its provider when `refresh` is
    /// true or its cache has no reading yet. None when the chat's account was removed.
    pub(crate) fn chat_usage_now(
        &self,
        chat_id: &str,
        agent: AgentKind,
        refresh: bool,
    ) -> Option<ProviderUsage> {
        match super::binding::bound_account(self, chat_id, agent) {
            Ok(Some(account)) => Some(self.account_usage_get(&account, refresh)),
            Ok(None) => Some(self.usage.get(agent, refresh)),
            Err(_) => None,
        }
    }

    /// The limits last known for the account `chat` runs on, without asking for them.
    pub(crate) fn known_usage(&self, chat: &crate::core::chats::Chat) -> Option<ProviderUsage> {
        self.known_usage_for(&chat.id, chat.agent)
    }

    pub(crate) fn known_usage_for(&self, chat_id: &str, agent: AgentKind) -> Option<ProviderUsage> {
        match super::binding::bound_account(self, chat_id, agent) {
            Ok(Some(account)) if !account.is_own() => {
                self.account_usage_cache(&account)?.known(agent)
            }
            Ok(_) => self.usage.known(agent),
            Err(_) => None,
        }
    }
}
