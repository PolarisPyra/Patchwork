//! The account registry: adding, removing, naming and choosing accounts, and how each provider's
//! own status is shown.
//!
//! Everything here passes through [`AccountCapabilities`]; an operation a provider does not
//! support is refused with an error, never attempted.

use std::path::Path;

use crate::core::provider::AgentKind;
use crate::core::settings::Settings;
use crate::core::system::{new_id, now_ms};
use crate::core::usage::ProviderUsage;
use crate::core::{Core, Error};

use super::capabilities::AccountCapabilities;
use super::providers;
use super::sign_in::{self, CodexSignIn, SignIn};
use crate::providers::grok::{LoginFlow, LoginSession};
use super::folders::FoundAccount;
use super::types::{
    ACCOUNT_PROVIDERS, Account, AccountKind, AccountStatus, AccountView, provider_id,
    supports_accounts,
};

/// A window counts as used up from here, as the provider's own limit shows it.
const USED_UP: f64 = 99.5;

/// The longest display name an account can be given.
const MAX_NAME_CHARS: usize = 80;

impl Core {
    /// What `provider` officially allows Patchwork to do with its accounts.
    #[must_use]
    pub fn account_capabilities(&self, provider: AgentKind) -> AccountCapabilities {
        super::capabilities(provider)
    }

    /// The name an account is shown under: Patchwork's own name for it when set, else the
    /// account's name, else its provider's.
    pub(crate) fn named(&self, account: Account) -> Account {
        self.store
            .with_settings(|settings| named_in(account, settings))
    }

    /// The account with id `id`: a provider's own sign-in or an added account.
    #[must_use]
    pub fn account(&self, id: &str) -> Option<Account> {
        for provider in ACCOUNT_PROVIDERS {
            if super::types::own_id(provider) == id {
                return Some(self.named(Account::own(provider)));
            }
        }
        self.store.with_settings(|settings| {
            settings
                .accounts
                .iter()
                .find(|account| account.id == id)
                .cloned()
                .map(|account| named_in(account, settings))
        })
    }

    /// The accounts of `provider`: its own sign-in first, then the added ones in the order they
    /// were added.
    #[must_use]
    pub fn accounts_of(&self, provider: AgentKind) -> Vec<Account> {
        if !supports_accounts(provider) {
            return Vec::new();
        }
        self.store.with_settings(|settings| {
            std::iter::once(Account::own(provider))
                .chain(
                    settings
                        .accounts
                        .iter()
                        .filter(|account| account.provider == provider)
                        .cloned(),
                )
                .map(|account| named_in(account, settings))
                .collect()
        })
    }

    /// Every account Patchwork manages, by provider in the accounts pages' order.
    #[must_use]
    pub fn all_accounts(&self) -> Vec<Account> {
        ACCOUNT_PROVIDERS
            .into_iter()
            .flat_map(|provider| self.accounts_of(provider))
            .collect()
    }

    /// Drops every cached provider account status, so the next look asks each provider again.
    /// For an explicit refresh after a sign-in Patchwork did not perform itself.
    pub fn invalidate_account_probes(&self) {
        super::invalidate_probes();
        super::folders::invalidate();
    }

    /// Profile folders that are signed in and were not added yet.
    #[must_use]
    pub fn found_accounts(&self) -> Vec<FoundAccount> {
        super::folders::found(&self.store.settings().accounts)
    }

    /// The added account id new chats of `provider` start on in `project` (or anywhere when
    /// None). None means the provider's own sign-in.
    #[must_use]
    pub fn default_account_id(&self, provider: AgentKind, project: Option<&str>) -> Option<String> {
        let settings = self.store.settings();
        default_account_for(provider, project, &settings)
    }

    /// The added account id `project` chose for `provider`, when it has its own choice.
    #[must_use]
    pub fn project_account_id(&self, project_id: &str, provider: AgentKind) -> Option<String> {
        self.store
            .settings()
            .project_accounts
            .get(project_id)
            .and_then(|providers| providers.get(provider_id(provider)).cloned())
    }

