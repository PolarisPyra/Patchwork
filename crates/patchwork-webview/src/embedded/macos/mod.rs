//! `WebKit`, the web engine macOS comes with, in views of its own beside Patchwork's.
//!
//! Each page is a view that the system draws and moves at the display's pace. The window borrows
//! the one in front, which takes the mouse and keys itself. The others wait in a window nobody
//! sees, where they go on as if they were looked at, as their agent may be using them.

#![expect(unsafe_code, reason = "WebKit is an Objective-C framework")]
// Rust guideline compliant 2026-10-09

mod delegate;
mod dialog;
mod input;
mod picture;
mod script;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol as _, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly as _, class, define_class, msg_send, sel};
use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest, ns_string};
use objc2_web_kit::{
    WKAudiovisualMediaTypes, WKBackForwardListItem, WKNavigation, WKPreferences, WKUserScript,
    WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use raw_window_handle::RawWindowHandle;
use serde_json::{Value, json};

use self::delegate::Delegate;
use self::dialog::Dialog;
pub use self::input::Edit;
use self::script::Answer;
use super::{Done, Job, Links, Outside, Page};
use crate::View;

/// What a page is told the browser is, after the engine's own name. Without it, sites take a
/// page for one inside an app and some refuse it.
const BROWSER: &str = "Version/18.5 Safari/605.1.15";

/// The name pages reach Patchwork by, which `page.js` uses.
const PORT: &str = "patchwork";

/// The one frame the protocol is told of, which is the page itself.
const FRAME: &str = "main";

/// What the protocol calls a navigation that something else took the place of.
const ABORTED: &str = "net::ERR_ABORTED";

/// Whether there is a window to show pages in.
static READY: AtomicBool = AtomicBool::new(false);

/// Takes in that Patchwork has a window.
pub(super) fn connect(window: RawWindowHandle) {
    if matches!(window, RawWindowHandle::AppKit(_)) {
        READY.store(true, Ordering::Release);
    } else {
        log::warn!("pages cannot be shown on {window:?}");
    }
}

pub(super) fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

pub(super) fn is_main() -> bool {
    MainThreadMarker::new().is_some()
}

pub(super) fn post(job: Job) {
    DispatchQueue::main().exec_async(job);
}

/// The view of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target(Retained<WKWebView>);

impl Target {
    /// The `NSView`, which lives at least as long as this.
    #[must_use]
    pub fn view(&self) -> NonNull<c_void> {
        NonNull::from(&*self.0).cast()
    }
}

define_class!(
    // SAFETY: a window may be subclassed, and this adds no state and no `Drop`.
    #[unsafe(super(NSWindow))]
    #[thread_kind = objc2::MainThreadOnly]
    #[name = "PatchworkPages"]
    struct Backstage;

    impl Backstage {
        /// Keeps a key that a page has no use for from making the system beep.
        #[unsafe(method(noResponderFor:))]
        fn no_responder(&self, _: objc2::runtime::Sel) {}
    }
);

impl Backstage {
    /// Makes the window pages wait in, which is on the screen but cannot be seen or clicked.
    ///
    /// A page only draws, runs its timers and takes keys while it is in a window like that.
    fn open(main: MainThreadMarker) -> Retained<Self> {
        let room = NSRect::new(NSPoint::ZERO, size(View::default()));
        // SAFETY: this is how a window is made, and it is kept for as long as it is used.
        let window: Retained<Self> = unsafe {
            msg_send![
                Self::alloc(main),
                initWithContentRect: room,
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        // SAFETY: Rust lets go of the window, so closing it must not.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setAlphaValue(0.);
        window.setIgnoresMouseEvents(true);
        window.setHasShadow(false);
        window.setExcludedFromWindowsMenu(true);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        window.orderBack(None);
        window
    }
}

/// A navigation the protocol waits to hear of.
struct Going {
    navigation: Option<Retained<WKNavigation>>,
    answer: Answer,
}

/// Files the agent chose, until the page asks for them.
struct Files {
    paths: Vec<String>,
    answer: Answer,
}

/// One page.
struct Tab {
    id: String,
    opener: Option<String>,
    view: Retained<WKWebView>,
    links: Links,
    going: RefCell<Option<Going>>,
    files: RefCell<Option<Files>>,
    dialog: RefCell<Option<Dialog>>,
    /// Identifies each presented sheet so a stale completion handler is ignored.
    dialog_seq: Cell<u64>,
    /// The size its agent gave it.
    size: Cell<Option<NSSize>>,
    /// The documents it asked for so far.
    documents: Cell<u64>,
    /// Whether the next document is Patchwork's own word on why there is none.
    explaining: Cell<bool>,
}

/// `WebKit` with a profile of its own, which is gone with it.
pub(super) struct Engine {
    main: MainThreadMarker,
    outside: Arc<Outside>,
    /// Dropped when the pages are closed. Their processes end by themselves.
    end: RefCell<Option<Sender<()>>>,
    settings: Retained<WKWebViewConfiguration>,
    delegate: Retained<Delegate>,
    backstage: Retained<Backstage>,
    tabs: RefCell<Vec<Rc<Tab>>>,
    front: RefCell<Option<String>>,
    /// The page the window has.
    lent: RefCell<Option<Rc<Tab>>>,
    view: Cell<View>,
    made: Cell<u64>,
}

fn size(view: View) -> NSSize {
    NSSize::new(f64::from(view.width), f64::from(view.height))
}

impl Engine {
    /// Makes `WebKit` ready. Its profile is kept in memory, so it needs no folder.
    pub(super) fn start(_: &Path, outside: Arc<Outside>, end: Sender<()>, done: Done<Rc<Self>>) {
        let Some(main) = MainThreadMarker::new() else {
            done(Err("pages can only be made on the main thread".into()));
            return;
        };
        done(Ok(Rc::new_cyclic(|me| {
            let delegate = Delegate::new(main, Weak::clone(me));
            Self {
                main,
                outside,
                end: RefCell::new(Some(end)),
                settings: settings(main, &delegate),
                delegate,
                backstage: Backstage::open(main),
                tabs: RefCell::default(),
                front: RefCell::default(),
                lent: RefCell::default(),
                view: Cell::default(),
                made: Cell::default(),
            }
        })));
    }

    pub(super) fn pages(&self) -> Vec<Page> {
        self.tabs
            .borrow()
            .iter()
            .map(|tab| Page {
                id: tab.id.clone(),
                url: tab.url(),
                opener: tab.opener.clone(),
            })
            .collect()
    }

    pub(super) fn open(&self, behind: bool, done: Done<String>) {
        let tab = self.make(&self.settings, None, behind);
        tab.load(&request("about:blank"));
        done(Ok(tab.id.clone()));
    }

    /// Makes a page with `settings`, opened by `opener` when one is named.
    fn make(
        &self,
        settings: &WKWebViewConfiguration,
        opener: Option<String>,
        behind: bool,
    ) -> Rc<Tab> {
        self.made.set(self.made.get() + 1);
        let room = NSRect::new(NSPoint::ZERO, size(self.view.get()));
        // SAFETY: the settings are the engine's, or those WebKit made from them for a pop-up.
        let view = unsafe {
            WKWebView::initWithFrame_configuration(WKWebView::alloc(self.main), room, settings)
        };
        keep_drawing(&view);
        // SAFETY: a view keeps its delegates weakly, and the engine outlives its views.
        unsafe { view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*self.delegate))) };
        // SAFETY: as above.
        unsafe { view.setUIDelegate(Some(ProtocolObject::from_ref(&*self.delegate))) };
        // SAFETY: the view is used on its own thread.
        unsafe { view.setAllowsMagnification(true) };
        let tab = Rc::new(Tab {
            id: format!("page-{}", self.made.get()),
            opener,
            view,
            links: Links::default(),
            going: RefCell::default(),
            files: RefCell::default(),
            dialog: RefCell::default(),
            dialog_seq: Cell::default(),
            size: Cell::default(),
            documents: Cell::default(),
            explaining: Cell::default(),
        });
        self.keep(&tab);
        self.tabs.borrow_mut().push(Rc::clone(&tab));
        if !behind || self.front.borrow().is_none() {
            self.show(&tab.id);
        }
        tab
    }

    /// Puts `tab` with the pages that wait.
    fn keep(&self, tab: &Tab) {
        if let Some(room) = self.backstage.contentView() {
            room.addSubview(&tab.view);
        }
        tab.view.setHidden(false);
        self.fit(tab);
    }

    /// Gives a page that waits the size it is to have.
    fn fit(&self, tab: &Tab) {
        let wanted = tab.size.get().unwrap_or_else(|| size(self.view.get()));
        if let Some(room) = self.backstage.contentView() {
            let has = room.frame().size;
            if has.width < wanted.width || has.height < wanted.height {
                self.backstage.setContentSize(NSSize::new(
                    has.width.max(wanted.width),
                    has.height.max(wanted.height),
                ));
            }
        }
        tab.view.setFrame(NSRect::new(NSPoint::ZERO, wanted));
    }

    fn tab(&self, id: &str) -> Option<Rc<Tab>> {
        self.tabs.borrow().iter().find(|tab| tab.id == id).cloned()
    }

    /// The page `view` shows.
    fn tab_of(&self, view: &WKWebView) -> Option<Rc<Tab>> {
        self.tabs
            .borrow()
            .iter()
            .find(|tab| std::ptr::eq(&raw const *tab.view, view))
            .cloned()
    }

    fn front(&self) -> Option<Rc<Tab>> {
        let front = self.front.borrow().clone()?;
        self.tab(&front)
    }

    /// Whether the window has `tab`.
    fn has_lent(&self, tab: &Rc<Tab>) -> bool {
        self.lent
            .borrow()
            .as_ref()
            .is_some_and(|lent| Rc::ptr_eq(lent, tab))
    }

    pub(super) fn show(&self, id: &str) {
        if self.tab(id).is_none() {
            return;
        }
        let before = self.front.replace(Some(id.to_string()));
        if before.as_deref() != Some(id) {
            // The window takes the new one when it hears of this.
            self.outside.notify();
        }
    }

    pub(super) fn close_page(&self, id: &str) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        self.tabs.borrow_mut().retain(|tab| tab.id != id);
        tab.close(self.has_lent(&tab));
        if self.front.borrow().as_deref() == Some(id) {
            let next = tab
                .opener
                .as_deref()
                .and_then(|opener| self.tab(opener))
                .or_else(|| self.tabs.borrow().last().cloned())
                .map(|next| next.id.clone());
            *self.front.borrow_mut() = next;
            self.outside.notify();
        }
    }

    pub(super) fn link(&self, page: &str, link: u64, heard: Sender<String>) -> bool {
        self.tab(page)
            .map(|tab| tab.links.add(link, heard))
            .is_some()
    }

    pub(super) fn unlink(&self, page: &str, link: u64) {
        if let Some(tab) = self.tab(page) {
            tab.links.remove(link);
        }
    }

    /// Has `page` do `method`, and answers connection `link`'s call `id`.
    ///
    /// These are the methods the browser tools and the canvas use, out of the many there are.
    pub(super) fn say(&self, page: &str, link: u64, id: u64, method: &str, params: &Value) {
        let Some(tab) = self.tab(page) else {
            return;
        };
        let this = Rc::downgrade(&tab);
        let answer: Answer = Box::new(move |said| {
            if let Some(tab) = this.upgrade() {
                tab.links.answer(link, id, said);
            }
        });
        let view = &tab.view;
        let text = |name: &str| params[name].as_str().unwrap_or_default();
        let said = match method {
            "Page.navigate" => return tab.go(text("url"), answer),
            "Page.captureScreenshot" => return picture::take(view, params, answer),
            "Runtime.evaluate" => {
                let by_value = params["returnByValue"] == true;
                return script::evaluate(view, text("expression"), by_value, answer);
            }
            "DOM.setFileInputFiles" => return tab.choose(&params["files"], answer),
            "Page.getNavigationHistory" => Ok(tab.history()),
            "Page.navigateToHistoryEntry" => tab.go_to_entry(&params["entryId"]),
            "Page.resetNavigationHistory" => {
                tab.forget();
                Ok(json!({}))
            }
            "Page.reload" => {
                // SAFETY: the view is used on its own thread.
                unsafe { view.reload() };
                Ok(json!({}))
            }
            "Page.stopLoading" => {
                // SAFETY: the view is used on its own thread.
                unsafe { view.stopLoading() };
                Ok(json!({}))
            }
            "Page.handleJavaScriptDialog" => {
                let text = params["promptText"].as_str().map(str::to_string);
                if tab.decide(params["accept"] == true, text) {
                    Ok(json!({}))
                } else {
                    Err("No dialog is showing".into())
                }
            }
            "Input.insertText" => {
                input::insert(view, text("text"));
                Ok(json!({}))
            }
            "Input.dispatchKeyEvent" => input::key(view, params).map(|()| json!({})),
            "Input.dispatchMouseEvent" => input::mouse(view, params).map(|()| json!({})),
            "Emulation.setDeviceMetricsOverride" => self.resize_page(&tab, params),
            "Emulation.clearDeviceMetricsOverride" => {
                tab.size.set(None);
                if !self.has_lent(&tab) {
                    self.fit(&tab);
                }
                Ok(json!({}))
            }
            // Pages here are heard, and act as if they had focus, without being asked to.
            "Page.enable"
            | "Runtime.enable"
            | "Network.enable"
            | "Log.enable"
            | "Emulation.setFocusEmulationEnabled" => Ok(json!({})),
            _ => Err(format!("'{method}' wasn't found")),
        };
        answer(said);
    }

    /// Gives `tab` the size `params` has, when no window decides it.
    fn resize_page(&self, tab: &Rc<Tab>, params: &Value) -> Result<Value, String> {
        if self.has_lent(tab) {
            return Err(
                "The page is open in the canvas, which gives it its size. Close it there first."
                    .into(),
            );
        }
        let side = |name: &str| params[name].as_f64().filter(|side| *side >= 1.);
        let (Some(width), Some(height)) = (side("width"), side("height")) else {
            return Err("The page needs a width and a height".into());
        };
        tab.size.set(Some(NSSize::new(width, height)));
        self.fit(tab);
        Ok(json!({}))
    }

    pub(super) fn target(&self) -> Option<Target> {
        self.front().map(|tab| Target(tab.view.clone()))
    }

    pub(super) fn lend(&self) -> Option<Target> {
        self.take_back();
        let tab = self.front()?;
        tab.view.removeFromSuperview();
        *self.lent.borrow_mut() = Some(Rc::clone(&tab));
        let target = Target(tab.view.clone());
        // A question can only be put over a page that is in the window, which it soon is.
        let id = tab.id.clone();
        let engine = MainThreadBound::new(Weak::clone(self.delegate.engine()), self.main);
        DispatchQueue::main().exec_async(move || {
            if let Some(main) = MainThreadMarker::new()
                && let Some(engine) = engine.get(main).upgrade()
                && let Some(tab) = engine.tab(&id)
                && engine.has_lent(&tab)
            {
                tab.present();
            }
        });
        Some(target)
    }

    pub(super) fn detach(&self) {
        self.take_back();
    }

    /// Takes the page back that the window let go of.
    fn take_back(&self) {
        let Some(tab) = self.lent.take() else {
            return;
        };
        tab.withdraw();
        // A page that closed meanwhile has nowhere to go back to.
        if self.tab(&tab.id).is_some() {
            self.keep(&tab);
        }
    }

    pub(super) fn edit(&self, edit: Edit) {
        if let Some(tab) = self.front() {
            input::edit(&tab.view, edit);
        }
    }

    pub(super) fn resize(&self, view: View) {
        if self.view.replace(view) == view {
            return;
        }
        for tab in self.tabs.borrow().iter() {
            if !self.has_lent(tab) {
                self.fit(tab);
            }
        }
    }

    /// Closes every page.
    pub(super) fn close(&self) {
        for tab in self.tabs.take() {
            tab.close(self.has_lent(&tab));
        }
        self.lent.take();
        self.backstage.close();
        self.end.take();
    }
}

