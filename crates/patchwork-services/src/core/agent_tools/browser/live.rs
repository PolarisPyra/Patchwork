//! The live view of a chat's browser: the tab the agent works in, with the person's keys and
//! addresses sent to it and word of where it is sent back.
//!
//! The page itself is not part of this. The browser draws it on a [`Display`], which the canvas
//! puts on the screen and passes the mouse to, at the screen's own pace.
//!
//! A view opens its own debugging connection to the tab, beside the one the browser tools use,
//! so watching never waits on the agent and the agent never waits on the view.

// Rust guideline compliant 2026-10-09

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use patchwork_webview::{Display, View};
use serde_json::{Value, json};

use super::cdp::{ABORTED, ABORTED_TRIES, ABORTED_WAIT, DETACHED};
use super::wire::{self, Address, Speaker};
use super::{Session, open_session, session_for, with_scheme};
use crate::core::Error;

/// How often the view checks which tab the agent works in.
const FOLLOW_EVERY: Duration = Duration::from_millis(800);

/// How soon the view looks for a page that another is opening.
const FOLLOW_SOON: Duration = Duration::from_millis(60);

/// How long a picture of the page may take.
const PICTURE_LIMIT: Duration = Duration::from_secs(10);

/// What a tab shows before it went anywhere.
const BLANK: &str = "about:blank";

/// What the tab shows, as the view last heard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LivePage {
    /// The page's title.
    pub title: String,
    /// The page's address, empty before the tab went anywhere.
    pub url: String,
    /// Whether there is a page to go back to.
    pub can_back: bool,
    /// Whether there is a page to go forward to.
    pub can_forward: bool,
    /// Whether the page is loading.
    pub loading: bool,
}

/// Keys held with another, as the protocol counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a separate key")]
pub struct Modifiers {
    /// Alt or Option.
    pub alt: bool,
    /// Control.
    pub control: bool,
    /// Command or Super.
    pub meta: bool,
    /// Shift.
    pub shift: bool,
}

impl Modifiers {
    fn bits(self) -> u8 {
        u8::from(self.alt)
            | u8::from(self.control) << 1
            | u8::from(self.meta) << 2
            | u8::from(self.shift) << 3
    }
}

/// What the person does to the page, other than with the mouse.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// Goes to an address, or searches for words that are not one.
    Navigate(String),
    /// Shows an address: goes to it unless the tab is already there, so a page the agent is
    /// part way through is not loaded again.
    Show(String),
    /// Goes back a page.
    Back,
    /// Goes forward a page.
    Forward,
    /// Loads the page again.
    Reload,
    /// Stops loading the page.
    Stop,
    /// A key was pressed: its DOM name (`Enter`, `a`), the text it types, and keys held.
    Key {
        key: String,
        text: String,
        modifiers: Modifiers,
    },
    /// Text put in at once, as a paste.
    Text(String),
    /// Copies the page's selected text; it arrives through [`LiveView::take_copied`].
    Copy,
}

/// What the worker waits for.
enum Heard {
    Input(Input),
    /// The page has room for this many CSS pixels.
    Room((u32, u32)),
    /// Someone wants a picture of the page.
    Picture(Sender<Vec<u8>>),
    /// The browser said something over link `link`.
    Message {
        link: u64,
        message: Value,
    },
    /// Link `link` ended.
    Closed {
        link: u64,
    },
    Stop,
}

/// What the worker shares with the view.
#[derive(Debug, Default)]
struct Shared {
    page: LivePage,
    copied: Option<String>,
    error: Option<String>,
}

/// A view of a chat's browser, which ends when it is dropped.
pub struct LiveView {
    tell: Sender<Heard>,
    shared: Arc<Mutex<Shared>>,
    display: Option<Display>,
}

impl std::fmt::Debug for LiveView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveView").finish_non_exhaustive()
    }
}

impl Drop for LiveView {
    fn drop(&mut self) {
        let _ = self.tell.send(Heard::Stop);
    }
}

