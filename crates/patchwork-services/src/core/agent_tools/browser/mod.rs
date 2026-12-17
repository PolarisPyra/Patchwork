//! The browser tools: a browser of the chat's own that the agent reads, clicks, fills in and
//! photographs, with its console and network kept per tab.
//!
//! The canvas shows the same browser (see [`live`]), so the person can watch and take over.
//!
//! The preview tools (see `super::preview`) drive tabs of the same browser.

// Rust guideline compliant 2026-10-09

pub(crate) mod cdp;
mod gif;
pub mod live;
mod profile;
mod wire;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use patchwork_domain::chats::{CardAction, CardKind, ToolCard};
use patchwork_webview::Display;
use serde_json::{Value, json};

use super::{Cx, number, open, required, row, spec, text};
use crate::core::Error;
use cdp::{Browser, Tab};
use wire::Address;

pub(super) const NAVIGATE: &str = "browser_navigate";
pub(super) const TABS: &str = "browser_tabs";
pub(super) const PAGE_TEXT: &str = "browser_get_page_text";
pub(super) const READ_PAGE: &str = "browser_read_page";
pub(super) const FIND: &str = "browser_find";
pub(super) const CLICK: &str = "browser_click";
pub(super) const FORM_INPUT: &str = "browser_form_input";
pub(super) const TYPE: &str = "browser_type";
pub(super) const KEY: &str = "browser_press_key";
pub(super) const SCROLL: &str = "browser_scroll";
pub(super) const JAVASCRIPT: &str = "browser_javascript";
pub(super) const SCREENSHOT: &str = "browser_screenshot";
pub(super) const CONSOLE: &str = "browser_read_console_messages";
pub(super) const NETWORK: &str = "browser_read_network_requests";
pub(super) const GIF: &str = "browser_gif_creator";
pub(super) const RESIZE: &str = "browser_resize";
pub(super) const BOOKMARKS: &str = "browser_bookmarks";
pub(super) const CLOSE: &str = "browser_close";
pub(super) const UPLOAD: &str = "browser_file_upload";

/// How long a chat's browser stays open unused.
const IDLE_LIMIT: Duration = Duration::from_secs(20 * 60);

/// The most characters of page text returned at once.
const TEXT_LIMIT: usize = 40_000;

/// A chat's browser and its tabs.
pub(crate) struct Session {
    browser: Browser,
    #[cfg(test)]
    _profiles: tempfile::TempDir,
    /// Tabs by name: `tab1`, `tab2`, … for the browser tools, `preview:<id>` for previews.
    tabs: Vec<(String, Tab)>,
    current: String,
    used: Instant,
    made: u32,
    /// The page in front of the browser's window, when known.
    front: Option<String>,
    /// The size of the room the browser's pages are shown in.
    room: (u32, u32),
    /// Held by each view of the browser.
    watch: Arc<()>,
}

impl Session {
    fn launch() -> Result<Self, Error> {
        #[cfg(test)]
        let profiles = tempfile::tempdir().map_err(|e| format!("Browser test folder: {e}"))?;
        #[cfg(test)]
        let browser = Browser::launch(profiles.path())?;
        #[cfg(not(test))]
        let browser = Browser::launch(&crate::core::system::dirs().cache.join("browsers"))?;
        Ok(Self {
            #[cfg(test)]
            _profiles: profiles,
            browser,
            tabs: Vec::new(),
            current: "tab1".into(),
            used: Instant::now(),
            made: 1,
            front: None,
            room: cdp::DEFAULT_SIZE,
            watch: Arc::new(()),
        })
    }

