//! Signing Patchwork in to one of its own MCP servers at a URL, with the OAuth flow MCP sets out,
//! as Claude Code and Codex do for theirs.
//!
//! A server that wants a sign-in answers 401 and names its protected resource metadata, which
//! names the authorization server. Patchwork registers itself there as a client, opens the
//! server's sign-in page in the browser, and waits on this computer for the page to hand back a
//! code, which it trades for a token. The token, and the refresh token that renews it, are kept
//! in the vault, and every request to the server carries it.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::PROTOCOL;
use super::config::read_config;
use crate::core::Error;
use crate::core::system::Locked;

/// How long a sign-in waits for the user to finish it in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// How often a sign-in checks for the browser's answer or a cancel.
const SIGN_IN_POLL: Duration = Duration::from_millis(100);

/// A token this close to running out is renewed before it is sent.
const RENEW_MARGIN: u64 = 60;

/// What a sign-in says when the server registers only the apps it has approved.
const REFUSED: &str = "This server lets only approved apps sign in, and Patchwork is not one of \
     them. Sign in through an installed CLI on its row below.";

/// The path the browser comes back to on this computer.
const CALLBACK: &str = "/callback";

/// The sign-ins waiting on the browser, by server name, each with what cancels it.
static RUNNING: Mutex<BTreeMap<String, Arc<AtomicBool>>> = Mutex::new(BTreeMap::new());

/// Serializes token renewals, so two requests do not both spend one refresh token.
static RENEWING: Mutex<()> = Mutex::new(());

/// A sign-in to a server, as kept in the vault.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Grant {
    /// The server's URL when signed in; a sign-in does not carry over to another URL.
    url: String,
    client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    /// Whether the client proves itself with HTTP basic auth rather than in the form.
    #[serde(default)]
    basic_auth: bool,
    token_endpoint: String,
    resource: String,
    access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    /// Seconds since the epoch when the access token runs out, if the server said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<u64>,
}

/// Where a server's sign-in happens, found from the server.
#[derive(Debug, PartialEq)]
struct Endpoints {
    authorize: String,
    token: String,
    register: Option<String>,
    /// The protected resource the token is asked for.
    resource: String,
    scope: Option<String>,
}

fn secret_name(name: &str) -> String {
    format!("mcp-oauth/{name}")
}

fn grant(name: &str, url: &str) -> Option<Grant> {
    crate::core::provider::api::read_secret(&secret_name(name))
        .and_then(|text| serde_json::from_str::<Grant>(&text).ok())
        .filter(|g| g.url == url)
}

fn store(name: &str, grant: &Grant) -> Result<(), Error> {
    let text = serde_json::to_string(grant).map_err(|e| e.to_string())?;
    crate::core::provider::api::store_secret(&secret_name(name), &text)?;
    Ok(())
}

/// Drops a server's sign-in, as when the server is removed or renamed.
pub(super) fn forget(name: &str) {
    crate::core::provider::api::delete_secret(&secret_name(name));
    crate::core::provider::api::delete_secret(&refused_name(name));
}

fn refused_name(name: &str) -> String {
    format!("mcp-oauth-refused/{name}")
}

/// Whether the server with this name at this URL let only other apps sign in, so Patchwork leaves
/// it to Claude Code and Codex, which connect to it themselves.
pub(super) fn cli_only(name: &str, url: &str) -> bool {
    crate::core::provider::api::read_secret(&refused_name(name)).is_some_and(|at| at == url)
}

/// Whether Patchwork runs this server itself: it is on, and not left to the CLIs.
pub(super) fn runs_here(name: &str, server: &super::McpServer) -> bool {
    !server.disabled && !server.url.as_deref().is_some_and(|url| cli_only(name, url))
}

/// Whether Patchwork holds a sign-in to the server with this name at this URL.
pub(super) fn signed_in(name: &str, url: &str) -> bool {
    grant(name, url).is_some()
}

