//! `WebView2`, the web engine Windows comes with, drawing into the window's own composition.
//!
//! Each page is a visual beside Patchwork's own, which the system's compositor puts on the
//! screen at the display's pace. The window gets the mouse and passes it on.

#![expect(unsafe_code, reason = "WebView2 is a COM library")]
// Rust guideline compliant 2026-10-09

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use raw_window_handle::RawWindowHandle;
use serde_json::Value;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS, COREWEBVIEW2_MOUSE_EVENT_KIND,
    COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL, COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE,
    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOUBLE_CLICK,
    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP, COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE,
    COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP,
    COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL, COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN,
    COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS,
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2CompositionController,
    ICoreWebView2Controller, ICoreWebView2Controller3, ICoreWebView2Environment,
    ICoreWebView2Environment3, ICoreWebView2Environment5, ICoreWebView2EnvironmentOptions,
    ICoreWebView2NewWindowRequestedEventArgs,
};
use webview2_com::{
    BrowserProcessExitedEventHandler, CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, CursorChangedEventHandler,
    DevToolsProtocolEventReceivedEventHandler, NewWindowRequestedEventHandler,
    ProcessFailedEventHandler, WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IDC_APPSTARTING, IDC_CROSS, IDC_HAND, IDC_HELP, IDC_IBEAM,
    IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT,
    PostMessageW, RegisterClassW, WINDOW_EX_STYLE, WM_APP, WNDCLASSW, WS_POPUP,
};
use windows::core::{HRESULT, IUnknown, Interface, PCWSTR, PWSTR, w};

use super::{Done, Job, Links, Outside, Page};
use crate::{Button, Cursor, Modifiers, Pointer, View};

/// What the browser tools and the canvas listen for on a page.
const EVENTS: [&str; 14] = [
    "Page.frameStartedLoading",
    "Page.frameStoppedLoading",
    "Page.frameNavigated",
    "Page.navigatedWithinDocument",
    "Page.loadEventFired",
    "Page.windowOpen",
    "Page.javascriptDialogOpening",
    "Page.javascriptDialogClosed",
    "Runtime.consoleAPICalled",
    "Runtime.exceptionThrown",
    "Log.entryAdded",
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFailed",
];

/// Tells the thread of the windows that there is a job for it.
const JOB: u32 = WM_APP;

/// How far apart, in logical pixels, two clicks can be and still be a double click.
const DOUBLE_CLICK_REACH: f64 = 4.;

/// The bits that say what is held while the mouse is used: `MK_LBUTTON` and its kin.
const HELD_LEFT: i32 = 0x01;
const HELD_RIGHT: i32 = 0x02;
const HELD_SHIFT: i32 = 0x04;
const HELD_CONTROL: i32 = 0x08;
const HELD_MIDDLE: i32 = 0x10;
const HELD_BACK: i32 = 0x20;
const HELD_FORWARD: i32 = 0x40;

/// Where jobs are sent, and what pages belong to while no window shows them.
#[derive(Debug)]
struct Host {
    /// A window that is never shown.
    window: isize,
    /// The thread of the windows.
    thread: u32,
}

static HOST: OnceLock<Host> = OnceLock::new();

/// Patchwork's window, as the last [`connect`] gave it.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// The jobs that were posted and not yet done.
static JOBS: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut c_void)
}

/// Takes in Patchwork's window, and makes the place jobs are sent to.
pub(super) fn connect(window: RawWindowHandle) {
    let RawWindowHandle::Win32(window) = window else {
        log::warn!("pages cannot be shown on {window:?}");
        return;
    };
    WINDOW.store(window.hwnd.get(), Ordering::Release);
    if HOST.get().is_some() {
        return;
    }
    match make_host() {
        Ok(host) => {
            let _ = HOST.set(host);
        }
        Err(error) => log::error!("pages cannot be shown: {error}"),
    }
}