    /// The tab named `name`, opened when there is none, and in front.
    ///
    /// While someone watches the browser, the tab they watch stays in front.
    pub(crate) fn tab(&mut self, name: &str) -> Result<&mut Tab, Error> {
        let watched = Arc::strong_count(&self.watch) > 1;
        let behind = watched && name != self.current && self.has(&self.current);
        if !self.has(name) {
            let mut tab = self.browser.open_tab(self.tabs.is_empty(), behind)?;
            if !tab.sized {
                tab.size = self.room;
            }
            if !behind {
                self.front = Some(tab.target.clone());
            }
            self.tabs.push((name.to_string(), tab));
        }
        let tab = self
            .tabs
            .iter_mut()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t)
            .ok_or("The tab is gone")?;
        if !behind && self.front.as_ref() != Some(&tab.target) {
            self.browser.raise(&tab.target)?;
            self.front = Some(tab.target.clone());
        }
        Ok(tab)
    }

    /// The tab the browser tools act on.
    pub(crate) fn current(&mut self) -> Result<&mut Tab, Error> {
        let name = self.current.clone();
        self.tab(&name)
    }

    /// Where the tab the browser tools act on is reached, opening it when there is none.
    pub(crate) fn current_address(&mut self) -> Result<Address, Error> {
        let target = self.current()?.target.clone();
        Ok(self.browser.address(&target))
    }

    /// Whether the tab the browser tools act on was opened by another that is still there.
    pub(crate) fn current_was_opened(&self) -> bool {
        self.tabs
            .iter()
            .find(|(n, _)| *n == self.current)
            .and_then(|(_, tab)| tab.opener.as_ref())
            .is_some_and(|opener| self.tabs.iter().any(|(_, t)| t.target == *opener))
    }

    /// The target of the tab the browser tools act on, when it is open.
    pub(crate) fn current_target(&self) -> Option<&str> {
        self.tabs
            .iter()
            .find(|(n, _)| *n == self.current)
            .map(|(_, t)| t.target.as_str())
    }

    /// Marks the browser as in use, so it is not closed as idle.
    pub(crate) fn touch(&mut self) {
        self.used = Instant::now();
    }

    /// Whether the tab `name` is open.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.tabs.iter().any(|(n, _)| n == name)
    }

    /// Where the browser's pages are drawn, or `None` for a headless browser.
    pub(crate) fn display(&self) -> Option<&Display> {
        self.browser.display()
    }

    /// Counts as a view of the browser for as long as what it gives is held.
    pub(crate) fn watch(&self) -> Arc<()> {
        Arc::clone(&self.watch)
    }

    /// Takes in that pages now have `size` CSS pixels of room, and has the one watched fill it.
    ///
    /// Any size the agent gave that page ends with this.
    pub(crate) fn fit(&mut self, size: (u32, u32)) -> Result<(), Error> {
        self.room = size;
        for (name, tab) in &mut self.tabs {
            if *name == self.current {
                tab.fit(size)?;
            } else if !tab.sized {
                tab.size = size;
            }
        }
        Ok(())
    }

    /// Takes in the pages that opened or closed on their own: one a page opened becomes the
    /// current tab, and when it closes the tab it came from is current again.
    ///
    /// # Errors
    ///
    /// Returns an error when the browser is gone.
    pub(crate) fn adopt(&mut self) -> Result<(), Error> {
        if self.tabs.is_empty() {
            return Ok(());
        }
        let pages = self.browser.pages()?;
        let open = |target: &str| pages.iter().any(|page| page.id == target);
        if self.front.as_deref().is_some_and(|front| !open(front)) {
            self.front = None;
        }
        let gone = self
            .tabs
            .extract_if(.., |(_, tab)| !open(&tab.target))
            .collect::<Vec<_>>();
        if let Some((_, tab)) = gone.into_iter().find(|(name, _)| *name == self.current) {
            self.current = self.instead_of(&tab);
        }
        for page in pages {
            if self.tabs.iter().any(|(_, tab)| tab.target == page.id) {
                continue;
            }
            let mut tab = match self.browser.join(page.id) {
                Ok(tab) => tab,
                // It can close again before it is reached.
                Err(error) => {
                    log::debug!("a page that just opened could not be reached: {error}");
                    continue;
                }
            };
            if !tab.sized {
                tab.size = self.room;
            }
            tab.opener = page.opener;
            self.made += 1;
            self.current = format!("tab{}", self.made);
            // The browser itself decides whether a page opens in front, so this is asked for.
            self.front = None;
            self.tabs.push((self.current.clone(), tab));
        }
        Ok(())
    }

    /// The tab to act on once `closed` is gone: the one it came from, or else the first.
    fn instead_of(&self, closed: &Tab) -> String {
        self.tabs
            .iter()
            .find(|(_, tab)| Some(&tab.target) == closed.opener.as_ref())
            .or_else(|| self.tabs.iter().find(|(name, _)| name.starts_with("tab")))
            .map_or_else(|| "tab1".into(), |(name, _)| name.clone())
    }

    /// Closes the tab `name`.
    pub(crate) fn close(&mut self, name: &str) {
        let Some(at) = self.tabs.iter().position(|(n, _)| n == name) else {
            return;
        };
        let (_, mut tab) = self.tabs.remove(at);
        if self.tabs.is_empty() {
            // The browser ends with its last page, so that one is emptied for the next tab.
            if let Err(error) = tab
                .navigate("about:blank")
                .and_then(|_| tab.call("Page.resetNavigationHistory", json!({})))
            {
                log::debug!("the browser's last page could not be emptied: {error}");
            }
        } else {
            self.browser.close_page(&tab.target);
            if self.front.as_ref() == Some(&tab.target) {
                self.front = None;
            }
        }
        if self.current == name {
            self.current = self.instead_of(&tab);
        }
    }

    /// Closes the tab the browser tools act on and goes back to the one that opened it.
    pub(crate) fn close_current(&mut self) {
        let current = self.current.clone();
        self.close(&current);
    }
}

type Sessions = Mutex<HashMap<String, Arc<Mutex<Session>>>>;

fn sessions() -> &'static Sessions {
    static SESSIONS: OnceLock<Sessions> = OnceLock::new();
    SESSIONS.get_or_init(|| {
        // Without the reaper an idle browser stays open until Patchwork quits and calls
        // `end_all_sessions`.
        let _reaper = std::thread::Builder::new()
            .name("browser-reaper".into())
            .spawn(|| {
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                    let idle: Vec<String> = sessions()
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .iter()
                        .filter(|(_, s)| s.try_lock().is_ok_and(|s| s.used.elapsed() > IDLE_LIMIT))
                        .map(|(id, _)| id.clone())
                        .collect();
                    let mut all = sessions().lock().unwrap_or_else(PoisonError::into_inner);
                    for id in idle {
                        all.remove(&id);
                    }
                }
            });
        Mutex::new(HashMap::new())
    })
}

/// Runs `f` on the chat's browser, which is started when it has none.
///
/// # Errors
///
/// Returns an error when no browser can start, or what `f` returns.
pub(crate) fn with_session<T>(
    cx: &Cx<'_>,
    f: impl FnOnce(&mut Session) -> Result<T, Error>,
) -> Result<T, Error> {
    let session = session_for(&cx.chat.id)?;
    let mut guard: MutexGuard<'_, Session> = session.lock().unwrap_or_else(PoisonError::into_inner);
    guard.used = Instant::now();
    let result = guard.adopt().and_then(|()| f(&mut guard));
    if let Err(e) = &result
        && e.to_string().contains("tab closed")
        && !guard.browser.alive()
    {
        // The browser went away; start a new one next time.
        drop(guard);
        sessions()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&cx.chat.id);
    }
    result
}

/// The browser of chat `chat_id`, started when it has none.
///
/// # Errors
///
/// Returns an error when no browser can start.
pub(crate) fn session_for(chat_id: &str) -> Result<Arc<Mutex<Session>>, Error> {
    let mut all = sessions().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(s) = all.get(chat_id) {
        // A browser that crashed or was ended from outside is replaced. One that is busy runs.
        let ended = match s.try_lock() {
            Ok(mut held) => !held.browser.alive(),
            Err(TryLockError::Poisoned(poisoned)) => !poisoned.into_inner().browser.alive(),
            Err(TryLockError::WouldBlock) => false,
        };
        if !ended {
            return Ok(Arc::clone(s));
        }
    }
    let session = Arc::new(Mutex::new(Session::launch()?));
    all.insert(chat_id.to_string(), Arc::clone(&session));
    Ok(session)
}