/// What pages are made with, who have nothing in common with the person's own browser.
fn settings(main: MainThreadMarker, delegate: &Delegate) -> Retained<WKWebViewConfiguration> {
    // SAFETY: the settings are new, and everything given to them is what they ask for.
    unsafe {
        let settings = WKWebViewConfiguration::new(main);
        settings.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(main));
        settings.setApplicationNameForUserAgent(Some(&NSString::from_str(BROWSER)));
        settings.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::Audio);
        let preferences = settings.preferences();
        preferences.setJavaScriptCanOpenWindowsAutomatically(true);
        keep_pace(&preferences);
        let scripts = settings.userContentController();
        scripts.addUserScript(
            &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(main),
                &NSString::from_str(script::PAGE),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
            ),
        );
        scripts.addScriptMessageHandler_name(
            ProtocolObject::from_ref(delegate),
            &NSString::from_str(PORT),
        );
        settings
    }
}

/// Lets pages draw as often as the display does, which `WebKit` otherwise holds to 60 a second.
///
/// The switch is the one Safari has among its feature flags, and an app only reaches it by name.
/// From macOS 13.3 on there is a list of them.
fn keep_pace(preferences: &WKPreferences) {
    let has_list = class!(WKPreferences)
        .class_method(sel!(_features))
        .is_some();
    if !has_list || !preferences.respondsToSelector(sel!(_setEnabled:forFeature:)) {
        log::info!("pages draw at most 60 times a second before macOS 13.3");
        return;
    }
    // SAFETY: both methods are there, the list holds objects with a key, and the switch takes
    // one of them.
    unsafe {
        let features: Retained<NSArray<AnyObject>> = msg_send![class!(WKPreferences), _features];
        for feature in features {
            let key: Option<Retained<NSString>> = msg_send![&*feature, key];
            if key.is_some_and(|key| {
                key.isEqualToString(ns_string!("PreferPageRenderingUpdatesNear60FPSEnabled"))
            }) {
                let _: () = msg_send![preferences, _setEnabled: false, forFeature: &*feature];
                return;
            }
        }
    }
    log::warn!("WebKit has no switch for how often pages draw");
}