impl LiveView {
    /// Opens a view of chat `chat_id`'s browser, starting it when the chat has none, and goes
    /// to `url` when one is given.
    ///
    /// `changed` is called from another thread whenever the page or a copy comes in. This waits
    /// for the browser to start, and for a browser tool the agent is running, so call it off
    /// the main thread.
    ///
    /// # Errors
    ///
    /// Returns an error when no browser can start or its tab cannot be reached.
    pub fn open(
        chat_id: &str,
        url: Option<&str>,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let session = session_for(chat_id)?;
        let mut held = session.lock().unwrap_or_else(PoisonError::into_inner);
        held.adopt()?;
        let address = held.current_address()?;
        let opened = held.current_was_opened();
        let watch = held.watch();
        let display = held.display().cloned();
        drop(held);

        let (tell, heard) = mpsc::channel();
        let link = Link::start(&address, 0, &tell)?;
        if let Some(url) = url.filter(|u| !u.trim().is_empty()) {
            let _ = tell.send(Heard::Input(Input::Show(url.to_string())));
        }
        let shared = Arc::new(Mutex::new(Shared::default()));
        let worker = Worker {
            chat_id: chat_id.to_string(),
            link,
            address,
            opened,
            heard,
            tell: tell.clone(),
            shared: Arc::clone(&shared),
            changed: Box::new(changed),
            shown: display.is_some(),
            dialog: false,
            room: None,
            follow_at: Instant::now() + FOLLOW_EVERY,
            retry: None,
            _watch: watch,
        };
        std::thread::Builder::new()
            .name("browser-live".into())
            .spawn(move || worker.run())
            .map_err(|e| format!("Could not start the browser view: {e}"))?;
        Ok(Self {
            tell,
            shared,
            display,
        })
    }

    /// Where the page is drawn, or `None` when the browser has no window to be shown in.
    #[must_use]
    pub fn display(&self) -> Option<&Display> {
        self.display.as_ref()
    }

    /// Gives the page the room it is shown in. A page without a display keeps its own size.
    pub fn resize(&self, view: View) {
        if let Some(display) = &self.display {
            display.resize(view);
            let _ = self.tell.send(Heard::Room((view.width, view.height)));
        }
    }

    /// Sends what the person did to the page.
    pub fn send(&self, input: Input) {
        let _ = self.tell.send(Heard::Input(input));
    }

    /// A PNG of the page as it is shown, or `None` when the browser cannot take one.
    ///
    /// This waits for the browser, so call it off the main thread.
    #[must_use]
    pub fn picture(&self) -> Option<Vec<u8>> {
        let (give, given) = mpsc::channel();
        self.tell.send(Heard::Picture(give)).ok()?;
        given.recv_timeout(PICTURE_LIMIT).ok()
    }

    /// What the tab shows.
    #[must_use]
    pub fn page(&self) -> LivePage {
        self.lock().page.clone()
    }

    /// The text a [`Input::Copy`] copied, once.
    #[must_use]
    pub fn take_copied(&self) -> Option<String> {
        self.lock().copied.take()
    }

