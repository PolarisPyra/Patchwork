//! Cached status probes of the Grok CLI through its ACP server, and its account details.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::platform::Locked;
use crate::providers::core::cli_info;
use crate::providers::core::{AgentStatus, ModelOption};

use super::acp::AcpClient;
use super::cli::{grok_bin, home, is_older_than_minimum};
use super::models::{is_third_party_model, parse_model_state};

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

/// Whether a signed-in Grok account can use Grok-hosted third-party models (Gemini, Claude, GPT,
/// etc.), based on what Grok's subscription and billing extension methods report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThirdPartyAccess {
    /// Plan/account supports third-party models (team/org, API key, backend-billed, prepaid
    /// credits, on-demand billing, or a custom endpoint).
    Allowed,
    /// Could not verify from Grok's ACP server; fail open and let Grok decide.
    Unknown,
    /// Not evaluated during `initialize` because the catalog advertised no third-party models.
    NotChecked,
    /// Subscription tier (such as Free, Basic, or Plus) does not include third-party models.
    IneligiblePlan(String),
    /// Personal tier unlocks third-party models, but has no prepaid credits or on-demand billing
    /// enabled to cover them.
    NeedsPrepaidCredits(Option<String>),
}

/// Custom BYOK/endpoint overrides read from Grok's environment and `config.toml`, so user-hosted
/// or API-key-backed models are never gated by Grok's subscription plan.
#[derive(Debug, Clone, Default)]
pub struct CustomModelAccess {
    all_models: bool,
    model_ids: HashSet<String>,
}

impl CustomModelAccess {
    fn allows(&self, id: &str) -> bool {
        self.all_models || self.model_ids.contains(&id.trim().to_ascii_lowercase())
    }
}