/// Has `view` draw also in a window that others cover, as the one pages wait in always is.
fn keep_drawing(view: &WKWebView) {
    if view.respondsToSelector(sel!(_setWindowOcclusionDetectionEnabled:)) {
        // SAFETY: the method is there, and takes yes or no.
        unsafe {
            let _: () = msg_send![view, _setWindowOcclusionDetectionEnabled: false];
        }
    } else {
        log::warn!("pages rest while nobody looks at them");
    }
}

/// A request for `url`, or for nothing when that is no address.
fn request(url: &str) -> Retained<NSURLRequest> {
    let url = NSURL::URLWithString(&NSString::from_str(url)).unwrap_or_default();
    NSURLRequest::requestWithURL(&url)
}

/// `url` up to the place in the page it names.
fn document(url: &str) -> &str {
    url.split_once('#').map_or(url, |(document, _)| document)
}

/// What is shown in place of a page that did not come, which is told why in `reason`.
fn apology(title: &str, reason: &str) -> String {
    let plain = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    format!(
        "<!doctype html><meta charset=utf-8><meta name=color-scheme content='light dark'>\
         <title>{title}</title><body style='font:15px system-ui;max-width:32em;\
         margin:20vh auto;padding:0 2em'><h1 style='font-size:20px'>{title}</h1><p>{reason}</p>",
        title = plain(title),
        reason = plain(reason),
    )
}

