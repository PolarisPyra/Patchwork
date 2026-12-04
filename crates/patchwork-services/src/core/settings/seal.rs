//! Keeping the values of the terminal's and the agent CLIs' variables out of the saved settings:
//! the values go in the vault, and the settings keep each variable's name.

// Rust guideline compliant 2026-11-29

use std::collections::BTreeMap;

use zeroize::Zeroizing;

use super::types::Settings;
use crate::core::Error;
use crate::core::persistence::Store;
use crate::core::provider::AgentKind;
use crate::core::vault;

/// The secret the terminal variables' values are saved as, by variable name.
const TERMINAL_ENV: &str = "terminal:env";
/// The secret the agent CLIs' variables' values are saved as, by [`agent_key`].
const AGENT_ENV: &str = "agents:env";

/// The key an agent CLI's variable's value is saved under: the agent's saved name and the
/// variable's, such as `claude/MAX_THINKING_TOKENS`.
fn agent_key(kind: AgentKind, name: &str) -> String {
    let kind = serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{kind:?}"));
    format!("{kind}/{name}")
}

/// The terminal variables' values worth keeping, by variable name.
fn terminal_values(settings: &Settings) -> BTreeMap<String, String> {
    settings
        .terminal
        .env
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), value.clone()?)))
        .filter(|(_, value)| !value.is_empty())
        .collect()
}

/// The agent CLIs' variables' values worth keeping, by [`agent_key`].
fn agent_values(settings: &Settings) -> BTreeMap<String, String> {
    settings
        .agent_env
        .iter()
        .flat_map(|(&kind, vars)| {
            vars.iter()
                .filter(|v| !v.value.is_empty())
                .map(move |v| (agent_key(kind, &v.name), v.value.clone()))
        })
        .collect()
}

/// Saves `values` as the secret `key`, or removes it when there are none.
fn keep(key: &str, values: &BTreeMap<String, String>) -> Result<(), Error> {
    if values.is_empty() {
        return vault::remove(key);
    }
    let text = serde_json::to_string(values)
        .map(Zeroizing::new)
        .map_err(|e| Error::from(e.to_string()))?;
    // Most saves change another setting, and leave the values as they are.
    if vault::get(key).as_deref() == Some(text.as_str()) {
        Ok(())
    } else {
        vault::put(key, &text)
    }
}

/// The values saved as the secret `key`.
fn saved(key: &str) -> BTreeMap<String, String> {
    vault::get(key)
        .map(Zeroizing::new)
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Empties every variable's value in `settings`.
fn clear(settings: &mut Settings) {
    for value in settings.terminal.env.values_mut().flatten() {
        value.clear();
    }
    for var in settings.agent_env.values_mut().flatten() {
        var.value.clear();
    }
}

/// The settings as the database keeps them: every variable's value is in the vault, and empty
/// here. Without an open vault, or when it cannot be written, they are `settings`.
pub(super) fn sealed(settings: &Settings) -> Settings {
    if !matches!(vault::status(), vault::Status::Open(_)) {
        return settings.clone();
    }
    let saved = keep(TERMINAL_ENV, &terminal_values(settings))
        .and_then(|()| keep(AGENT_ENV, &agent_values(settings)));
    if let Err(e) = saved {
        log::warn!(error:% = e; "variables stay in the settings: {{error}}");
        return settings.clone();
    }
    let mut kept = settings.clone();
    clear(&mut kept);
    kept
}

/// Fills the variables' values in from the vault, as the app starts, and moves the values an
/// earlier version left in the saved settings into it.
///
/// # Errors
///
/// Returns an error when the settings cannot be written to the database.
pub(crate) fn unseal(store: &Store) -> Result<(), Error> {
    if !matches!(vault::status(), vault::Status::Open(_)) {
        return Ok(());
    }
    let terminal = saved(TERMINAL_ENV);
    let agents = saved(AGENT_ENV);
    let settings = store.settings();
    let empty = settings
        .terminal
        .env
        .values()
        .flatten()
        .all(String::is_empty)
        && settings
            .agent_env
            .values()
            .flatten()
            .all(|v| v.value.is_empty());
    if terminal.is_empty() && agents.is_empty() && empty {
        return Ok(());
    }
    store.update_settings_as(
        |settings| {
            for (name, value) in &mut settings.terminal.env {
                if let Some(value) = value
                    && value.is_empty()
                    && let Some(saved) = terminal.get(name)
                {
                    value.clone_from(saved);
                }
            }
            for (&kind, vars) in &mut settings.agent_env {
                for var in vars {
                    if var.value.is_empty()
                        && let Some(saved) = agents.get(&agent_key(kind, &var.name))
                    {
                        var.value.clone_from(saved);
                    }
                }
            }
        },
        sealed,
    )
}

/// Empties the variables' values in memory, as the vault is locked. The vault keeps them, and
/// `unseal` fills them in when it opens.
///
/// # Errors
///
/// Returns an error when the settings cannot be written to the database.
pub(crate) fn forget(store: &Store) -> Result<(), Error> {
    store.update_settings_as(clear, Settings::clone)
}

#[cfg(test)]
mod tests {
    use super::{agent_key, agent_values, clear};
    use crate::core::provider::AgentKind;
    use crate::core::settings::{AgentVar, Settings};

    fn var(name: &str, value: &str) -> AgentVar {
        AgentVar {
            name: name.into(),
            value: value.into(),
            on: true,
        }
    }

    #[test]
    fn an_agent_variable_is_kept_under_its_agent_and_name() {
        assert_eq!(agent_key(AgentKind::Claude, "X"), "claude/X");
        let mut settings = Settings::default();
        settings
            .agent_env
            .insert(AgentKind::Codex, vec![var("A", "1"), var("B", "")]);
        let values = agent_values(&settings);
        assert_eq!(values.len(), 1, "an empty value is not kept");
        assert_eq!(values.get("codex/A").map(String::as_str), Some("1"));
    }

    #[test]
    fn clearing_keeps_the_names_and_drops_the_values() {
        let mut settings = Settings::default();
        settings
            .agent_env
            .insert(AgentKind::Claude, vec![var("A", "secret")]);
        clear(&mut settings);
        assert_eq!(settings.agent_env[&AgentKind::Claude], vec![var("A", "")]);
    }
}