/// Outcome of a short `initialize` probe of `grok agent stdio`.
#[derive(Debug, Clone)]
pub enum AcpProbe {
    SignedIn {
        version: Option<String>,
        default_model: Option<String>,
        models: Vec<ModelOption>,
        third_party: ThirdPartyAccess,
        custom: CustomModelAccess,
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
    let custom = read_custom_model_access(profile);
    let has_third_party = models
        .iter()
        .any(|model| model.id.as_deref().is_some_and(is_third_party_model));
    let third_party = if custom.all_models {
        ThirdPartyAccess::Allowed
    } else if has_third_party {
        probe_third_party_access(profile, &mut client)
    } else {
        ThirdPartyAccess::NotChecked
    };
    AcpProbe::SignedIn {
        version: meta["agentVersion"].as_str().map(String::from),
        default_model,
        models,
        third_party,
        custom,
    }
}

/// Queries Grok's subscription and billing extension methods on an open ACP client (falling back
/// to `grok usage --json` on Grok 2.x where `_x.ai/billing` was removed) to decide whether
/// Grok-hosted third-party models are available on this account.
fn probe_third_party_access(profile: Option<&Path>, client: &mut AcpClient) -> ThirdPartyAccess {
    let subscription = client.ext("auth/check_subscription", &json!({})).ok();
    let billing = client.ext("billing", &json!({})).ok();
    let cli_usage = if billing.is_none() {
        super::usage::cli_usage_json(profile).ok()
    } else {
        None
    };
    evaluate_third_party_access(subscription.as_ref(), billing.as_ref(), cli_usage.as_ref())
}

fn evaluate_third_party_access(
    subscription: Option<&Value>,
    billing: Option<&Value>,
    cli_usage: Option<&Value>,
) -> ThirdPartyAccess {
    let sub_meta = subscription.map(|value| &value["meta"]);
    if let Some(meta) = sub_meta {
        let api_key_auth = meta["auth_mode"].as_str().is_some_and(|mode| {
            let lower = mode.trim().to_ascii_lowercase();
            lower == "apikey" || lower == "api_key"
        });
        let team_or_org = meta["is_team_principal"].as_bool() == Some(true)
            || meta["is_organization_principal"].as_bool() == Some(true);
        let backend_billed = meta["backend_billed"].as_bool() == Some(true);
        if api_key_auth || team_or_org || backend_billed {
            return ThirdPartyAccess::Allowed;
        }
    }

    if let Some(cli) = cli_usage
        && matches!(
            cli["status"].as_str(),
            Some("managedByTeam" | "apiKey" | "modelEndpoint" | "selfMetered")
        )
    {
        return ThirdPartyAccess::Allowed;
    }

    let tier = billing
        .and_then(|value| text(&value["subscription_tier"]))
        .or_else(|| sub_meta.and_then(|meta| text(&meta["subscription_tier"])))
        .or_else(|| {
            cli_usage.and_then(|cli| text(&cli["plan"]).or_else(|| text(&cli["plan"]["name"])))
        });

    if let Some(tier) = tier.as_deref()
        && is_ineligible_tier(tier)
    {
        return ThirdPartyAccess::IneligiblePlan(tier.to_string());
    }

    if let Some(cli) = cli_usage {
        let payg = &cli["payAsYouGo"];
        let payg_enabled = match payg["mode"].as_str() {
            Some("unlimited" | "noPersonalLimit") => true,
            Some("limited") => cents_raw(&payg["limitCents"]).is_some_and(|cap| cap > 0.0),
            _ => false,
        };
        if payg_enabled {
            return ThirdPartyAccess::Allowed;
        }
    }

    // Only enforce the prepaid/on-demand check when `_x.ai/auth/check_subscription` returned a
    // `meta` object (already verified above not to be API key, team, org, or backend-billed) and
    // `_x.ai/billing` returned a billing config object.
    let personal_confirmed = sub_meta.is_some_and(Value::is_object);
    if personal_confirmed
        && let Some(bill) = billing
        && let Some(config) = bill.get("config").filter(|value| value.is_object())
    {
        let on_demand = bill["on_demand_enabled"].as_bool() == Some(true)
            || config["onDemandEnabled"].as_bool() == Some(true)
            || config["on_demand_enabled"].as_bool() == Some(true)
            || cents_raw(&config["onDemandCap"]).is_some_and(|cap| cap > 0.0)
            || cents_raw(&config["on_demand_cap"]).is_some_and(|cap| cap > 0.0);
        if on_demand {
            return ThirdPartyAccess::Allowed;
        }
        let prepaid = cents_raw(&config["prepaidBalance"]);
        if prepaid.is_some_and(|balance| balance > 0.0) {
            return ThirdPartyAccess::Allowed;
        }
        let unified_zero = prepaid.is_some_and(|balance| balance <= 0.0)
            || config["isUnifiedBillingUser"].as_bool() == Some(true);
        if unified_zero {
            return ThirdPartyAccess::NeedsPrepaidCredits(tier);
        }
    }

    ThirdPartyAccess::Unknown
}

fn is_ineligible_tier(tier: &str) -> bool {
    let normalized: String = tier
        .trim()
        .to_ascii_lowercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        normalized.as_str(),
        "free"
            | "none"
            | "hobby"
            | "basic"
            | "x basic"
            | "xbasic"
            | "grok free"
            | "grok basic"
            | "plus"
            | "x plus"
            | "xplus"
            | "grok plus"
    )
}

fn cents_raw(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value["val"].as_f64())
        .filter(|amount| amount.is_finite())
}

fn read_custom_model_access(profile: Option<&Path>) -> CustomModelAccess {
    let mut access = CustomModelAccess::default();
    if std::env::var_os("GROK_MODELS_BASE_URL").is_some_and(|value| !value.is_empty()) {
        access.all_models = true;
        return access;
    }
    let Some(dir) = profile.map(Path::to_path_buf).or_else(home) else {
        return access;
    };
    let Ok(raw) = std::fs::read_to_string(dir.join("config.toml")) else {
        return access;
    };
    let Ok(doc) = raw.parse::<toml::Table>() else {
        return access;
    };
    let non_empty = |table: &toml::Table, key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .is_some_and(|value| !value.trim().is_empty())
    };
    if doc
        .get("auth")
        .and_then(toml::Value::as_table)
        .is_some_and(|auth| non_empty(auth, "auth_provider_command"))
    {
        access.all_models = true;
        return access;
    }
    if doc
        .get("endpoints")
        .and_then(toml::Value::as_table)
        .is_some_and(|endpoints| non_empty(endpoints, "models_base_url"))
    {
        access.all_models = true;
        return access;
    }
    if let Some(models) = doc.get("model").and_then(toml::Value::as_table) {
        for (key, value) in models {
            let Some(table) = value.as_table() else {
                continue;
            };
            let has_custom_route = [
                "api_key",
                "env_key",
                "base_url",
                "api_base_url",
                "auth_provider",
                "model_provider",
            ]
            .iter()
            .any(|field| table.contains_key(*field));
            if !has_custom_route {
                continue;
            }
            access.model_ids.insert(key.trim().to_ascii_lowercase());
            if let Some(model_id) = table.get("model").and_then(toml::Value::as_str)
                && !model_id.trim().is_empty()
            {
                access
                    .model_ids
                    .insert(model_id.trim().to_ascii_lowercase());
            }
        }
    }
    access
}

