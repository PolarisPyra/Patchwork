//! The models the saved providers offer, and the connection a turn makes to one.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::providers::core::ModelOption;
use crate::harness::error_text;
use crate::platform::{Error, Locked};
use serde::Deserialize;
use serde_json::{Value, json};

use patchwork_domain::provider::api::{ApiModel, ApiProvider, Header, blank};
use super::secrets::{key, with_headers};
use super::store::{check_url, provider, providers_arc};

/// Models of every enabled provider, as `provider/model` ids.
#[must_use]
pub fn models() -> Vec<ModelOption> {
    providers_arc()
        .iter()
        .filter(|p| p.enabled)
        .flat_map(|p| {
            p.models.iter().map(move |m| ModelOption {
                id: Some(format!("{}/{}", p.id, m.id)),
                label: m.name.clone().unwrap_or_else(|| m.id.clone()),
                default_model: None,
                is_legacy: false,
                efforts: m.efforts.clone(),
                context_window: m.context_window,
                needs_cli: None,
            })
        })
        .collect()
}

/// The first model of the first enabled provider, which a task with no model uses.
#[must_use]
pub fn default_model() -> Option<String> {
    providers_arc()
        .iter()
        .filter(|p| p.enabled)
        .find_map(|p| p.models.first().map(|m| format!("{}/{}", p.id, m.id)))
}

/// Splits `provider/model` into the provider and the model's own id.
#[must_use]
pub fn resolve(model: &str) -> Option<(ApiProvider, String)> {
    let (id, model) = model.split_once('/')?;
    Some((provider(id)?, model.to_string()))
}

/// Whether `model` (a `provider/model` id) is a DeepSeek model served by DeepSeek's own API.
///
/// The provider must point at DeepSeek's API host, `api.deepseek.com`, and the model must be one
/// of DeepSeek's, whose ids start with `deepseek`.
#[must_use]
pub fn is_deepseek(model: &str) -> bool {
    let Some((provider, id)) = resolve(model) else {
        return false;
    };
    url_host(&provider.base_url).as_deref() == Some("api.deepseek.com")
        && id.to_ascii_lowercase().starts_with("deepseek")
}

/// The host of `url` in lowercase, without a scheme, user info, port, or path.
fn url_host(url: &str) -> Option<String> {
    let rest = url.trim();
    let rest = rest.split_once("://").map_or(rest, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// What the models request needs: either a saved provider, or the settings being edited.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsQuery {
    pub base_url: String,
    #[serde(default)]
    pub headers: Vec<Header>,
    /// A key typed but not saved yet.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub key_env: Option<String>,
    /// The saved provider whose key to use when none was typed.
    #[serde(default)]
    pub provider_id: Option<String>,
}

/// Asks the endpoint for its models (`GET /models`), which also checks the URL and key.
///
/// # Errors
///
/// Returns an error when the base URL does not start with `http://` or `https://`, when the server
/// cannot be reached, when it answers with an error status, or when its reply holds no model list.
pub fn fetch_models(query: ModelsQuery) -> Result<Vec<ApiModel>, Error> {
    let key = query
        .key
        .filter(|k| !k.trim().is_empty())
        .map(|k| k.trim().to_string())
        .or_else(|| {
            let var = query.key_env.filter(|v| !v.trim().is_empty());
            let saved = query.provider_id.as_deref().and_then(provider);
            match (var, saved) {
                (Some(var), _) => key(&ApiProvider {
                    key_env: Some(var),
                    ..blank()
                }),
                (None, Some(saved)) => key(&ApiProvider {
                    key_env: None,
                    ..saved
                }),
                (None, None) => None,
            }
        });
    let base = query.base_url.trim().trim_end_matches('/');
    check_url(base)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        // A cloud model list can be slow to build, but the dialog is waiting on it.
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.get(format!("{base}/models"));
    if let Some(key) = &key {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }
    for h in &query.headers {
        request = request.header(h.name.trim(), h.value.trim());
    }
    let mut response = request
        .call()
        .map_err(|e| crate::platform::unreachable(base, &e))?;
    let status = response.status();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(error_text(status.as_u16(), &body, &text).into());
    }
    let list = body["data"]
        .as_array()
        .or_else(|| body["models"].as_array());
    let Some(list) = list else {
        return Err(format!(
            "{base}/models returned no model list: {} Local servers such as LM Studio serve models under /v1; check the base URL.",
            error_text(0, &body, &text)
        )
        .into());
    };
    let mut models: Vec<ApiModel> = list
        .iter()
        .filter(|m| {
            match m
                .pointer("/architecture/output_modalities")
                .and_then(Value::as_array)
            {
                Some(modalities) if !modalities.is_empty() => {
                    modalities.iter().any(|v| v == "text")
                }
                _ => true,
            }
        })
        .filter_map(|m| {
            let id = m["id"].as_str().or_else(|| m["name"].as_str())?.to_string();
            let name = m["name"]
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty() && *n != id)
                .map(String::from);
            Some(ApiModel {
                efforts: parse_api_efforts(m),
                context_window: parse_api_context_window(m),
                id,
                name,
            })
        })
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(models)
}

