//! Cached status probes of the Grok CLI through its ACP server, and its account details.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::platform::Locked;
use crate::providers::core::cli_info;
use crate::providers::core::{AgentStatus, ModelOption};

use super::acp::AcpClient;
use super::cli::{grok_bin, home, is_older_than_minimum};
use super::models::parse_model_state;

/// How long a successful probe is reused.
const PROBE_CACHE_TTL: Duration = Duration::from_secs(60);
/// How long a failed probe is reused, so signing in recovers promptly.
const PROBE_FAILED_TTL: Duration = Duration::from_secs(5);
/// How long an account's identity and plan are reused.
const ACCOUNT_TTL: Duration = Duration::from_secs(60);

/// Whether an ACP error from Grok means the user has to sign in.
#[must_use]
pub fn auth_required(code: Option<i64>, message: &str) -> bool {
    let lower = message.to_lowercase();
    code == Some(-32000) && (lower.contains("authentication") || lower.contains("signed in"))
        || lower.contains("authentication required")
        || lower.contains("not authenticated")
        || lower.contains("not signed in")
}

/// ACP `clientInfo` for `initialize`: always identifies honestly as Patchwork.
#[must_use]
pub fn client_info() -> Value {
    json!({
        "name": "patchwork",
        "title": "Patchwork",
        "version": crate::platform::VERSION,
    })
}

/// Outcome of a short `initialize` probe of `grok agent stdio`.
#[derive(Debug, Clone)]
pub enum AcpProbe {
    SignedIn {
        version: Option<String>,
        default_model: Option<String>,
        models: Vec<ModelOption>,
    },
    AuthRequired,
    Unavailable(String),
}

type ProbeCache = Mutex<HashMap<PathBuf, (Instant, AcpProbe)>>;

fn probe_cache() -> &'static ProbeCache {
    static CACHE: std::sync::OnceLock<ProbeCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// The key a profile is cached under: its folder, or the user's own Grok home.
fn profile_key(profile: Option<&Path>) -> PathBuf {
    profile
        .map(Path::to_path_buf)
        .or_else(home)
        .unwrap_or_default()
}

/// Drops every cached probe, so the next status or model read asks the CLI fresh.
pub fn invalidate_probe_cache() {
    let mut cache = probe_cache().locked();
    cache.clear();
    *account_cache().locked() = HashMap::new();
}

fn probe_cached_in(profile: Option<&Path>) -> AcpProbe {
    static RUNNING: Mutex<()> = Mutex::new(());
    let key = profile_key(profile);
    let cached = |cache: &ProbeCache| {
        let cache = cache.locked();
        cache.get(&key).and_then(|(at, probe)| {
            let ttl = match probe {
                AcpProbe::SignedIn { .. } => PROBE_CACHE_TTL,
                AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => PROBE_FAILED_TTL,
            };
            (at.elapsed() < ttl).then(|| probe.clone())
        })
    };
    if let Some(probe) = cached(probe_cache()) {
        return probe;
    }
    let _running = RUNNING.locked();
    if let Some(probe) = cached(probe_cache()) {
        return probe;
    }
    let fresh = run_probe(profile);
    probe_cache()
        .locked()
        .insert(key, (Instant::now(), fresh.clone()));
    fresh
}

/// The cached probe of Grok for `profile` (None for the user's own `~/.grok`).
pub(crate) fn probe_in(profile: Option<&Path>) -> AcpProbe {
    probe_cached_in(profile)
}

fn run_probe(profile: Option<&Path>) -> AcpProbe {
    let Some(bin) = grok_bin() else {
        return AcpProbe::Unavailable("The Grok CLI is not installed".into());
    };
    if profile.is_none() {
        let version = cli_info::version(&bin);
        if is_older_than_minimum(&version) {
            return AcpProbe::Unavailable(format!(
                "Grok CLI {version} is too old. Run `grok update` to get {} or newer.",
                super::cli::MIN_VERSION
            ));
        }
    }
    let mut client = match AcpClient::start(profile) {
        Ok(client) => client,
        Err(e) => return AcpProbe::Unavailable(e),
    };
    let Ok(result) = client.initialize() else {
        return AcpProbe::Unavailable("Grok ACP server did not answer".into());
    };
    let signed_in = result["authMethods"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|method| method["id"].as_str() == Some("cached_token"));
    if !signed_in {
        return AcpProbe::AuthRequired;
    }
    let meta = &result["_meta"];
    let (default_model, models) = parse_model_state(&meta["modelState"]);
    AcpProbe::SignedIn {
        version: meta["agentVersion"].as_str().map(String::from),
        default_model,
        models,
    }
}

