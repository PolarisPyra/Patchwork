//! Which account each chat and task runs as, and what changing it does to a started chat.

use crate::core::chats::Chat;
use crate::core::provider::AgentKind;
use crate::core::{Core, Error};

use super::types::{Account, AccountKind, supports_accounts};

/// The `app_state` key of a chat's account. Absent means the provider's own sign-in.
fn key(chat_id: &str) -> String {
    format!("account:{chat_id}")
}

/// The key earlier versions used for Claude accounts, read so chats made then keep their account.
fn legacy_key(chat_id: &str) -> String {
    format!("claude-account:{chat_id}")
}

/// The account bound to `chat_id` for its provider, the provider's own when none is bound.
pub(super) fn bound_account(
    core: &Core,
    chat_id: &str,
    provider: AgentKind,
) -> Result<Option<Account>, Error> {
    if !supports_accounts(provider) {
        return Ok(None);
    }
    core.chat_account_for(chat_id, provider).map(Some)
}

impl Core {
    /// The id of the added account chat `chat_id` is bound to, None for its provider's own
    /// sign-in. A sub agent's chat runs on the account of the chat that started it.
    #[must_use]
    pub fn chat_account_id(&self, chat_id: &str) -> Option<String> {
        if let Some(id) = self
            .store
            .state(&key(chat_id))
            .or_else(|| self.store.state(&legacy_key(chat_id)))
        {
            return Some(id);
        }
        let parent = self
            .store
            .with_chat_as_held(chat_id, |chat| Some(chat.parent.as_ref()?.chat_id.clone()))??;
        self.store
            .state(&key(&parent))
            .or_else(|| self.store.state(&legacy_key(&parent)))
    }

    /// The id of the account chat `chat_id` is bound to for `provider`, None when it is bound to
    /// its provider's own sign-in or to an account of another provider (as a chat switched to
    /// another agent keeps no binding here). A removed account's id is still returned, so callers
    /// say it was removed instead of silently using another account.
    #[must_use]
    pub fn chat_account_id_for(&self, chat_id: &str, provider: AgentKind) -> Option<String> {
        let id = self.chat_account_id(chat_id)?;
        match self.account(&id) {
            Some(account) if account.provider != provider => None,
            _ => Some(id),
        }
    }

    /// The account chat `chat_id` runs on for `provider`, the provider's own when none is bound.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat's account was removed, rather than running on another one.
    pub fn chat_account_for(&self, chat_id: &str, provider: AgentKind) -> Result<Account, Error> {
        let Some(id) = self.chat_account_id_for(chat_id, provider) else {
            return Ok(self.named(Account::own(provider)));
        };
        self.account(&id)
            .filter(|account| account.provider == provider)
            .ok_or_else(|| {
                "The account this chat ran on was removed. Pick another under the message box"
                    .into()
            })
    }

    /// The account chat `chat_id` runs on when its agent keeps accounts in Patchwork.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or its account was removed.
    pub(crate) fn chat_account(&self, chat_id: &str) -> Result<Option<Account>, Error> {
        let agent = self
            .store
            .with_chat_as_held(chat_id, |chat| Some(chat.agent))
            .flatten()
            .ok_or(crate::core::chats::NOT_FOUND)?;
        if !supports_accounts(agent) {
            return Ok(None);
        }
        self.chat_account_for(chat_id, agent).map(Some)
    }

    /// Has a new chat run on the account its provider and project start on.
    ///
    /// # Errors
    ///
    /// Returns an error when the binding cannot be saved.
    pub(crate) fn give_default_account(&self, chat: &Chat) -> Result<(), Error> {
        if !supports_accounts(chat.agent) {
            return Ok(());
        }
        let settings = self.store.settings();
        let target =
            super::registry::default_account_for(chat.agent, chat.project_id.as_deref(), &settings);
        match target.as_deref() {
            Some(id) => self.put_account(&chat.id, Some(id)),
            None => self.clear_account(&chat.id),
        }
    }

    /// Has new chat `to`, made from chat `from`, run on the same account, whatever new chats start
    /// on.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be saved.
    pub(crate) fn inherit_account(&self, from: &str, to: &str) -> Result<(), Error> {
        self.put_account(to, self.chat_account_id(from).as_deref())
    }

