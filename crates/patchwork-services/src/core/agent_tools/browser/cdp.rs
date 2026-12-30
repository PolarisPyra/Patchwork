//! A small Chrome `DevTools` Protocol client: a Chromium-family browser started for a chat, and
//! one connection per tab that keeps the tab's console and network events.
//!
//! In Patchwork's app the pages are drawn on a [`Display`] of their own, which the canvas can
//! show. On Windows and macOS that is the system's own web engine, so no browser is started. Where
//! there is no window, as on a server, the browser runs headless.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use base64::Engine;
use patchwork_webview::Display;
use serde_json::{Value, json};

use super::profile::Profile;
use super::wire::{self, Address, Listener, Speaker};
use crate::core::Error;

/// The most console lines and requests a tab keeps.
const KEPT: usize = 500;

/// What the browser answers a navigation it gave up on.
pub(crate) const ABORTED: &str = "net::ERR_ABORTED";

/// What the browser answers while a tab is between pages.
pub(crate) const DETACHED: &str = "Not attached to an active page";

/// How many more times an aborted navigation is tried.
///
/// For a second or two after the browser or a tab starts, the browser can abort a navigation
/// and then load the same address a moment later.
pub(crate) const ABORTED_TRIES: u32 = 12;

/// How long to wait before trying an aborted navigation again.
pub(crate) const ABORTED_WAIT: Duration = Duration::from_millis(250);

/// How long one protocol call may take.
const CALL_LIMIT: Duration = Duration::from_secs(30);

/// The size of a page that nobody has sized yet.
pub(crate) const DEFAULT_SIZE: (u32, u32) = (1280, 800);

/// The browser programs looked for on `PATH`, best first.
const PROGRAMS: [&str; 10] = [
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
    "helium-browser",
    "helium",
    "brave",
    "brave-browser",
    "microsoft-edge",
    "chrome",
];

/// Where browsers are installed outside `PATH`.
const PLACES: [&str; 4] = [
    "/opt/helium-browser-bin/helium",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
];

/// The Chromium-family browser to drive: `PATCHWORK_BROWSER`, one on `PATH`, or a known place.
#[must_use]
pub(crate) fn find_browser() -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("PATCHWORK_BROWSER").map(PathBuf::from)
        && given.is_file()
    {
        return Some(given);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    for program in PROGRAMS {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    PLACES.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Starts the browser on `profile`, drawing on the Wayland display named `display` or headless
/// without one, and connects to it.
fn spawn(profile: &Path, display: Option<&OsStr>) -> Result<Program, Error> {
    let program = find_browser().ok_or(
        "No Chromium-family browser was found. Install Chromium or Google Chrome, or set PATCHWORK_BROWSER to one.",
    )?;
    let mut command = crate::platform::command(&program);
    command.args([
        "--remote-debugging-port=0",
        "--no-first-run",
        "--no-default-browser-check",
        "--mute-audio",
        "--disable-background-networking",
        &format!("--user-data-dir={}", profile.display()),
    ]);
    if let Some(display) = display {
        // Kiosk mode leaves the page as all there is to the window. The basic password store
        // keeps a browser with a throwaway profile from asking to unlock the user's keyring.
        command
            .args([
                "--ozone-platform=wayland",
                "--kiosk",
                "--password-store=basic",
            ])
            .env("WAYLAND_DISPLAY", display)
            .env_remove("DISPLAY");
    } else {
        command.args([
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            &format!("--window-size={},{}", DEFAULT_SIZE.0, DEFAULT_SIZE.1),
        ]);
    }
    // Its own process group so force-stopping at app quit also stops Chromium's child processes.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", program.display()))?;
    let stderr = child.stderr.take().ok_or("The browser gave no output")?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(at) = line.find("ws://") {
                let _ = tx.send(line[at..].trim().to_string());
            }
        }
    });
    let reached = rx
        .recv_timeout(Duration::from_secs(20))
        .map_err(|e| format!("{} did not open its debugging port: {e}", program.display()).into())
        .and_then(|url| {
            let port = url
                .trim_start_matches("ws://")
                .split('/')
                .next()
                .and_then(|host| host.rsplit(':').next())
                .and_then(|p| p.parse().ok())
                .ok_or("The browser named no debugging port")?;
            Ok((port, Wire::connect(&Address::Port(url))?))
        });
    match reached {
        Ok((port, root)) => Ok(Program { child, port, root }),
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(e)
        }
    }
}