    /// Why the view stopped, when it did.
    #[must_use]
    pub fn error(&self) -> Option<String> {
        self.lock().error.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a call's answer is for.
#[derive(Debug)]
enum Asked {
    Nothing,
    History,
    Back,
    Forward,
    Selection,
    Picture(Sender<Vec<u8>>),
    Show(String),
    /// A navigation to `to`, tried `tries` times before.
    Open {
        to: String,
        tries: u32,
    },
}

/// A debugging connection to one tab, whose messages come in as [`Heard`].
struct Link {
    /// Which link of the view this is, as messages of an earlier one can still be on their way.
    number: u64,
    /// A thread of its own hears the answers, until this is dropped.
    speaker: Speaker,
    next: u64,
    asked: Vec<(u64, Asked)>,
    history_changed: bool,
}

impl Link {
    /// Connects to the tab at `address`, turns on its events and asks for its history.
    fn start(address: &Address, number: u64, tell: &Sender<Heard>) -> Result<Self, Error> {
        let (speaker, mut listener) = wire::connect(address, None)?;
        let tell = tell.clone();
        std::thread::Builder::new()
            .name("browser-live-read".into())
            .spawn(move || {
                while let Ok(heard) = listener.next() {
                    if let Some(message) = heard.and_then(|text| serde_json::from_str(&text).ok())
                        && tell
                            .send(Heard::Message {
                                link: number,
                                message,
                            })
                            .is_err()
                    {
                        return;
                    }
                }
                let _ = tell.send(Heard::Closed { link: number });
            })
            .map_err(|e| format!("Could not listen to the browser: {e}"))?;
        let mut link = Self {
            number,
            speaker,
            next: 0,
            asked: Vec::new(),
            history_changed: false,
        };
        link.send("Page.enable", json!({}), Asked::Nothing);
        link.send("Page.getNavigationHistory", json!({}), Asked::History);
        Ok(link)
    }

    /// Frame events arrive in bursts. Keep one history query in flight and
    /// refresh once more if a later event could have changed its answer.
    fn refresh_history(&mut self) {
        if self.asked.iter().any(|(_, a)| matches!(a, Asked::History)) {
            self.history_changed = true;
        } else {
            self.send("Page.getNavigationHistory", json!({}), Asked::History);
        }
    }

    /// Sends `method` without waiting; its answer is read later as `asked`.
    ///
    /// When the link has ended the reader says so, so a failure here needs no word of its own.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "callers build the parameters inline with json!"
    )]
    fn send(&mut self, method: &str, params: Value, asked: Asked) {
        self.next += 1;
        if !matches!(asked, Asked::Nothing) {
            self.asked.push((self.next, asked));
        }
        if let Err(error) = self
            .speaker
            .send(json!({"id": self.next, "method": method, "params": params}).to_string())
        {
            log::debug!("the browser did not take {method}: {error}");
        }
    }
}

/// The thread that keeps one view.
struct Worker {
    chat_id: String,
    link: Link,
    address: Address,
    /// Whether another tab that is still there opened this one.
    opened: bool,
    heard: Receiver<Heard>,
    tell: Sender<Heard>,
    shared: Arc<Mutex<Shared>>,
    changed: Box<dyn Fn() + Send + Sync>,
    /// Whether the page is on a display, where the person sees and answers its dialogs.
    shown: bool,
    /// Whether the page stands still behind a dialog.
    dialog: bool,
    /// The room the page was given, until it was passed on.
    room: Option<(u32, u32)>,
    follow_at: Instant,
    /// A navigation the browser aborted, to try again: when, where and how many tries so far.
    retry: Option<(Instant, String, u32)>,
    /// Counts this view among those watching the browser.
    _watch: Arc<()>,
}

impl Worker {
    fn run(mut self) {
        if let Err(e) = self.serve() {
            self.shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .error = Some(e.to_string());
            (self.changed)();
        }
    }

