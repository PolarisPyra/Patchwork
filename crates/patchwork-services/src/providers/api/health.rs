//! Whether a provider's endpoint answers, and which local model servers are running.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::platform::Error;
use serde::Serialize;
use serde_json::Value;

use super::models::{ModelsQuery, fetch_models};
use super::secrets::with_headers;
use super::servers;
use super::store::provider;

/// The live health of a saved provider's endpoint, probed on demand so Settings → Providers can
/// show whether a local server is answering and which models it serves right now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHealth {
    /// The endpoint answered its model list.
    pub reachable: bool,
    /// Round-trip of the probe in milliseconds, when it answered.
    pub latency_ms: Option<u32>,
    /// The model ids the endpoint serves right now.
    pub served_models: Vec<String>,
    /// Why the probe failed, when it did.
    pub error: Option<String>,
    /// Whether each of its saved models reads images, for a local server whose engine says.
    pub images: HashMap<String, bool>,
}

/// Checks a saved provider's endpoint and reports its health and latency.
///
/// Probes a saved provider's endpoint (`GET /models`) with its stored key and headers, timing the
/// round-trip. A failure is reported in `error`, not as an `Err`, so one unreachable server does
/// not read as a broken request.
///
/// # Errors
///
/// Returns an error when the provider is no longer saved; an unreachable server is reported in the
/// returned health instead.
pub fn probe(id: &str) -> Result<ProviderHealth, Error> {
    let provider = provider(id).ok_or("That provider is no longer saved")?;
    let provider = with_headers(provider);
    let query = ModelsQuery {
        base_url: provider.base_url.clone(),
        headers: provider.headers.clone(),
        key: None,
        key_env: provider.key_env.clone(),
        provider_id: Some(provider.id.clone()),
    };
    let started = Instant::now();
    match fetch_models(query) {
        Ok(models) => {
            let latency_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
            let served_models: Vec<String> = models.into_iter().map(|m| m.id).collect();
            let saved: Vec<String> = provider
                .models
                .iter()
                .map(|m| m.id.clone())
                .filter(|m| served_models.contains(m))
                .collect();
            let images = if provider.local {
                servers::images(&provider, &saved)
            } else {
                HashMap::new()
            };
            Ok(ProviderHealth {
                reachable: true,
                latency_ms: Some(latency_ms),
                served_models,
                error: None,
                images,
            })
        }
        Err(error) => Ok(ProviderHealth {
            reachable: false,
            latency_ms: None,
            served_models: Vec::new(),
            error: Some(error.to_string()),
            images: HashMap::new(),
        }),
    }
}

/// A local model server found on this machine, offered to prefill the add-server form.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredServer {
    /// The engine the port is known for, e.g. `Ollama`.
    pub name: String,
    pub base_url: String,
    /// The model ids it serves right now.
    pub models: Vec<String>,
}

/// Ports well-known OpenAI-compatible local servers listen on, with the engine each belongs to.
const DISCOVERY_CANDIDATES: &[(&str, &str)] = &[
    ("Ollama", "http://localhost:11434/v1"),
    ("LM Studio", "http://localhost:1234/v1"),
    ("Strata", "http://localhost:47831/v1"),
    ("Strata", "http://localhost:8791/v1"),
    ("llama.cpp", "http://localhost:8080/v1"),
    ("llama.cpp", "http://localhost:8081/v1"),
    ("vLLM", "http://localhost:8000/v1"),
    ("Local server", "http://localhost:5000/v1"),
];

/// Identifies the engine behind a local `/v1/models` answer when a port is shared (such as port
/// 8080, used by both Strata's terminal server and llama.cpp).
fn identify_server(agent: &ureq::Agent, default_name: &str, base: &str, list: &[Value]) -> String {
    if list.iter().any(|m| m["owned_by"] == "strata") {
        return "Strata".to_string();
    }
    if default_name != "Strata" {
        let origin = base.strip_suffix("/v1").unwrap_or(base);
        if let Ok(mut response) = agent.get(format!("{origin}/health")).call()
            && response.status().is_success()
            && let Ok(text) = response.body_mut().read_to_string()
            && let Ok(body) = serde_json::from_str::<Value>(&text)
            && body["service"] == "strata"
        {
            return "Strata".to_string();
        }
    }
    default_name.to_string()
}

/// Whether a `/models` entry can answer chat turns (leaves out image-generation-only entries).
fn is_chat_model(model: &Value) -> bool {
    match model
        .pointer("/architecture/output_modalities")
        .and_then(Value::as_array)
    {
        Some(modalities) if !modalities.is_empty() => modalities.iter().any(|m| m == "text"),
        _ => true,
    }
}

/// Looks for local model servers on well-known ports, sending no key, and returns the ones that
/// answer their model list. Runs each time Settings → Providers opens.
#[must_use]
pub fn discover() -> Vec<DiscoveredServer> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        // Only local ports are asked, which answer at once when anything is listening.
        .timeout_global(Some(Duration::from_millis(1500)))
        .http_status_as_error(false)
        .build()
        .into();
    let probed: Vec<Option<DiscoveredServer>> = std::thread::scope(|scope| {
        let handles: Vec<_> = DISCOVERY_CANDIDATES
            .iter()
            .map(|&(default_name, base)| {
                let agent = &agent;
                scope.spawn(move || {
                    let mut response = agent.get(format!("{base}/models")).call().ok()?;
                    if !response.status().is_success() {
                        return None;
                    }
                    let text = response.body_mut().read_to_string().unwrap_or_default();
                    let body = serde_json::from_str::<Value>(&text).ok()?;
                    let list = body["data"]
                        .as_array()
                        .or_else(|| body["models"].as_array())?;
                    let name = identify_server(agent, default_name, base, list);
                    let ids: Vec<&str> = list
                        .iter()
                        .filter(|m| is_chat_model(m))
                        .filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str()))
                        .collect();
                    let models = list
                        .iter()
                        .filter(|m| is_chat_model(m))
                        // Strata lists aliases alongside the canonical model with `alias_of`; skip
                        // duplicates when prefilling a newly discovered server.
                        .filter(|m| {
                            m["alias_of"]
                                .as_str()
                                .is_none_or(|canonical| !ids.contains(&canonical))
                        })
                        .filter_map(|m| {
                            m["id"]
                                .as_str()
                                .or_else(|| m["name"].as_str())
                                .map(String::from)
                        })
                        .collect();
                    Some(DiscoveredServer {
                        name,
                        base_url: base.to_string(),
                        models,
                    })
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().ok().flatten())
            .collect()
    });
    let mut found: Vec<DiscoveredServer> = Vec::new();
    for server in probed.into_iter().flatten() {
        if !found.iter().any(|d| d.base_url == server.base_url) {
            found.push(server);
        }
    }
    found
}