/// The browser of chat `chat_id` when it has one, without starting it.
pub(crate) fn open_session(chat_id: &str) -> Option<Arc<Mutex<Session>>> {
    sessions()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(chat_id)
        .cloned()
}

/// Closes the chat's browser.
pub(crate) fn end_session(chat_id: &str) -> bool {
    sessions()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(chat_id)
        .is_some()
}

/// Closes every chat's browser, for quitting the app.
///
/// The sessions live in a static, which is never dropped, so without this each browser would
/// outlive Patchwork. A browser busy with a tool call gets two seconds to finish it.
pub(crate) fn end_all_sessions() {
    let all: Vec<Arc<Mutex<Session>>> = sessions()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain()
        .map(|(_, session)| session)
        .collect();
    for session in all {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match session.try_lock() {
                Ok(mut held) => break held.browser.stop(),
                Err(TryLockError::Poisoned(poisoned)) => {
                    break poisoned.into_inner().browser.stop();
                }
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(TryLockError::WouldBlock) => {
                    log::warn!("a browser busy with a tool call was left running at quit");
                    break;
                }
            }
        }
    }
}

/// A script that finds an element by a reference from a snapshot (`e12`), a CSS selector, or
/// its visible text, and calls `then(el)`.
fn on_element(target: &str, then: &str) -> String {
    format!(
        r#"(() => {{
  const t = {target};
  let el = /^e\d+$/.test(t) ? document.querySelector('[data-pw-ref="' + t + '"]') : null;
  if (!el) {{ try {{ el = document.querySelector(t); }} catch (_) {{}} }}
  if (!el) {{
    const want = t.trim().toLowerCase();
    const all = document.querySelectorAll('a,button,input,select,textarea,label,summary,[role],[contenteditable=true]');
    const said = e => (e.innerText || e.value || e.getAttribute('aria-label') || e.getAttribute('placeholder') || e.getAttribute('title') || '').trim().toLowerCase();
    for (const candidate of all) {{
      const name = said(candidate);
      if (name === want) {{ el = candidate; break; }}
      if (!el && name.includes(want)) el = candidate;
    }}
  }}
  if (!el && /^e\d+$/.test(t)) throw new Error('The reference ' + t + ' is from before the page changed; read the page again for fresh references');
  if (!el) throw new Error('Nothing on the page matches ' + t);
  return ({then})(el);
}})()"#,
        target = Value::from(target),
    )
}

/// The script that lists what a person sees and can use on the page, each with a reference the
/// other tools take.
const SNAPSHOT: &str = r#"(() => {
  const out = [], pending = [];
  const seen = e => { const r = e.getBoundingClientRect(); const s = getComputedStyle(e); return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none'; };
  const roleOf = e => e.getAttribute('role') || ({A: 'link', BUTTON: 'button', SELECT: 'select', TEXTAREA: 'textbox', SUMMARY: 'button', IMG: 'image', H1: 'heading', H2: 'heading', H3: 'heading', H4: 'heading', LI: 'item', P: 'text', LABEL: 'label'})[e.tagName] || (e.tagName === 'INPUT' ? (['checkbox','radio','submit','button'].includes(e.type) ? e.type : 'textbox') : e.tagName.toLowerCase());
  const nameOf = e => (e.getAttribute('aria-label') || e.getAttribute('alt') || e.getAttribute('placeholder') || e.innerText || e.value || e.getAttribute('title') || e.getAttribute('name') || '').replace(/\s+/g, ' ').trim().slice(0, 100);
  window.__pwRef = window.__pwRef || 0;
  for (const e of document.querySelectorAll('h1,h2,h3,h4,a,button,input,select,textarea,summary,label,img[alt],p,li,[role=button],[role=link],[role=checkbox],[role=tab],[role=menuitem],[role=switch],[contenteditable=true]')) {
    if (out.length >= 400) break;
    if (!seen(e)) continue;
    let ref = e.getAttribute('data-pw-ref');
    if (!ref) { ref = 'e' + (++window.__pwRef); pending.push([e, ref]); }
    const role = roleOf(e);
    let line = ref + ' ' + role + ' "' + nameOf(e) + '"';
    if (e.tagName === 'INPUT' || e.tagName === 'TEXTAREA' || e.tagName === 'SELECT') {
      if (e.type === 'checkbox' || e.type === 'radio') line += e.checked ? ' checked' : ' unchecked';
      else if (e.value) line += ' value="' + String(e.value).slice(0, 60) + '"';
    }
    if (e.tagName === 'A' && e.href) line += ' -> ' + e.href;
    if (e.disabled) line += ' disabled';
    out.push(line);
  }
  // Finish layout reads before mutating attributes that can invalidate style.
  for (const [e, ref] of pending) e.setAttribute('data-pw-ref', ref);
  return document.title + '\n' + location.href + '\n\n' + out.join('\n');
})()"#;

/// The script body that sets a field to `v` the way typing would.
const SET_VALUE: &str = r"el => {
  const v = VALUE;
  el.scrollIntoView({block: 'center'});
  el.focus();
  if (el.tagName === 'SELECT') {
    const o = [...el.options].find(o => o.value == v || o.text.trim() == String(v).trim());
    el.value = o ? o.value : v;
  } else if (el.type === 'checkbox' || el.type === 'radio') {
    el.checked = v === true || v === 'true' || v === 'on' || v === 'checked';
  } else if (el.isContentEditable) {
    el.textContent = v;
  } else {
    const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, v);
  }
  el.dispatchEvent(new Event('input', {bubbles: true}));
  el.dispatchEvent(new Event('change', {bubbles: true}));
  return el.tagName.toLowerCase() + (el.name ? ' ' + el.name : '');
}";

/// The script body that tells where an element's middle is, after scrolling to it.
const CENTER: &str = r"el => { el.scrollIntoView({block: 'center', inline: 'center'}); const r = el.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2, (el.innerText || el.value || el.getAttribute('aria-label') || el.tagName).trim().slice(0, 60)]; }";