/// A browser program that runs.
struct Program {
    child: Child,
    port: u16,
    /// The connection to the browser itself, for what concerns all its pages.
    root: Wire,
}

impl Program {
    /// Asks the browser itself, rather than one of its pages.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        self.root.call(method, params, &mut |_, _| Ok(()))
    }

    /// The pages the browser has open, apart from its own and its extensions'.
    fn pages(&mut self) -> Result<Vec<Page>, Error> {
        let targets = self.ask("Target.getTargets", json!({}))?;
        Ok(targets["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|target| target["type"] == "page")
            .filter_map(|target| {
                Some(Page {
                    id: target["targetId"].as_str()?.to_string(),
                    url: target["url"].as_str()?.to_string(),
                    opener: target["openerId"].as_str().map(str::to_string),
                })
            })
            .filter(|page| {
                !["chrome-extension:", "devtools:"]
                    .iter()
                    .any(|own| page.url.starts_with(own))
            })
            .collect())
    }
}

/// What runs the pages.
enum Runs {
    Program(Box<Program>),
    /// The system's web engine, which the display is the whole of.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    System(Display),
}

/// Starts what runs the pages on `profile`, drawing on `display` when there is one.
#[cfg(target_os = "linux")]
fn start(profile: &Path, display: Option<&Display>) -> Result<Runs, Error> {
    spawn(profile, display.map(|display| display.name().as_os_str()))
        .map(|program| Runs::Program(Box::new(program)))
}

/// Starts what runs the pages on `profile`, unless it is the engine `display` came with.
#[cfg(any(target_os = "windows", target_os = "macos"))]
fn start(profile: &Path, display: Option<&Display>) -> Result<Runs, Error> {
    match display {
        Some(display) => Ok(Runs::System(display.clone())),
        None => spawn(profile, None).map(|program| Runs::Program(Box::new(program))),
    }
}

/// Handle that can force-stop a browser without waiting for the session mutex.
///
/// The PID slot is cleared under this small lock before [`Browser::stop`] reaps `Child`, so a
/// force-stop at quit can never signal a recycled PID.
#[derive(Clone)]
pub(crate) struct KillHandle {
    pid: Arc<Mutex<u32>>,
    display: Option<Display>,
}

impl KillHandle {
    /// Force-terminates the browser process group and closes its display.
    pub(crate) fn force_stop(&self) {
        {
            let mut guard = self.pid.lock().unwrap_or_else(PoisonError::into_inner);
            let pid = std::mem::take(&mut *guard);
            if pid != 0 {
                crate::platform::processes::running::signal_process_group(
                    pid,
                    crate::platform::processes::running::SIGKILL,
                );
            }
        }
        if let Some(display) = &self.display {
            display.close();
        }
    }
}

/// A browser this process started, stopped when dropped.
pub(crate) struct Browser {
    runs: Runs,
    profile: Profile,
    /// Where its pages are drawn, or `None` for a headless browser.
    display: Option<Display>,
    kill: KillHandle,
}

