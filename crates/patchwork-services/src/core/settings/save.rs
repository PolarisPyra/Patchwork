//! Saving the app's settings, and what the rest of the backend does when they change.

use crate::core::system::Locked;
use std::sync::Arc;

use super::seal::sealed;
use super::types::Settings;
use crate::core::extensions::{hooks, skills};
use crate::core::permissions;
use crate::core::{Error, Core};

impl Core {
    /// Shares Patchwork's skills and MCP servers with the CLIs started outside it while
    /// [`Settings::share_with_clis`] is on, and takes them back once it is off.
    ///
    /// Links the enabled skills into the CLIs' skills folders, again on every change to them, and
    /// writes each enabled MCP server into their user config under its own name, again on every
    /// change to the servers (see [`skills::export`] and [`crate::core::mcp::register`]).
    pub(crate) fn share_with_clis(self: &Arc<Self>) {
        let settings = self.store.settings();
        let share = settings.share_with_clis;
        let mut current = self.share_watch.locked();
        *current = None;
        let core = Arc::downgrade(self);
        let link = move || {
            if let Some(core) = core.upgrade() {
                skills::export(&core.store.settings());
            }
        };
        let folder = skills::dir(&settings);
        if share && folder.is_dir() {
            match skills::watch(std::slice::from_ref(&folder), link.clone()) {
                Ok(watcher) => *current = Some(watcher),
                Err(e) => {
                    log::warn!(error:% = e; "changes to skills will reach the CLIs only at the next launch: {{error}}");
                }
            }
        }
        std::thread::spawn(move || {
            link();
            crate::core::mcp::register(share);
        });
    }

    pub(crate) fn follow_skills(self: &Arc<Self>) {
        skills::invalidate_cache();
        let settings = self.store.settings();
        let mut current = self.follow_watch.locked();
        *current = None;
        let core = Arc::downgrade(self);
        let last = std::sync::Mutex::new(skill_set(&skills::all(&settings)));
        match skills::watch(&skills::watched(&settings), move || {
            let Some(core) = core.upgrade() else {
                return;
            };
            let now = skill_set(&skills::all(&core.store.settings()));
            let mut last = last.locked();
            if *last != now {
                *last = now;
                log::info!("skills changed, idle agents restart on their next message");
                core.runner.retire_all_idle();
            }
        }) {
            Ok(watcher) => *current = Some(watcher),
            Err(e) => {
                log::warn!(error:% = e; "new skills will reach running agents only after a restart: {{error}}");
            }
        }
    }

    /// Watches the skills folders in place of any watch before, passing the skills to
    /// `on_change` after each settled burst of changes.
    ///
    /// # Errors
    ///
    /// Returns an error when the skills watcher cannot be created or cannot watch a skills
    /// folder.
    pub fn watch_skills(
        self: &Arc<Self>,
        on_change: impl Fn(Vec<skills::Skill>) + Send + 'static,
    ) -> Result<(), Error> {
        skills::invalidate_cache();
        let mut current = self.skills_watch.locked();
        *current = None;
        // The watcher lives in the core, so it holds the core weakly.
        let core = Arc::downgrade(self);
        let watcher = skills::watch(&skills::watched(&self.store.settings()), move || {
            if let Some(core) = core.upgrade() {
                on_change(skills::all(&core.store.settings()));
            }
        })?;
        *current = Some(watcher);
        Ok(())
    }

    pub fn unwatch_skills(&self) {
        *self.skills_watch.locked() = None;
    }

