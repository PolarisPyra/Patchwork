//! Agent Client Protocol (ACP) CLI registry and session config helpers.
//!
//! Defines the table of ACP agents (Qwen Code, Kimi Code, Auggie), their binary lookup, version
//! checks, command remapping, and model/mode config option normalization.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::providers::core::{
    AgentKind, AgentStatus, Logo, ModelOption, find_binary, is_older, located_or,
};
use crate::platform::Locked;
use crate::platform::files::dirs::dirs as platform_dirs;
use crate::platform::files::paths::{home_dir, write_private};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How Patchwork runs, installs and updates one ACP agent CLI.
#[derive(Debug)]
pub struct AcpSpec {
    pub kind: AgentKind,
    /// The name settings, chats and logs store, as `AgentKind` serializes it.
    pub id: &'static str,
    /// The name errors give the agent.
    pub label: &'static str,
    pub logo: Logo,
    /// The program's name on PATH.
    pub binary: &'static str,
    /// The arguments that start its ACP server on stdio.
    pub args: &'static [&'static str],
    pub env: &'static [(&'static str, &'static str)],
    /// The variables it reads its account's key from, which its turns keep.
    pub key_vars: &'static [&'static str],
    /// Folders under the home folder its installer puts it in, beside the usual ones.
    pub install_dirs: &'static [&'static str],
    /// The official install script for macOS and Linux, run with bash; None installs from npm.
    pub install_script: Option<&'static str>,
    /// The official PowerShell install script; None installs from npm.
    pub install_script_windows: Option<&'static str>,
    pub npm_package: &'static str,
    /// What the user runs in a terminal to sign in.
    pub login: &'static str,
    /// Its own update command, and the first version that has it. None updates through npm by hand.
    pub update: Option<(&'static [&'static str], &'static str)>,
    /// The first version whose ACP server works.
    pub min_version: &'static str,
    /// Its session modes for Supervised, Accept edits, Auto and Full access. None sets no mode.
    pub modes: Option<[&'static str; 4]>,
    /// Its own name for `/compact`.
    pub compact: Option<&'static str>,
    /// Commands it lists that would end or replace the session Patchwork keeps.
    pub hidden_commands: &'static [&'static str],
}

/// Qwen Code, Kimi Code and Auggie.
pub const SPECS: [AcpSpec; 3] = [
    AcpSpec {
        kind: AgentKind::Qwen,
        id: "qwen",
        label: "Qwen Code",
        logo: Logo::File {
            file: "qwen-color.svg",
            mono: false,
        },
        binary: "qwen",
        args: &["--acp"],
        env: &[],
        key_vars: &["DASHSCOPE_API_KEY", "OPENAI_API_KEY"],
        install_dirs: &[".local/bin"],
        install_script: Some(
            "https://qwen-code-assets.oss-cn-hangzhou.aliyuncs.com/installation/install-qwen-standalone.sh",
        ),
        install_script_windows: Some(
            "https://qwen-code-assets.oss-cn-hangzhou.aliyuncs.com/installation/install-qwen-standalone.ps1",
        ),
        npm_package: "@qwen-code/qwen-code",
        login: "qwen, then /auth",
        update: Some((&["update"], "0.20.0")),
        min_version: "0.16.0",
        modes: Some(["default", "auto-edit", "auto", "yolo"]),
        compact: Some("/compress"),
        hidden_commands: &["compress", "clear", "reset", "new"],
    },
    AcpSpec {
        kind: AgentKind::Kimi,
        id: "kimi",
        label: "Kimi Code",
        logo: Logo::File {
            file: "kimi.svg",
            mono: true,
        },
        binary: "kimi",
        args: &["acp"],
        env: &[("KIMI_CODE_NO_AUTO_UPDATE", "1")],
        key_vars: &[],
        install_dirs: &[".kimi-code/bin"],
        install_script: Some("https://code.kimi.com/kimi-code/install.sh"),
        install_script_windows: None,
        npm_package: "@moonshot-ai/kimi-code",
        login: "kimi login",
        update: Some((&["update", "--yes"], "2.0.0")),
        min_version: "2.5.0",
        modes: Some(["default", "default", "yolo", "auto"]),
        compact: None,
        hidden_commands: &[],
    },
    AcpSpec {
        kind: AgentKind::Auggie,
        id: "auggie",
        label: "Auggie",
        logo: Logo::Icon("robot"),
        binary: "auggie",
        args: &["--acp"],
        env: &[],
        key_vars: &[],
        install_dirs: &[],
        install_script: None,
        install_script_windows: None,
        npm_package: "@augmentcode/auggie",
        login: "auggie auth login --headless",
        update: None,
        min_version: "1.2.0",
        modes: None,
        compact: None,
        hidden_commands: &[],
    },
];