/// The script body that describes an element: its box, styles and markup.
const INSPECT: &str = r"el => {
  const r = el.getBoundingClientRect(); const s = getComputedStyle(el);
  const styles = {};
  for (const k of ['display','position','color','background-color','font-family','font-size','font-weight','line-height','margin','padding','border','border-radius','width','height','opacity','z-index','gap','flex-direction','justify-content','align-items']) styles[k] = s.getPropertyValue(k);
  const attrs = {}; for (const a of el.attributes) attrs[a.name] = a.value;
  return {tag: el.tagName.toLowerCase(), box: {x: r.x, y: r.y, width: r.width, height: r.height}, styles, attributes: attrs, text: (el.innerText || '').slice(0, 300), html: el.outerHTML.slice(0, 1500)};
}";

/// Clicks `target` (a snapshot reference, selector or text) or the point `x`, `y` in `tab`.
pub(crate) fn click(tab: &mut Tab, args: &Value) -> Result<String, Error> {
    if let (Some(x), Some(y)) = (args["x"].as_f64(), args["y"].as_f64()) {
        tab.click_at(x, y)?;
        return Ok(format!("Clicked at {x}, {y}"));
    }
    let target = required(args, "target")?;
    let at = tab.eval(&on_element(target, CENTER))?;
    let (x, y) = (at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
    tab.click_at(x, y)?;
    tab.settle()?;
    Ok(format!("Clicked {}", at[2].as_str().unwrap_or(target)))
}

/// Sets each field `args` names in `tab`: `fields`, or one `target` and `value`.
pub(crate) fn fill(tab: &mut Tab, args: &Value) -> Result<String, Error> {
    let mut fields: Vec<(String, Value)> = args["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            (
                f["target"].as_str().unwrap_or_default().to_string(),
                f["value"].clone(),
            )
        })
        .collect();
    if fields.is_empty() {
        fields.push((required(args, "target")?.to_string(), args["value"].clone()));
    }
    let mut done = Vec::new();
    for (target, value) in fields {
        let value = if value.is_null() {
            Value::from("")
        } else {
            value
        };
        let script = on_element(&target, &SET_VALUE.replace("VALUE", &value.to_string()));
        done.push(format!(
            "{} = {value}",
            tab.eval(&script)?.as_str().unwrap_or(&target)
        ));
    }
    tab.frame();
    Ok(format!("Filled in {}", done.join(", ")))
}

/// Sets the files of the file input `args` targets.
fn upload(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let target = required(args, "target")?;
    let paths: Vec<PathBuf> = args["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|p| cx.resolve(p.trim()))
        .collect();
    if paths.is_empty() {
        return Err("Give paths".into());
    }
    if let Some(gone) = paths.iter().find(|p| !p.is_file()) {
        return Err(format!("{} is not a file", gone.display()).into());
    }
    let files: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    with_session(cx, |s| {
        let tab = s.current()?;
        let script = on_element(
            target,
            "el => { if (el.tagName !== 'INPUT' || el.type !== 'file') throw new Error('That is not a file input'); return el; }",
        );
        let found = tab.call(
            "Runtime.evaluate",
            json!({"expression": script, "returnByValue": false}),
        )?;
        if let Some(details) = found.get("exceptionDetails") {
            let said = details["exception"]["description"]
                .as_str()
                .and_then(|d| d.lines().next())
                .unwrap_or("Nothing on the page matches that");
            return Err(said.trim_start_matches("Error: ").to_string().into());
        }
        let object = found["result"]["objectId"]
            .as_str()
            .ok_or("Nothing on the page matches that")?;
        tab.call(
            "DOM.setFileInputFiles",
            json!({"files": files, "objectId": object}),
        )?;
        tab.frame();
        let mut card = ToolCard::new(
            CardKind::File,
            format!("Chose {}", super::count(paths.len(), "file", "files")),
        );
        for path in &paths {
            let mut r = row(
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                "",
            );
            r.path = Some(path.to_string_lossy().into_owned());
            card = card.row(r);
        }
        Ok(card.to_json())
    })
}

/// What `target` in `tab` looks like: its box, styles and markup.
pub(crate) fn inspect(tab: &mut Tab, args: &Value) -> Result<String, Error> {
    let target = required(args, "target")?;
    Ok(serde_json::to_string_pretty(&tab.eval(&on_element(target, INSPECT))?).unwrap_or_default())
}

/// Bound the protocol reply before serialization. One Unicode scalar occupies at
/// most two UTF-16 units. Leave an extra scalar for the truncation marker.
fn page_text(tab: &mut Tab) -> Result<String, Error> {
    let units = 2 * (TEXT_LIMIT + 1);
    let text = tab.eval(&format!(
        r"(() => {{
        const text = document.body ? document.body.innerText : '';
        let end = {units};
        if (text.length <= end) return text;
        const last = text.charCodeAt(end - 1);
        if (last >= 0xd800 && last <= 0xdbff) end--;
        return text.slice(0, end);
    }})()"
    ))?;
    Ok(cut(text.as_str().unwrap_or_default(), TEXT_LIMIT))
}

/// The page's elements a person can see and use, with references.
pub(crate) fn snapshot(tab: &mut Tab) -> Result<String, Error> {
    Ok(match tab.eval(SNAPSHOT)? {
        Value::String(text) => text,
        _ => String::new(),
    })
}

/// Saves a PNG of `tab` under the chat's screenshots and returns its card.
pub(crate) fn screenshot(
    cx: &Cx<'_>,
    tab: &mut Tab,
    full: bool,
    title: &str,
) -> Result<String, Error> {
    let png = tab.png(full)?;
    let (page, url) = tab.where_now().unwrap_or_default();
    let path = cx
        .out_dir("screenshots")?
        .join(format!("{}.png", crate::core::system::now_ms()));
    std::fs::write(&path, &png).map_err(|e| format!("Could not save the screenshot: {e}"))?;
    let title = if title.is_empty() {
        if page.is_empty() { url.clone() } else { page }
    } else {
        title.to_string()
    };
    Ok(ToolCard::new(CardKind::Image, title)
        .image(path.to_string_lossy())
        .row(row(
            url.clone(),
            format!("{} by {}", tab.size.0, tab.size.1),
        ))
        .action(CardAction::OpenBrowser {
            label: "Open in canvas".into(),
            url: url.clone(),
        })
        .action(CardAction::OpenUrl {
            label: "Open in browser".into(),
            url: url.clone(),
        })
        .data(json!({"path": path, "url": url}))
        .to_json())
}

