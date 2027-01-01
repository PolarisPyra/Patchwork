//! Codex's own account interface, through its documented `codex app-server` JSON-RPC methods.
//!
//! Each profile is a `CODEX_HOME` folder, which Codex itself keeps the login in. Patchwork never
//! reads or stores that login: it asks app-server who is signed in, starts and cancels sign-ins,
//! signs out, and reads the limits Codex reports. All of it goes through Codex's own interface.

use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::core::accounts::{AccountKind, AccountProbe, AccountStatus};
use crate::core::provider::AgentKind;
use crate::core::Error;
use crate::platform::Locked;
use crate::platform::processes::running::{SIGKILL, signal_process_group};
use crate::providers::core::command_size;

/// A request's answer, or the end of the wait for it.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(20);
/// A device-code sign-in waits for the person in their browser.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Signing out is a local call.
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(20);
/// How often a wait checks whether the person cancelled it.
const CANCEL_POLL: Duration = Duration::from_millis(200);

/// The Codex CLI in use, with the profile's home folder when it is an added one.
fn command(home: Option<&Path>) -> Result<Command, Error> {
    let mut cmd = crate::core::provider::agent_command(AgentKind::Codex)?;
    apply_profile(home, &mut cmd);
    Ok(cmd)
}

/// Makes `cmd` use the profile at `home`; Codex's own leaves the environment as configured.
///
/// Another identity's key or endpoint in the environment must not override an added profile.
pub(crate) fn apply_profile(home: Option<&Path>, cmd: &mut Command) {
    if let Some(home) = home {
        cmd.env("CODEX_HOME", home);
        cmd.env_remove("OPENAI_API_KEY");
        cmd.env_remove("OPENAI_BASE_URL");
        cmd.env_remove("CODEX_ACCESS_TOKEN");
        cmd.env_remove("CODEX_API_KEY");
    }
}

/// Puts the app-server in a process group of its own, so it and its children can be stopped
/// together.
#[cfg(unix)]
fn in_process_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    cmd.process_group(0);
}

#[cfg(not(unix))]
fn in_process_group(_cmd: &mut Command) {}

/// One running `codex app-server`, with its JSON-RPC replies read on a thread of their own.
///
/// Its parts are shared, so a sign-in wait can be cancelled while it waits for Codex.
#[derive(Debug, Clone)]
struct AppServer {
    child: Arc<Mutex<Option<Child>>>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    lines: Arc<Mutex<Receiver<Value>>>,
}