    /// Saves the added account chat `chat_id` runs on, None for its provider's own sign-in.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be saved.
    pub(crate) fn put_account(&self, chat_id: &str, account: Option<&str>) -> Result<(), Error> {
        match account {
            Some(id) => self.store.set_state(&key(chat_id), id),
            None => self.clear_account(chat_id),
        }
    }

    /// Removes the chat's own key and the one earlier versions wrote.
    fn clear_account(&self, chat_id: &str) -> Result<(), Error> {
        self.store.clear_state(&legacy_key(chat_id))?;
        self.store.clear_state(&key(chat_id))
    }

    /// Forgets the account of a chat that is being deleted.
    pub(crate) fn forget_account(&self, chat_id: &str) {
        if let Err(e) = self
            .store
            .clear_state(&key(chat_id))
            .and_then(|()| self.store.clear_state(&legacy_key(chat_id)))
        {
            log::warn!(error:% = e; "could not forget a deleted chat's account: {{error}}");
        }
    }

    /// What switching chat `chat_id` to `account` would change, or None when it changes nothing
    /// that needs the person's consent.
    ///
    /// A started chat moves to a new provider session, carrying its conversation over as local
    /// context, and a switch between account kinds crosses an organization boundary. Both need
    /// explicit confirmation; the returned text says which.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat or the account is unknown, the chat is replying, is a sub
    /// agent's, or is carried on in a terminal.
    pub fn account_switch_confirmation(
        &self,
        chat_id: &str,
        account: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let (has_parent, agent) = self
            .store
            .with_chat_as_held(chat_id, |chat| (chat.parent.is_some(), chat.agent))
            .ok_or(crate::core::chats::NOT_FOUND)?;
        let provider = agent;
        let target = self.account_target(provider, account)?;
        let current = self.chat_account_id_for(chat_id, provider);
        let target_id = if target.is_own() {
            None
        } else {
            Some(target.id.as_str())
        };
        if current.as_deref() == target_id {
            return Ok(None);
        }
        if self.room(chat_id).is_some() {
            return Ok(None);
        }
        if has_parent {
            return Err("A sub agent runs on the account of the chat that started it".into());
        }
        if self.runner.is_running(chat_id) {
            return Err("Wait for the reply to finish, or stop it, first.".into());
        }
        if self.in_cli(chat_id) {
            return Err("Bring the chat back from the terminal first.".into());
        }
        if !supports_accounts(provider) {
            return Err("This agent does not keep accounts in Patchwork".into());
        }
        let before = current
            .as_deref()
            .and_then(|id| self.account(id))
            .map_or_else(
                || {
                    if current.is_some() {
                        Before {
                            name: "a removed account".into(),
                            kind: AccountKind::Unknown,
                        }
                    } else {
                        self.before_own(provider)
                    }
                },
                |account| Before {
                    name: account.name.clone(),
                    kind: account.kind,
                },
            );
        let mut reasons = Vec::new();
        let has_messages = self
            .store
            .with_chat_as_held(chat_id, |chat| !chat.messages.is_empty())
            .unwrap_or(false);
        if has_messages {
            reasons.push(format!(
                "This chat has started on {}. Switching to {} starts a new provider session and \
                 carries the conversation over as local context.",
                before.name, target.name
            ));
        }
        if before.kind != AccountKind::Unknown
            && target.kind != AccountKind::Unknown
            && before.kind != target.kind
        {
            reasons.push(format!(
                "This switches from a {} account ({}) to a {} account ({}), which changes whose \
                 organization the work belongs to.",
                kind_label(before.kind),
                before.name,
                kind_label(target.kind),
                target.name
            ));
        }
        Ok((!reasons.is_empty()).then(|| reasons.join(" ")))
    }