fn third_party_denial_reason(access: &ThirdPartyAccess, model: &str) -> Option<String> {
    match access {
        ThirdPartyAccess::IneligiblePlan(tier) => Some(format!(
            "Your Grok {tier} plan does not include third-party models like {model}. Switch to a \
             Grok model, or upgrade your Grok plan."
        )),
        ThirdPartyAccess::NeedsPrepaidCredits(tier) => {
            let plan = tier
                .as_deref()
                .map(|name| format!(" ({name})"))
                .unwrap_or_default();
            Some(format!(
                "Third-party models like {model} are not included in your Grok{plan} shared usage \
                 pool and require prepaid credits or on-demand billing. Add credits on grok.com \
                 or switch to a Grok model."
            ))
        }
        ThirdPartyAccess::Allowed | ThirdPartyAccess::Unknown | ThirdPartyAccess::NotChecked => {
            None
        }
    }
}

fn model_allowed(id: &str, third_party: &ThirdPartyAccess, custom: &CustomModelAccess) -> bool {
    if !is_third_party_model(id) || custom.allows(id) {
        return true;
    }
    third_party_denial_reason(third_party, id).is_none()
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

/// The models Grok's session offers for `profile`, omitting Grok-hosted third-party models when
/// the signed-in account's plan or credit state cannot use them.
#[must_use]
pub fn models_in(profile: Option<&Path>) -> Vec<ModelOption> {
    match probe_cached_in(profile) {
        AcpProbe::SignedIn {
            models,
            third_party,
            custom,
            ..
        } => models
            .into_iter()
            .filter(|option| {
                option
                    .id
                    .as_deref()
                    .is_none_or(|id| model_allowed(id, &third_party, &custom))
            })
            .collect(),
        AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => Vec::new(),
    }
}

/// The context window Grok advertises for `id` in `profile`, checking the unfiltered catalog so
/// usage reporting still finds models that belong to another account's plan.
#[must_use]
pub fn model_context_window(profile: Option<&Path>, id: &str) -> Option<u64> {
    match probe_cached_in(profile) {
        AcpProbe::SignedIn { models, .. } => models
            .into_iter()
            .find(|option| option.id.as_deref() == Some(id))
            .and_then(|option| option.context_window),
        AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => None,
    }
}

/// Checks whether `profile` is allowed to run `model`, returning a user-facing explanation when a
/// third-party model is blocked by the account's Grok plan or missing prepaid credits.
///
/// Fails open when Grok's ACP server does not report enough subscription or billing detail.
///
/// # Errors
///
/// Returns a message explaining why `model` is unavailable on the account.
pub fn check_model_access(profile: Option<&Path>, model: &str) -> Result<(), String> {
    if !is_third_party_model(model) {
        return Ok(());
    }
    let AcpProbe::SignedIn {
        third_party,
        custom,
        ..
    } = probe_cached_in(profile)
    else {
        return Ok(());
    };
    if custom.allows(model) {
        return Ok(());
    }
    let access = if third_party == ThirdPartyAccess::NotChecked {
        let checked = AcpClient::start(profile)
            .and_then(|mut client| {
                client.initialize()?;
                Ok(probe_third_party_access(profile, &mut client))
            })
            .unwrap_or(ThirdPartyAccess::Unknown);
        let key = profile_key(profile);
        if let Some((_, AcpProbe::SignedIn { third_party, .. })) =
            probe_cache().locked().get_mut(&key)
        {
            *third_party = checked.clone();
        }
        checked
    } else {
        third_party
    };
    if let Some(reason) = third_party_denial_reason(&access, model) {
        return Err(reason);
    }
    Ok(())
}

/// The model Grok's own config picks for a new session.
#[must_use]
pub fn configured_model() -> Option<String> {
    match probe_cached_in(None) {
        AcpProbe::SignedIn {
            default_model,
            third_party,
            custom,
            ..
        } => default_model.filter(|id| model_allowed(id, &third_party, &custom)),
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
    if account.plan.is_none()
        && let Ok(cli_usage) = super::usage::cli_usage_json(profile)
    {
        account.plan = text(&cli_usage["plan"]).or_else(|| text(&cli_usage["plan"]["name"]));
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