/// A page the browser has open.
#[derive(Debug, Clone)]
pub(crate) struct Page {
    /// The page's target.
    pub(crate) id: String,
    pub(crate) url: String,
    /// The target of the page that opened it, when one did.
    pub(crate) opener: Option<String>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Browser {
    /// Returns a handle that can force-stop this browser even while the session mutex is held.
    pub(crate) fn kill_handle(&self) -> KillHandle {
        self.kill.clone()
    }

    /// Stops the browser and removes its profile; dropping it later does nothing more.
    pub(crate) fn stop(&mut self) {
        #[cfg_attr(
            target_os = "linux",
            expect(
                irrefutable_let_patterns,
                reason = "other systems have an engine of their own"
            )
        )]
        if let Runs::Program(program) = &mut self.runs {
            {
                let mut guard = self.kill.pid.lock().unwrap_or_else(PoisonError::into_inner);
                let pid = std::mem::take(&mut *guard);
                if pid != 0 {
                    crate::platform::processes::running::signal_process_group(
                        pid,
                        crate::platform::processes::running::SIGKILL,
                    );
                }
                let _ = program.child.kill();
            }
            let _ = program.child.wait();
        }
        // Only a browser that has ended no longer draws.
        if let Some(display) = &self.display {
            display.close();
        }
        self.profile.remove();
    }

    /// Starts a browser with a profile of its own under `profiles`.
    ///
    /// # Errors
    ///
    /// Returns an error when no browser is installed, it has nowhere to draw, or it does not
    /// open its debugging port.
    pub(crate) fn launch(profiles: &Path) -> Result<Self, Error> {
        let profile = Profile::create(profiles)?;
        let display = Display::start(profile.dir())
            .map_err(|e| format!("Could not make a place to show the browser: {e}"))?;
        let runs = match start(profile.dir(), display.as_ref()) {
            Ok(runs) => runs,
            Err(e) => {
                if let Some(display) = display {
                    display.close();
                }
                return Err(e);
            }
        };
        let pid = match &runs {
            Runs::Program(program) => program.child.id(),
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Runs::System(_) => 0,
        };
        let kill = KillHandle {
            pid: Arc::new(Mutex::new(pid)),
            display: display.clone(),
        };
        Ok(Self {
            runs,
            profile,
            display,
            kill,
        })
    }

    /// Where the browser's pages are drawn, or `None` for a headless browser.
    pub(crate) fn display(&self) -> Option<&Display> {
        self.display.as_ref()
    }

    /// Whether the browser still runs.
    pub(crate) fn alive(&mut self) -> bool {
        match &mut self.runs {
            Runs::Program(program) => matches!(program.child.try_wait(), Ok(None)),
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Runs::System(display) => display.alive(),
        }
    }

    /// Where the page `target` is reached.
    pub(crate) fn address(&self, target: &str) -> Address {
        match &self.runs {
            Runs::Program(program) => Address::Port(format!(
                "ws://127.0.0.1:{}/devtools/page/{target}",
                program.port
            )),
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Runs::System(display) => Address::Page(display.clone(), target.to_string()),
        }
    }

    /// The pages the browser has open, apart from its own and its extensions'.
    ///
    /// # Errors
    ///
    /// Returns an error when the browser is gone.
    pub(crate) fn pages(&mut self) -> Result<Vec<Page>, Error> {
        match &mut self.runs {
            Runs::Program(program) => program.pages(),
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Runs::System(display) => Ok(display
                .pages()
                .map_err(|e| format!("The browser is gone: {e}"))?
                .into_iter()
                .map(|page| Page {
                    id: page.id,
                    url: page.url,
                    opener: page.opener,
                })
                .collect()),
        }
    }

    /// Opens a blank tab and connects to it, behind the one in front with `behind`.
    ///
    /// With `reuse_blank` it takes the blank tab the browser started with.
    ///
    /// # Errors
    ///
    /// Returns an error when the tab cannot be made or reached.
    pub(crate) fn open_tab(&mut self, reuse_blank: bool, behind: bool) -> Result<Tab, Error> {
        let blank = if reuse_blank {
            self.pages()?
                .into_iter()
                .find(|page| page.url == "about:blank")
        } else {
            None
        };
        let target = if let Some(page) = blank {
            page.id
        } else {
            match &mut self.runs {
                Runs::Program(program) => program.ask(
                    "Target.createTarget",
                    json!({"url": "about:blank", "background": behind}),
                )?["targetId"]
                    .as_str()
                    .ok_or("The browser's new tab has no name")?
                    .to_string(),
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                Runs::System(display) => display
                    .open(behind)
                    .map_err(|e| format!("Could not open a tab: {e}"))?,
            }
        };
        self.join(target)
    }

    /// Connects to the open page `target`.
    ///
    /// # Errors
    ///
    /// Returns an error when the page cannot be reached.
    pub(crate) fn join(&self, target: String) -> Result<Tab, Error> {
        let mut tab = Tab::connect(&self.address(&target), target)?;
        tab.call("Page.enable", json!({}))?;
        tab.call("Runtime.enable", json!({}))?;
        tab.call("Network.enable", json!({}))?;
        tab.call("Log.enable", json!({}))?;
        if self.display.is_some() {
            // Without this a tab behind another is told it is hidden and stops drawing, which
            // leaves the agent looking at a page that never finishes.
            tab.call(
                "Emulation.setFocusEmulationEnabled",
                json!({"enabled": true}),
            )?;
        } else {
            tab.resize(DEFAULT_SIZE.0, DEFAULT_SIZE.1)?;
        }
        Ok(tab)
    }

    /// Brings the page `target` in front of the others.
    ///
    /// # Errors
    ///
    /// Returns an error when the page or the browser is gone.
    pub(crate) fn raise(&mut self, target: &str) -> Result<(), Error> {
        match &mut self.runs {
            Runs::Program(program) => {
                program.ask("Target.activateTarget", json!({"targetId": target}))?;
            }
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Runs::System(display) => display.show(target),
        }
        Ok(())
    }

    /// Closes the page `target`, which must not be the last one or the browser ends with it.
    pub(crate) fn close_page(&mut self, target: &str) {
        match &mut self.runs {
            Runs::Program(program) => {
                let _ = program.ask("Target.closeTarget", json!({"targetId": target}));
            }
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Runs::System(display) => display.close_page(target),
        }
    }
}

