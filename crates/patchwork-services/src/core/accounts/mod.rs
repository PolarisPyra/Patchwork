//! The Claude accounts chats run on, beside the one in Claude Code's own folder.
//!
//! An account is a config folder Claude Code was signed in to, which its processes are given as
//! `CLAUDE_CONFIG_DIR`. Patchwork never signs in or out, and reads no token: it reads only which
//! account a folder is signed in to, to refuse a turn that would run on another one.
//!
//! A chat's account is kept in the app state, set as the chat is made. A chat without one runs in
//! Claude Code's own folder.

mod folders;
mod sign_in;

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::core::chats::Chat;
use crate::core::provider::AgentKind;
use crate::core::system::{Locked, new_id};
use crate::core::usage::{ProviderUsage, UsageCache, UsageWindow};
use crate::core::{Core, Error};

pub use folders::FoundFolder;
pub use sign_in::SignIn;

/// What the picker calls the account of Claude Code's own folder.
pub const OWN_FOLDER: &str = "Claude Code's own";

/// What a shared chat calls the account of Claude Code's own folder.
pub const OWN_FOLDER_NAME: &str = "claude";

/// Variables that would have Claude run on something else than its config folder's account: another
/// sign-in, or another provider, as the CLI's Details page offers.
const KEY_VARS: [&str; 7] = [
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

/// A Claude account, by the config folder it is signed in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeAccount {
    pub id: String,
    pub name: String,
    pub config_dir: PathBuf,
    /// The account the folder was signed in to when it was added, as Claude Code names it.
    pub account_id: String,
}

impl ClaudeAccount {
    /// What Claude's process is given to run on this account: a value to set, or None to remove.
    fn env(&self) -> Vec<(&'static str, Option<OsString>)> {
        let folder = self.config_dir.clone().into_os_string();
        std::iter::once(("CLAUDE_CONFIG_DIR", Some(folder)))
            .chain(KEY_VARS.iter().map(|&key| (key, None)))
            .collect()
    }

    /// Has `cmd`, a command that runs Claude, run on this account.
    pub(crate) fn apply(&self, cmd: &mut Command) {
        for (key, value) in self.env() {
            match value {
                Some(value) => cmd.env(key, value),
                None => cmd.env_remove(key),
            };
        }
    }

    /// Checks that the folder is still signed in to the account that was added.
    ///
    /// # Errors
    ///
    /// Returns an error when it is signed out, or signed in to another account.
    pub fn check(&self) -> Result<(), Error> {
        match folders::signed_in_as(&self.config_dir) {
            Some(id) if id == self.account_id => Ok(()),
            Some(_) => Err(format!(
                "{} is now signed in to a different Claude account than the one added, so nothing \
                 was sent. Sign it back in, or remove it and add it again in Settings → Providers",
                self.name
            )
            .into()),
            None => Err(format!(
                "{} isn't signed in. Sign in to Claude Code in {}",
                self.name,
                self.config_dir.display()
            )
            .into()),
        }
    }
}

/// The limits each added account's Claude last reported, by account.
#[derive(Debug, Default)]
pub(crate) struct AccountUsage(Mutex<HashMap<String, Arc<UsageCache>>>);

impl AccountUsage {
    fn of(&self, account: &str) -> Arc<UsageCache> {
        Arc::clone(self.0.locked().entry(account.to_owned()).or_default())
    }
}

/// The `app_state` key of a chat's account.
fn key(chat_id: &str) -> String {
    format!("claude-account:{chat_id}")
}

impl Core {
    /// The id of the account chat `chat_id` runs on, None for Claude Code's own folder. A sub
    /// agent's chat runs on the account of the chat that started it.
    #[must_use]
    pub fn chat_account_id(&self, chat_id: &str) -> Option<String> {
        if let Some(id) = self.store.state(&key(chat_id)) {
            return Some(id);
        }
        let parent = self.store.chat(chat_id)?.parent?;
        self.store.state(&key(&parent.chat_id))
    }

