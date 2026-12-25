//! GPUI's platform on the guest thread: tasks and timers, with no window, no text system and no
//! drawing. The app draws by sending Loom frames to Java.

mod dispatcher;
mod queue;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use futures::channel::oneshot;
use gpui::{
    Action, AnyWindowHandle, BackgroundExecutor, ClipboardItem, CursorStyle, DummyKeyboardMapper,
    ForegroundExecutor, Keymap, Menu, MenuItem, NoopTextSystem, PathPromptOptions, Platform,
    PlatformDisplay, PlatformInfo, PlatformKeyboardLayout, PlatformKeyboardMapper,
    PlatformTextSystem, PlatformWindow, Priority, Result, RunnableVariant, Task, ThermalState,
    WindowAppearance, WindowParams,
};

use self::dispatcher::GuestDispatcher;
use self::queue::{Receiver, Sender};

pub(crate) enum Job {
    Run(RunnableVariant),
    Wake,
}

static WAKER: OnceLock<Sender<Job>> = OnceLock::new();
static WAKE_QUEUED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ON_WAKE: RefCell<Option<Box<dyn FnMut()>>> = RefCell::new(None);
}

/// Asks the guest thread to run its [`on_wake`] callback soon. Any thread may call it, and
/// calls that come before the callback runs fold into one.
pub fn wake() {
    let Some(sender) = WAKER.get() else {
        return;
    };
    if WAKE_QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    if sender.send(Priority::High, Job::Wake).is_err() {
        WAKE_QUEUED.store(false, Ordering::Release);
    }
}

/// Sets what the guest thread runs on each [`wake`]. Call it on the guest thread.
pub fn on_wake(callback: impl FnMut() + 'static) {
    ON_WAKE.with(|slot| slot.replace(Some(Box::new(callback))));
}

fn woke() {
    WAKE_QUEUED.store(false, Ordering::Release);
    let callback = ON_WAKE.with(RefCell::take);
    if let Some(mut callback) = callback {
        callback();
        ON_WAKE.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                *slot = Some(callback);
            }
        });
    }
}

/// GPUI's platform on the guest thread.
pub struct GuestPlatform {
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    main_receiver: Receiver<Job>,
    text_system: Arc<NoopTextSystem>,
    files: PathBuf,
    quit_requested: Cell<bool>,
    clipboard: RefCell<Option<ClipboardItem>>,
}

impl std::fmt::Debug for GuestPlatform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuestPlatform").finish_non_exhaustive()
    }
}

impl GuestPlatform {
    /// Creates the platform for the app whose files live in `files`. Call it on the guest
    /// thread, which then runs the app.
    #[must_use]
    pub fn new(files: PathBuf) -> Self {
        let (main_sender, main_receiver) = queue::channel();
        if WAKER.set(main_sender.clone()).is_err() {
            log::warn!("a second guest platform shares the first one's wake-ups");
        }
        let dispatcher = Arc::new(GuestDispatcher::new(main_sender));
        let foreground_executor = ForegroundExecutor::new(dispatcher);
        let background_executor = foreground_executor.background_executor();
        Self {
            background_executor,
            foreground_executor,
            main_receiver,
            text_system: Arc::new(NoopTextSystem::new()),
            files,
            quit_requested: Cell::new(false),
            clipboard: RefCell::new(None),
        }
    }
}

struct GuestKeyboardLayout;

impl PlatformKeyboardLayout for GuestKeyboardLayout {
    fn id(&self) -> &'static str {
        "android"
    }

    fn name(&self) -> &'static str {
        "Android"
    }
}

impl Platform for GuestPlatform {
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo {
            os: gpui::OperatingSystem::Android,
            target: gpui::PlatformTarget::Native,
        }
    }

    fn background_executor(&self) -> BackgroundExecutor {
        self.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        Arc::clone(&self.text_system) as Arc<dyn PlatformTextSystem>
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        on_finish_launching();
        while !self.quit_requested.get() {
            match self.main_receiver.pop() {
                Some(Job::Run(runnable)) => dispatcher::run(runnable),
                Some(Job::Wake) => woke(),
                None => break,
            }
        }
    }

    fn quit(&self) {
        self.quit_requested.set(true);
        wake();
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<std::ffi::OsString>) {
        log::warn!("an Android app cannot restart itself");
    }

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        Vec::new()
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }

    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn active_window(&self) -> Option<AnyWindowHandle> {
        None
    }

    fn open_window(
        &self,
        _handle: AnyWindowHandle,
        _options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        anyhow::bail!("the guest platform draws through Loom and opens no windows")
    }

    fn window_appearance(&self) -> WindowAppearance {
        if crate::events::is_dark() {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        }
    }

    fn open_url(&self, url: &str) {
        crate::bridge::call("open_url", url);
    }

    fn on_open_urls(&self, _callback: Box<dyn FnMut(Vec<String>)>) {}

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        let (sender, receiver) = oneshot::channel();
        _ = sender.send(Err(anyhow::anyhow!(
            "file pickers are not supported on Android"
        )));
        receiver
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        let (sender, receiver) = oneshot::channel();
        _ = sender.send(Err(anyhow::anyhow!(
            "save dialogs are not supported on Android"
        )));
        receiver
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {}

    fn open_with_system(&self, _path: &Path) {}

    fn on_quit(&self, _callback: Box<dyn FnMut() -> bool>) {}

    fn on_reopen(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {}

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {}

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, _callback: Box<dyn FnMut()>) {}

    fn prevent_idle_sleep(&self, _reason: &str) -> Task<Result<gpui::ActivityGuard>> {
        Task::ready(Err(anyhow::anyhow!(
            "keeping the screen on is not supported on Android yet"
        )))
    }

    fn app_path(&self) -> Result<PathBuf> {
        Ok(self.files.clone())
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        anyhow::bail!("an Android app has no auxiliary executables: {name}")
    }

    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        self.clipboard.borrow().clone()
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        if let Some(text) = item.text() {
            crate::bridge::call("copy", &text);
        }
        self.clipboard.replace(Some(item));
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn read_from_primary(&self) -> Option<ClipboardItem> {
        None
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn write_to_primary(&self, _item: ClipboardItem) {}

    fn write_credentials(&self, _url: &str, _username: &str, _password: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow::anyhow!(
            "credentials are not supported on Android yet"
        )))
    }

    fn read_credentials(&self, _url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Ok(None))
    }

    fn delete_credentials(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(GuestKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn on_keyboard_layout_change(&self, _callback: Box<dyn FnMut()>) {}
}
