//! Grok's official sign-in and sign-out through its unmodified CLI: browser loopback OAuth
//! (`grok login --oauth`), device-code OAuth for SSH and remote machines (`grok login
//! --device-auth`), and `grok logout`.
//!
//! The CLI owns the entire flow: it opens its own callback or polls its own device endpoint,
//! writes its own credentials, and reports success or failure. Patchwork only shows the URL and
//! one-time code it prints, and never sees a token.

use std::io::{BufReader, Read};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::platform::processes::running::{SIGKILL, signal_process_group};
use crate::platform::{Error, Locked};

use super::cli::{grok_command_in, home};
use super::probe::invalidate_probe_cache;

/// How long the CLI may take to print its sign-in page.
const LOGIN_URL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a started sign-in waits for the person to finish in their browser.
const LOGIN_FINISH_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How long `grok logout` may take.
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(20);
/// The longest URL or code kept from the CLI's output.
const MAX_URL_LEN: usize = 16_384;
const MAX_CODE_LEN: usize = 256;

/// Which official sign-in transport to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginFlow {
    /// `grok login --oauth`: opens Grok's own loopback sign-in in the default browser.
    Browser,
    /// `grok login --device-auth`: prints a URL and a one-time code to confirm in any browser,
    /// for remote machines and SSH sessions.
    Device,
}

/// A running `grok login` process whose printed sign-in URL and code Patchwork shows while it
/// waits for the person to finish.
#[derive(Debug)]
pub struct LoginSession {
    flow: LoginFlow,
    profile: Option<PathBuf>,
    url: String,
    code: Option<String>,
    state: Arc<LoginState>,
}