/// One request a tab made.
#[derive(Debug, Clone, Default)]
pub(crate) struct Request {
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) kind: String,
    pub(crate) status: Option<u64>,
    pub(crate) failed: Option<String>,
}

/// How long a connection that asks one thing at a time waits before it looks at the clock.
const PATIENCE: Duration = Duration::from_millis(100);

/// A debugging connection that asks one thing at a time.
struct Wire {
    speaker: Speaker,
    listener: Listener,
    next: u64,
}

impl Wire {
    fn connect(address: &Address) -> Result<Self, Error> {
        let (speaker, listener) = wire::connect(address, Some(PATIENCE))?;
        Ok(Self {
            speaker,
            listener,
            next: 0,
        })
    }

    /// Reads one message, or None when none came in time.
    fn read(&mut self) -> Result<Option<Value>, Error> {
        Ok(self
            .listener
            .next()?
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    /// Sends `method` and gives the number its answer will carry.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "callers build the parameters inline with json!"
    )]
    fn send(&mut self, method: &str, params: Value) -> Result<u64, Error> {
        self.next += 1;
        self.speaker
            .send(json!({"id": self.next, "method": method, "params": params}).to_string())?;
        Ok(self.next)
    }

    /// Asks for `method` and waits for its answer, giving the events that come in meanwhile
    /// to `hear`.
    fn call(
        &mut self,
        method: &str,
        params: Value,
        hear: &mut dyn FnMut(&mut Self, &Value) -> Result<(), Error>,
    ) -> Result<Value, Error> {
        let id = self.send(method, params)?;
        let until = Instant::now() + CALL_LIMIT;
        while Instant::now() < until {
            let Some(mut message) = self.read()? else {
                continue;
            };
            if message["id"].as_u64() == Some(id) {
                if let Some(error) = message.get("error") {
                    return Err(format!(
                        "{method}: {}",
                        error["message"].as_str().unwrap_or("failed")
                    )
                    .into());
                }
                return Ok(message
                    .get_mut("result")
                    .map(Value::take)
                    .unwrap_or_default());
            }
            hear(self, &message)?;
        }
        Err(format!("The browser did not answer {method} in time").into())
    }
}