// Observe all events preceding the response on this same ordered connection.
// This works even when a page is busy running JavaScript.
fn sync_events(tab: &mut Tab) -> Result<(), Error> {
    tab.call("Page.getNavigationHistory", json!({}))?;
    Ok(())
}

/// The console lines kept for `tab`, those matching `pattern` when one is given, emptied with
/// `clear`.
pub(crate) fn console(tab: &mut Tab, pattern: &str, clear: bool) -> Result<String, Error> {
    sync_events(tab)?;
    let filter = (!pattern.is_empty())
        .then(|| regex::Regex::new(pattern))
        .transpose()
        .map_err(|e| format!("The pattern is not a regular expression: {e}"))?;
    let lines: Vec<&str> = tab
        .notes
        .console
        .iter()
        .filter(|l| filter.as_ref().is_none_or(|f| f.is_match(l)))
        .map(String::as_str)
        .collect();
    let output = if lines.is_empty() {
        "No console messages.".into()
    } else {
        lines.join("\n")
    };
    if clear {
        tab.notes.console.clear();
    }
    Ok(output)
}

/// The requests kept for `tab`, those whose address matches `pattern` when one is given.
pub(crate) fn network(tab: &mut Tab, pattern: &str, clear: bool) -> Result<String, Error> {
    use std::fmt::Write as _;
    sync_events(tab)?;
    let mut output = String::new();
    for (_, request) in &tab.notes.requests {
        if !request.url.contains(pattern) {
            continue;
        }
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(&request.method);
        output.push(' ');
        if let Some(reason) = &request.failed {
            output.push_str(reason);
        } else if let Some(status) = request.status {
            let _ = write!(output, "{status}");
        } else {
            output.push_str("pending");
        }
        let _ = write!(output, " {} [{}]", request.url, request.kind);
    }
    if clear {
        tab.notes.requests.clear();
    }
    if output.is_empty() {
        output.push_str("No requests.");
    }
    Ok(output)
}

/// `text` cut to `limit` characters, saying so when it was cut.
pub(crate) fn cut(text: &str, limit: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(limit) else {
        return text.to_string();
    };
    let kept = &text[..end];
    format!("{kept}\n\n[cut at {limit} characters]")
}

/// `url` with a scheme, so `example.com` opens.
pub(crate) fn with_scheme(url: &str) -> String {
    if url.contains("://")
        || url.starts_with("about:")
        || url.starts_with("data:")
        || url.starts_with("file:")
    {
        url.to_string()
    } else if url.starts_with("localhost") || url.starts_with("127.0.0.1") {
        format!("http://{url}")
    } else {
        format!("https://{url}")
    }
}

/// The browser's bookmarks files, for each Chromium-family browser that has one.
fn bookmark_files() -> Vec<PathBuf> {
    let home = super::home();
    let config =
        std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let support = home.join("Library/Application Support");
    [
        "chromium",
        "google-chrome",
        "net.imput.helium",
        "helium",
        "BraveSoftware/Brave-Browser",
        "microsoft-edge",
        "vivaldi",
        "Google/Chrome",
        "Chromium",
    ]
    .iter()
    .flat_map(|d| {
        [
            config.join(d).join("Default/Bookmarks"),
            support.join(d).join("Default/Bookmarks"),
        ]
    })
    .filter(|p| p.is_file())
    .collect()
}

/// Every bookmark under `node`, as folder path, name and address.
fn walk_bookmarks(node: &Value, folder: &str, out: &mut Vec<(String, String, String)>) {
    if node["type"] == "url" {
        out.push((
            folder.to_string(),
            node["name"].as_str().unwrap_or_default().into(),
            node["url"].as_str().unwrap_or_default().into(),
        ));
    }
    let here = node["name"].as_str().unwrap_or_default();
    let path = if folder.is_empty() {
        here.to_string()
    } else {
        format!("{folder}/{here}")
    };
    for child in node["children"].as_array().into_iter().flatten() {
        walk_bookmarks(child, &path, out);
    }
}