#[derive(Debug)]
struct LoginState {
    child: Mutex<Option<Child>>,
    cancelled: AtomicBool,
    stderr: Arc<Mutex<String>>,
    reader: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for LoginSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl LoginSession {
    /// The sign-in page the CLI printed for the person to open.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The one-time code to confirm on that page, for the device-code flow.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Which official flow this session runs.
    #[must_use]
    pub fn flow(&self) -> LoginFlow {
        self.flow
    }

    /// The profile folder being signed in, or None for Grok's own `~/.grok`.
    #[must_use]
    pub fn profile(&self) -> Option<&Path> {
        self.profile.as_deref()
    }

    /// Waits for the CLI to finish the sign-in.
    ///
    /// # Errors
    ///
    /// Returns an error when the sign-in was cancelled, timed out, or the CLI reported a failure.
    pub fn wait(&self) -> Result<(), Error> {
        let deadline = Instant::now() + LOGIN_FINISH_TIMEOUT;
        let status = loop {
            let tried = {
                let mut child = self.state.child.locked();
                match child.as_mut() {
                    Some(child) => match child.try_wait() {
                        Ok(Some(status)) => Some(Some(status)),
                        Ok(None) => None,
                        Err(_) => Some(None),
                    },
                    None => Some(None),
                }
            };
            if let Some(status) = tried {
                break status;
            }
            if self.state.cancelled.load(Ordering::SeqCst) || Instant::now() >= deadline {
                self.kill();
                break None;
            }
            std::thread::sleep(Duration::from_millis(40));
        };
        if let Some(mut child) = self.state.child.locked().take() {
            let _ = child.wait();
        }
        if let Some(reader) = self.state.reader.locked().take() {
            let _ = reader.join();
        }
        invalidate_probe_cache();
        if self.state.cancelled.load(Ordering::SeqCst) {
            return Err("Grok sign-in was cancelled".into());
        }
        match status {
            Some(status) if status.success() => Ok(()),
            Some(_) => {
                let said = self.state.stderr.locked();
                let said = said.trim();
                if said.is_empty() {
                    Err("Grok sign-in failed. Try again.".into())
                } else {
                    let tail: Vec<&str> = said.lines().rev().take(3).collect();
                    let tail: Vec<&str> = tail.into_iter().rev().collect();
                    Err(format!("Grok sign-in failed: {}", tail.join(" ")).into())
                }
            }
            None => Err("Grok sign-in timed out waiting for the browser".into()),
        }
    }

    /// Stops the pending sign-in.
    pub fn cancel(&self) {
        self.state.cancelled.store(true, Ordering::SeqCst);
        self.kill();
    }

    fn kill(&self) {
        if let Some(mut child) = self.state.child.locked().take() {
            signal_process_group(child.id(), SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Starts `grok login` with the official flow `flow` in `profile`, or in Grok's own `~/.grok`
/// when None, and waits for it to print its sign-in page.
///
/// # Errors
///
/// Returns an error when the Grok CLI is not installed, fails to start, or does not print a
/// sign-in link before timing out.
pub fn start_login(profile: Option<PathBuf>, flow: LoginFlow) -> Result<LoginSession, Error> {
    let mut cmd = grok_command_in(profile.as_deref())?;
    // The account flow must not be short-circuited by an API key in the environment.
    cmd.env_remove("XAI_API_KEY")
        .args([
            "login",
            match flow {
                LoginFlow::Browser => "--oauth",
                LoginFlow::Device => "--device-auth",
            },
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start Grok sign-in: {e}"))?;
    let stdout = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let buffer = Arc::new(Mutex::new(String::new()));
    let (tx, rx) = mpsc::channel();

    let reader_buffer = Arc::clone(&buffer);
    let reader = match stderr_pipe {
        Some(pipe) => {
            let tx = tx.clone();
            std::thread::spawn(move || read_lines(pipe, &reader_buffer, &tx, false))
        }
        None => std::thread::spawn(|| {}),
    };
    let out_buffer = Arc::clone(&buffer);
    let out_reader = match stdout {
        Some(pipe) => {
            let tx = tx.clone();
            std::thread::spawn(move || read_lines(pipe, &out_buffer, &tx, true))
        }
        None => std::thread::spawn(|| {}),
    };

    let parsed = wait_for_page(&mut child, &rx);
    drop(tx);
    let (url, code) = match parsed {
        Ok(page) => page,
        Err(e) => {
            signal_process_group(child.id(), SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            let _ = out_reader.join();
            let said = buffer.locked().clone();
            let said = said.trim();
            return Err(if said.is_empty() {
                e
            } else {
                let tail: Vec<&str> = said.lines().rev().take(3).collect();
                let tail: Vec<&str> = tail.into_iter().rev().collect();
                format!("{e}: {}", tail.join(" ")).into()
            });
        }
    };

    // Both output pipes end on their own once the process stops, so one reader thread waits for
    // the other before the stderr buffer is read.
    let reader = std::thread::spawn(move || {
        let _ = reader.join();
        let _ = out_reader.join();
    });

    Ok(LoginSession {
        flow,
        profile,
        url,
        code,
        state: Arc::new(LoginState {
            child: Mutex::new(Some(child)),
            cancelled: AtomicBool::new(false),
            stderr: buffer,
            reader: Mutex::new(Some(reader)),
        }),
    })
}

/// Reads a pipe line by line, keeping the output for failures and reporting the sign-in page.
fn read_lines(pipe: impl Read, buffer: &Mutex<String>, tx: &mpsc::Sender<PageEvent>, stdout: bool) {
    use std::io::BufRead as _;
    let mut previous = String::new();
    let mut reader = BufReader::new(pipe);
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = strip_ansi(&line);
        let trimmed = text.trim();
        {
            let mut kept = buffer.locked();
            if kept.len() < 64 * 1024 {
                kept.push_str(trimmed);
                kept.push('\n');
            }
        }
        if trimmed.starts_with("https://") && trimmed.len() <= MAX_URL_LEN {
            let _ = tx.send(PageEvent::Url(trimmed.to_string()));
        } else if !trimmed.is_empty()
            && trimmed.len() <= MAX_CODE_LEN
            && !stdout
            && previous.to_ascii_lowercase().contains("confirm this code")
            && !trimmed.contains(char::is_whitespace)
        {
            let _ = tx.send(PageEvent::Code(trimmed.to_string()));
        }
        previous = trimmed.to_string();
    }
}

enum PageEvent {
    Url(String),
    Code(String),
}

/// Waits until the CLI prints its sign-in URL (and one-time code, for the device flow).
fn wait_for_page(
    child: &mut Child,
    rx: &mpsc::Receiver<PageEvent>,
) -> Result<(String, Option<String>), Error> {
    let deadline = Instant::now() + LOGIN_URL_TIMEOUT;
    let mut url: Option<String> = None;
    let mut code: Option<String> = None;
    while Instant::now() < deadline {
        if let Ok(event) = rx.recv_timeout(Duration::from_millis(100)) {
            match event {
                PageEvent::Url(found) => {
                    if url.is_none() {
                        url = Some(found);
                        if let Some(found) =
                            device_code_from_url(url.as_deref().unwrap_or_default())
                        {
                            code.get_or_insert(found);
                        }
                        // The device flow prints its code right after the URL; give it a moment.
                        let settle = Instant::now() + Duration::from_millis(750);
                        while code.is_none() && Instant::now() < settle {
                            if let Ok(PageEvent::Code(found)) =
                                rx.recv_timeout(Duration::from_millis(100))
                            {
                                code = Some(found);
                            }
                        }
                        if code.is_some() || !url.as_deref().unwrap_or_default().contains("/device")
                        {
                            break;
                        }
                    }
                }
                PageEvent::Code(found) => {
                    if url.is_some() && code.is_none() {
                        code = Some(found);
                        break;
                    }
                    code = Some(found);
                }
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
    }
    let Some(url) = url else {
        return Err("Grok did not print a sign-in link".into());
    };
    if !url.starts_with("https://auth.x.ai/") && !url.starts_with("https://accounts.x.ai/") {
        return Err("Grok printed an unexpected sign-in link".into());
    }
    Ok((url, code))
}

/// The device flow's one-time code, carried in its sign-in URL as `user_code`.
fn device_code_from_url(url: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        if let Some(("user_code", value)) = pair.split_once('=') {
            let code = if let Some((user, rest)) = value.split_once("%2D") {
                format!("{user}-{rest}")
            } else {
                value.to_string()
            };
            if !code.is_empty() {
                return Some(code);
            }
        }
    }
    None
}

/// Strips terminal colour sequences from a line of the CLI's output.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Signs out of Grok in `profile` (None for the user's own `~/.grok`) with `grok logout`.
///
/// # Errors
///
/// Returns an error when the Grok CLI is unavailable or refuses to sign out.
pub fn sign_out(profile: Option<&Path>) -> Result<(), Error> {
    let cmd = grok_command_in(profile)?;
    let run = crate::providers::core::probe_command(cmd, &["logout"], LOGOUT_TIMEOUT, |_| false)
        .ok_or("Grok sign-out did not finish")?;
    invalidate_probe_cache();
    if run.success {
        return Ok(());
    }
    let said = if run.stderr.trim().is_empty() {
        &run.stdout
    } else {
        &run.stderr
    };
    let said = said.trim();
    Err(if said.is_empty() {
        "Grok sign-out failed".into()
    } else {
        format!("Grok sign-out failed: {said}").into()
    })
}

/// The profile `profile` names, or the effective `~/.grok` for display.
#[must_use]
pub fn profile_home(profile: Option<&Path>) -> Option<PathBuf> {
    profile.map(Path::to_path_buf).or_else(home)
}