/// The `Authorization` value for a request to the server, renewed first if it is running out,
/// or `None` when Patchwork has not signed in to it.
pub(super) fn bearer(name: &str, url: &str) -> Option<String> {
    let mut grant = grant(name, url)?;
    if grant
        .expires_at
        .is_some_and(|at| at <= now() + RENEW_MARGIN)
        && grant.refresh_token.is_some()
    {
        let _one = RENEWING.locked();
        // Another request may have renewed it while this one waited.
        grant = self::grant(name, url)?;
        if grant
            .expires_at
            .is_some_and(|at| at <= now() + RENEW_MARGIN)
        {
            match renew(&grant) {
                Ok(renewed) => {
                    if let Err(e) = store(name, &renewed) {
                        log::warn!(name:%, error:% = e; "could not keep the renewed sign-in to {{name}}: {{error}}");
                    }
                    grant = renewed;
                }
                Err(e) => {
                    log::warn!(name:%, error:% = e; "could not renew the sign-in to the MCP server {{name}}: {{error}}");
                }
            }
        }
    }
    Some(format!("Bearer {}", grant.access_token))
}

pub(super) fn refresh_bearer(name: &str, url: &str, failed_bearer: Option<&str>) -> Option<String> {
    let _one = RENEWING.locked();
    let grant = self::grant(name, url)?;
    let current = format!("Bearer {}", grant.access_token);
    if failed_bearer.is_some_and(|failed| failed != current) {
        return Some(current);
    }
    grant.refresh_token.as_ref()?;
    match renew(&grant) {
        Ok(renewed) => {
            if let Err(e) = store(name, &renewed) {
                log::warn!(name:%, error:% = e; "could not keep the renewed sign-in to {{name}}: {{error}}");
            }
            Some(format!("Bearer {}", renewed.access_token))
        }
        Err(e) => {
            log::warn!(name:%, error:% = e; "could not renew the sign-in to the MCP server {{name}}: {{error}}");
            None
        }
    }
}

