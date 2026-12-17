//! A place in Patchwork's window for a page, on Windows.
//!
//! The pane is a child window of Patchwork's own with a composition visual of its own, which the
//! page draws into. The system's compositor puts it on the screen at the display's pace, so the
//! window is not drawn again for it. The pane lets the mouse through to Patchwork's window, which
//! passes it on to the page.

#![expect(
    unsafe_code,
    reason = "the pane is made of Win32 and DirectComposition calls"
)]

use std::sync::Once;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{E_HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, RegisterClassW, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNA, SetWindowPos, ShowWindow, WM_NCHITTEST, WNDCLASSW, WS_CHILD,
    WS_CLIPSIBLINGS, WS_EX_NOREDIRECTIONBITMAP,
};
use windows::core::{IUnknown, Interface, PCWSTR, w};

use crate::Target;

/// The class of every pane's window.
const CLASS: PCWSTR = w!("PatchworkPage");

/// A child window of Patchwork's that shows a page.
#[derive(Debug)]
pub struct Pane {
    window: HWND,
    device: IDCompositionDevice,
    /// Keeps the visual on the window.
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
}

impl Pane {
    /// Makes a hidden pane in `parent`, which must be a window of this thread.
    ///
    /// # Errors
    ///
    /// Returns an error when `parent` is not a Win32 window, or the system cannot make the pane.
    pub fn new(parent: &impl HasWindowHandle) -> windows::core::Result<Self> {
        let handle = parent
            .window_handle()
            .map_err(|error| windows::core::Error::new(E_HANDLE, error.to_string()))?;
        let RawWindowHandle::Win32(parent) = handle.as_raw() else {
            return Err(windows::core::Error::new(E_HANDLE, "not a Win32 window"));
        };
        let parent = HWND(parent.hwnd.get() as *mut core::ffi::c_void);
        register_class()?;
        // SAFETY: the parent is a live window of this thread, the class was registered above,
        // and every object made here is kept by the pane until it is dropped.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let window = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                CLASS,
                PCWSTR::null(),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                Some(module.into()),
                None,
            )?;
            let made = (|| {
                let device: IDCompositionDevice = DCompositionCreateDevice(None::<&IDXGIDevice>)?;
                let target = device.CreateTargetForHwnd(window, true)?;
                let visual = device.CreateVisual()?;
                target.SetRoot(&visual)?;
                device.Commit()?;
                Ok((device, target, visual))
            })();
            match made {
                Ok((device, target, visual)) => Ok(Self {
                    window,
                    device,
                    _target: target,
                    visual,
                }),
                Err(error) => {
                    let _ = DestroyWindow(window);
                    Err(error)
                }
            }
        }
    }

    /// The visual a page is drawn into.
    ///
    /// # Errors
    ///
    /// Returns an error when the visual does not give the interface a page takes.
    pub fn target(&self) -> windows::core::Result<Target> {
        let unknown: IUnknown = self.visual.cast()?;
        Target::new(&unknown).ok_or_else(windows::core::Error::empty)
    }

    /// Puts the pane at `x`, `y` in device pixels of the window, `width` by `height`.
    pub fn place(&self, x: i32, y: i32, width: i32, height: i32) {
        // SAFETY: the window is the pane's own and lives until it is dropped.
        let placed = unsafe {
            SetWindowPos(
                self.window,
                None,
                x,
                y,
                width.max(0),
                height.max(0),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        if let Err(error) = placed {
            log::warn!("a page could not be placed: {error}");
        }
    }

    /// Shows or hides the pane.
    pub fn set_visible(&self, visible: bool) {
        // SAFETY: the window is the pane's own and lives until it is dropped. The result says
        // whether it was visible before, which nothing here needs.
        let _ = unsafe { ShowWindow(self.window, if visible { SW_SHOWNA } else { SW_HIDE }) };
    }

    /// Puts what changed in the pane's visual on the screen.
    pub fn commit(&self) {
        // SAFETY: the device is the pane's own.
        if let Err(error) = unsafe { self.device.Commit() } {
            log::warn!("a page's pane could not be updated: {error}");
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        // SAFETY: the window is the pane's own, and nothing uses it after this.
        if let Err(error) = unsafe { DestroyWindow(self.window) } {
            log::debug!("a page's pane was already gone: {error}");
        }
    }
}

/// Registers the class of the panes' windows, once.
fn register_class() -> windows::core::Result<()> {
    static REGISTERED: Once = Once::new();
    let mut result = Ok(());
    REGISTERED.call_once(|| {
        // SAFETY: the class names a procedure that lives as long as the process.
        result = unsafe {
            GetModuleHandleW(None).and_then(|module| {
                let atom = RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(serve),
                    hInstance: module.into(),
                    lpszClassName: CLASS,
                    ..WNDCLASSW::default()
                });
                if atom == 0 {
                    Err(windows::core::Error::from_thread())
                } else {
                    Ok(())
                }
            })
        };
    });
    result
}

/// Lets the mouse through to Patchwork's window, which passes it on to the page.
extern "system" fn serve(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    if message == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    // SAFETY: these are the values this procedure was called with.
    unsafe { DefWindowProcW(window, message, wide, long) }
}