/// Marks a config option synthesized from an older session result's `models` or `modes`.
pub const LEGACY: &str = "patchworkLegacy";

/// Disk cache of the models each ACP agent last offered, so pickers show them after restart.
const MODELS_CACHE_FILE: &str = "acp-models.json";

#[derive(Serialize, Deserialize)]
struct StoredModel {
    id: String,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    efforts: Option<Vec<String>>,
}

/// The models each agent's last session offered, which it lists only inside a session.
static OFFERED: OnceLock<Mutex<BTreeMap<String, Vec<ModelOption>>>> = OnceLock::new();

fn cache_key(kind: AgentKind) -> Option<&'static str> {
    match kind {
        AgentKind::Qwen => Some("qwen"),
        AgentKind::Kimi => Some("kimi"),
        AgentKind::Auggie => Some("auggie"),
        AgentKind::Antigravity => Some("antigravity"),
        _ => None,
    }
}

fn cache_path() -> PathBuf {
    platform_dirs().cache.join(MODELS_CACHE_FILE)
}

fn offered() -> std::sync::MutexGuard<'static, BTreeMap<String, Vec<ModelOption>>> {
    OFFERED
        .get_or_init(|| {
            let saved: BTreeMap<String, Vec<StoredModel>> = std::fs::read_to_string(cache_path())
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default();
            let restored = saved
                .into_iter()
                .map(|(k, list)| {
                    let models = list
                        .into_iter()
                        .map(|m| ModelOption {
                            id: Some(m.id),
                            label: m.label,
                            default_model: None,
                            is_legacy: false,
                            efforts: m.efforts,
                            context_window: None,
                            needs_cli: None,
                        })
                        .collect();
                    (k, models)
                })
                .collect();
            Mutex::new(restored)
        })
        .locked()
}

fn save_offered(map: &BTreeMap<String, Vec<ModelOption>>) {
    let stored: BTreeMap<&String, Vec<StoredModel>> = map
        .iter()
        .map(|(k, list)| {
            let items = list
                .iter()
                .filter_map(|m| {
                    m.id.as_ref().map(|id| StoredModel {
                        id: id.clone(),
                        label: m.label.clone(),
                        efforts: m.efforts.clone(),
                    })
                })
                .collect();
            (k, items)
        })
        .collect();
    if let Ok(json) = serde_json::to_string_pretty(&stored)
        && let Err(e) = write_private(&cache_path(), &json)
    {
        log::warn!(error:% = e; "could not save ACP models cache: {{error}}");
    }
}

/// `kind`'s spec, when it is one of the listed ACP agents.
#[must_use]
pub fn spec(kind: AgentKind) -> Option<&'static AcpSpec> {
    SPECS.iter().find(|s| s.kind == kind)
}

/// The name errors give an ACP agent.
#[must_use]
pub fn label(kind: AgentKind) -> &'static str {
    spec(kind).map_or("Antigravity", |s| s.label)
}

/// Where `spec`'s CLI is: the path the user chose, else PATH, the usual folders, or its own.
#[must_use]
pub fn binary(spec: &AcpSpec) -> Option<PathBuf> {
    located_or(spec.kind, || {
        find_binary(spec.binary).or_else(|| {
            let home = home_dir()?;
            let name = if cfg!(windows) {
                format!("{}.exe", spec.binary)
            } else {
                spec.binary.to_string()
            };
            spec.install_dirs
                .iter()
                .map(|dir| home.join(dir).join(&name))
                .find(|p| p.is_file())
        })
    })
}

/// Fills in whether `status`'s CLI can run.
///
/// These agents say whether they are signed in only when a session starts, so an installed one
/// reads as ready once it meets the minimum version.
pub fn auth(spec: &AcpSpec, status: &mut AgentStatus) {
    let too_old = status
        .version
        .as_deref()
        .is_some_and(|v| is_older(v, spec.min_version));
    if too_old {
        status.detail = format!("Needs version {} or newer", spec.min_version);
        return;
    }
    status.signed_in = true;
    status.detail = "Ready".into();
}