/// What a tab logged and fetched.
#[derive(Debug, Default)]
pub(crate) struct Notes {
    pub(crate) console: VecDeque<String>,
    pub(crate) requests: VecDeque<(String, Request)>,
}

/// A connection to one tab, with what it logged and fetched.
pub(crate) struct Tab {
    wire: Wire,
    pub(crate) target: String,
    /// The target of the page that opened this one, when one did.
    pub(crate) opener: Option<String>,
    pub(crate) notes: Notes,
    /// The frames of a recording, as PNG, while one runs.
    pub(crate) recording: Option<VecDeque<Vec<u8>>>,
    pub(crate) size: (u32, u32),
    /// Whether the page was given a size of its own, rather than the room it is shown in.
    pub(crate) sized: bool,
}

impl Notes {
    /// Keeps what an event says about the console or the network.
    fn note(&mut self, event: &Value) {
        let params = &event["params"];
        let line = match event["method"].as_str().unwrap_or_default() {
            "Runtime.consoleAPICalled" => {
                let words: Vec<String> = params["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|a| {
                        a["value"]
                            .as_str()
                            .map(str::to_string)
                            .or_else(|| (!a["value"].is_null()).then(|| a["value"].to_string()))
                            .or_else(|| a["description"].as_str().map(str::to_string))
                            .unwrap_or_default()
                    })
                    .collect();
                Some(format!(
                    "[{}] {}",
                    params["type"].as_str().unwrap_or("log"),
                    words.join(" ")
                ))
            }
            "Runtime.exceptionThrown" => {
                let details = &params["exceptionDetails"];
                let text = details["exception"]["description"]
                    .as_str()
                    .or_else(|| details["text"].as_str())
                    .unwrap_or("Uncaught exception");
                Some(format!("[exception] {text}"))
            }
            "Page.javascriptDialogOpening" => Some(format!(
                "[dialog] {}",
                params["message"].as_str().unwrap_or_default()
            )),
            "Log.entryAdded" => {
                let entry = &params["entry"];
                Some(format!(
                    "[{}] {} {}",
                    entry["level"].as_str().unwrap_or("info"),
                    entry["text"].as_str().unwrap_or_default(),
                    entry["url"].as_str().unwrap_or_default()
                ))
            }
            "Network.requestWillBeSent" => {
                let id = params["requestId"].as_str().unwrap_or_default().to_string();
                let request = Request {
                    method: params["request"]["method"]
                        .as_str()
                        .unwrap_or_default()
                        .into(),
                    url: params["request"]["url"].as_str().unwrap_or_default().into(),
                    kind: params["type"].as_str().unwrap_or_default().into(),
                    ..Request::default()
                };
                self.requests.push_back((id, request));
                if self.requests.len() > KEPT {
                    self.requests.pop_front();
                }
                None
            }
            "Network.responseReceived" => {
                let id = params["requestId"].as_str().unwrap_or_default();
                if let Some((_, r)) = self.requests.iter_mut().rev().find(|(i, _)| i == id) {
                    r.status = params["response"]["status"].as_u64();
                }
                None
            }
            "Network.loadingFailed" => {
                let id = params["requestId"].as_str().unwrap_or_default();
                if let Some((_, r)) = self.requests.iter_mut().rev().find(|(i, _)| i == id) {
                    r.failed = params["errorText"].as_str().map(str::to_string);
                }
                None
            }
            _ => None,
        };
        if let Some(line) = line {
            self.console.push_back(line);
            if self.console.len() > KEPT {
                self.console.pop_front();
            }
        }
    }

    /// Keeps what `event` says, and answers a dialog the page asks with.
    ///
    /// The page stands still until its dialog is answered, so whoever drives it says yes.
    fn hear(&mut self, wire: &mut Wire, event: &Value) -> Result<(), Error> {
        self.note(event);
        if event["method"] == "Page.javascriptDialogOpening" {
            wire.send("Page.handleJavaScriptDialog", json!({"accept": true}))?;
        }
        Ok(())
    }
}