    fn serve(&mut self) -> Result<(), Error> {
        loop {
            let due = match &self.retry {
                Some((at, _, _)) => self.follow_at.min(*at),
                None => self.follow_at,
            };
            match self
                .heard
                .recv_timeout(due.saturating_duration_since(Instant::now()))
            {
                Ok(Heard::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(Heard::Input(input)) => self.apply(&input),
                Ok(Heard::Room(size)) => {
                    self.room = Some(size);
                    self.follow()?;
                }
                Ok(Heard::Picture(give)) => self.link.send(
                    "Page.captureScreenshot",
                    json!({"format": "png"}),
                    Asked::Picture(give),
                ),
                Ok(Heard::Message { link, message }) if link == self.link.number => {
                    self.on_message(&message)?;
                }
                Ok(Heard::Closed { link }) if link == self.link.number => self.recover()?,
                // What an earlier link still had to say, or nothing until something is due.
                Ok(Heard::Message { .. } | Heard::Closed { .. })
                | Err(RecvTimeoutError::Timeout) => {}
            }
            if self
                .retry
                .as_ref()
                .is_some_and(|(at, _, _)| Instant::now() >= *at)
                && let Some((_, to, tries)) = self.retry.take()
            {
                self.go(to, tries);
            }
            if Instant::now() >= self.follow_at {
                self.follow()?;
            }
        }
    }

    /// Goes to `to`, which was tried `tries` times before.
    fn go(&mut self, to: String, tries: u32) {
        self.link.send(
            "Page.navigate",
            json!({"url": &to}),
            Asked::Open { to, tries },
        );
    }

    fn apply(&mut self, input: &Input) {
        if matches!(input, Input::Navigate(_) | Input::Show(_)) {
            // The person asked for somewhere else.
            self.retry = None;
        }
        if self.dialog
            && let Input::Key { key, .. } = input
        {
            // The page takes no keys now. The dialog does, though none from here.
            if let Some(accept) = match key.as_str() {
                "Enter" => Some(true),
                "Escape" => Some(false),
                _ => None,
            } {
                self.answer_dialog(accept);
            }
            return;
        }
        let link = &mut self.link;
        match input {
            Input::Navigate(to) => self.go(address_for(to), 0),
            Input::Show(to) => link.send(
                "Page.getNavigationHistory",
                json!({}),
                Asked::Show(address_for(to)),
            ),
            Input::Back => link.send("Page.getNavigationHistory", json!({}), Asked::Back),
            Input::Forward => link.send("Page.getNavigationHistory", json!({}), Asked::Forward),
            Input::Reload => link.send("Page.reload", json!({}), Asked::Nothing),
            Input::Stop => link.send("Page.stopLoading", json!({}), Asked::Nothing),
            Input::Key {
                key,
                text,
                modifiers,
            } => {
                let (code, vk) = key_code(key);
                let mut down = json!({
                    "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" },
                    "key": key,
                    "code": code,
                    "windowsVirtualKeyCode": vk,
                    "modifiers": modifiers.bits(),
                });
                if !text.is_empty() {
                    down["text"] = Value::from(text.as_str());
                }
                if let Some(command) = editing_command(key, *modifiers) {
                    down["commands"] = json!([command]);
                }
                link.send("Input.dispatchKeyEvent", down, Asked::Nothing);
                link.send(
                    "Input.dispatchKeyEvent",
                    json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": modifiers.bits()}),
                    Asked::Nothing,
                );
            }
            Input::Text(text) => {
                link.send("Input.insertText", json!({"text": text}), Asked::Nothing);
            }
            Input::Copy => link.send(
                "Runtime.evaluate",
                json!({"expression": "String(getSelection())", "returnByValue": true}),
                Asked::Selection,
            ),
        }
    }

    /// Answers the dialog the page stands still behind.
    fn answer_dialog(&mut self, accept: bool) {
        self.link.send(
            "Page.handleJavaScriptDialog",
            json!({"accept": accept}),
            Asked::Nothing,
        );
    }

    fn on_message(&mut self, message: &Value) -> Result<(), Error> {
        if let Some(id) = message["id"].as_u64() {
            if let Some(error) = message.get("error") {
                return self.on_answer(id, &json!({"errorText": error["message"]}));
            }
            return self.on_answer(id, &message["result"]);
        }
        let params = &message["params"];
        match message["method"].as_str().unwrap_or_default() {
            "Page.frameStartedLoading" | "Page.frameStoppedLoading"
                if params["frameId"].as_str().is_some() =>
            {
                let loading = message["method"] == "Page.frameStartedLoading";
                self.set_loading(loading);
                self.link.refresh_history();
            }
            "Page.frameNavigated" | "Page.navigatedWithinDocument" | "Page.loadEventFired" => {
                self.link.refresh_history();
            }
            "Page.windowOpen" => {
                self.follow_at = self.follow_at.min(Instant::now() + FOLLOW_SOON);
            }
            "Page.javascriptDialogOpening" => {
                if self.shown {
                    self.dialog = true;
                } else {
                    // Nobody can see it, and the page stands still until it is answered.
                    self.answer_dialog(true);
                }
            }
            "Page.javascriptDialogClosed" => self.dialog = false,
            _ => {}
        }
        Ok(())
    }

    fn set_loading(&self, loading: bool) {
        self.show(|page| std::mem::replace(&mut page.loading, loading) != loading);
    }

    /// Changes what the view says of the page, and tells when that made a difference.
    fn show(&self, change: impl FnOnce(&mut LivePage) -> bool) {
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = change(&mut shared.page);
        drop(shared);
        if changed {
            (self.changed)();
        }
    }