/// `text` with `/compact` renamed to the agent's own command for it.
#[must_use]
pub fn own_command(kind: AgentKind, text: String) -> String {
    let Some(compact) = spec(kind).and_then(|s| s.compact) else {
        return text;
    };
    match text.trim_start().strip_prefix("/compact") {
        Some(rest) if rest.is_empty() || rest.starts_with(char::is_whitespace) => {
            format!("{compact}{rest}")
        }
        _ => text,
    }
}

/// Whether the agent's command `name` is kept out of the slash menu.
#[must_use]
pub fn hides_command(kind: AgentKind, name: &str) -> bool {
    spec(kind).is_some_and(|s| s.hidden_commands.contains(&name))
}

/// A session result's settings as `configOptions`, with older `models` and `modes` lists included.
#[must_use]
pub fn config_options(result: &Value) -> Value {
    let mut options = result["configOptions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let has = |options: &[Value], category: &str| {
        options
            .iter()
            .any(|o| o["id"] == category || o["category"] == category)
    };
    let legacy = |category: &str, current: &Value, list: &Value, id_key: &str| {
        let choices: Vec<Value> = list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let value = entry[id_key].as_str()?;
                Some(json!({"value": value, "name": entry["name"].as_str().unwrap_or(value)}))
            })
            .collect();
        (!choices.is_empty()).then(|| {
            json!({
                "id": category,
                "category": category,
                "currentValue": current,
                "options": choices,
                LEGACY: true,
            })
        })
    };
    if !has(&options, "model")
        && let Some(option) = legacy(
            "model",
            &result["models"]["currentModelId"],
            &result["models"]["availableModels"],
            "modelId",
        )
    {
        options.push(option);
    }
    if !has(&options, "mode")
        && let Some(option) = legacy(
            "mode",
            &result["modes"]["currentModeId"],
            &result["modes"]["availableModes"],
            "id",
        )
    {
        options.push(option);
    }
    Value::Array(options)
}

#[must_use]
pub fn flatten_config_options(options: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    for entry in options.as_array().into_iter().flatten() {
        if let Some(group) = entry.get("options").and_then(Value::as_array) {
            out.extend(group.iter());
        } else {
            out.push(entry);
        }
    }
    out
}

#[must_use]
pub fn config_efforts(config: &Value) -> Option<Vec<String>> {
    let option = config.as_array()?.iter().find(|o| {
        o["category"].as_str() == Some("thought_level")
            || matches!(
                o["id"].as_str(),
                Some("thought_level" | "reasoning_effort" | "effort")
            )
    })?;
    let mut levels = Vec::new();
    for choice in flatten_config_options(&option["options"]) {
        if let Some(value) = choice["value"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && !levels.iter().any(|seen| seen == value)
        {
            levels.push(value.to_string());
        }
    }
    Some(levels)
}

pub fn remember_models(kind: AgentKind, config: &Value) {
    let Some(model) = config
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["id"] == "model" || o["category"] == "model")
    else {
        return;
    };
    let efforts = config_efforts(config);
    let models: Vec<ModelOption> = flatten_config_options(&model["options"])
        .into_iter()
        .filter_map(|choice| {
            let id = choice["value"].as_str()?.trim();
            (!id.is_empty()).then(|| ModelOption {
                id: Some(id.to_string()),
                label: choice["name"].as_str().unwrap_or(id).trim().to_string(),
                default_model: None,
                is_legacy: false,
                efforts: efforts.clone(),
                context_window: None,
                needs_cli: None,
            })
        })
        .collect();
    if models.is_empty() {
        return;
    }
    let Some(key) = cache_key(kind) else {
        return;
    };
    let mut map = offered();
    if map.get(key).is_some_and(|prev| *prev == models) {
        return;
    }
    map.insert(key.to_string(), models);
    save_offered(&map);
}

pub fn invalidate_models(kind: Option<AgentKind>) {
    let mut map = offered();
    match kind {
        Some(target) => {
            if let Some(key) = cache_key(target)
                && map.remove(key).is_some()
            {
                save_offered(&map);
            }
        }
        None => {
            if !map.is_empty() {
                map.clear();
                save_offered(&map);
            }
        }
    }
}

#[must_use]
pub fn models(kind: AgentKind) -> Vec<ModelOption> {
    let Some(key) = cache_key(kind) else {
        return Vec::new();
    };
    offered().get(key).cloned().unwrap_or_default()
}

/// The environment each listed agent's turn runs with, by kind.
#[must_use]
pub fn env(kind: AgentKind) -> Vec<(&'static str, String)> {
    spec(kind)
        .map(|s| s.env.iter().map(|(k, v)| (*k, (*v).to_string())).collect())
        .unwrap_or_default()
}