pub(super) fn tools() -> Vec<Value> {
    let target = json!({"type": "string", "description": "A reference from browser_read_page such as e12, a CSS selector, or the element's visible text"});
    vec![
        spec(
            NAVIGATE,
            "Open a web address in the chat's own browser, or go back or forward, and wait for the page to load.",
            json!({
                "url": {"type": "string", "description": "The address, or back, forward or reload"},
            }),
            &["url"],
        ),
        spec(
            TABS,
            "List, open, switch to or close the browser's tabs.",
            json!({
                "action": {"type": "string", "enum": ["list", "new", "select", "close"]},
                "tab": {"type": "string", "description": "The tab's name from the list, for select and close; close takes the current tab without it"},
                "url": {"type": "string", "description": "For new"},
            }),
            &["action"],
        ),
        spec(
            PAGE_TEXT,
            "Read the page's text, as a person reading it would see it.",
            json!({}),
            &[],
        ),
        spec(
            READ_PAGE,
            "List what is on the page that a person can see and use, each with a reference such as e12 that the other browser tools take.",
            json!({}),
            &[],
        ),
        spec(
            FIND,
            "Find the elements on the page whose text, label or address matches words.",
            json!({"query": {"type": "string"}}),
            &["query"],
        ),
        spec(
            CLICK,
            "Click an element, or a point of the page.",
            json!({"target": target, "x": {"type": "number"}, "y": {"type": "number"}}),
            &[],
        ),
        spec(
            FORM_INPUT,
            "Set form fields as typing would: text fields, selects, checkboxes and radios.",
            json!({
                "fields": {"type": "array", "items": {"type": "object", "properties": {"target": {"type": "string"}, "value": {}}, "required": ["target", "value"]}},
                "target": target, "value": {},
            }),
            &[],
        ),
        spec(
            TYPE,
            "Type text into the focused element, or into target after clicking it, optionally pressing Enter after.",
            json!({
                "text": {"type": "string"}, "target": target, "submit": {"type": "boolean"},
            }),
            &["text"],
        ),
        spec(
            KEY,
            "Press a key such as Enter, Tab, Escape, ArrowDown or PageDown.",
            json!({"key": {"type": "string"}}),
            &["key"],
        ),
        spec(
            SCROLL,
            "Scroll the page, or to an element.",
            json!({
                "direction": {"type": "string", "enum": ["up", "down", "left", "right"]},
                "amount": {"type": "integer", "description": "Pixels; a screen when left out"},
                "target": target,
            }),
            &[],
        ),
        spec(
            JAVASCRIPT,
            "Run JavaScript in the page and return its value, awaited when it is a promise.",
            json!({"code": {"type": "string"}}),
            &["code"],
        ),
        spec(
            SCREENSHOT,
            "Take a screenshot of the page, shown to the person and returned to you.",
            json!({"full_page": {"type": "boolean"}}),
            &[],
        ),
        spec(
            CONSOLE,
            "Read the page's console messages and uncaught errors.",
            json!({"pattern": {"type": "string", "description": "A regular expression to keep only matching lines"}, "clear": {"type": "boolean"}}),
            &[],
        ),
        spec(
            NETWORK,
            "Read the requests the page made, with their status.",
            json!({"url_contains": {"type": "string"}, "clear": {"type": "boolean"}}),
            &[],
        ),
        spec(
            GIF,
            "Record the browser as a GIF: start, then act, then stop to save it. Each navigation, click and input adds a frame.",
            json!({
                "action": {"type": "string", "enum": ["start", "stop", "frame"]},
                "name": {"type": "string", "description": "The file name, for stop"},
                "frame_ms": {"type": "integer", "description": "How long each frame shows, for stop"},
            }),
            &["action"],
        ),
        spec(
            RESIZE,
            "Set the page's size, to see it as on a phone or a wide screen.",
            json!({"width": {"type": "integer"}, "height": {"type": "integer"}}),
            &["width", "height"],
        ),
        spec(
            BOOKMARKS,
            "Search the person's browser bookmarks, from Chromium-family browsers on this computer.",
            json!({"query": {"type": "string"}}),
            &[],
        ),
        spec(
            UPLOAD,
            "Choose files for a file input on the page, as picking them in the file dialog would.",
            json!({
                "target": target,
                "paths": {"type": "array", "items": {"type": "string"}, "description": "Absolute, or relative to the work folder"},
            }),
            &["target", "paths"],
        ),
        spec(
            CLOSE,
            "Close the chat's browser and its tabs.",
            json!({}),
            &[],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        NAVIGATE => navigate(cx, args),
        TABS => tabs(cx, args),
        PAGE_TEXT => with_session(cx, |s| page_text(s.current()?)),
        READ_PAGE => with_session(cx, |s| snapshot(s.current()?).map(|t| cut(&t, TEXT_LIMIT))),
        FIND => find(cx, args),
        CLICK => with_session(cx, |s| click(s.current()?, args)),
        FORM_INPUT => with_session(cx, |s| fill(s.current()?, args)),
        TYPE => type_text(cx, args),
        KEY => with_session(cx, |s| {
            let key = required(args, "key")?;
            s.current()?.press(key)?;
            Ok(format!("Pressed {key}"))
        }),
        SCROLL => scroll(cx, args),
        JAVASCRIPT => with_session(cx, |s| {
            let value = s.current()?.eval(required(args, "code")?)?;
            Ok(cut(
                &value.as_str().map_or_else(
                    || serde_json::to_string_pretty(&value).unwrap_or_default(),
                    str::to_string,
                ),
                TEXT_LIMIT,
            ))
        }),
        SCREENSHOT => with_session(cx, |s| {
            let full = args["full_page"].as_bool().unwrap_or(false);
            screenshot(cx, s.current()?, full, "")
        }),
        CONSOLE => with_session(cx, |s| {
            console(
                s.current()?,
                text(args, "pattern"),
                args["clear"].as_bool().unwrap_or(false),
            )
        }),
        NETWORK => with_session(cx, |s| {
            network(
                s.current()?,
                text(args, "url_contains"),
                args["clear"].as_bool().unwrap_or(false),
            )
        }),
        GIF => gif::call(cx, args),
        UPLOAD => upload(cx, args),
        RESIZE => with_session(cx, |s| {
            let (w, h) = (
                number(args, "width", 1280).clamp(200, 4000),
                number(args, "height", 800).clamp(200, 4000),
            );
            s.current()?.resize(
                u32::try_from(w).unwrap_or(1280),
                u32::try_from(h).unwrap_or(800),
            )?;
            Ok(format!("The page is {w} by {h} now"))
        }),
        BOOKMARKS => Ok(bookmarks(args)),
        CLOSE => Ok(if end_session(&cx.chat.id) {
            "Closed the browser.".into()
        } else {
            "The browser was not open.".into()
        }),
        _ => return None,
    })
}

fn navigate(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let url = required(args, "url")?;
    with_session(cx, |s| {
        let tab = s.current()?;
        let (title, at) = match url {
            "back" | "forward" => {
                tab.eval(&format!("history.{url}()"))?;
                tab.pump(Duration::from_millis(500))?;
                tab.settle()?;
                tab.where_now()?
            }
            "reload" => {
                tab.call("Page.reload", json!({}))?;
                tab.settle()?;
                tab.where_now()?
            }
            _ => tab.navigate(&with_scheme(url))?,
        };
        Ok(ToolCard::new(CardKind::Preview, if title.is_empty() { at.clone() } else { title })
            .row(CardRowUrl::of(&at))
            .action(CardAction::OpenBrowser { label: "Open in canvas".into(), url: at.clone() })
            .action(CardAction::OpenUrl { label: "Open in browser".into(), url: at.clone() })
            .data(json!({"url": at, "next": "browser_read_page lists what is on it; browser_screenshot shows it"}))
            .to_json())
    })
}