fn make_host() -> windows::core::Result<Host> {
    let name = w!("PatchworkPages");
    // SAFETY: the class names a procedure that lives as long as the process, and the window is
    // made of that class on the thread that will serve it.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(serve),
            hInstance: module,
            lpszClassName: name,
            ..WNDCLASSW::default()
        });
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            name,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module),
            None,
        )?;
        Ok(Host {
            window: window.0 as isize,
            thread: GetCurrentThreadId(),
        })
    }
}

/// Does the next job when told there is one.
extern "system" fn serve(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    if message == JOB {
        let job = JOBS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        if let Some(job) = job {
            job();
        }
        return LRESULT(0);
    }
    // SAFETY: these are the values this procedure was called with.
    unsafe { DefWindowProcW(window, message, wide, long) }
}

pub(super) fn ready() -> bool {
    HOST.get().is_some()
}

pub(super) fn is_main() -> bool {
    // SAFETY: the call takes nothing and cannot fail.
    HOST.get()
        .is_some_and(|host| host.thread == unsafe { GetCurrentThreadId() })
}

pub(super) fn post(job: Job) {
    let Some(host) = HOST.get() else {
        return;
    };
    JOBS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(job);
    // SAFETY: the window lives as long as the process, and the message carries no pointer.
    let told = unsafe { PostMessageW(Some(hwnd(host.window)), JOB, WPARAM(0), LPARAM(0)) };
    if let Err(error) = told {
        log::error!("a page's job could not be sent: {error}");
    }
}

/// A surface of Patchwork's window that a page can be shown on.
#[derive(Debug, Clone)]
pub struct Target(IUnknown);

impl Target {
    /// Takes the handle a window's native surface gives, or `None` for anything else.
    #[must_use]
    pub fn new(handle: &dyn Any) -> Option<Self> {
        handle.downcast_ref::<IUnknown>().cloned().map(Self)
    }
}

/// What the mouse did last, as the next thing it does depends on it.
#[derive(Debug, Clone, Copy, Default)]
struct Mouse {
    x: f64,
    y: f64,
    /// The buttons and keys held.
    held: i32,
    /// When and where the main button last went down, until that made a double click.
    pressed: Option<(Instant, f64, f64)>,
    /// What is left of scrolls smaller than the engine can be told.
    left: (f64, f64),
}

/// One page.
struct Tab {
    id: String,
    opener: Option<String>,
    composition: ICoreWebView2CompositionController,
    controller: ICoreWebView2Controller,
    page: ICoreWebView2,
    links: Links,
}

/// `WebView2` with a profile of its own.
pub(super) struct Engine {
    me: Weak<Self>,
    environment: ICoreWebView2Environment,
    outside: Arc<Outside>,
    /// Told when the engine's processes have ended.
    end: RefCell<Option<Sender<()>>>,
    tabs: RefCell<Vec<Rc<Tab>>>,
    front: RefCell<Option<String>>,
    target: RefCell<Option<Target>>,
    view: Cell<View>,
    mouse: Cell<Mouse>,
    made: Cell<u64>,
}

/// Says what went wrong, in words for the person when they can do something about it.
fn failed(error: &windows::core::Error) -> String {
    if error.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) {
        "Microsoft Edge WebView2 is not installed. Install the WebView2 Runtime from Microsoft, then try again.".into()
    } else {
        format!("WebView2 failed: {error}")
    }
}