    fn on_answer(&mut self, id: u64, result: &Value) -> Result<(), Error> {
        let Some(at) = self.link.asked.iter().position(|(i, _)| *i == id) else {
            return Ok(());
        };
        let (_, asked) = self.link.asked.remove(at);
        match asked {
            Asked::Nothing => {}
            Asked::Picture(give) => {
                let picture = base64::engine::general_purpose::STANDARD
                    .decode(result["data"].as_str().unwrap_or_default())
                    .ok()
                    .filter(|png| !png.is_empty());
                // Without a picture the one who waits hears that none is coming.
                if let Some(png) = picture {
                    let _ = give.send(png);
                }
            }
            Asked::History => {
                if std::mem::take(&mut self.link.history_changed) {
                    self.link.refresh_history();
                }
                let history = History::of(result);
                let Some(entry) = history.entries.get(history.current) else {
                    return Ok(());
                };
                let text = |key: &str| entry[key].as_str().unwrap_or_default();
                let (title, url) = if entry["url"] == BLANK {
                    ("", "")
                } else {
                    (text("title"), text("url"))
                };
                let back = self.opened || history.back().is_some();
                let forward = history.forward().is_some();
                self.show(|page| {
                    if page.title == title
                        && page.url == url
                        && page.can_back == back
                        && page.can_forward == forward
                    {
                        return false;
                    }
                    title.clone_into(&mut page.title);
                    url.clone_into(&mut page.url);
                    page.can_back = back;
                    page.can_forward = forward;
                    true
                });
            }
            Asked::Show(to) => {
                let history = History::of(result);
                let here = history.entries.get(history.current);
                if here.is_none_or(|entry| entry["url"] != to) {
                    self.go(to, 0);
                }
            }
            Asked::Open { to, tries } => {
                let error = result["errorText"].as_str().unwrap_or_default();
                // Right after an abort the tab is between pages for a moment.
                let aborted = error == ABORTED || (tries > 0 && error == DETACHED);
                if aborted && tries < ABORTED_TRIES {
                    self.retry = Some((Instant::now() + ABORTED_WAIT, to, tries + 1));
                }
            }
            Asked::Back => match History::of(result).back() {
                Some(entry) => self.go_to_entry(entry),
                None if self.opened => self.leave()?,
                None => {}
            },
            Asked::Forward => {
                if let Some(entry) = History::of(result).forward() {
                    self.go_to_entry(entry);
                }
            }
            Asked::Selection => {
                let text = result["result"]["value"].as_str().unwrap_or_default();
                if !text.is_empty() {
                    self.shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .copied = Some(text.to_string());
                    (self.changed)();
                }
            }
        }
        Ok(())
    }

    fn go_to_entry(&mut self, entry: &Value) {
        self.link.send(
            "Page.navigateToHistoryEntry",
            json!({"entryId": entry["id"]}),
            Asked::Nothing,
        );
    }

    /// Closes the tab and goes back to the one that opened it.
    fn leave(&mut self) -> Result<(), Error> {
        let session = open_session(&self.chat_id).ok_or(GONE)?;
        session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .close_current();
        self.follow()
    }

    /// Goes on after the link ended, with the tab that is current now when the page closed.
    fn recover(&mut self) -> Result<(), Error> {
        let session = open_session(&self.chat_id).ok_or(GONE)?;
        let mut session = session.lock().unwrap_or_else(PoisonError::into_inner);
        session.adopt().map_err(|error| gone(&error))?;
        self.join(&mut session)
    }

    /// Moves the view to the tab the agent works in when it changed tabs, and keeps the browser
    /// from being closed as idle while it is watched.
    fn follow(&mut self) -> Result<(), Error> {
        self.follow_at = Instant::now() + FOLLOW_EVERY;
        let session = open_session(&self.chat_id).ok_or(GONE)?;
        // The agent holds the browser while a tool runs; the view looks again later.
        let Ok(mut session) = session.try_lock() else {
            if self.room.is_some() {
                self.follow_at = Instant::now() + FOLLOW_SOON;
            }
            return Ok(());
        };
        session.touch();
        session.adopt().map_err(|error| gone(&error))?;
        if let Some(size) = self.room.take()
            && let Err(error) = session.fit(size)
        {
            // The tab closed in between. Whichever is next takes the size.
            log::debug!("a page could not be fitted to its room: {error}");
            self.room = Some(size);
        }
        match session.current_target() {
            Some(target) if !self.address.is_of(target) => self.join(&mut session),
            _ => Ok(()),
        }
    }