/// A row that opens a web address.
struct CardRowUrl;

impl CardRowUrl {
    fn of(url: &str) -> patchwork_domain::chats::CardRow {
        patchwork_domain::chats::CardRow {
            label: url.to_string(),
            url: Some(url.to_string()),
            ..Default::default()
        }
    }
}

fn tabs(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    with_session(cx, |s| {
        match required(args, "action")? {
            "new" => {
                s.made += 1;
                let name = format!("tab{}", s.made);
                s.current.clone_from(&name);
                let url = text(args, "url");
                let tab = s.tab(&name)?;
                if !url.is_empty() {
                    tab.navigate(&with_scheme(url))?;
                }
            }
            "select" => {
                let name = required(args, "tab")?;
                if !s.has(name) {
                    return Err(format!("No tab is called {name}").into());
                }
                s.current = name.to_string();
            }
            "close" => {
                let name = match text(args, "tab") {
                    "" => s.current.clone(),
                    name => name.to_string(),
                };
                s.close(&name);
            }
            _ => {}
        }
        // Opens a tab when none is left, and brings the one chosen in front.
        s.current()?;
        let current = s.current.clone();
        let mut lines = Vec::new();
        for (name, tab) in &mut s.tabs {
            if name.starts_with("tab") {
                let (title, url) = tab.where_now().unwrap_or_default();
                lines.push(format!(
                    "{}{name}: {title} {url}",
                    if *name == current { "* " } else { "  " }
                ));
            }
        }
        Ok(lines.join("\n"))
    })
}

fn find(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let query = required(args, "query")?.to_lowercase();
    with_session(cx, |s| {
        let page = snapshot(s.current()?)?;
        let hits: Vec<&str> = page
            .lines()
            .skip(3)
            .filter(|l| l.to_lowercase().contains(&query))
            .take(50)
            .collect();
        Ok(if hits.is_empty() {
            format!("Nothing on the page mentions {query}.")
        } else {
            hits.join("\n")
        })
    })
}

fn type_text(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let typed = required(args, "text")?;
    with_session(cx, |s| {
        let tab = s.current()?;
        if !text(args, "target").is_empty() {
            click(tab, args)?;
        }
        tab.insert_text(typed)?;
        if args["submit"].as_bool().unwrap_or(false) {
            tab.press("Enter")?;
            tab.settle()?;
        }
        Ok(format!(
            "Typed {}",
            super::count(typed.chars().count(), "character", "characters")
        ))
    })
}

fn scroll(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    with_session(cx, |s| {
        let tab = s.current()?;
        if text(args, "target").is_empty() {
            let amount =
                i64::try_from(number(args, "amount", u64::from(tab.size.1) * 4 / 5)).unwrap_or(600);
            let (dx, dy) = match text(args, "direction") {
                "up" => (0, -amount),
                "left" => (-amount, 0),
                "right" => (amount, 0),
                _ => (0, amount),
            };
            tab.eval(&format!("window.scrollBy({dx}, {dy})"))?;
        } else {
            tab.eval(&on_element(
                text(args, "target"),
                "el => { el.scrollIntoView({block: 'center'}); return true; }",
            ))?;
        }
        tab.pump(Duration::from_millis(250))?;
        tab.frame();
        let at = tab.eval("[Math.round(scrollY), Math.round(document.documentElement.scrollHeight - innerHeight)]")?;
        Ok(format!("Scrolled to {} of {}", at[0], at[1]))
    })
}

fn bookmarks(args: &Value) -> String {
    bookmarks_in(&bookmark_files(), args)
}

/// The bookmarks in the browsers' bookmark `files` that match the call's words, as a card.
fn bookmarks_in(files: &[PathBuf], args: &Value) -> String {
    let query = text(args, "query").to_lowercase();
    let mut found = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(doc) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        for root in doc["roots"]
            .as_object()
            .into_iter()
            .flat_map(|r| r.values())
        {
            walk_bookmarks(root, "", &mut found);
        }
    }
    let hits: Vec<_> = found
        .into_iter()
        .filter(|(folder, name, url)| {
            query.is_empty()
                || format!("{folder} {name} {url}")
                    .to_lowercase()
                    .contains(&query)
        })
        .take(60)
        .collect();
    if hits.is_empty() {
        return "No bookmarks match.".into();
    }
    let mut card = ToolCard::new(
        CardKind::List,
        super::count(hits.len(), "bookmark", "bookmarks"),
    );
    for (folder, name, url) in &hits {
        card = card.row(patchwork_domain::chats::CardRow {
            label: name.clone(),
            detail: folder.clone(),
            url: Some(url.clone()),
            ..Default::default()
        });
    }
    card.to_json()
}

#[cfg(test)]
mod bookmark_tests {
    use patchwork_domain::chats::{CardKind, ToolCard};
    use serde_json::json;

    use super::bookmarks_in;