impl Engine {
    /// Starts `WebView2` with its profile in `dir`.
    pub(super) fn start(dir: &Path, outside: Arc<Outside>, end: Sender<()>, done: Done<Rc<Self>>) {
        // Either the handler or a failure to call it needs this.
        let done = Rc::new(Cell::new(Some(done)));
        let made = Rc::clone(&done);
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |result, environment| {
                let Some(done) = made.take() else {
                    return Ok(());
                };
                match result.and(environment.ok_or_else(windows::core::Error::empty)) {
                    Ok(environment) => done(Ok(Rc::new_cyclic(|me| Self {
                        me: Weak::clone(me),
                        environment,
                        outside,
                        end: RefCell::new(Some(end)),
                        tabs: RefCell::default(),
                        front: RefCell::default(),
                        target: RefCell::default(),
                        view: Cell::default(),
                        mouse: Cell::default(),
                        made: Cell::default(),
                    }))),
                    Err(error) => done(Err(failed(&error))),
                }
                Ok(())
            },
        ));
        let dir = CoTaskMemPWSTR::from(&*dir.to_string_lossy());
        let options = CoreWebView2EnvironmentOptions::default();
        // SAFETY: nothing else has the options yet, and the folder's name outlives the call.
        let asked = unsafe {
            options.set_additional_browser_arguments(
                "--mute-audio --disable-background-networking --no-first-run".into(),
            );
            let options: ICoreWebView2EnvironmentOptions = options.into();
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                *dir.as_ref().as_pcwstr(),
                &options,
                &handler,
            )
        };
        if let Err(error) = asked
            && let Some(done) = done.take()
        {
            done(Err(failed(&error)));
        }
    }

    pub(super) fn pages(&self) -> Vec<Page> {
        self.all()
            .iter()
            .map(|tab| Page {
                id: tab.id.clone(),
                url: tab.url(),
                opener: tab.opener.clone(),
            })
            .collect()
    }

    pub(super) fn open(&self, behind: bool, done: Done<String>) {
        self.make(
            None,
            behind,
            Box::new(move |tab| done(tab.map(|tab| tab.id.clone()))),
        );
    }

    /// Makes a page, opened by `opener` when one is named.
    fn make(&self, opener: Option<String>, behind: bool, done: Done<Rc<Tab>>) {
        let done = Rc::new(Cell::new(Some(done)));
        let made = Rc::clone(&done);
        let me = Weak::clone(&self.me);
        let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
            move |result, composition| {
                let Some(done) = made.take() else {
                    return Ok(());
                };
                let tab = result
                    .and(composition.ok_or_else(windows::core::Error::empty))
                    .map_err(|error| failed(&error))
                    .and_then(|composition| {
                        let engine = me.upgrade().ok_or("the web engine has ended")?;
                        engine
                            .take_in(composition, opener, behind)
                            .map_err(|error| failed(&error))
                    });
                done(tab);
                Ok(())
            },
        ));
        let asked = self
            .environment
            .cast::<ICoreWebView2Environment3>()
            .and_then(|environment| {
                // SAFETY: the parent is a window of this thread that outlives the page.
                unsafe {
                    environment.CreateCoreWebView2CompositionController(self.parent(), &handler)
                }
            });
        if let Err(error) = asked
            && let Some(done) = done.take()
        {
            done(Err(failed(&error)));
        }
    }

    /// The window pages belong to: Patchwork's while they are shown in it.
    fn parent(&self) -> HWND {
        let window = if self.target.borrow().is_some() {
            WINDOW.load(Ordering::Acquire)
        } else {
            HOST.get().map_or(0, |host| host.window)
        };
        hwnd(window)
    }

    /// Adds the page `composition` made, listening to what it has to say.
    fn take_in(
        self: &Rc<Self>,
        composition: ICoreWebView2CompositionController,
        opener: Option<String>,
        behind: bool,
    ) -> windows::core::Result<Rc<Tab>> {
        let controller: ICoreWebView2Controller = composition.cast()?;
        // SAFETY: the controller was just made and this is its thread.
        let page = unsafe { controller.CoreWebView2()? };
        self.made.set(self.made.get() + 1);
        let tab = Rc::new(Tab {
            id: format!("page-{}", self.made.get()),
            opener,
            composition,
            controller,
            page,
            links: Links::default(),
        });
        self.listen(&tab)?;
        let scaled: ICoreWebView2Controller3 = tab.controller.cast()?;
        // SAFETY: the page's interfaces are used on their own thread.
        unsafe {
            scaled.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS)?;
            scaled.SetShouldDetectMonitorScaleChanges(false)?;
            tab.controller.SetIsVisible(true)?;
            tab.page.Settings()?.SetIsStatusBarEnabled(false)
        }?;
        tab.fit(self.view.get())?;
        self.tabs.borrow_mut().push(Rc::clone(&tab));
        if !behind || self.front.borrow().is_none() {
            self.show(&tab.id);
        }
        Ok(tab)
    }

    /// Has the engine hear what `tab` does.
    fn listen(self: &Rc<Self>, tab: &Rc<Tab>) -> windows::core::Result<()> {
        // The handlers belong to the page, so they must not keep it or the engine.
        let (me, this) = (Weak::clone(&self.me), Rc::downgrade(tab));
        let mut token = 0;
        let opened = NewWindowRequestedEventHandler::create(Box::new({
            let (me, this) = (Weak::clone(&me), Weak::clone(&this));
            move |_, args| {
                if let (Some(engine), Some(tab), Some(args)) = (me.upgrade(), this.upgrade(), args)
                {
                    engine.open_for(&tab, args)?;
                }
                Ok(())
            }
        }));
        let closed = WindowCloseRequestedEventHandler::create(Box::new({
            let (me, this) = (Weak::clone(&me), Weak::clone(&this));
            move |_, _| {
                if let (Some(engine), Some(tab)) = (me.upgrade(), this.upgrade()) {
                    engine.close_page(&tab.id);
                }
                Ok(())
            }
        }));
        let failed = ProcessFailedEventHandler::create(Box::new({
            let me = Weak::clone(&me);
            move |_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    // SAFETY: the argument is written before the call comes back.
                    unsafe { args.ProcessFailedKind(&raw mut kind)? };
                }
                log::warn!("a web engine's process ended: {kind:?}");
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                    && let Some(engine) = me.upgrade()
                {
                    engine.outside.alive.store(false, Ordering::Release);
                    // Without its pages, everyone who listens hears that they closed.
                    engine.tabs.take();
                }
                Ok(())
            }
        }));
        let pointed = CursorChangedEventHandler::create(Box::new({
            let this = Weak::clone(&this);
            move |_, _| {
                if let (Some(engine), Some(tab)) = (me.upgrade(), this.upgrade())
                    && engine.front.borrow().as_ref() == Some(&tab.id)
                {
                    engine.outside.point_with(Some(tab.cursor()));
                }
                Ok(())
            }
        }));
        // SAFETY: the page keeps the handlers, which are called on this thread.
        unsafe {
            tab.page.add_NewWindowRequested(&opened, &raw mut token)?;
            tab.page.add_WindowCloseRequested(&closed, &raw mut token)?;
            tab.page.add_ProcessFailed(&failed, &raw mut token)?;
            tab.composition.add_CursorChanged(&pointed, &raw mut token)
        }?;
        for event in EVENTS {
            let this = Weak::clone(&this);
            let heard =
                DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    if let (Some(tab), Some(args)) = (this.upgrade(), args) {
                        let mut params = PWSTR::null();
                        // SAFETY: the text is written before the call comes back, and is this
                        // handler's to free.
                        let params = unsafe {
                            args.ParameterObjectAsJson(&raw mut params)?;
                            take_pwstr(params)
                        };
                        let params = serde_json::from_str(&params).unwrap_or_default();
                        tab.links.tell(event, &params);
                    }
                    Ok(())
                }));
            let name = CoTaskMemPWSTR::from(event);
            // SAFETY: the event's name outlives the call, and the page keeps the handler.
            unsafe {
                tab.page
                    .GetDevToolsProtocolEventReceiver(*name.as_ref().as_pcwstr())?
                    .add_DevToolsProtocolEventReceived(&heard, &raw mut token)
            }?;
        }
        Ok(())
    }

    /// Gives `tab` the page it asked for, as another of ours.
    fn open_for(
        &self,
        tab: &Tab,
        args: ICoreWebView2NewWindowRequestedEventArgs,
    ) -> windows::core::Result<()> {
        // SAFETY: the request is answered on the thread it came in on.
        let deferral = unsafe {
            args.SetHandled(true)?;
            args.GetDeferral()?
        };
        self.make(
            Some(tab.id.clone()),
            false,
            Box::new(move |made| {
                // SAFETY: the deferral keeps the request open until it is completed.
                let given = made.and_then(|made| unsafe {
                    args.SetNewWindow(&made.page)
                        .map_err(|error| error.to_string())
                });
                if let Err(error) = given {
                    log::warn!("a page could not be opened: {error}");
                }
                // SAFETY: as above, and this is the one time it is completed.
                if let Err(error) = unsafe { deferral.Complete() } {
                    log::debug!("a page's opener was not answered: {error}");
                }
            }),
        );
        Ok(())
    }

    /// The pages, apart from the list, which can change while the engine is spoken to.
    fn all(&self) -> Vec<Rc<Tab>> {
        self.tabs.borrow().clone()
    }

    fn tab(&self, id: &str) -> Option<Rc<Tab>> {
        self.tabs.borrow().iter().find(|tab| tab.id == id).cloned()
    }

    fn front(&self) -> Option<Rc<Tab>> {
        let front = self.front.borrow().clone()?;
        self.tab(&front)
    }

    pub(super) fn show(&self, id: &str) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        if let Some(before) = self.front()
            && before.id != tab.id
        {
            before.put_on(None);
        }
        *self.front.borrow_mut() = Some(tab.id.clone());
        let target = self.target.borrow().clone();
        if target.is_some() {
            tab.put_on(target.as_ref());
        }
        self.outside.point_with(Some(tab.cursor()));
        // The window commits its composition when it hears of this.
        self.outside.notify();
    }

    pub(super) fn close_page(&self, id: &str) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let in_front = self.front.borrow().as_deref() == Some(id);
        self.tabs.borrow_mut().retain(|tab| tab.id != id);
        tab.close();
        if in_front {
            self.front.take();
            let next = tab
                .opener
                .as_deref()
                .and_then(|opener| self.tab(opener))
                .or_else(|| self.tabs.borrow().last().cloned());
            if let Some(next) = next {
                self.show(&next.id);
            }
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
    pub(super) fn say(&self, page: &str, link: u64, id: u64, method: &str, params: &Value) {
        let Some(tab) = self.tab(page) else {
            return;
        };
        let this = Rc::downgrade(&tab);
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
            move |result, said: String| {
                if let Some(tab) = this.upgrade() {
                    let said: Value = serde_json::from_str(&said).unwrap_or_default();
                    let answer = match result {
                        Ok(()) => Ok(said),
                        Err(error) => Err(said["message"]
                            .as_str()
                            .map_or_else(|| error.to_string(), str::to_string)),
                    };
                    tab.links.answer(link, id, answer);
                }
                Ok(())
            },
        ));
        let name = CoTaskMemPWSTR::from(method);
        let params = CoTaskMemPWSTR::from(&*params.to_string());
        // SAFETY: both texts outlive the call, and the page keeps the handler.
        let asked = unsafe {
            tab.page.CallDevToolsProtocolMethod(
                *name.as_ref().as_pcwstr(),
                *params.as_ref().as_pcwstr(),
                &handler,
            )
        };
        if let Err(error) = asked {
            tab.links.answer(link, id, Err(error.to_string()));
        }
    }

    pub(super) fn attach(&self, target: Target) {
        self.target.replace(Some(target));
        self.adopt();
        if let Some(tab) = self.front() {
            tab.put_on(self.target.borrow().clone().as_ref());
        }
    }

    pub(super) fn detach(&self) {
        if let Some(tab) = self.front() {
            tab.put_on(None);
        }
        self.target.take();
        self.adopt();
    }

    /// Gives every page to the window they belong to now.
    fn adopt(&self) {
        let parent = self.parent();
        for tab in self.all() {
            // SAFETY: both windows are of this thread.
            if let Err(error) = unsafe { tab.controller.SetParentWindow(parent) } {
                log::warn!("a page could not change windows: {error}");
            }
        }
    }

    pub(super) fn resize(&self, view: View) {
        if self.view.replace(view) == view {
            return;
        }
        for tab in self.all() {
            if let Err(error) = tab.fit(view) {
                log::warn!("a page could not be resized: {error}");
            }
        }
    }

    pub(super) fn hold(&self, held: Modifiers) {
        let mut mouse = self.mouse.get();
        mouse.held &= !(HELD_SHIFT | HELD_CONTROL);
        if held.shift {
            mouse.held |= HELD_SHIFT;
        }
        if held.control {
            mouse.held |= HELD_CONTROL;
        }
        self.mouse.set(mouse);
    }

    pub(super) fn pointer(&self, pointer: Pointer) {
        let Some(tab) = self.front() else {
            return;
        };
        let mut mouse = self.mouse.get();
        match pointer {
            Pointer::Move { x, y } => {
                (mouse.x, mouse.y) = (x, y);
                self.point(&tab, &mouse, COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE, 0);
            }
            Pointer::Leave => self.point(&tab, &mouse, COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, 0),
            Pointer::Press(button) => {
                let (bit, data, down, _) = wires(button);
                mouse.held |= bit;
                let again = button == Button::Left && mouse.again();
                let kind = if again {
                    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOUBLE_CLICK
                } else {
                    down
                };
                mouse.pressed =
                    (button == Button::Left && !again).then(|| (Instant::now(), mouse.x, mouse.y));
                // SAFETY: the page's interfaces are used on their own thread.
                if let Err(error) = unsafe { tab.controller.NotifyParentWindowPositionChanged() } {
                    log::debug!("a page was not told where its window is: {error}");
                }
                self.point(&tab, &mouse, kind, data);
            }
            Pointer::Release(button) => {
                let (bit, data, _, up) = wires(button);
                mouse.held &= !bit;
                self.point(&tab, &mouse, up, data);
            }
            Pointer::Scroll { x, y, .. } => {
                // A page moves by a pixel for each step of the wheel's 120, as Patchwork's own
                // views do. Sideways the wheel counts the other way.
                let turned = (mouse.left.0 - x, mouse.left.1 + y);
                let whole = (turned.0.trunc(), turned.1.trunc());
                mouse.left = (turned.0 - whole.0, turned.1 - whole.1);
                for (kind, by) in [
                    (COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL, whole.0),
                    (COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL, whole.1),
                ] {
                    if by != 0. {
                        self.point(&tab, &mouse, kind, by as i32);
                    }
                }
            }
        }
        self.mouse.set(mouse);
    }

    /// Tells `tab` one thing the mouse did.
    fn point(&self, tab: &Tab, mouse: &Mouse, kind: COREWEBVIEW2_MOUSE_EVENT_KIND, data: i32) {
        let scale = self.view.get().scale;
        let at = POINT {
            x: (mouse.x * scale).round() as i32,
            y: (mouse.y * scale).round() as i32,
        };
        // The data is a signed number in an unsigned field, as in the system's own messages.
        // SAFETY: the page's interfaces are used on their own thread.
        let told = unsafe {
            tab.composition.SendMouseInput(
                kind,
                COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(mouse.held),
                data as u32,
                at,
            )
        };
        if let Err(error) = told {
            log::debug!("a page did not take the mouse: {error}");
        }
    }

    /// Closes every page, and tells when the engine's processes have ended.
    pub(super) fn close(&self) {
        if let Some(end) = self.end.take()
            && let Ok(environment) = self.environment.cast::<ICoreWebView2Environment5>()
        {
            let mut token = 0;
            let keep = RefCell::new(Some(self.environment.clone()));
            let ended = BrowserProcessExitedEventHandler::create(Box::new(move |_, _| {
                let _ = end.send(());
                keep.take();
                Ok(())
            }));
            // SAFETY: the environment keeps the handler, which keeps it until it is called.
            let heard = unsafe { environment.add_BrowserProcessExited(&ended, &raw mut token) };
            if let Err(error) = heard {
                log::debug!("a web engine will not say when it ends: {error}");
            }
        }
        for tab in self.tabs.take() {
            tab.close();
        }
    }
}