/// Signs Patchwork in to its server with this name, and returns once the user has finished in
/// the browser.
///
/// The server restarts with the sign-in.
///
/// # Errors
///
/// Returns an error when the server is not one of Patchwork's at a URL, does not say where to
/// sign in, will not register Patchwork as a client, the browser cannot be opened, the user
/// cancels or takes longer than five minutes, or the server refuses the sign-in.
pub fn sign_in(name: &str) -> Result<(), Error> {
    let server = read_config()
        .mcp_servers
        .remove(name)
        .ok_or("Unknown MCP server")?;
    let server = super::config::resolved(name, &server);
    super::config::validate(&server)?;
    let url = server
        .url
        .ok_or("That server is not at a URL, so it has no sign-in")?;
    let http = agent();
    let endpoints = discover(&http, &url)?;
    // The browser may reach `localhost` over either IP version, so both listen on one port.
    let v4 = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Could not listen for the sign-in: {e}"))?;
    let port = v4.local_addr().map_err(|e| e.to_string())?.port();
    let listeners: Vec<TcpListener> = std::iter::once(v4)
        .chain(TcpListener::bind(("::1", port)).ok())
        .collect();
    for l in &listeners {
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let redirect = format!("http://localhost:{port}{CALLBACK}");
    let (client_id, client_secret, basic_auth) = if let Some(client_id) = server
        .oauth_client_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        (
            client_id.to_string(),
            server.oauth_client_secret.filter(|s| !s.is_empty()),
            false,
        )
    } else {
        let registered = register(&http, &endpoints, &redirect);
        if let Err(e) = &registered
            && e.to_string() == REFUSED
        {
            // Asking again would be refused again; installed CLIs can sign in instead.
            if let Err(e) = crate::core::provider::api::store_secret(&refused_name(name), &url) {
                log::warn!(name:%, error:% = e; "could not note that {{name}} refuses Patchwork: {{error}}");
            }
            log::info!(name:%; "the MCP server {{name}} lets only other apps sign in; it is left to the CLIs");
            super::restart(name);
        }
        registered?
    };
    let verifier = format!("{}{}", random(), random());
    let state = random();
    let mut authorize = validate_browser_url(&endpoints.authorize, "sign-in page")?;
    {
        let mut query = authorize.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("code_challenge", &challenge(&verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", &endpoints.resource);
        if let Some(scope) = &endpoints.scope {
            query.append_pair("scope", scope);
        }
    }
    let cancel = Arc::new(AtomicBool::new(false));
    RUNNING.locked().insert(name.into(), Arc::clone(&cancel));
    let answer =
        open_browser(authorize.as_str()).and_then(|()| wait_for_code(&listeners, &state, &cancel));
    RUNNING.locked().remove(name);
    let code = answer?;
    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", redirect),
        ("code_verifier", verifier),
        ("resource", endpoints.resource.clone()),
    ];
    let pending = Grant {
        url,
        client_id,
        client_secret,
        basic_auth,
        token_endpoint: endpoints.token,
        resource: endpoints.resource,
        access_token: String::new(),
        refresh_token: None,
        expires_at: None,
    };
    let granted = token(&http, &pending, &mut form)?;
    store(name, &granted)?;
    log::info!(name:%; "signed in to the MCP server {{name}}");
    super::restart(name);
    Ok(())
}

/// Stops the sign-in to the server with this name, if one is waiting on the browser.
pub fn cancel_sign_in(name: &str) {
    if let Some(cancel) = RUNNING.locked().remove(name) {
        cancel.store(true, Ordering::Relaxed);
    }
}

/// Signs Patchwork out of its server with this name, and restarts the server without it.
pub fn sign_out(name: &str) {
    forget(name);
    log::info!(name:%; "signed out of the MCP server {{name}}");
    super::restart(name);
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .tls_config(super::http::tls_config())
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into()
}

/// Whether `url` points at the local loopback interface.
pub(super) fn is_loopback_host(url: &url::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.eq_ignore_ascii_case("localhost") {
        return true;
    }
    bare.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// Whether `ip` is a loopback, private, link-local, or otherwise non-public address that an
/// untrusted remote MCP server must not redirect Patchwork's OAuth client to.
fn is_blocked_ssrf_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                // Shared address space / CGNAT (100.64.0.0/10)
                || (a == 100 && (64..=127).contains(&b))
                // "This network" (0.0.0.0/8)
                || a == 0
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_ssrf_ip(std::net::IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local (fc00::/7) and link-local (fe80::/10)
                || (seg0 & 0xfe00) == 0xfc00
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

/// Validates a URL opened in the user's browser: only `https://`, or `http://` for loopback.
fn validate_browser_url(raw: &str, label: &str) -> Result<url::Url, Error> {
    let parsed =
        url::Url::parse(raw).map_err(|e| format!("The server's {label} is not a URL: {e}"))?;
    let allowed =
        parsed.scheme() == "https" || (parsed.scheme() == "http" && is_loopback_host(&parsed));
    if !allowed
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return Err(format!(
            "Refused to open {label} with unsupported scheme or host: {}",
            parsed.scheme()
        )
        .into());
    }
    Ok(parsed)
}

/// Validates a server-to-server OAuth discovery/token/registration URL against scheme abuse and SSRF.
fn validate_endpoint_url(raw: &str, allow_local: bool, label: &str) -> Result<url::Url, Error> {
    let parsed =
        url::Url::parse(raw).map_err(|e| format!("The server's {label} is not a URL: {e}"))?;
    let is_loopback = is_loopback_host(&parsed);
    let scheme_ok =
        parsed.scheme() == "https" || (parsed.scheme() == "http" && allow_local && is_loopback);
    if !scheme_ok
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return Err(format!(
            "Refused {label} with unsupported scheme {}",
            parsed.scheme()
        )
        .into());
    }
    let Some(host) = parsed.host_str() else {
        return Err(format!("The server's {label} has no host").into());
    };
    if !allow_local {
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        let lower = bare.to_ascii_lowercase();
        if lower == "localhost"
            || lower
                .rsplit_once('.')
                .is_some_and(|(_, tld)| matches!(tld, "localhost" | "local"))
        {
            return Err(format!("Refused local {label} host {host}").into());
        }
        if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
            if is_blocked_ssrf_ip(ip) {
                return Err(format!("Refused private or loopback {label} address {ip}").into());
            }
        } else if let Some(port) = parsed.port_or_known_default()
            && let Ok(addrs) = std::net::ToSocketAddrs::to_socket_addrs(&(bare, port))
        {
            for addr in addrs {
                if is_blocked_ssrf_ip(addr.ip()) {
                    return Err(format!(
                        "Refused {label} host {host} resolving to non-public address {}",
                        addr.ip()
                    )
                    .into());
                }
            }
        }
    }
    Ok(parsed)
}