    /// Moves chat `chat_id` to the added account `account`, None for its provider's own sign-in.
    ///
    /// A provider session belongs to the account it was made on, so a chat that has started goes
    /// on in a new session, which is sent the conversation as a transcript. `confirmed` must be
    /// true when [`Core::account_switch_confirmation`] returned a reason.
    ///
    /// # Errors
    ///
    /// Returns an error when the switch needs confirmation that was not given, or when the chat
    /// or the account is unknown, the chat is replying or is carried on in a terminal, or the
    /// change cannot be saved.
    pub fn set_chat_account(
        &self,
        chat_id: &str,
        account: Option<&str>,
        confirmed: bool,
    ) -> Result<(), Error> {
        let _auth = super::auth_guard();
        let (has_parent, agent) = self
            .store
            .with_chat_as_held(chat_id, |chat| (chat.parent.is_some(), chat.agent))
            .ok_or(crate::core::chats::NOT_FOUND)?;
        let provider = agent;
        let target = self.account_target(provider, account)?;
        let target_id = if target.is_own() {
            None
        } else {
            Some(target.id.as_str())
        };
        if self.chat_account_id_for(chat_id, provider).as_deref() == target_id {
            return Ok(());
        }
        // A shared chat's accounts each have their own session; picking one is addressing it.
        if let Some(room) = self.room(chat_id) {
            return self.speak_next(chat_id, &room, target_id);
        }
        if let Some(reason) = self.account_switch_confirmation(chat_id, account)?
            && !confirmed
        {
            return Err(reason.into());
        }
        if has_parent {
            return Err("A sub agent runs on the account of the chat that started it".into());
        }
        // Its idle agent was started on the account before.
        self.runner.retire_idle(chat_id);
        match target_id {
            Some(id) => self.put_account(chat_id, Some(id))?,
            None => self.clear_account(chat_id)?,
        }
        if matches!(provider, AgentKind::Claude | AgentKind::Codex) {
            let has_messages = self
                .store
                .with_chat_as_held(chat_id, |chat| !chat.messages.is_empty())
                .unwrap_or(false);
            if provider == AgentKind::Claude {
                self.set_resume_point(chat_id, None)?;
            }
            self.store.try_update_chat_metadata(chat_id, |chat| {
                chat.session_id = None;
                chat.context_pending = has_messages;
            })?;
        }
        Ok(())
    }

    /// The account `account` names for `provider`: an added account, or the provider's own.
    fn account_target(&self, provider: AgentKind, account: Option<&str>) -> Result<Account, Error> {
        match account {
            Some(id) => self
                .account(id)
                .filter(|account| account.provider == provider)
                .ok_or_else(|| "That account is no longer in Settings → Accounts".into()),
            None => Ok(self.named(Account::own(provider))),
        }
    }

    /// The provider's own account, named as the accounts pages show it.
    pub(crate) fn before_own(&self, provider: AgentKind) -> Before {
        let account = self.named(Account::own(provider));
        Before {
            name: account.name,
            kind: account.kind,
        }
    }
}

/// What a chat ran on before a switch: enough to explain the change.
pub(crate) struct Before {
    pub name: String,
    pub kind: AccountKind,
}

fn kind_label(kind: AccountKind) -> &'static str {
    kind.label().unwrap_or("unknown")
}

/// Whether `error` is the provider saying the account is no longer signed in or its sign-in
/// expired.
fn auth_failure(error: &str) -> bool {
    let lower = error.to_lowercase();
    [
        "sign-in expired",
        "sign in expired",
        "login expired",
        "login reached its time limit",
        "not signed in",
        "not logged in",
        "authentication failed",
        "authentication_failed",
        "authentication required",
        "re-authenticate",
        "reauthenticate",
        "sign in again",
        "run `claude` to log in",
        "run `codex login`",
        "oauth token",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}

impl Core {
    /// Notes that a turn of `agent` failed because its account is no longer signed in: the
    /// account shows as expired at once, and the window and chat apps are told to sign in again.
    pub(crate) fn note_auth_failure(&self, chat_id: &str, agent: AgentKind, error: &str) {
        if !auth_failure(error) {
            return;
        }
        let Ok(account) = self.chat_account_for(chat_id, agent) else {
            return;
        };
        super::mark_probe(
            &account,
            super::types::AccountProbe {
                status: super::types::AccountStatus::Expired,
                identity: account.identity.clone(),
                plan: account.plan.clone(),
                kind: account.kind,
                detail: Some(format!(
                    "Sign-in expired. Sign in again to continue ({})",
                    error
                        .lines()
                        .next()
                        .unwrap_or("authentication failed")
                        .trim()
                )),
            },
        );
        self.notify_account_needs_sign_in(chat_id, &account.name);
    }
}