fn parse_api_efforts(model: &Value) -> Option<Vec<String>> {
    let raw = [
        model.get("variants"),
        model.get("reasoning_efforts"),
        model.get("supported_reasoning_levels"),
        model.get("supported_effort_levels"),
        model.get("reasoning_effort_options"),
        model.pointer("/thinking/effort_options"),
    ]
    .into_iter()
    .flatten()
    .next()?;
    let mut out = Vec::new();
    match raw {
        Value::Array(items) => {
            for item in items {
                let level = item
                    .as_str()
                    .or_else(|| item["effort"].as_str())
                    .or_else(|| item["id"].as_str())
                    .or_else(|| item["value"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(level) = level
                    && crate::providers::core::AgentKind::Api.allows_effort(level)
                    && !out.iter().any(|seen| seen == level)
                {
                    out.push(level.to_string());
                }
            }
            Some(out)
        }
        Value::Object(map) => {
            for key in map.keys() {
                let level = key.trim();
                if !level.is_empty()
                    && crate::providers::core::AgentKind::Api.allows_effort(level)
                    && !out.iter().any(|seen| seen == level)
                {
                    out.push(level.to_string());
                }
            }
            Some(out)
        }
        _ => None,
    }
}

fn parse_api_context_window(model: &Value) -> Option<u64> {
    [
        model.get("context_length"),
        model.get("context_window"),
        model.get("max_model_len"),
        model.get("n_ctx"),
        model.get("max_context_length"),
        model.pointer("/limit/context"),
        model.pointer("/meta/n_ctx"),
        model.pointer("/meta/context"),
        model.pointer("/top_provider/context_length"),
    ]
    .into_iter()
    .flatten()
    .find_map(Value::as_u64)
    .filter(|&n| n > 0)
}

/// How long a probed endpoint context window is reused across turns before re-probing, balancing
/// avoided per-turn HTTP probes against a local server reloading with a new `n_ctx`.
const PROBED_WINDOW_TTL: Duration = Duration::from_secs(60);
const PROBED_WINDOW_CAP: usize = 32;

static PROBED_WINDOWS: Mutex<Vec<(String, String, u64, Instant)>> = Mutex::new(Vec::new());

/// Remembers a context window reported by an endpoint probe for `(base_url, model)`.
pub fn remember_context_window(base_url: &str, model: &str, tokens: u64) {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() || model.is_empty() || tokens == 0 {
        return;
    }
    let now = Instant::now();
    let mut cache = PROBED_WINDOWS.locked();
    cache.retain(|(b, m, _, at)| !(b == base && m == model) && at.elapsed() < PROBED_WINDOW_TTL);
    if cache.len() >= PROBED_WINDOW_CAP {
        cache.remove(0);
    }
    cache.push((base.to_owned(), model.to_owned(), tokens, now));
}

fn cached_probed_window(base_url: &str, model: &str) -> Option<u64> {
    let base = base_url.trim().trim_end_matches('/');
    PROBED_WINDOWS
        .locked()
        .iter()
        .find(|(b, m, _, at)| b == base && m == model && at.elapsed() < PROBED_WINDOW_TTL)
        .map(|(_, _, tokens, _)| *tokens)
}

/// The request line the API bridge reads first: everything a turn needs, key included, so
/// the key never appears in the bridge's arguments or environment.
///
/// # Errors
///
/// Returns an error when no enabled provider has the model, the base URL is invalid, or the
/// configured key environment variable is unset.
pub fn connection(model: Option<&str>) -> Result<Value, Error> {
    let model = model
        .map(String::from)
        .or_else(default_model)
        .ok_or("Add a provider with a model in Settings → Providers first")?;
    let (provider, model_id) =
        resolve(&model).ok_or_else(|| format!("No API provider has the model {model}"))?;
    if !provider.enabled {
        return Err(format!("{} is turned off in Settings → Providers", provider.name).into());
    }
    check_url(&provider.base_url)?;
    let provider = with_headers(provider);
    let key = key(&provider);
    if key.is_none() && provider.key_env.is_some() {
        let var = provider.key_env.as_deref().unwrap_or_default();
        return Err(format!("{var} is not set, so {} has no key", provider.name).into());
    }
    let model_context_window = (!provider.local)
        .then(|| {
            provider
                .models
                .iter()
                .find(|m| m.id == model_id)
                .and_then(|m| m.context_window)
                .filter(|&n| n > 0)
        })
        .flatten()
        .or_else(|| cached_probed_window(&provider.base_url, &model_id));
    let headers: serde_json::Map<String, Value> = provider
        .headers
        .iter()
        .map(|h| (h.name.trim().to_string(), json!(h.value.trim())))
        .collect();
    Ok(json!({
        "baseUrl": provider.base_url,
        "apiKey": key,
        "headers": headers,
        "model": model_id,
        "provider": provider.name,
        "local": provider.local,
        "preset": provider.preset,
        "modelContextWindow": model_context_window,
        "systemPrompt": provider.system_prompt,
    }))
}