    /// Links the view to the tab that is current in `session`, in place of the one before.
    fn join(&mut self, session: &mut Session) -> Result<(), Error> {
        self.address = session.current_address()?;
        self.opened = session.current_was_opened();
        // Answers to the old link never come.
        self.link = Link::start(&self.address, self.link.number + 1, &self.tell)?;
        self.retry = None;
        self.dialog = false;
        self.set_loading(false);
        Ok(())
    }
}

/// What the view says when its browser ended.
const GONE: &str = "The browser closed.";

/// What the view says when the browser stopped answering with `error`.
fn gone(error: &Error) -> Error {
    log::debug!("the browser stopped answering: {error}");
    GONE.into()
}

/// A tab's history, as the browser tells it.
struct History<'a> {
    entries: &'a [Value],
    current: usize,
}

impl<'a> History<'a> {
    fn of(result: &'a Value) -> Self {
        Self {
            entries: result["entries"].as_array().map_or(&[], Vec::as_slice),
            current: result["currentIndex"]
                .as_u64()
                .and_then(|at| usize::try_from(at).ok())
                .unwrap_or(0),
        }
    }

    /// The page before, unless it is only the blank one the tab started with.
    fn back(&self) -> Option<&'a Value> {
        let before = self.current.checked_sub(1)?;
        self.entries
            .get(before)
            .filter(|entry| before > 0 || entry["url"] != BLANK)
    }

    /// The page after.
    fn forward(&self) -> Option<&'a Value> {
        self.entries.get(self.current + 1)
    }
}

/// `typed` as an address to open: an address as it is, with `https://` when it has no scheme,
/// or else a search for the words.
#[must_use]
pub fn address_for(typed: &str) -> String {
    let typed = typed.trim();
    // A page written inline keeps its spaces; it is an address all the same.
    if ["about:", "data:", "file:", "http://", "https://"]
        .iter()
        .any(|scheme| typed.starts_with(scheme))
    {
        return typed.to_string();
    }
    let looks_like_address = !typed.contains(char::is_whitespace)
        && (typed.contains("://") || typed.contains('.') || typed.starts_with("localhost"));
    if looks_like_address {
        with_scheme(typed)
    } else {
        let words: String = typed
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    char::from(b).to_string()
                }
                b' ' => "+".to_string(),
                b => format!("%{b:02X}"),
            })
            .collect();
        format!("https://duckduckgo.com/?q={words}")
    }
}

/// The DOM code and the key code of the key named `key`.
fn key_code(key: &str) -> (String, i64) {
    let named = match key {
        "Enter" => Some(("Enter", 13)),
        "Tab" => Some(("Tab", 9)),
        "Escape" => Some(("Escape", 27)),
        "Backspace" => Some(("Backspace", 8)),
        "Delete" => Some(("Delete", 46)),
        "ArrowUp" => Some(("ArrowUp", 38)),
        "ArrowDown" => Some(("ArrowDown", 40)),
        "ArrowLeft" => Some(("ArrowLeft", 37)),
        "ArrowRight" => Some(("ArrowRight", 39)),
        "PageUp" => Some(("PageUp", 33)),
        "PageDown" => Some(("PageDown", 34)),
        "Home" => Some(("Home", 36)),
        "End" => Some(("End", 35)),
        " " => Some(("Space", 32)),
        _ => None,
    };
    if let Some((code, vk)) = named {
        return (code.to_string(), vk);
    }
    match key.chars().next() {
        Some(c) if key.chars().count() == 1 && c.is_ascii_alphabetic() => (
            format!("Key{}", c.to_ascii_uppercase()),
            i64::from(u32::from(c.to_ascii_uppercase())),
        ),
        Some(c) if key.chars().count() == 1 && c.is_ascii_digit() => {
            (format!("Digit{c}"), i64::from(u32::from(c)))
        }
        _ => (String::new(), 0),
    }
}