impl Mouse {
    /// Whether a press here and now is the second of a double click.
    fn again(&self) -> bool {
        // SAFETY: the call takes nothing and cannot fail.
        let within = Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }));
        self.pressed.is_some_and(|(when, x, y)| {
            when.elapsed() < within
                && (x - self.x).abs() <= DOUBLE_CLICK_REACH
                && (y - self.y).abs() <= DOUBLE_CLICK_REACH
        })
    }
}

/// What the engine calls `button`: the bit that says it is held, its number when it has one,
/// and its going down and coming up.
fn wires(
    button: Button,
) -> (
    i32,
    i32,
    COREWEBVIEW2_MOUSE_EVENT_KIND,
    COREWEBVIEW2_MOUSE_EVENT_KIND,
) {
    match button {
        Button::Left => (
            HELD_LEFT,
            0,
            COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN,
            COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP,
        ),
        Button::Middle => (
            HELD_MIDDLE,
            0,
            COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN,
            COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP,
        ),
        Button::Right => (
            HELD_RIGHT,
            0,
            COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN,
            COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP,
        ),
        Button::Back => (
            HELD_BACK,
            1,
            COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN,
            COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP,
        ),
        Button::Forward => (
            HELD_FORWARD,
            2,
            COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN,
            COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP,
        ),
    }
}