    /// Sets the account new chats of `provider` start on, None for its own sign-in.
    ///
    /// # Errors
    ///
    /// Returns an error when the provider does not support per-task account selection, when the
    /// account is unknown, or when the settings cannot be saved.
    pub fn set_default_account(
        &self,
        provider: AgentKind,
        account: Option<&str>,
    ) -> Result<(), Error> {
        let capabilities = super::capabilities(provider);
        if !capabilities.per_task_selection {
            return Err(format!(
                "{} keeps one signed-in account at a time, so there is no default to choose",
                provider.identity().title
            )
            .into());
        }
        let id = match account {
            Some(id) => Some(self.checked_account(provider, id)?.id),
            None => None,
        };
        let key = provider_id(provider).to_owned();
        self.update_settings(move |settings| match id {
            Some(id) => {
                settings.default_accounts.insert(key, id);
            }
            None => {
                settings.default_accounts.remove(&key);
            }
        })
    }

    /// Sets the account new tasks of `project` start on for `provider`, None to follow the
    /// provider's default again.
    ///
    /// # Errors
    ///
    /// Returns an error when the provider does not support project preferences, the project or
    /// account is unknown, or the settings cannot be saved.
    pub fn set_project_account(
        &self,
        project_id: &str,
        provider: AgentKind,
        account: Option<&str>,
    ) -> Result<(), Error> {
        let capabilities = super::capabilities(provider);
        if !capabilities.project_preference {
            return Err(format!(
                "{} keeps one signed-in account at a time, so there is no project account to choose",
                provider.identity().title
            )
            .into());
        }
        if !self
            .store
            .settings()
            .projects
            .iter()
            .any(|project| project.id == project_id)
        {
            return Err("That project is no longer in Patchwork".into());
        }
        let id = match account {
            Some(id) => Some(self.checked_account(provider, id)?.id),
            None => None,
        };
        let project = project_id.to_owned();
        let key = provider_id(provider).to_owned();
        self.update_settings(move |settings| {
            let providers = settings
                .project_accounts
                .entry(project.clone())
                .or_default();
            if let Some(id) = id {
                providers.insert(key, id);
            } else {
                providers.remove(&key);
                if providers.is_empty() {
                    settings.project_accounts.remove(&project);
                }
            }
        })
    }

    /// The account with id `id`, checked to exist and belong to `provider`.
    fn checked_account(&self, provider: AgentKind, id: &str) -> Result<Account, Error> {
        self.account(id)
            .filter(|account| account.provider == provider)
            .ok_or_else(|| {
                format!(
                    "That {} account is no longer in Settings",
                    provider.identity().title
                )
                .into()
            })
    }