    /// The account chat `chat_id` runs on, None for Claude Code's own folder.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat's account was removed, rather than another one's turn.
    pub(crate) fn chat_account(&self, chat_id: &str) -> Result<Option<ClaudeAccount>, Error> {
        let Some(id) = self.chat_account_id(chat_id) else {
            return Ok(None);
        };
        self.store
            .settings()
            .claude_accounts
            .into_iter()
            .find(|account| account.id == id)
            .map(Some)
            .ok_or_else(|| {
                "The Claude account this chat ran on was removed. Pick another under the message box"
                    .into()
            })
    }

    /// Has a new chat run on the account new chats start on.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be saved.
    pub(crate) fn give_default_account(&self, chat_id: &str) -> Result<(), Error> {
        match self.store.settings().claude_account {
            Some(id) => self.store.set_state(&key(chat_id), &id),
            None => Ok(()),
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

    /// Saves the account chat `chat_id` runs on, None for Claude Code's own folder.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be saved.
    pub(crate) fn put_account(&self, chat_id: &str, account: Option<&str>) -> Result<(), Error> {
        match account {
            Some(id) => self.store.set_state(&key(chat_id), id),
            None => self.store.clear_state(&key(chat_id)),
        }
    }

    /// Forgets the account of a chat that is being deleted.
    pub(crate) fn forget_account(&self, chat_id: &str) {
        if let Err(e) = self.store.clear_state(&key(chat_id)) {
            log::warn!(error:% = e; "could not forget a deleted chat's account: {{error}}");
        }
    }

    /// Moves chat `chat_id` to account `account`, None for Claude Code's own folder.
    ///
    /// A Claude session belongs to the account it was made on, so a chat that has started goes on
    /// in a new one, which is sent the conversation as a transcript.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat or the account is unknown, the chat is replying or is
    /// carried on in a terminal, or the change cannot be saved.
    pub fn set_chat_account(&self, chat_id: &str, account: Option<&str>) -> Result<(), Error> {
        let chat = self.chat(chat_id)?;
        if self.chat_account_id(chat_id).as_deref() == account {
            return Ok(());
        }
        // A shared chat's accounts each have their own session; picking one is addressing it.
        if let Some(room) = self.room(chat_id) {
            return self.speak_next(chat_id, &room, account);
        }
        if chat.parent.is_some() {
            return Err("A sub agent runs on the account of the chat that started it".into());
        }
        if self.runner.is_running(chat_id) {
            return Err("Wait for the reply to finish, or stop it, first.".into());
        }
        if self.in_cli(chat_id) {
            return Err("Bring the chat back from the terminal first.".into());
        }
        if let Some(id) = account {
            let settings = self.store.settings();
            if !settings.claude_accounts.iter().any(|a| a.id == id) {
                return Err("That Claude account is no longer in Settings".into());
            }
        }
        // Its idle Claude was started on the account before.
        self.runner.retire_idle(chat_id);
        self.put_account(chat_id, account)?;
        if chat.agent == AgentKind::Claude {
            self.set_resume_point(chat_id, None)?;
            self.store.update_chat(chat_id, |t| {
                t.session_id = None;
                t.context_pending = !t.messages.is_empty();
            })?;
        }
        Ok(())
    }

    /// Adds the account the config folder `dir` is signed in to, and returns it.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder is not signed in, it or its account was added already, or
    /// the settings cannot be saved.
    pub fn add_claude_account(&self, dir: &Path) -> Result<ClaudeAccount, Error> {
        let account_id = folders::signed_in_as(dir)
            .ok_or_else(|| format!("{} isn't signed in to Claude Code", dir.display()))?;
        let accounts = self.store.settings().claude_accounts;
        if let Some(same) = accounts
            .iter()
            .find(|a| a.config_dir == dir || a.account_id == account_id)
        {
            return Err(format!("{} is this account already", same.name).into());
        }
        let account = ClaudeAccount {
            id: new_id(),
            name: folders::name_of(dir),
            config_dir: dir.to_path_buf(),
            account_id,
        };
        let added = account.clone();
        self.update_settings(|s| s.claude_accounts.push(added))?;
        Ok(account)
    }

    /// Removes account `id` from Patchwork, leaving its folder and its sign-in as they are.
    ///
    /// Chats that ran on it say so until another account is picked for them.
    ///
    /// # Errors
    ///
    /// Returns an error when the settings cannot be saved.
    pub fn remove_claude_account(&self, id: &str) -> Result<(), Error> {
        self.update_settings(|s| {
            s.claude_accounts.retain(|a| a.id != id);
            if s.claude_account.as_deref() == Some(id) {
                s.claude_account = None;
            }
        })
    }

    /// Sets the account new chats start on, None for Claude Code's own folder.
    ///
    /// # Errors
    ///
    /// Returns an error when the settings cannot be saved.
    pub fn set_default_claude_account(&self, id: Option<&str>) -> Result<(), Error> {
        let id = id.map(str::to_owned);
        self.update_settings(|s| s.claude_account = id)
    }

    /// The signed-in config folders in the home folder that were not added yet.
    #[must_use]
    pub fn found_claude_folders(&self) -> Vec<FoundFolder> {
        folders::found(&self.store.settings().claude_accounts)
    }

    /// The limits account `id`'s Claude last reported in this run of the app.
    #[must_use]
    pub fn account_usage(&self, id: &str) -> Option<ProviderUsage> {
        self.account_usage.of(id).known(AgentKind::Claude)
    }

    /// Records the limits `agent` reported in chat `chat_id`, for the account the chat runs on.
    pub(crate) fn record_usage(&self, chat_id: &str, agent: AgentKind, windows: Vec<UsageWindow>) {
        match self.account_for_usage(chat_id, agent) {
            Some(id) => self.account_usage.of(&id).record(agent, windows),
            None => self.usage.record(agent, windows),
        }
    }

    /// The limits last known for the account `chat` runs on, without asking for them.
    pub(crate) fn known_usage(&self, chat: &Chat) -> Option<ProviderUsage> {
        match self.account_for_usage(&chat.id, chat.agent) {
            Some(id) => self.account_usage.of(&id).known(chat.agent),
            None => self.usage.known(chat.agent),
        }
    }

    /// The added account whose limits chat `chat_id` counts against, when it runs on one.
    fn account_for_usage(&self, chat_id: &str, agent: AgentKind) -> Option<String> {
        if agent == AgentKind::Claude {
            self.chat_account_id(chat_id)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(dir: &Path) -> ClaudeAccount {
        ClaudeAccount {
            id: "one".into(),
            name: "Account one".into(),
            config_dir: dir.to_path_buf(),
            account_id: "uuid-one".into(),
        }
    }

    #[test]
    fn claude_is_given_the_accounts_folder_and_no_other_sign_in() {
        let dir = std::env::temp_dir().join("account-one");
        let mut cmd = Command::new("claude");
        for key in KEY_VARS {
            cmd.env(key, "another account");
        }
        account(&dir).apply(&mut cmd);
        let set: HashMap<_, _> = cmd.get_envs().collect();
        assert_eq!(
            set.get(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR")),
            Some(&Some(dir.as_os_str()))
        );
        for key in KEY_VARS {
            assert_eq!(set.get(std::ffi::OsStr::new(key)), Some(&None), "{key}");
        }
    }

    #[test]
    fn a_folder_signed_in_to_another_account_is_refused() {
        let dir = std::env::temp_dir().join(format!("pw-account-{}", new_id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let account = account(&dir);
        let file = dir.join(".claude.json");

        account.check().expect_err("a signed-out folder is refused");
        std::fs::write(&file, r#"{"oauthAccount":{"accountUuid":"uuid-one"}}"#).expect("written");
        account
            .check()
            .expect("the account that was added is accepted");
        std::fs::write(&file, r#"{"oauthAccount":{"accountUuid":"uuid-two"}}"#).expect("written");
        account.check().expect_err("another account is refused");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_accounts_limits_are_kept_apart() {
        let usage = AccountUsage::default();
        let window = UsageWindow {
            label: "Weekly".into(),
            group: None,
            used_percent: 100.,
            resets_at: None,
        };
        usage.of("one").record(AgentKind::Claude, vec![window]);
        assert!(usage.of("one").known(AgentKind::Claude).is_some());
        assert!(usage.of("two").known(AgentKind::Claude).is_none());
    }
}