/// Checks Grok sign-in state through its ACP server and fills in `status`.
pub fn auth(status: &mut AgentStatus) {
    if grok_bin().is_none() {
        status.signed_in = false;
        status.detail = "The Grok CLI is not installed".into();
        return;
    }
    match probe_cached_in(None) {
        AcpProbe::SignedIn { .. } => {
            status.signed_in = true;
            status.detail = "Signed in with Grok".into();
        }
        AcpProbe::AuthRequired => {
            status.signed_in = false;
            status.detail = "Sign in with `grok login` or Settings → Accounts".into();
        }
        AcpProbe::Unavailable(reason) => {
            status.signed_in = false;
            status.detail = reason;
        }
    }
}

/// Whether Grok's own sign-in (not an API key) is in place, as its ACP server reports.
#[must_use]
pub fn signed_in() -> bool {
    matches!(probe_cached_in(None), AcpProbe::SignedIn { .. })
}

/// Whether the profile in `profile` is signed in to Grok.
#[must_use]
pub fn profile_signed_in(profile: &Path) -> bool {
    matches!(probe_cached_in(Some(profile)), AcpProbe::SignedIn { .. })
}

/// The models Grok offers, with their context windows and reasoning efforts.
#[must_use]
pub fn models() -> Vec<ModelOption> {
    models_in(None)
}

/// The models Grok's session offers for `profile`.
#[must_use]
pub fn models_in(profile: Option<&Path>) -> Vec<ModelOption> {
    match probe_cached_in(profile) {
        AcpProbe::SignedIn { models, .. } => models,
        AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => Vec::new(),
    }
}

/// The model Grok's own config picks for a new session.
#[must_use]
pub fn configured_model() -> Option<String> {
    match probe_cached_in(None) {
        AcpProbe::SignedIn { default_model, .. } => default_model,
        AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => None,
    }
}

/// What Grok's ACP server reports about the signed-in account.
#[derive(Debug, Clone, Default)]
pub struct GrokAccount {
    pub email: Option<String>,
    pub name: Option<String>,
    pub plan: Option<String>,
    /// The provider's own id for the account, stable across a rename.
    pub principal_id: Option<String>,
    /// Whether the account is a team or organization principal rather than a personal one.
    pub team: bool,
}

type AccountCache = Mutex<HashMap<PathBuf, (Instant, Option<GrokAccount>)>>;

fn account_cache() -> &'static AccountCache {
    static CACHE: std::sync::OnceLock<AccountCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// The account details Grok reports through its official `x.ai/auth/info` and `x.ai/billing`
/// extension methods, cached for a minute.
#[must_use]
pub fn account_details(profile: Option<&Path>) -> Option<GrokAccount> {
    let key = profile_key(profile);
    {
        let cache = account_cache().locked();
        if let Some((at, details)) = cache.get(&key)
            && at.elapsed() < ACCOUNT_TTL
        {
            return details.clone();
        }
    }
    let details = read_account_details(profile);
    account_cache()
        .locked()
        .insert(key, (Instant::now(), details.clone()));
    details
}

fn read_account_details(profile: Option<&Path>) -> Option<GrokAccount> {
    let mut client = AcpClient::start(profile).ok()?;
    client.initialize().ok()?;
    let info = client.ext("auth/info", &json!({})).ok()?;
    let mut account = GrokAccount {
        email: text(&info["email"]),
        name: match (text(&info["firstName"]), text(&info["lastName"])) {
            (Some(first), Some(last)) => Some(format!("{first} {last}")),
            (Some(first), None) => Some(first),
            (None, Some(last)) => Some(last),
            (None, None) => None,
        },
        principal_id: text(&info["principalId"]),
        team: info["principalType"]
            .as_str()
            .is_some_and(|kind| !kind.eq_ignore_ascii_case("user") && !kind.is_empty()),
        plan: None,
    };
    if let Ok(billing) = client.ext("billing", &json!({})) {
        account.plan = text(&billing["subscription_tier"]);
    }
    if account.plan.is_none()
        && let Ok(subscription) = client.ext("auth/check_subscription", &json!({}))
    {
        account.plan = text(&subscription["meta"]["subscription_tier"]);
    }
    Some(account)
}

/// Grok's billing configuration through its official `x.ai/billing` extension method.
///
/// # Errors
///
/// Returns an error when the CLI is unavailable, not signed in, or the billing service fails.
pub fn billing(profile: Option<&Path>) -> Result<Value, String> {
    let mut client = AcpClient::start(profile)?;
    client.initialize()?;
    client.ext("billing", &json!({}))
}

/// The account `profile` is signed in to, as an identity label for display or binding.
#[must_use]
pub fn account_identity(profile: Option<&Path>) -> Option<String> {
    account_details(profile)
        .and_then(|account| account.email.or(account.name).or(account.principal_id))
}

/// The plan Grok reports for `profile`.
#[must_use]
pub fn account_plan(profile: Option<&Path>) -> Option<String> {
    account_details(profile).and_then(|account| account.plan)
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(String::from)
}