    /// Gives account `id` a display name of Patchwork's own, or clears it with an empty name so
    /// the provider's label shows again.
    ///
    /// # Errors
    ///
    /// Returns an error when the account is unknown, the name is too long, or the settings cannot
    /// be saved.
    pub fn rename_account(&self, id: &str, name: &str) -> Result<(), Error> {
        let account = self
            .account(id)
            .ok_or("That account is no longer in Settings")?;
        let name = name.trim();
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(
                format!("An account name can be up to {MAX_NAME_CHARS} characters.").into(),
            );
        }
        let id = account.id;
        let name = (!name.is_empty()).then(|| name.to_owned());
        self.update_settings(move |settings| match name {
            Some(name) => {
                settings.account_names.insert(id, name);
            }
            None => {
                settings.account_names.remove(&id);
            }
        })
    }

    /// Removes an added account from Patchwork, leaving the provider's own sign-in and profile
    /// folder as they are. Chats bound to it keep saying so until another account is picked for
    /// them, so none of them moves to another identity by itself.
    ///
    /// # Errors
    ///
    /// Returns an error when the account is a provider's own sign-in, is running a task, or the
    /// settings cannot be saved.
    pub fn remove_account(&self, id: &str) -> Result<(), Error> {
        let account = self
            .account(id)
            .ok_or("That account is no longer in Settings")?;
        if account.built_in {
            return Err(format!(
                "{} is the provider's own sign-in. Sign out of it instead",
                account.name
            )
            .into());
        }
        let _auth = super::auth_guard();
        if self.running_on(account.provider, Some(&account.id)) {
            return Err(format!(
                "Stop or wait for the task running on {} before removing it",
                account.name
            )
            .into());
        }
        let remove_id = account.id.clone();
        let provider = account.provider;
        let key = provider_id(provider).to_owned();
        self.update_settings(|settings| {
            settings.accounts.retain(|a| a.id != remove_id);
            settings.account_names.remove(&remove_id);
            if settings.default_accounts.get(&key) == Some(&remove_id) {
                settings.default_accounts.remove(&key);
            }
            for providers in settings.project_accounts.values_mut() {
                if providers.get(&key) == Some(&remove_id) {
                    providers.remove(&key);
                }
            }
            settings
                .project_accounts
                .retain(|_, providers| !providers.is_empty());
        })?;
        self.account_usage.forget(&remove_id);
        self.retire_idle_on(provider, Some(&remove_id));
        self.note_account_changed(provider);
        Ok(())
    }

    /// Adds the signed-in profile folder `profile` as an account of `provider`.
    ///
    /// # Errors
    ///
    /// Returns an error when the provider does not support several accounts, the folder is not
    /// signed in, it or its account was added already, or the settings cannot be saved.
    pub fn add_account(
        &self,
        provider: AgentKind,
        profile: &Path,
        fallback_name: &str,
    ) -> Result<Account, Error> {
        let capabilities = super::capabilities(provider);
        if !capabilities.simultaneous_profiles {
            return Err(format!(
                "{} keeps one signed-in account at a time, so no account folder can be added",
                provider.identity().title
            )
            .into());
        }
        let settings = self.store.settings();
        if let Some(same) = settings
            .accounts
            .iter()
            .find(|a| a.provider == provider && a.profile.as_deref() == Some(profile))
        {
            return Err(
                format!("{} is this account already", self.named(same.clone()).name).into(),
            );
        }
        let mut account = Account {
            id: new_id(),
            provider,
            name: fallback_name.trim().to_owned(),
            identity: None,
            kind: AccountKind::Unknown,
            plan: None,
            profile: Some(profile.to_path_buf()),
            built_in: false,
            provider_account: None,
        };
        let adapter = providers::adapter(provider).ok_or_else(|| {
            format!(
                "{} does not keep accounts in Patchwork",
                provider.identity().title
            )
        })?;
        let probe = adapter.probe(&account);
        if probe.status != AccountStatus::Active {
            let why = probe
                .detail
                .unwrap_or_else(|| "the profile is not signed in".into());
            return Err(format!("{} isn't signed in: {why}", profile.display()).into());
        }
        account.identity.clone_from(&probe.identity);
        account.plan.clone_from(&probe.plan);
        account.kind = probe.kind;
        if matches!(provider, AgentKind::Claude | AgentKind::Antigravity) {
            let provider_account = if provider == AgentKind::Claude {
                crate::providers::claude::identity(Some(profile)).account_id
            } else {
                probe.identity.clone()
            };
            let Some(provider_account) = provider_account else {
                return Err(format!(
                    "{} isn't signed in to {}",
                    profile.display(),
                    provider.identity().title
                )
                .into());
            };
            if let Some(same) = settings.accounts.iter().find(|a| {
                a.provider == provider
                    && a.provider_account.as_deref() == Some(provider_account.as_str())
            }) {
                return Err(
                    format!("{} is this account already", self.named(same.clone()).name).into(),
                );
            }
            account.provider_account = Some(provider_account);
        }
        if account.name.is_empty() {
            account.name = account
                .identity
                .clone()
                .unwrap_or_else(|| provider.identity().title.to_owned());
        }
        let added = account.clone();
        let duplicate = std::cell::RefCell::new(false);
        let _auth = super::auth_guard();
        self.update_settings(|settings| {
            let exists = settings.accounts.iter().any(|existing| {
                existing.provider == provider
                    && (existing.profile == added.profile
                        || (added.provider_account.is_some()
                            && existing.provider_account == added.provider_account))
            });
            if exists {
                *duplicate.borrow_mut() = true;
            } else {
                settings.accounts.push(added.clone());
            }
        })?;
        if *duplicate.borrow() {
            return Err(format!("{} is this account already", account.name).into());
        }
        super::invalidate_probes();
        Ok(self.named(account))
    }

    /// Adds the signed-in Claude config folder `dir`, naming it after the folder.
    ///
    /// # Errors
    ///
    /// Returns an error as [`Core::add_account`] does.
    pub fn add_claude_account(&self, dir: &Path) -> Result<Account, Error> {
        let name = folder_name(dir, ".claude-");
        self.add_account(AgentKind::Claude, dir, &name)
    }

    /// Adds the signed-in Codex `CODEX_HOME` folder `dir`, naming it after the folder.
    ///
    /// # Errors
    ///
    /// Returns an error as [`Core::add_account`] does.
    pub fn add_codex_account(&self, dir: &Path) -> Result<Account, Error> {
        let name = folder_name(dir, ".codex-");
        self.add_account(AgentKind::Codex, dir, &name)
    }

    /// Adds the signed-in Antigravity profile folder `dir`, naming it after the folder.
    ///
    /// # Errors
    ///
    /// Returns an error as [`Core::add_account`] does.
    pub fn add_antigravity_account(&self, dir: &Path) -> Result<Account, Error> {
        let name = folder_name(dir, ".antigravity-");
        self.add_account(AgentKind::Antigravity, dir, &name)
    }

    /// Adds the signed-in Grok `GROK_HOME` folder `dir`, naming it after the folder.
    ///
    /// # Errors
    ///
    /// Returns an error as [`Core::add_account`] does.
    pub fn add_grok_account(&self, dir: &Path) -> Result<Account, Error> {
        let name = folder_name(dir, ".grok-");
        self.add_account(AgentKind::Grok, dir, &name)
    }

    /// The account facts, status and known limits of each account of `provider`, as the Accounts
    /// page draws them. With `live`, a provider that reports usage live is asked once for each
    /// account; call it off the UI thread.
    #[must_use]
    pub fn account_views(
        &self,
        provider: AgentKind,
        project: Option<&str>,
        live: bool,
    ) -> Vec<AccountView> {
        if !supports_accounts(provider) {
            return Vec::new();
        }
        let settings = self.store.settings();
        let default = default_account_for(provider, project, &settings);
        let project_choice = project
            .and_then(|project| settings.project_accounts.get(project))
            .and_then(|providers| providers.get(provider_id(provider)))
            .map(|id| {
                if id == &super::types::own_id(provider) {
                    None
                } else {
                    Some(id.clone())
                }
            });
        self.accounts_of(provider)
            .into_iter()
            .map(|account| {
                let probe = providers::probe(&account);
                let mut account = account;
                if probe.identity.is_some() {
                    account.identity.clone_from(&probe.identity);
                }
                if probe.plan.is_some() {
                    account.plan.clone_from(&probe.plan);
                }
                if probe.kind != AccountKind::Unknown {
                    account.kind = probe.kind;
                }
                let usage = if live {
                    Some(self.account_usage_get(&account, false))
                } else {
                    self.account_usage(&account.id)
                };
                let mut status = probe.status;
                let mut detail = probe.detail.unwrap_or_else(|| status.label().to_owned());
                if matches!(status, AccountStatus::Active | AccountStatus::Unknown)
                    && usage.as_ref().is_some_and(usage_used_up)
                {
                    status = AccountStatus::RateLimited;
                    "Usage limit reached".clone_into(&mut detail);
                }
                let bound = if account.is_own() {
                    None
                } else {
                    Some(account.id.as_str())
                };
                let is_default = default.as_deref() == bound;
                let is_project_default = project_choice
                    .as_ref()
                    .is_some_and(|choice| choice.as_deref() == bound);
                let plan = account.plan.clone();
                let kind = account.kind;
                AccountView {
                    account,
                    status,
                    detail,
                    plan,
                    kind,
                    usage,
                    is_default,
                    is_project_default,
                }
            })
            .collect()
    }

    /// A machine-readable summary of every provider's accounts for the capabilities and chat
    /// apps: capabilities, names, labels, plans, status and usage. Never a credential, a token,
    /// or a profile path.
    #[must_use]
    pub fn accounts_summary(&self) -> serde_json::Value {
        let now = now_ms();
        let providers: Vec<serde_json::Value> = ACCOUNT_PROVIDERS
            .into_iter()
            .map(|provider| {
                let capabilities = super::capabilities(provider);
                let accounts: Vec<serde_json::Value> = self
                    .account_views(provider, None, false)
                    .into_iter()
                    .map(|view| {
                        let limits: Vec<serde_json::Value> = view
                            .usage
                            .as_ref()
                            .map(|usage| {
                                usage
                                    .windows
                                    .iter()
                                    .map(|w| {
                                        serde_json::json!({
                                            "limit": w.label,
                                            "group": w.group,
                                            "used_percent": w.used_percent,
                                            "resets_at_epoch_ms": w.resets_at,
                                            "resets_in_ms": w.resets_at.map(|at| at.saturating_sub(now)),
                                            "paused": w.disabled,
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        serde_json::json!({
                            "id": view.account.id,
                            "name": view.account.name,
                            "identity": view.account.identity,
                            "kind": view.kind.label(),
                            "plan": view.plan,
                            "status": view.status.label(),
                            "detail": view.detail,
                            "default_for_new_tasks": view.is_default,
                            "limits": limits,
                            "usage_unavailable_because": view
                                .usage
                                .as_ref()
                                .and_then(|usage| usage.error.clone()),
                            "credits": view.usage.as_ref().and_then(|usage| usage.credits.clone()),
                            "billing_note": view
                                .usage
                                .as_ref()
                                .and_then(|usage| usage.billing_note.clone()),
                        })
                    })
                    .collect();
                serde_json::json!({
                    "provider": provider_id(provider),
                    "title": provider.identity().title,
                    "capabilities": {
                        "simultaneous_profiles": capabilities.simultaneous_profiles,
                        "per_task_selection": capabilities.per_task_selection,
                        "project_preference": capabilities.project_preference,
                        "native_sign_in": capabilities.native_sign_in,
                        "in_app_sign_in": capabilities.in_app_sign_in,
                        "native_sign_out": capabilities.native_sign_out,
                        "live_usage": capabilities.live_usage,
                        "event_usage": capabilities.event_usage,
                        "plan_info": capabilities.plan_info,
                        "identity_info": capabilities.identity_info,
                        "native_session_transfer": capabilities.native_session_transfer,
                    },
                    "accounts": accounts,
                })
            })
            .collect();
        serde_json::json!({
            "providers": providers,
            "now_epoch_ms": now,
        })
    }

    /// Starts signing in to another Claude account in the unmodified Claude Code CLI, in a new
    /// config folder or in `account`'s own folder to sign it in again. The CLI runs in a terminal,
    /// so Patchwork never sees the sign-in.
    ///
    /// # Errors
    ///
    /// Returns an error when Claude Code is not installed, the account is unknown, or the folder
    /// cannot be made.
    pub fn start_claude_sign_in(&self, account: Option<&str>) -> Result<SignIn, Error> {
        if !super::capabilities(AgentKind::Claude).native_sign_in {
            return Err("Claude Code accounts sign in through Claude Code's own CLI only".into());
        }
        let profile = if let Some(id) = account {
            let account = self.checked_account(AgentKind::Claude, id)?;
            if account.built_in {
                None
            } else {
                Some(
                    account
                        .profile
                        .clone()
                        .ok_or("That Claude account has no config folder")?,
                )
            }
        } else {
            let home = crate::platform::files::paths::home_dir()
                .ok_or("Patchwork can't find the home folder")?;
            let profile = super::folders::next_profile(AgentKind::Claude, &home);
            std::fs::create_dir_all(&profile)
                .map_err(|e| format!("Cannot make {}: {e}", profile.display()))?;
            Some(profile)
        };
        sign_in::claude_sign_in(profile)
    }

    /// Starts signing in to Codex through `account/login/start`'s device-code flow, in a new
    /// `CODEX_HOME` or in `account`'s own folder to sign it in again.
    ///
    /// # Errors
    ///
    /// Returns an error when Codex does not support in-app sign-in, the account is unknown, or
    /// Codex refuses the flow.
    pub fn start_codex_sign_in(&self, account: Option<&str>) -> Result<CodexSignIn, Error> {
        let capabilities = super::capabilities(AgentKind::Codex);
        if !capabilities.native_sign_in || !capabilities.in_app_sign_in {
            return Err("Codex accounts sign in through Codex's own login only".into());
        }
        let profile = if let Some(id) = account {
            let account = self.checked_account(AgentKind::Codex, id)?;
            if account.built_in {
                None
            } else {
                Some(
                    account
                        .profile
                        .clone()
                        .ok_or("That Codex account has no profile folder")?,
                )
            }
        } else {
            let home = crate::platform::files::paths::home_dir()
                .ok_or("Patchwork can't find the home folder")?;
            Some(super::folders::next_profile(AgentKind::Codex, &home))
        };
        sign_in::codex_sign_in(profile)
    }

    /// Finishes a Codex sign-in in `profile` by adding it as an account.
    ///
    /// # Errors
    ///
    /// Returns an error as [`Core::add_account`] does.
    pub fn finish_codex_sign_in(&self, profile: &Path) -> Result<Account, Error> {
        let name = folder_name(profile, ".codex-");
        self.add_account(AgentKind::Codex, profile, &name)
    }

    /// Starts Grok's official sign-in through `grok login`, either its browser loopback flow or
    /// its device-code flow. A None `account` signs in to a new `GROK_HOME` profile; an account's
    /// id re-signs that account's own folder, and the provider's own sign-in when it is built in.
    ///
    /// # Errors
    ///
    /// Returns an error when Grok does not support in-app sign-in, the account is unknown, a task
    /// is running on it, or the CLI cannot start the flow.
    pub fn start_grok_sign_in(
        &self,
        account: Option<&str>,
        flow: LoginFlow,
    ) -> Result<LoginSession, Error> {
        let capabilities = super::capabilities(AgentKind::Grok);
        if !capabilities.native_sign_in || !capabilities.in_app_sign_in {
            return Err("Grok accounts sign in through Grok's own login only".into());
        }
        if crate::providers::grok::grok_bin().is_none() {
            return Err("The Grok CLI is not installed".into());
        }
        let profile = if let Some(id) = account {
            let account = self.checked_account(AgentKind::Grok, id)?;
            if account.built_in {
                None
            } else {
                Some(
                    account
                        .profile
                        .clone()
                        .ok_or("That Grok account has no GROK_HOME folder")?,
                )
            }
        } else {
            let home = crate::platform::files::paths::home_dir()
                .ok_or("Patchwork can't find the home folder")?;
            let profile = super::folders::next_profile(AgentKind::Grok, &home);
            std::fs::create_dir_all(&profile)
                .map_err(|e| format!("Cannot make {}: {e}", profile.display()))?;
            Some(profile)
        };
        self.start_grok_login_in(profile.as_deref(), flow)
    }

    /// Starts Grok's official sign-in in `profile` (None for Grok's own `~/.grok`), after
    /// checking that the account bound to that folder is not running a task.
    ///
    /// # Errors
    ///
    /// Returns an error when the CLI is not installed, a task is running on the account, or the
    /// CLI cannot start the flow.
    pub fn start_grok_login_in(
        &self,
        profile: Option<&Path>,
        flow: LoginFlow,
    ) -> Result<LoginSession, Error> {
        if crate::providers::grok::grok_bin().is_none() {
            return Err("The Grok CLI is not installed".into());
        }
        let bound = profile.and_then(|profile| {
            self.store
                .settings()
                .accounts
                .iter()
                .find(|account| {
                    account.provider == AgentKind::Grok
                        && account.profile.as_deref() == Some(profile)
                })
                .map(|account| account.id.clone())
        });
        if profile.is_none() && self.running_on(AgentKind::Grok, None)
            || self.running_on(AgentKind::Grok, bound.as_deref())
        {
            return Err("Stop or wait for the running Grok task before signing in.".into());
        }
        crate::providers::grok::start_login(profile.map(Path::to_path_buf), flow)
    }

    /// Finishes a Grok sign-in in `profile` by adding it as an account.
    ///
    /// # Errors
    ///
    /// Returns an error as [`Core::add_account`] does.
    pub fn finish_grok_sign_in(&self, profile: &Path) -> Result<Account, Error> {
        let name = folder_name(profile, ".grok-");
        self.add_account(AgentKind::Grok, profile, &name)
    }

    /// Starts Antigravity's Google sign-in through `agy acp --login`. A None `account` signs in
    /// to a new profile home, added as an account once done; an account's id signs that
    /// account's own profile in again, and the provider's own unified sign-in when it is the
    /// built-in account.
    ///
    /// # Errors
    ///
    /// Returns an error when the account is unknown, the built-in sign-in is already signed in,
    /// a task is running on it, or the CLI cannot start the flow.
    pub fn start_antigravity_sign_in(
        &self,
        account: Option<&str>,
    ) -> Result<crate::providers::antigravity::LoginSession, Error> {
        let capabilities = super::capabilities(AgentKind::Antigravity);
        if !capabilities.native_sign_in || !capabilities.in_app_sign_in {
            return Err("Antigravity accounts sign in through Antigravity only".into());
        }
        if crate::providers::antigravity::antigravity_bin().is_none() {
            return Err("The Antigravity CLI is not installed".into());
        }
        let (profile, own, bound) = if let Some(id) = account {
            let found = self.checked_account(AgentKind::Antigravity, id)?;
            if found.is_own() {
                (None, true, None)
            } else {
                let profile = found
                    .profile
                    .clone()
                    .ok_or("That Antigravity account has no profile folder")?;
                (Some(profile), false, Some(found.id))
            }
        } else {
            let home = crate::platform::files::paths::home_dir()
                .ok_or("Patchwork can't find the home folder")?;
            let profile = super::folders::next_profile(AgentKind::Antigravity, &home);
            std::fs::create_dir_all(&profile)
                .map_err(|e| format!("Cannot make {}: {e}", profile.display()))?;
            (Some(profile), false, None)
        };
        if own && crate::providers::antigravity::probe::signed_in() {
            return Err(
                "Antigravity is already signed in. Sign out first to sign in with another account."
                    .into(),
            );
        }
        if (own && self.running_on(AgentKind::Antigravity, None))
            || bound
                .as_deref()
                .is_some_and(|bound| self.running_on(AgentKind::Antigravity, Some(bound)))
        {
            return Err("Stop or wait for the running Antigravity task before signing in.".into());
        }
        crate::providers::antigravity::start_login_in(profile.as_deref())
    }

    /// Finishes an Antigravity sign-in in `profile` by adding it as an account.
    ///
    /// # Errors
    ///
    /// Returns an error as [`Core::add_account`] does.
    pub fn finish_antigravity_sign_in(&self, profile: &Path) -> Result<Account, Error> {
        let name = folder_name(profile, ".antigravity-");
        self.add_account(AgentKind::Antigravity, profile, &name)
    }

    /// Signs `account` out through its provider's own sign-out.
    ///
    /// # Errors
    ///
    /// Returns an error when the account is unknown, a task is running on it, or the provider
    /// refuses to sign out.
    pub fn sign_out_account(&self, id: &str) -> Result<(), Error> {
        let account = self
            .account(id)
            .ok_or("That account is no longer in Settings")?;
        let capabilities = super::capabilities(account.provider);
        if !capabilities.native_sign_out {
            return Err(format!(
                "{} has no sign-out Patchwork can use",
                account.provider.identity().title
            )
            .into());
        }
        let bound = (!account.is_own()).then_some(account.id.as_str());
        let adapter = providers::adapter(account.provider)
            .ok_or("That provider has no account operations in Patchwork")?;
        let provider = account.provider;
        let _auth = super::auth_guard();
        if self.running_on(account.provider, bound) {
            return Err(format!(
                "Stop or wait for the task running on {} before signing it out",
                account.name
            )
            .into());
        }
        adapter.sign_out(&account)?;
        let own_identity_change = provider != AgentKind::Antigravity || account.is_own();
        if provider == AgentKind::Antigravity {
            self.reset_provider_sessions_bound(AgentKind::Antigravity, bound);
        }
        self.retire_idle_on(provider, bound);
        self.account_usage.forget(&account.id);
        if own_identity_change {
            self.note_account_changed(provider);
        } else {
            super::invalidate_probes();
            self.usage.invalidate(provider);
            crate::providers::antigravity::probe::invalidate_probe_cache();
        }
        Ok(())
    }

    /// Notes that a provider's own sign-in was changed outside Patchwork (signed in, signed out
    /// or signed in to another account) and that its provider sessions belong to the account
    /// before: no chat bound to it keeps resuming the old session, and no cached status or idle
    /// agent keeps the old identity.
    pub fn note_own_identity_changed(&self, provider: AgentKind) {
        if !supports_accounts(provider) {
            return;
        }
        self.retire_idle_on(provider, None);
        let chats: Vec<String> = self.store.with_chats(|chats| {
            chats
                .iter()
                .filter(|chat| chat.agent == provider && !chat.messages.is_empty())
                .map(|chat| chat.id.clone())
                .collect()
        });
        for chat_id in chats {
            if self.chat_account_id_for(&chat_id, provider).is_some() {
                continue;
            }
            if let Err(e) = self.store.try_update_chat_metadata(&chat_id, |chat| {
                chat.session_id = None;
                chat.context_pending = true;
            }) {
                log::warn!(chat:% = chat_id, error:% = e; "could not reset a chat's provider session: {{error}}");
            }
        }
        self.note_account_changed(provider);
    }

    /// Records that a provider's own sign-in changed (signed in, signed out, or signed in to
    /// another account), so no cached status or task keeps the old identity.
    pub fn note_account_changed(&self, provider: AgentKind) {
        super::invalidate_probes();
        self.usage.invalidate(provider);
        if provider == AgentKind::Codex {
            crate::core::provider::invalidate_models(Some(AgentKind::Codex));
        }
        if provider == AgentKind::Grok {
            crate::core::provider::invalidate_models(Some(AgentKind::Grok));
        }
        if provider == AgentKind::Antigravity {
            crate::providers::antigravity::probe::invalidate_probe_cache();
            self.reset_provider_sessions(AgentKind::Antigravity);
            // Antigravity's identity is shared by everything that runs on it.
            self.retire_idle_on(AgentKind::Antigravity, None);
        }
    }

    /// Whether a turn of `provider` is running on the account bound to `bound` (None for the
    /// provider's own sign-in).
    pub(crate) fn running_on(&self, provider: AgentKind, bound: Option<&str>) -> bool {
        for chat_id in self.runner.running() {
            let agent = self
                .store
                .with_chat_as_held(&chat_id, |chat| Some(chat.agent))
                .flatten();
            if agent != Some(provider) {
                continue;
            }
            if self.chat_account_id_for(&chat_id, provider).as_deref() == bound {
                return true;
            }
        }
        false
    }

    /// Stops the idle agents of `provider` on the account `bound`, so none keeps an identity that
    /// is gone. Their chats start a fresh process on their next message.
    pub(crate) fn retire_idle_on(&self, provider: AgentKind, bound: Option<&str>) {
        let chats: Vec<String> = self.store.with_chats(|chats| {
            chats
                .iter()
                .filter(|chat| chat.agent == provider)
                .map(|chat| chat.id.clone())
                .collect()
        });
        for chat_id in chats {
            if self.chat_account_id_for(&chat_id, provider).as_deref() == bound {
                self.runner.retire_idle(&chat_id);
            }
        }
    }

    /// Clears the provider sessions of `provider`'s own started chats after its active account
    /// changed. Their next turn starts a new session and carries the conversation over as local
    /// context; no provider-side session is moved between accounts.
    fn reset_provider_sessions(&self, provider: AgentKind) {
        self.reset_provider_sessions_bound(provider, None);
    }

    /// Clears the provider sessions of `provider`'s started chats bound to `bound` (None for the
    /// provider's own sign-in). Added accounts keep their own provider sessions unless they are
    /// the account whose sign-in changed.
    fn reset_provider_sessions_bound(&self, provider: AgentKind, bound: Option<&str>) {
        let chats: Vec<String> = self.store.with_chats(|chats| {
            chats
                .iter()
                .filter(|chat| chat.agent == provider && !chat.messages.is_empty())
                .map(|chat| chat.id.clone())
                .collect()
        });
        for chat_id in chats {
            if self.chat_account_id_for(&chat_id, provider).as_deref() != bound {
                continue;
            }
            if let Err(e) = self.store.try_update_chat_metadata(&chat_id, |chat| {
                chat.session_id = None;
                chat.context_pending = true;
            }) {
                log::warn!(chat:% = chat_id, error:% = e; "could not reset a chat's provider session: {{error}}");
            }
        }
    }
}

/// `account` with the name Patchwork shows for it: its own chosen name, else its name, else the
/// provider's.
fn named_in(mut account: Account, settings: &Settings) -> Account {
    if let Some(name) = settings.account_names.get(&account.id) {
        account.name.clone_from(name);
    } else if account.name.trim().is_empty() {
        account.name = account
            .identity
            .clone()
            .unwrap_or_else(|| account.provider.identity().title.to_owned());
    }
    account
}

/// The added account id new chats of `provider` start on, from the project's choice or the
/// provider's default, as long as the account still exists. None is the provider's own sign-in,
/// including when a project or default explicitly picks it.
pub(super) fn default_account_for(
    provider: AgentKind,
    project: Option<&str>,
    settings: &Settings,
) -> Option<String> {
    let chosen = |id: &str| -> Option<Option<String>> {
        if id == super::types::own_id(provider) {
            Some(None)
        } else if settings
            .accounts
            .iter()
            .any(|account| account.id == id && account.provider == provider)
        {
            Some(Some(id.to_owned()))
        } else {
            None
        }
    };
    let by_project = project
        .and_then(|project| settings.project_accounts.get(project))
        .and_then(|providers| providers.get(provider_id(provider)))
        .and_then(|id| chosen(id));
    by_project
        .or_else(|| {
            settings
                .default_accounts
                .get(provider_id(provider))
                .and_then(|id| chosen(id))
        })
        .flatten()
}

/// The name a profile folder is offered under: the part after the provider's prefix.
fn folder_name(dir: &Path, prefix: &str) -> String {
    let name = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.strip_prefix(prefix) {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => name,
    }
}

/// Whether any of a provider's reported windows is used up and still to reset.
fn usage_used_up(usage: &ProviderUsage) -> bool {
    let now = now_ms();
    usage
        .windows
        .iter()
        .filter(|w| !w.disabled)
        .any(|w| w.used_percent >= USED_UP && w.resets_at.is_none_or(|at| at > now))
}