    /// The settings as they are now.
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.store.settings()
    }

    /// Changes the settings with `f`, saves them and applies what changed.
    ///
    /// This is the one way the settings change, so every change reaches the logging, the
    /// permission rules, idle agents, the vault and the chat apps that follow them.
    ///
    /// # Errors
    ///
    /// Returns an error when the settings cannot be written to the database.
    pub fn update_settings<R>(&self, f: impl FnOnce(&mut Settings) -> R) -> Result<R, Error> {
        let old = self.store.settings();
        let result = self.store.update_settings_as(f, sealed)?;
        self.settings_changed(&old, &self.store.settings());
        Ok(result)
    }

    /// A value the app keeps under `key`, such as the chat that was open last.
    #[must_use]
    pub fn state(&self, key: &str) -> Option<String> {
        self.store.state(key)
    }

    /// Keeps `value` under `key` in the app state.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_state(&self, key: &str, value: &str) -> Result<(), Error> {
        self.store.set_state(key, value)
    }

    /// Keeps each `(key, value)` pair in `entries` in the app state in a single transaction.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_states(&self, entries: &[(&str, &str)]) -> Result<(), Error> {
        self.store.set_states(entries)
    }

    pub fn saved_prompts(&self) -> Vec<String> {
        self.store.saved_prompts()
    }

    pub fn save_prompt(&self, text: &str, keep: bool) -> Result<(), Error> {
        use sha2::{Digest, Sha256};
        let key = format!("prompt-library/{:x}", Sha256::digest(text.as_bytes()));
        if keep {
            self.set_state(&key, text)
        } else {
            self.store.clear_state(&key)
        }
    }

    /// Applies what changed between `old` and `new` to the rest of the backend.
    fn settings_changed(&self, old: &Settings, new: &Settings) {
        follow(new);
        crate::core::logging::follow(&new.logging);
        let changed = changed_sections(old, new);
        if changed.is_empty() {
            return;
        }
        log::info!(changed:% = changed.join(", "); "settings changed: {{changed}}");
        let core = self.me.upgrade();
        // A rule the user just added may answer requests already waiting.
        if let Some(core) = &core {
            self.runner.apply_rules(core);
        }
        let guards_changed = !permissions::same_guards(&old.permissions, &new.permissions);
        // The system prompts are what an agent's launch instructions are made of.
        let prompt_changed = old.system_prompts != new.system_prompts;
        // An agent is handed its skills and hooks as it launches.
        let extensions_changed = old.skills_dir != new.skills_dir
            || old.disabled_skills != new.disabled_skills
            || old.hooks_dir != new.hooks_dir
            || old.disabled_hooks != new.disabled_hooks;
        // Idle agents were told the old deny and ask rules, or launched with the old system
        // prompt, skills or hooks, so the next message starts a new one.
        if guards_changed || prompt_changed || extensions_changed {
            self.runner.retire_all_idle();
        }
        // The CLIs' folders and config follow the sharing switch, the skills that are on, and the
        // folder they come from.
        if (old.share_with_clis != new.share_with_clis
            || old.skills_dir != new.skills_dir
            || old.disabled_skills != new.disabled_skills)
            && let Some(core) = &core
        {
            core.share_with_clis();
        }
        if old.skills_dir != new.skills_dir {
            skills::invalidate_cache();
            if let Some(core) = &core {
                core.follow_skills();
            }
        }
        if old.hooks_dir != new.hooks_dir {
            hooks::invalidate_cache();
        }
        // Keeping or dropping the key that opens a vault that never locks waits on the keychain.
        if old.vault.timeout != new.vault.timeout {
            let never = new.vault.timeout == crate::core::vault::VaultTimeout::Never;
            std::thread::spawn(move || crate::core::vault::keep_open(never));
        }
        // Which chat apps are connected, and how, is what the gateway connects with.
        if old.gateway.platforms != new.gateway.platforms
            && let Some(core) = core
        {
            std::thread::spawn(move || core.restart_gateway());
        }
        if changed.iter().any(|key| key == "projects") {
            Self::push_projects_changed();
        }
        if old.project_sort != new.project_sort
            || old.default_agent() != new.default_agent()
            || old.show_thoughts != new.show_thoughts
            || old.tokens.default_models != new.tokens.default_models
        {
            self.push_settings();
        }
    }
}

fn skill_set(list: &[skills::Skill]) -> Vec<(String, String, Option<String>)> {
    list.iter()
        .map(|s| (s.name.clone(), s.path.clone(), s.description.clone()))
        .collect()
}

/// Hands the agent paths to the code that reads them outside the settings; called whenever the
/// settings are loaded or changed.
pub(crate) fn follow(settings: &Settings) {
    crate::core::provider::set_agent_paths(&settings.agent_paths);
}

/// The top-level sections of the settings that differ, for `main.log`. Values are left out, since
/// some hold keys.
fn changed_sections(old: &Settings, new: &Settings) -> Vec<String> {
    let (Ok(serde_json::Value::Object(old)), Ok(serde_json::Value::Object(new))) =
        (serde_json::to_value(old), serde_json::to_value(new))
    else {
        return Vec::new();
    };
    new.iter()
        .filter(|(key, value)| old.get(*key) != Some(value))
        .map(|(key, _)| key.clone())
        .collect()
}