/// The editing command a shortcut runs, which a page without a window's menus does not run on
/// its own.
fn editing_command(key: &str, held: Modifiers) -> Option<&'static str> {
    if !(held.control || held.meta) || held.alt {
        return None;
    }
    Some(match (key.to_ascii_lowercase().as_str(), held.shift) {
        ("a", false) => "selectAll",
        ("z", false) => "undo",
        ("z", true) | ("y", false) => "redo",
        ("x", false) => "cut",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Closes a test chat's browser when the test ends, passed or failed.
    struct Closes(&'static str);

    impl Drop for Closes {
        fn drop(&mut self) {
            super::super::end_session(self.0);
        }
    }

    /// A view of a real page reads its title and takes its picture.
    #[test]
    #[ignore = "starts a real browser"]
    fn views_a_page() {
        let _closes = Closes("live-test");
        let (tell, told) = mpsc::channel();
        let view = LiveView::open(
            "live-test",
            Some("data:text/html,<title>Live check</title><h1>Hi</h1>"),
            move || {
                let _ = tell.send(());
            },
        )
        .expect("the browser opens");
        let deadline = Instant::now() + Duration::from_secs(20);
        while view.page().title != "Live check" && Instant::now() < deadline {
            let _ = told.recv_timeout(Duration::from_millis(200));
        }
        assert_eq!(view.page().title, "Live check");
        assert!(!view.page().can_back, "the blank page is not one to go to");
        let picture = view.picture().expect("a picture");
        let picture = image::load_from_memory(&picture).expect("a whole picture");
        assert_eq!((picture.width(), picture.height()), (1280, 800));
        assert_eq!(view.error(), None);
    }

    /// A view opened on an address beside a preview tab, as the Open preview link opens it,
    /// shows that address, every time.
    #[test]
    #[ignore = "starts a real browser"]
    fn shows_an_address_beside_a_preview_tab() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let url = format!(
            "http://127.0.0.1:{}/",
            listener.local_addr().expect("an address").port()
        );
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut asked = [0_u8; 2048];
                let _ = stream.read(&mut asked);
                let body = "<title>Shown</title><h1>Shown</h1>";
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        for round in 0..5 {
            let chat = format!("live-show-test-{round}");
            let _closes = Closes(Box::leak(chat.clone().into_boxed_str()));
            session_for(&chat)
                .expect("the browser opens")
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .tab("preview:site")
                .expect("the preview tab opens")
                .navigate(&url)
                .expect("the preview loads");
            let view = LiveView::open(&chat, Some(&url), || {}).expect("the view opens");
            let deadline = Instant::now() + Duration::from_secs(10);
            while view.page().title != "Shown" && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
            }
            assert_eq!(
                view.page().title,
                "Shown",
                "round {round}: {:?}",
                view.page()
            );
        }
    }

    #[test]
    fn typed_addresses_and_searches() {
        assert_eq!(address_for("example.com"), "https://example.com");
        assert_eq!(address_for("localhost:5173"), "http://localhost:5173");
        assert_eq!(address_for("http://a.b/c"), "http://a.b/c");
        assert_eq!(
            address_for("rust gpui"),
            "https://duckduckgo.com/?q=rust+gpui"
        );
        assert_eq!(address_for("a&b"), "https://duckduckgo.com/?q=a%26b");
        assert_eq!(
            address_for("data:text/html,<p>a b</p>"),
            "data:text/html,<p>a b</p>"
        );
    }

    #[test]
    fn keys_and_shortcuts() {
        assert_eq!(key_code("Enter"), ("Enter".into(), 13));
        assert_eq!(key_code("q"), ("KeyQ".into(), 81));
        assert_eq!(key_code("7"), ("Digit7".into(), 55));
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert_eq!(editing_command("a", control), Some("selectAll"));
        assert_eq!(editing_command("a", Modifiers::default()), None);
        assert_eq!(control.bits(), 2);
    }
}