impl AppServer {
    fn start(home: Option<&Path>) -> Result<Self, Error> {
        let mut cmd = command(home)?;
        cmd.arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        in_process_group(&mut cmd);
        let mut child = command_size::spawn(&mut cmd, "codex app-server")?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            stop(&mut child);
            return Err("Codex app-server stdio is unavailable".into());
        };
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in crate::platform::lossy_lines(BufReader::new(stdout)) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    let _ = tx.send(value);
                }
            }
        });
        let server = Self {
            child: Arc::new(Mutex::new(Some(child))),
            stdin: Arc::new(Mutex::new(Some(stdin))),
            lines: Arc::new(Mutex::new(lines)),
        };
        server.send(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "clientInfo": {
                    "name": "patchwork",
                    "title": "Patchwork",
                    "version": crate::platform::VERSION,
                },
            },
        }))?;
        server.answer(1, RESPONSE_TIMEOUT)?;
        server.send(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}))?;
        Ok(server)
    }

    fn send(&self, value: &Value) -> Result<(), Error> {
        let mut stdin = self.stdin.locked();
        let stdin = stdin
            .as_mut()
            .ok_or("Codex app-server is no longer running")?;
        writeln!(stdin, "{value}")
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("Could not write to Codex app-server: {e}").into())
    }

    /// Waits for the reply to request `id`, keeping none of the notifications before it.
    fn answer(&self, id: i64, timeout: Duration) -> Result<Value, Error> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let received = self.lines.locked().recv_timeout(left);
            match received {
                Ok(value) if value.get("method").is_none() && value["id"] == id => {
                    if let Some(error) = value.get("error").filter(|e| !e.is_null()) {
                        let message = error["message"]
                            .as_str()
                            .unwrap_or("Codex app-server refused the request");
                        return Err(format!("Codex: {message}").into());
                    }
                    return Ok(value);
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    return Err("Codex app-server did not answer in time".into());
                }
            }
        }
    }

    /// Waits for a notification matching `wanted` until `deadline`, unless `stop` is set first.
    fn notification(
        &self,
        deadline: Instant,
        stop: &AtomicBool,
        wanted: impl Fn(&Value) -> bool,
    ) -> Option<Value> {
        loop {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let left = deadline
                .saturating_duration_since(Instant::now())
                .min(CANCEL_POLL);
            let received = self.lines.locked().recv_timeout(left);
            match received {
                Ok(value) if wanted(&value) => return Some(value),
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    fn kill(&self) {
        self.stdin.locked().take();
        let child = self.child.locked().take();
        if let Some(mut child) = child {
            stop(&mut child);
        }
    }
}

impl Drop for AppServer {
    fn drop(&mut self) {
        self.kill();
    }
}

fn stop(child: &mut Child) {
    signal_process_group(child.id(), SIGKILL);
    let _ = child.kill();
    let _ = child.wait();
}

/// What Codex's `account/read` reports for one profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodexAccountInfo {
    /// The authentication mode Codex reports, such as `chatgpt` or `apikey`.
    pub auth_mode: Option<String>,
    /// The account label Codex reports, when it has one.
    pub identity: Option<String>,
    /// The plan Codex reports, such as `plus` or `business`.
    pub plan: Option<String>,
}

impl CodexAccountInfo {
    /// The plan's kind, as far as the plan name says.
    #[must_use]
    pub fn kind(&self) -> AccountKind {
        kind_of(self.plan.as_deref())
    }
}

/// The kind an OpenAI plan name describes, Unknown when the name says nothing of the sort.
#[must_use]
pub fn kind_of(plan: Option<&str>) -> AccountKind {
    match plan
        .map(str::trim)
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "team" | "business" | "self_serve_business_usage_based" | "business_usage_based" => {
            AccountKind::Business
        }
        "enterprise" | "edu" | "education" | "enterprise_usage_based" => AccountKind::Enterprise,
        "free" | "plus" | "pro" | "go" | "personal" => AccountKind::Personal,
        _ => AccountKind::Unknown,
    }
}

/// Reads who is signed in to the profile at `home`, or Codex's own when None.
///
/// # Errors
///
/// Returns an error when Codex is not installed or does not answer.
pub fn read_account(home: Option<&Path>) -> Result<CodexAccountInfo, Error> {
    let server = AppServer::start(home)?;
    server.send(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "account/read",
        "params": {"refreshToken": false},
    }))?;
    let response = server.answer(2, RESPONSE_TIMEOUT)?;
    Ok(parse_account(&response["result"]))
}

/// Turns an `account/read` result into the account facts Patchwork uses.
#[must_use]
pub fn parse_account(result: &Value) -> CodexAccountInfo {
    let account = &result["account"];
    if account.is_null() {
        return CodexAccountInfo::default();
    }
    let auth_mode = account["type"].as_str().map(str::to_owned);
    let identity = account["email"].as_str().map(str::to_owned).or_else(|| {
        account["type"].as_str().map(|kind| match kind {
            "apiKey" => "API key".to_owned(),
            "amazonBedrock" => "Amazon Bedrock".to_owned(),
            other => other.to_owned(),
        })
    });
    CodexAccountInfo {
        auth_mode,
        identity,
        plan: account["planType"].as_str().map(str::to_owned),
    }
}

/// What Codex reports about the profile at `home`, as a status for the accounts pages.
///
/// # Errors
///
/// Returns an error when Codex is not installed or does not answer.
pub fn probe(home: Option<&Path>) -> Result<AccountProbe, Error> {
    let info = read_account(home)?;
    let kind = info.kind();
    let signed_in = info.auth_mode.is_some();
    let detail = match (info.auth_mode.as_deref(), signed_in) {
        (_, false) => Some("Not signed in".into()),
        (Some("chatgpt"), _) => Some("Signed in with ChatGPT".into()),
        (Some("apikey"), _) => Some("Signed in with an API key".into()),
        (Some(other), _) => Some(format!("Signed in ({other})")),
        (None, true) => None,
    };
    Ok(AccountProbe {
        status: if signed_in {
            AccountStatus::Active
        } else {
            AccountStatus::SignedOut
        },
        identity: info.identity,
        plan: info.plan,
        kind,
        detail,
    })
}