impl Tab {
    /// The address the page is at.
    fn url(&self) -> String {
        // SAFETY: the view is used on its own thread.
        unsafe { self.view.URL() }
            .and_then(|url| url.absoluteString())
            .map_or_else(|| "about:blank".into(), |url| url.to_string())
    }

    fn load(&self, request: &NSURLRequest) -> Option<Retained<WKNavigation>> {
        // SAFETY: the view is used on its own thread.
        unsafe { self.view.loadRequest(request) }
    }

    /// Goes to `url`, and answers when the page is there or could not come.
    fn go(&self, url: &str, answer: Answer) {
        let Some(address) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return answer(Err("Cannot navigate to invalid URL".into()));
        };
        let within = url.contains('#') && document(url) == document(&self.url());
        let navigation = if address.isFileURL() {
            // A page from a file may use the files beside it.
            let beside = address
                .URLByDeletingLastPathComponent()
                .unwrap_or_else(|| address.clone());
            // SAFETY: both are addresses of files.
            unsafe {
                self.view
                    .loadFileURL_allowingReadAccessToURL(&address, &beside)
            }
        } else {
            self.load(&NSURLRequest::requestWithURL(&address))
        };
        if within {
            // Nothing loads, so nothing more is heard of it.
            return answer(Ok(json!({"frameId": FRAME})));
        }
        self.arrive(None, Some(ABORTED));
        *self.going.borrow_mut() = Some(Going { navigation, answer });
    }

    /// Answers whoever waits for `navigation`, or for any when it is not given.
    fn arrive(&self, navigation: Option<&WKNavigation>, error: Option<&str>) {
        let meant = self.going.borrow().as_ref().is_some_and(|going| {
            navigation.is_none_or(|navigation| {
                going
                    .navigation
                    .as_ref()
                    .is_none_or(|own| std::ptr::eq(&raw const **own, navigation))
            })
        });
        if !meant {
            return;
        }
        if let Some(going) = self.going.take() {
            (going.answer)(Ok(match error {
                Some(error) => json!({"frameId": FRAME, "errorText": error}),
                None => json!({"frameId": FRAME}),
            }));
        }
    }

    /// Shows why there is no page at `url`.
    fn explain(&self, url: &str, title: &str, reason: &str) {
        let page = NSString::from_str(&apology(title, reason));
        self.explaining.set(true);
        // SAFETY: the view is used on its own thread, and the newer method only where it is.
        unsafe {
            // With this the page is at the address that failed, so loading again tries that.
            if self
                .view
                .respondsToSelector(sel!(loadSimulatedRequest:responseHTMLString:))
            {
                self.view
                    .loadSimulatedRequest_responseHTMLString(&request(url), &page);
            } else {
                let at = NSURL::URLWithString(&NSString::from_str(url));
                self.view.loadHTMLString_baseURL(&page, at.as_deref());
            }
        }
    }

    /// The pages gone through: those before, this one and those after.
    fn entries(&self) -> (Vec<Retained<WKBackForwardListItem>>, usize) {
        // SAFETY: the view is used on its own thread.
        unsafe {
            let list = self.view.backForwardList();
            let mut entries = list.backList().to_vec();
            let current = entries.len();
            entries.extend(list.currentItem());
            entries.extend(list.forwardList().to_vec());
            (entries, current)
        }
    }

    fn history(&self) -> Value {
        // SAFETY: the view is used on its own thread.
        let title = unsafe { self.view.title() }.map(|title| title.to_string());
        let (entries, current) = self.entries();
        let mut entries: Vec<Value> = entries
            .iter()
            .enumerate()
            .map(|(id, entry)| {
                // SAFETY: as above.
                let (url, title) = unsafe { (entry.URL(), entry.title()) };
                json!({
                    "id": id,
                    "url": url.absoluteString().map(|url| url.to_string()).unwrap_or_default(),
                    "title": title.map(|title| title.to_string()).unwrap_or_default(),
                })
            })
            .collect();
        // The list knows this page by what it was when it came.
        let now = json!({"id": current, "url": self.url(), "title": title.unwrap_or_default()});
        if let Some(entry) = entries.get_mut(current) {
            *entry = now;
        } else {
            entries.push(now);
        }
        json!({"currentIndex": current, "entries": entries})
    }

    fn go_to_entry(&self, id: &Value) -> Result<Value, String> {
        let (entries, _) = self.entries();
        let entry = id
            .as_u64()
            .and_then(|id| entries.get(usize::try_from(id).ok()?))
            .ok_or("No entry with passed id")?;
        // SAFETY: the view is used on its own thread.
        unsafe { self.view.goToBackForwardListItem(entry) };
        Ok(json!({}))
    }

    /// Forgets the pages gone through.
    fn forget(&self) {
        // SAFETY: the view is used on its own thread, and the method only where it is.
        unsafe {
            let list = self.view.backForwardList();
            if list.respondsToSelector(sel!(_removeAllItems)) {
                let _: () = msg_send![&*list, _removeAllItems];
            }
        }
    }

    /// Gives `files` to the field the page holds, by asking for them as a click does.
    fn choose(self: &Rc<Self>, files: &Value, answer: Answer) {
        let paths = files
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        *self.files.borrow_mut() = Some(Files { paths, answer });
        let this = Rc::downgrade(self);
        script::evaluate(
            &self.view,
            script::CLICK_HELD,
            true,
            Box::new(move |said| {
                // The page asked for the files before it said it was done, and then has them.
                let Some(files) = this.upgrade().and_then(|tab| tab.files.take()) else {
                    return;
                };
                let error = said.map_or_else(
                    |error| error,
                    |said| {
                        said["exceptionDetails"]["exception"]["description"]
                            .as_str()
                            .and_then(|said| said.lines().next())
                            .unwrap_or("The page did not ask for the files")
                            .to_string()
                    },
                );
                (files.answer)(Err(error));
            }),
        );
    }

    /// Ends the page. One the window has stays in it until the window lets go.
    fn close(&self, lent: bool) {
        // SAFETY: the view is used on its own thread.
        unsafe { self.view.stopLoading() };
        // SAFETY: as above.
        unsafe { self.view.setNavigationDelegate(None) };
        // SAFETY: as above.
        unsafe { self.view.setUIDelegate(None) };
        drop(self.dialog.take());
        if !lent {
            self.view.removeFromSuperview();
        }
    }
}