/// Finds where to sign in to the server at `url`: from the protected resource metadata its 401
/// names, or at the well-known places, then the authorization server's metadata.
fn discover(http: &ureq::Agent, url: &str) -> Result<Endpoints, Error> {
    let parsed = url::Url::parse(url).map_err(|e| format!("The server's URL is not valid: {e}"))?;
    let allow_local = is_loopback_host(&parsed);
    let origin = parsed.origin().ascii_serialization();
    let init = json!({
        "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": {"protocolVersion": PROTOCOL, "capabilities": {},
                   "clientInfo": {"name": "Patchwork", "version": crate::core::system::VERSION}},
    });
    let post_resp = http
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", PROTOCOL)
        .send_json(&init)
        .map_err(|e| crate::core::system::unreachable("the MCP authorization challenge", &e))?;
    let mut challenge = post_resp
        .headers()
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .map(String::from)
        .unwrap_or_default();
    if challenge.is_empty()
        && let Ok(get_resp) = http.get(url).header("Accept", "text/event-stream").call()
        && let Some(hdr) = get_resp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
    {
        challenge = hdr.to_string();
    }
    let named = auth_param(&challenge, "resource_metadata")
        .filter(|at| validate_endpoint_url(at, allow_local, "resource metadata").is_ok());
    let path = parsed.path().trim_end_matches('/');
    let metadata = named
        .into_iter()
        .chain([
            format!("{origin}/.well-known/oauth-protected-resource{path}"),
            format!("{origin}/.well-known/oauth-protected-resource"),
        ])
        .find_map(|at| get_json(http, &at));
    let (issuer, resource, supported) = match &metadata {
        Some(m) => (
            m["authorization_servers"][0]
                .as_str()
                .unwrap_or(&origin)
                .trim_end_matches('/')
                .to_string(),
            m["resource"].as_str().unwrap_or(url).to_string(),
            m["scopes_supported"].as_array().map(|s| {
                s.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            }),
        ),
        // A server from before protected resource metadata is its own authorization server.
        None => (origin.clone(), url.to_string(), None),
    };
    let target = url::Url::parse(&resource).map_err(|_url| "Invalid OAuth resource")?;
    if target.origin() != parsed.origin()
        || !target.username().is_empty()
        || target.password().is_some()
        || target.fragment().is_some()
        || !parsed
            .path()
            .trim_end_matches('/')
            .strip_prefix(target.path().trim_end_matches('/'))
            .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
    {
        return Err("The OAuth resource does not match this MCP server".into());
    }
    validate_endpoint_url(&issuer, allow_local, "authorization server")?;
    let scope = auth_param(&challenge, "scope")
        .or(supported)
        .filter(|s| !s.is_empty());
    let server = metadata_urls(&issuer)
        .iter()
        .filter(|at| validate_endpoint_url(at, allow_local, "authorization metadata").is_ok())
        .find_map(|at| get_json(http, at).filter(|m| m["authorization_endpoint"].is_string()));
    let endpoints = match server {
        Some(m)
            if m["issuer"]
                .as_str()
                .is_none_or(|id| id.trim_end_matches('/') != issuer) =>
        {
            return Err("OAuth metadata issuer mismatch".into());
        }
        Some(m)
            if !m["code_challenge_methods_supported"]
                .as_array()
                .is_some_and(|methods| methods.iter().any(|method| method == "S256")) =>
        {
            return Err("The authorization server must advertise PKCE S256".into());
        }
        Some(m) => Endpoints {
            authorize: m["authorization_endpoint"]
                .as_str()
                .unwrap_or_default()
                .into(),
            token: m["token_endpoint"]
                .as_str()
                .ok_or("The server's sign-in has no token endpoint")?
                .into(),
            register: m["registration_endpoint"].as_str().map(String::from),
            resource,
            scope,
        },
        None => return Err("The server does not say where to sign in".into()),
    };
    validate_browser_url(&endpoints.authorize, "authorization endpoint")?;
    validate_endpoint_url(&endpoints.token, allow_local, "token endpoint")?;
    if let Some(reg) = &endpoints.register {
        validate_endpoint_url(reg, allow_local, "registration endpoint")?;
    }
    Ok(endpoints)
}