impl Tab {
    fn connect(address: &Address, target: String) -> Result<Self, Error> {
        Ok(Self {
            wire: Wire::connect(address)?,
            target,
            opener: None,
            notes: Notes::default(),
            recording: None,
            size: DEFAULT_SIZE,
            sized: false,
        })
    }

    /// Reads the events that come in within `wait`.
    pub(crate) fn pump(&mut self, wait: Duration) -> Result<(), Error> {
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if let Some(event) = self.wire.read()? {
                self.notes.hear(&mut self.wire, &event)?;
            }
        }
        Ok(())
    }

    /// Calls `method` and waits for its result, keeping the events that come in meanwhile.
    ///
    /// # Errors
    ///
    /// Returns the browser's error, or one when it does not answer in time.
    pub(crate) fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        let notes = &mut self.notes;
        self.wire
            .call(method, params, &mut |wire, event| notes.hear(wire, event))
    }

    /// Runs `expression` in the page and returns its value.
    ///
    /// # Errors
    ///
    /// Returns the exception the script threw.
    pub(crate) fn eval(&mut self, expression: &str) -> Result<Value, Error> {
        let mut result = self.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "awaitPromise": true, "userGesture": true}),
        )?;
        if let Some(details) = result.get("exceptionDetails") {
            let text = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("The script failed");
            return Err(text.to_string().into());
        }
        Ok(result
            .pointer_mut("/result/value")
            .map(Value::take)
            .unwrap_or_default())
    }

    /// Goes to `url` and waits for the page to load, then returns its title and address.
    ///
    /// # Errors
    ///
    /// Returns an error when the page cannot be reached.
    pub(crate) fn navigate(&mut self, url: &str) -> Result<(String, String), Error> {
        let mut tries = 0;
        loop {
            let error = match self.call("Page.navigate", json!({"url": url})) {
                Ok(result) => result["errorText"]
                    .as_str()
                    .filter(|e| !e.is_empty())
                    .map(str::to_string),
                // The tab is between pages while an aborted navigation is undone.
                Err(e) if tries > 0 && e.to_string().contains(DETACHED) => Some(ABORTED.into()),
                Err(e) => return Err(e),
            };
            match error {
                None => break,
                Some(error) if error == ABORTED && tries < ABORTED_TRIES => {
                    tries += 1;
                    self.pump(ABORTED_WAIT)?;
                }
                Some(error) => return Err(format!("Could not open {url}: {error}").into()),
            }
        }
        self.settle()?;
        self.frame();
        self.where_now()
    }

    /// Waits for the page to finish loading, up to a while.
    pub(crate) fn settle(&mut self) -> Result<(), Error> {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            if self
                .eval("document.readyState")
                .ok()
                .as_ref()
                .and_then(Value::as_str)
                == Some("complete")
            {
                break;
            }
            self.pump(Duration::from_millis(200))?;
        }
        self.pump(Duration::from_millis(300))
    }

    /// The page's title and address.
    pub(crate) fn where_now(&mut self) -> Result<(String, String), Error> {
        let at = self.eval("[document.title, location.href]")?;
        Ok((
            at[0].as_str().unwrap_or_default().to_string(),
            at[1].as_str().unwrap_or_default().to_string(),
        ))
    }

    /// A PNG of the page, the whole length of it with `full`.
    ///
    /// # Errors
    ///
    /// Returns an error when the browser cannot take it.
    pub(crate) fn png(&mut self, full: bool) -> Result<Vec<u8>, Error> {
        let result = self.call(
            "Page.captureScreenshot",
            json!({"format": "png", "captureBeyondViewport": full, "fromSurface": true}),
        )?;
        base64::engine::general_purpose::STANDARD
            .decode(result["data"].as_str().unwrap_or_default())
            .map_err(|e| format!("The screenshot was unreadable: {e}").into())
    }

    /// Takes a picture of the page's region `[x, y, width, height]`, drawn at `scale`.
    pub(crate) fn png_region(&mut self, region: [f64; 4], scale: f64) -> Result<Vec<u8>, Error> {
        let [x, y, width, height] = region;
        let result = self.call(
            "Page.captureScreenshot",
            json!({
                "format": "png",
                "captureBeyondViewport": true,
                "fromSurface": true,
                "clip": {"x": x, "y": y, "width": width, "height": height, "scale": scale},
            }),
        )?;
        base64::engine::general_purpose::STANDARD
            .decode(result["data"].as_str().unwrap_or_default())
            .map_err(|e| format!("The screenshot was unreadable: {e}").into())
    }

    /// Takes a frame of a recording, when one runs.
    pub(crate) fn frame(&mut self) {
        if self.recording.is_some()
            && let Ok(png) = self.png(false)
            && let Some(frames) = self.recording.as_mut()
        {
            super::gif::push_frame(frames, png);
        }
    }

    /// Gives the page a size of its own, as a window of `width` by `height`.
    pub(crate) fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": width, "height": height, "deviceScaleFactor": 1, "mobile": width < 600}),
        )?;
        self.size = (width, height);
        self.sized = true;
        Ok(())
    }

    /// Lets the page fill the room it is shown in, which is `size`.
    pub(crate) fn fit(&mut self, size: (u32, u32)) -> Result<(), Error> {
        // The browser keeps one size per connection, so only the one that set it can clear it.
        self.call("Emulation.clearDeviceMetricsOverride", json!({}))?;
        self.size = size;
        self.sized = false;
        Ok(())
    }

    /// Clicks the page at `x`, `y`.
    pub(crate) fn click_at(&mut self, x: f64, y: f64) -> Result<(), Error> {
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseMoved", "x": x, "y": y}),
        )?;
        for kind in ["mousePressed", "mouseReleased"] {
            self.call(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}),
            )?;
        }
        self.pump(Duration::from_millis(300))?;
        self.frame();
        Ok(())
    }

    /// Types `text` into what has focus.
    pub(crate) fn insert_text(&mut self, text: &str) -> Result<(), Error> {
        self.call("Input.insertText", json!({"text": text}))?;
        self.frame();
        Ok(())
    }

    /// Presses `key`, such as Enter, Tab, Escape or `ArrowDown`.
    pub(crate) fn press(&mut self, key: &str) -> Result<(), Error> {
        let codes: HashMap<&str, (i64, &str)> = HashMap::from([
            ("Enter", (13, "\r")),
            ("Tab", (9, "")),
            ("Escape", (27, "")),
            ("Backspace", (8, "")),
            ("Delete", (46, "")),
            ("ArrowUp", (38, "")),
            ("ArrowDown", (40, "")),
            ("ArrowLeft", (37, "")),
            ("ArrowRight", (39, "")),
            ("PageDown", (34, "")),
            ("PageUp", (33, "")),
            ("Home", (36, "")),
            ("End", (35, "")),
            ("Space", (32, " ")),
        ]);
        let (code, text) = codes.get(key).copied().unwrap_or((0, ""));
        let key_name = if key == "Space" { " " } else { key };
        self.call(
            "Input.dispatchKeyEvent",
            json!({"type": "keyDown", "key": key_name, "windowsVirtualKeyCode": code, "text": text}),
        )?;
        self.call(
            "Input.dispatchKeyEvent",
            json!({"type": "keyUp", "key": key_name, "windowsVirtualKeyCode": code}),
        )?;
        self.pump(Duration::from_millis(300))?;
        self.frame();
        Ok(())
    }
}