    #[test]
    fn bookmarks_become_a_list_of_links() {
        let dir = std::env::temp_dir().join(format!("pw-bookmarks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join("Bookmarks");
        let doc = json!({"roots": {
            "bookmark_bar": {"type": "folder", "name": "Bar", "children": [
                {"type": "url", "name": "Rust docs", "url": "https://doc.rust-lang.org/"},
                {"type": "folder", "name": "Work", "children": [
                    {"type": "url", "name": "Tracker", "url": "https://example.com/tracker"},
                ]},
            ]},
            "other": {"type": "folder", "name": "Other", "children": []},
        }});
        std::fs::write(&file, doc.to_string()).expect("written");

        let all = ToolCard::parse(&bookmarks_in(std::slice::from_ref(&file), &json!({})))
            .expect("a card");
        assert_eq!(all.card, CardKind::List);
        assert_eq!(all.rows.len(), 2);
        assert_eq!(all.rows[1].label, "Tracker");
        assert_eq!(all.rows[1].detail, "Bar/Work");
        assert_eq!(
            all.rows[1].url.as_deref(),
            Some("https://example.com/tracker")
        );

        let some = ToolCard::parse(&bookmarks_in(
            std::slice::from_ref(&file),
            &json!({"query": "rust"}),
        ))
        .expect("a card");
        assert_eq!(some.rows.len(), 1);
        assert_eq!(some.rows[0].label, "Rust docs");

        assert_eq!(
            bookmarks_in(&[file], &json!({"query": "nothing like it"})),
            "No bookmarks match."
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod live_tests {
    use super::cdp::Browser;
    use serde_json::json;

    /// Run in separate processes with and without `PATCHWORK_FULL_TEXT` to compare peak RSS.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "starts the installed Chromium-family browser"]
    fn browser_read_memory() {
        let dir = tempfile::tempdir().unwrap();
        let mut browser = Browser::launch(dir.path()).unwrap();
        let mut tab = browser.open_tab(true, false).unwrap();
        tab.navigate("data:text/html,<p>test</p>").unwrap();
        tab.eval("document.body.textContent = 'x'.repeat(16000000); true")
            .unwrap();
        let peak = || {
            std::fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find(|line| line.starts_with("VmHWM:"))
                .unwrap()
                .to_owned()
        };
        let before = peak();
        let full = std::env::var_os("PATCHWORK_FULL_TEXT").is_some();
        let result = if full {
            let text = tab
                .eval("document.body ? document.body.innerText : ''")
                .unwrap();
            super::cut(text.as_str().unwrap(), super::TEXT_LIMIT)
        } else {
            super::page_text(&mut tab).unwrap()
        };
        assert_eq!(
            result,
            format!(
                "{}\n\n[cut at 40000 characters]",
                "x".repeat(super::TEXT_LIMIT)
            )
        );
        eprintln!("full={full} before={before} after={}", peak());
    }

    #[test]
    #[ignore = "starts the installed Chromium-family browser"]
    fn browser_read_cost() {
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let mut browser = Browser::launch(dir.path()).unwrap();
        let mut tab = browser.open_tab(true, false).unwrap();
        tab.navigate("data:text/html,<title>Read test</title><p>Hello</p>")
            .unwrap();
        tab.eval("console.log('read marker')").unwrap();
        assert!(
            super::console(&mut tab, "marker", true)
                .unwrap()
                .contains("read marker")
        );
        assert_eq!(
            super::console(&mut tab, "", false).unwrap(),
            "No console messages."
        );
        let requests = super::network(&mut tab, "", true).unwrap();
        assert!(requests.contains("data:text/html"), "{requests}");
        assert_eq!(super::network(&mut tab, "", false).unwrap(), "No requests.");
        tab.eval("document.body.textContent = 'x'.repeat(4000000); true")
            .unwrap();
        let expected = format!(
            "{}\n\n[cut at 40000 characters]",
            "x".repeat(super::TEXT_LIMIT)
        );
        for _ in 0..5 {
            let start = Instant::now();
            tab.pump(Duration::from_millis(200)).unwrap();
            let wait = start.elapsed();
            let start = Instant::now();
            super::console(&mut tab, "", false).unwrap();
            let read = start.elapsed();
            let start = Instant::now();
            let full = tab
                .eval("document.body ? document.body.innerText : ''")
                .unwrap();
            assert_eq!(
                super::cut(full.as_str().unwrap(), super::TEXT_LIMIT),
                expected
            );
            let old = start.elapsed();
            drop(full);
            let start = Instant::now();
            assert_eq!(super::page_text(&mut tab).unwrap(), expected);
            eprintln!(
                "events {wait:?} -> {read:?}, page {old:?} -> {:?}",
                start.elapsed()
            );
        }
        tab.eval(
            r"document.body.textContent = 'A' + String.fromCodePoint(0x10400).repeat(50000); true",
        )
        .unwrap();
        let full = tab.eval("document.body.innerText").unwrap();
        assert_eq!(
            super::page_text(&mut tab).unwrap(),
            super::cut(full.as_str().unwrap(), super::TEXT_LIMIT)
        );
    }

    /// Drives a real browser: snapshot, fill, click, console, screenshot and a GIF.
    #[test]
    #[ignore = "starts the installed Chromium-family browser"]
    fn drives_a_real_page() {
        let out = std::env::temp_dir().join("patchwork-live-browser");
        std::fs::create_dir_all(&out).unwrap();
        let mut browser = Browser::launch(&out.join("profiles")).unwrap();
        let mut tab = browser.open_tab(true, false).unwrap();
        let page = "data:text/html,<title>Live check</title><input id=name placeholder=Name>\
            <button onclick=\"document.getElementById('said').textContent='Hello '+\
            document.getElementById('name').value;console.log('clicked')\">Greet</button><p id=said></p>";
        let (title, _) = tab.navigate(page).unwrap();
        println!("TITLE {title}");
        let snap = super::snapshot(&mut tab).unwrap();
        println!("SNAPSHOT\n{snap}");
        let first = tab.png(false).unwrap();
        println!(
            "{}",
            super::fill(&mut tab, &json!({"target": "#name", "value": "Ada"})).unwrap()
        );
        println!(
            "{}",
            super::click(&mut tab, &json!({"target": "Greet"})).unwrap()
        );
        let said = tab
            .eval("document.getElementById('said').textContent")
            .unwrap();
        println!("SAID {said}");
        assert_eq!(said, "Hello Ada");
        let console = super::console(&mut tab, "", false).unwrap();
        println!("CONSOLE {console}");
        assert!(console.contains("clicked"), "{console}");
        let second = tab.png(false).unwrap();
        let shot = out.join("page.png");
        std::fs::write(&shot, &second).unwrap();
        let picture = image::load_from_memory(&second).unwrap();
        println!(
            "PNG {} {}x{}",
            shot.display(),
            picture.width(),
            picture.height()
        );
        let gif = out.join("page.gif");
        let frames = super::gif::encode([first, second].into(), &gif, 600).unwrap();
        println!(
            "GIF {} frames {frames} bytes {}",
            gif.display(),
            std::fs::metadata(&gif).unwrap().len()
        );
    }
}