/// Where an authorization server at `issuer` may keep its metadata, most likely first.
fn metadata_urls(issuer: &str) -> Vec<String> {
    let Ok(parsed) = url::Url::parse(issuer) else {
        return Vec::new();
    };
    let origin = parsed.origin().ascii_serialization();
    let path = parsed.path().trim_end_matches('/');
    if path.is_empty() {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server"),
            format!("{origin}/.well-known/openid-configuration"),
        ]
    } else {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
            format!("{origin}{path}/.well-known/openid-configuration"),
        ]
    }
}

/// A parameter of a `WWW-Authenticate` challenge, quoted or not.
fn auth_param(challenge: &str, key: &str) -> Option<String> {
    let mut rest = challenge;
    while let Some(at) = rest.find(key) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + key.len()..].trim_start();
        rest = &rest[at + key.len()..];
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let Some(value) = after.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        return Some(match value.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or_default().to_string(),
            None => value
                .split([',', ' '])
                .next()
                .unwrap_or_default()
                .to_string(),
        });
    }
    None
}

fn get_json(http: &ureq::Agent, url: &str) -> Option<Value> {
    let mut response = http
        .get(url)
        .header("Accept", "application/json")
        .call()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.body_mut().read_json::<Value>().ok()
}

/// Registers Patchwork with the authorization server as a client that comes back to
/// `redirect`: its id, its secret if it was given one, and whether that goes in basic auth.
fn register(
    http: &ureq::Agent,
    endpoints: &Endpoints,
    redirect: &str,
) -> Result<(String, Option<String>, bool), Error> {
    let at = endpoints
        .register
        .as_deref()
        .ok_or("The server does not let Patchwork register to sign in")?;
    let mut request = json!({
        "client_name": "Patchwork",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    if let Some(scope) = &endpoints.scope {
        request["scope"] = scope.clone().into();
    }
    let mut response = http
        .post(at)
        .send_json(&request)
        .map_err(|e| crate::core::system::unreachable(at, &e))?;
    let status = response.status().as_u16();
    let body: Value = response.body_mut().read_json().unwrap_or(Value::Null);
    let Some(id) = body["client_id"].as_str().filter(|_| status < 300) else {
        // Some servers, such as Figma's, register only the apps they have approved.
        if status == 403 {
            return Err(REFUSED.into());
        }
        return Err(format!(
            "The server would not register Patchwork to sign in: {}",
            reason(&body, status)
        )
        .into());
    };
    let secret = body["client_secret"].as_str().map(String::from);
    let basic = body["token_endpoint_auth_method"] == "client_secret_basic";
    Ok((id.into(), secret, basic))
}

/// Asks the token endpoint for a token with `form`, and returns `grant` with it.
fn token(
    http: &ureq::Agent,
    grant: &Grant,
    form: &mut Vec<(&'static str, String)>,
) -> Result<Grant, Error> {
    let mut request = http
        .post(&grant.token_endpoint)
        .header("Accept", "application/json");
    match &grant.client_secret {
        Some(secret) if grant.basic_auth => {
            let pair = format!("{}:{secret}", grant.client_id);
            let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
            request = request.header("Authorization", format!("Basic {encoded}"));
        }
        Some(secret) => {
            form.push(("client_id", grant.client_id.clone()));
            form.push(("client_secret", secret.clone()));
        }
        None => form.push(("client_id", grant.client_id.clone())),
    }
    let mut response = request
        .send_form(form.iter().map(|(k, v)| (*k, v.as_str())))
        .map_err(|e| crate::core::system::unreachable(&grant.token_endpoint, &e))?;
    let status = response.status().as_u16();
    let body: Value = response.body_mut().read_json().unwrap_or(Value::Null);
    let Some(access) = body["access_token"].as_str().filter(|_| status < 300) else {
        return Err(format!("The server refused the sign-in: {}", reason(&body, status)).into());
    };
    Ok(Grant {
        access_token: access.into(),
        refresh_token: body["refresh_token"]
            .as_str()
            .map(String::from)
            .or_else(|| grant.refresh_token.clone()),
        expires_at: body["expires_in"].as_u64().map(|s| now().saturating_add(s)),
        ..grant.clone()
    })
}

fn renew(grant: &Grant) -> Result<Grant, Error> {
    let refresh = grant
        .refresh_token
        .clone()
        .ok_or("The sign-in cannot be renewed")?;
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh),
        ("resource", grant.resource.clone()),
    ];
    token(&agent(), grant, &mut form)
}

/// What an OAuth error answer says went wrong.
fn reason(body: &Value, status: u16) -> String {
    match body["error"].as_str() {
        Some("invalid_client") => "the client registration is invalid".into(),
        Some("invalid_grant") => "the grant expired or was revoked".into(),
        Some("invalid_scope") => "the requested scope is unavailable".into(),
        Some("access_denied") => "access was denied".into(),
        _ => format!("the authorization server answered {status}"),
    }
}

/// Waits for the browser to come back with the code, checking `state` so another page cannot
/// hand one in.
fn wait_for_code(
    listeners: &[TcpListener],
    state: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("The sign-in was cancelled".into());
        }
        if started.elapsed() >= SIGN_IN_TIMEOUT {
            return Err("The sign-in was not finished in the browser within five minutes".into());
        }
        let accepted = listeners.iter().find_map(|l| l.accept().ok());
        let Some((stream, _)) = accepted else {
            std::thread::sleep(SIGN_IN_POLL);
            continue;
        };
        if let Some(answer) = answer_browser(stream, state) {
            return answer;
        }
    }
}