impl Tab {
    /// The address the page is at.
    fn url(&self) -> String {
        let mut url = PWSTR::null();
        // SAFETY: the text is written before the call comes back, and is ours to free.
        unsafe {
            if self.page.Source(&raw mut url).is_err() {
                return String::new();
            }
            take_pwstr(url)
        }
    }

    /// How the page wants the pointer to look. A picture of its own has no name.
    fn cursor(&self) -> Cursor {
        let mut id = 0;
        // SAFETY: the number is written before the call comes back.
        if unsafe { self.composition.SystemCursorId(&raw mut id) }.is_err() {
            return Cursor::Default;
        }
        [
            (IDC_IBEAM, Cursor::Text),
            (IDC_HAND, Cursor::Pointer),
            (IDC_WAIT, Cursor::Wait),
            (IDC_CROSS, Cursor::Crosshair),
            (IDC_SIZENWSE, Cursor::NwseResize),
            (IDC_SIZENESW, Cursor::NeswResize),
            (IDC_SIZEWE, Cursor::EwResize),
            (IDC_SIZENS, Cursor::NsResize),
            (IDC_SIZEALL, Cursor::Move),
            (IDC_NO, Cursor::NotAllowed),
            (IDC_APPSTARTING, Cursor::Progress),
            (IDC_HELP, Cursor::Help),
        ]
        .into_iter()
        .find(|(name, _)| name.0 as usize == id as usize)
        .map_or(Cursor::Default, |(_, cursor)| cursor)
    }

    /// Draws the page on `target`, or nowhere.
    fn put_on(&self, target: Option<&Target>) {
        // SAFETY: the target is a visual of the window's composition, which this holds on to.
        let put = unsafe {
            self.composition
                .SetRootVisualTarget(target.map(|target| &target.0))
        };
        if let Err(error) = put {
            log::warn!("a page could not be put in the window: {error}");
        }
    }

    /// Gives the page the room `view`.
    fn fit(&self, view: View) -> windows::core::Result<()> {
        let pixels = |side: u32| (f64::from(side) * view.scale).round() as i32;
        // SAFETY: the page's interfaces are used on their own thread.
        unsafe {
            self.controller
                .cast::<ICoreWebView2Controller3>()?
                .SetRasterizationScale(view.scale)?;
            self.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: pixels(view.width),
                bottom: pixels(view.height),
            })
        }
    }

    fn close(&self) {
        // SAFETY: the page's interfaces are used on their own thread.
        if let Err(error) = unsafe { self.controller.Close() } {
            log::debug!("a page did not close: {error}");
        }
    }
}
