//! The models Grok reports, with the reasoning efforts and context window each one advertises.

use serde_json::Value;

use crate::providers::core::ModelOption;

/// Whether `id` is a third-party model hosted through Grok Build rather than a first-party xAI
/// model (`default`, `grok-*`, `composer-*`).
#[must_use]
pub fn is_third_party_model(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "gemini" | "claude" | "o1" | "o3" | "o4")
        || [
            "gemini-",
            "gemini.",
            "claude-",
            "claude.",
            "gpt-",
            "gpt.",
            "o1-",
            "o3-",
            "o4-",
            "kimi-",
            "glm-",
            "deepseek-",
            "muse-",
            "aws-bedrock-",
            "anthropic/",
            "google/",
            "openai/",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

/// Parses the model state Grok sends in `initialize`'s `_meta.modelState` and in `session/new`'s
/// `models`, with each model's context window and reasoning efforts as it reports them.
#[must_use]
pub fn parse_model_state(state: &Value) -> (Option<String>, Vec<ModelOption>) {
    let current = state["currentModelId"]
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(String::from);
    let mut models = Vec::new();
    for model in state["availableModels"].as_array().into_iter().flatten() {
        let Some(id) = model["modelId"]
            .as_str()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        if models
            .iter()
            .any(|existing: &ModelOption| existing.id.as_deref() == Some(id))
        {
            continue;
        }
        let label = model["name"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(id)
            .to_string();
        let meta = &model["_meta"];
        models.push(ModelOption {
            id: Some(id.to_string()),
            label,
            default_model: None,
            is_legacy: false,
            efforts: efforts(meta),
            context_window: context_window(meta),
            needs_cli: None,
        });
    }
    (current, models)
}

/// The reasoning efforts a model lists, or None when it reports no effort menu.
fn efforts(meta: &Value) -> Option<Vec<String>> {
    if meta["supportsReasoningEffort"] == false {
        return Some(Vec::new());
    }
    let list: Vec<String> = meta["reasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|effort| {
            effort["value"]
                .as_str()
                .or_else(|| effort["id"].as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(String::from)
        })
        .collect();
    (!list.is_empty()).then_some(list)
}

/// The context window the model reports as its current size, or the largest it offers.
fn context_window(meta: &Value) -> Option<u64> {
    meta["totalContextTokens"]
        .as_u64()
        .filter(|&size| size > 0)
        .or_else(|| {
            meta["contextWindows"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .filter(|&size| size > 0)
                .max()
        })
}