/// Reads one request from the browser and answers it: the code or the server's refusal when it
/// is the sign-in coming back, else `None`, as for the browser asking for an icon.
fn answer_browser(mut stream: TcpStream, state: &str) -> Option<Result<String, Error>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).ok()?;
    let target = line.split_whitespace().nth(1)?;
    let parsed = url::Url::parse(&format!("http://localhost{target}")).ok()?;
    if parsed.path() != CALLBACK {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let query: BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
    let answer = if query.get("state").map(String::as_str) != Some(state) {
        Err("The sign-in came back from the wrong page".into())
    } else if let Some(code) = query.get("code") {
        Ok(code.clone())
    } else {
        let why = query
            .get("error_description")
            .or(query.get("error"))
            .map_or("no reason given", String::as_str);
        Err(format!("The server refused the sign-in: {why}").into())
    };
    let message = match &answer {
        Ok(_) => "Signed in. You can close this tab and go back to Patchwork.".to_string(),
        Err(e) => format!("Could not sign in: {e}"),
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Patchwork</title>\
         <body style=\"font:16px system-ui;margin:4em auto;max-width:32em\"><p>{}</p>",
        escape(&message)
    );
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    );
    Some(answer)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn open_browser(url: &str) -> Result<(), Error> {
    let validated = validate_browser_url(url, "sign-in page")?;
    crate::platform::open_url_blocking(validated.as_str())
        .map_err(|e| format!("Could not open the browser to sign in: {e}").into())
}

/// The PKCE challenge for `verifier`.
fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 32 random hex digits.
fn random() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