/// Whether `codex login status` reports the profile at `home` as signed in, and what it says.
#[must_use]
pub fn login_status(home: Option<&Path>) -> (bool, String) {
    let Ok(mut cmd) = command(home) else {
        return (false, "The Codex CLI is not installed".into());
    };
    cmd.arg("login")
        .arg("status")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Some(probe) = crate::providers::core::probe_command(cmd, &[], RESPONSE_TIMEOUT, |_| false)
    else {
        return (false, "Codex did not answer `codex login status`".into());
    };
    let line = probe
        .stdout
        .lines()
        .chain(probe.stderr.lines())
        .find(|line| !line.trim().is_empty())
        .unwrap_or("Not signed in")
        .trim()
        .to_owned();
    let signed_in = probe.success && line.to_lowercase().starts_with("logged in");
    (signed_in, line)
}

/// A pending device-code sign-in in a new profile: the URL and code to show, and the wait for
/// Codex to complete it.
#[derive(Debug, Clone)]
pub struct CodexLogin {
    url: String,
    code: String,
    login_id: String,
    server: AppServer,
    cancelled: Arc<AtomicBool>,
}

impl CodexLogin {
    /// Starts `account/login/start` with the device-code flow in the profile at `home`, or in
    /// Codex's own profile when None.
    ///
    /// # Errors
    ///
    /// Returns an error when Codex is not installed, refuses device-code sign-in, or answers
    /// without a sign-in URL.
    pub fn start(home: Option<&Path>) -> Result<Self, Error> {
        if let Some(home) = home {
            std::fs::create_dir_all(home)
                .map_err(|e| format!("Cannot make {}: {e}", home.display()))?;
        }
        let server = AppServer::start(home)?;
        server.send(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "account/login/start",
            "params": {"type": "chatgptDeviceCode"},
        }))?;
        let response = server.answer(2, RESPONSE_TIMEOUT)?;
        let result = &response["result"];
        let url = result["verificationUrl"]
            .as_str()
            .filter(|url| url.starts_with("https://"))
            .ok_or(
                "Codex returned no sign-in link. Enable device code sign-in in ChatGPT and try \
                 again, or run `codex login` in that folder.",
            )?
            .to_owned();
        let code = result["userCode"]
            .as_str()
            .filter(|code| !code.trim().is_empty())
            .ok_or("Codex returned no sign-in code")?
            .to_owned();
        let login_id = result["loginId"].as_str().unwrap_or_default().to_owned();
        Ok(Self {
            url,
            code,
            login_id,
            server,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    /// The URL to open in the browser.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The one-time code the person enters on that page.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Waits for Codex to report the sign-in finished.
    ///
    /// # Errors
    ///
    /// Returns an error when the sign-in is refused, times out, or the flow was cancelled.
    pub fn wait(&self) -> Result<(), Error> {
        let login_id = self.login_id.clone();
        let completed =
            self.server
                .notification(Instant::now() + LOGIN_TIMEOUT, &self.cancelled, |value| {
                    value.get("method").and_then(Value::as_str) == Some("account/login/completed")
                        && (login_id.is_empty()
                            || value["params"]["loginId"]
                                .as_str()
                                .is_none_or(|id| id == login_id))
                });
        let Some(completed) = completed else {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err("Codex sign-in was cancelled".into());
            }
            return Err("Codex sign-in did not finish in time".into());
        };
        if completed["params"]["success"].as_bool() == Some(true) {
            Ok(())
        } else {
            let message = completed["params"]["error"]
                .as_str()
                .unwrap_or("Codex sign-in was not completed");
            Err(format!("Codex sign-in failed: {message}").into())
        }
    }

    /// Cancels the pending sign-in and stops its app-server.
    pub fn cancel(&self) {
        if self.cancelled.swap(true, Ordering::Relaxed) {
            return;
        }
        if !self.login_id.is_empty() {
            let cancel = json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "account/login/cancel",
                "params": {"loginId": self.login_id},
            });
            // Sent, then the process is stopped at once: waiting for the answer would hold the
            // person's click on the window while Codex replies.
            let _ = self.server.send(&cancel);
        }
        self.server.kill();
    }
}

/// Signs the profile at `home` out through `account/logout`.
///
/// # Errors
///
/// Returns an error when Codex is not installed or refuses to sign out.
pub fn logout(home: Option<&Path>) -> Result<(), Error> {
    let server = AppServer::start(home)?;
    server.send(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "account/logout",
    }))?;
    server.answer(2, LOGOUT_TIMEOUT)?;
    Ok(())
}
