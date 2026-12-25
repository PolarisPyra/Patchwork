//! Native Win32 window chrome integration for Patchwork's custom title bar on Windows 10/11.
//!
//! GPUI's Windows backend (`gpui_platform_windows 0.3`) has several chrome limitations:
//! non-client hit testing relies on the previous frame's mouse hit test instead of the
//! `WM_NCHITTEST` coordinates, frame metrics swap X/Y system metrics and overlap the close
//! button, caption buttons lack mouse capture and leave tracking, non-client clicks are
//! routed through GPUI before `DefWindowProcW`, and maximized `WM_DPICHANGED` shrinks the
//! window inside the work area.
//!
//! This module installs a Win32 window subclass (`SetWindowSubclass`) on Patchwork's HWND
//! to handle non-client frame sizing, hit testing, cursor selection, caption button pointer
//! capture and visual states, native dragging/snapping/double-click maximize, and multi-DPI
//! maximized geometry using native Win32 APIs while keeping the existing GPUI title bar look.

#![expect(
    unsafe_code,
    reason = "Win32 window subclassing and non-client message handling require FFI calls"
)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, Entity, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Window,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT,
    TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, EnableMenuItem, GWL_STYLE, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetSystemMenu, GetWindowLongPtrW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT,
    HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed,
    MA_ACTIVATE, MF_BYCOMMAND, MF_DISABLED, MF_ENABLED, MF_GRAYED, NCCALCSIZE_PARAMS, PostMessageW,
    SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, SM_CXPADDEDBORDER,
    SM_CXSIZEFRAME, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN,
    TrackPopupMenu, USER_DEFAULT_SCREEN_DPI, WA_INACTIVE, WM_ACTIVATE, WM_CANCELMODE,
    WM_CAPTURECHANGED, WM_DPICHANGED, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCCALCSIZE,
    WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
    WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_SETCURSOR, WM_SIZE,
    WM_SYSCOMMAND, WM_WINDOWPOSCHANGED, WS_MAXIMIZEBOX, WS_THICKFRAME, WindowFromPoint,
};

/// Unique subclass ID (`"PWCH"`).
const SUBCLASS_ID: usize = 0x5057_4348;

/// Edge inset in device pixels when maximized on a monitor with an auto-hide taskbar,
/// matching Chromium and Windows Terminal so the pointer can still unhide the taskbar.
const AUTO_HIDE_TASKBAR_INSET: i32 = 2;

/// Fractional-DPI edge tolerance in logical pixels for Fitts's Law clamping at the top
/// and right edges of the window.
const EDGE_SNAP_TOLERANCE: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptionButton {
    Minimize,
    Maximize,
    Close,
}

impl CaptionButton {
    const fn from_hit_test(ht: u32) -> Option<Self> {
        match ht {
            HTMINBUTTON => Some(Self::Minimize),
            HTMAXBUTTON => Some(Self::Maximize),
            HTCLOSE => Some(Self::Close),
            _ => None,
        }
    }
}

/// Visual state for Windows caption buttons and inactive title bar styling, driven
/// authoritatively by Win32 window messages rather than GPUI's hover/active tracking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptionVisualState {
    pub(crate) hovered: Option<CaptionButton>,
    pub(crate) pressed: Option<CaptionButton>,
    pub(crate) pressed_inside: bool,
    pub(crate) maximized: bool,
    pub(crate) active: bool,
}

impl Default for CaptionVisualState {
    fn default() -> Self {
        Self {
            hovered: None,
            pressed: None,
            pressed_inside: false,
            maximized: false,
            active: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct LogicalRect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl LogicalRect {
    fn from_bounds(bounds: Bounds<Pixels>) -> Self {
        Self {
            left: f32::from(bounds.left()),
            top: f32::from(bounds.top()),
            right: f32::from(bounds.right()),
            bottom: f32::from(bounds.bottom()),
        }
    }

    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    fn contains_top_clamped(self, x: f32, y: f32) -> bool {
        let top = if self.top <= EDGE_SNAP_TOLERANCE {
            0.0
        } else {
            self.top
        };
        x >= self.left && x < self.right && y >= top && y < self.bottom
    }

    fn contains_top_right_clamped(self, x: f32, y: f32, client_right: f32) -> bool {
        let top = if self.top <= EDGE_SNAP_TOLERANCE {
            0.0
        } else {
            self.top
        };
        let right = if (client_right - self.right).abs() <= EDGE_SNAP_TOLERANCE {
            client_right + 1.0
        } else {
            self.right
        };
        x >= self.left && x < right && y >= top && y < self.bottom
    }
}

#[derive(Debug, Default, Clone)]
struct ChromeLayout {
    drag_area: Option<LogicalRect>,
    minimize: Option<LogicalRect>,
    maximize: Option<LogicalRect>,
    close: Option<LogicalRect>,
    interactive_rects: Vec<LogicalRect>,
}

struct ChromeState {
    layout: ChromeLayout,
    pending_layout: Option<ChromeLayout>,
    visual: CaptionVisualState,
    root_overlay_active: bool,
    workspace_overlay_active: bool,
    tracking_nc_leave: bool,
    notify_pending: Arc<AtomicBool>,
    notify_tx: Option<mpsc::UnboundedSender<()>>,
}

impl ChromeState {
    fn new(hwnd: HWND) -> Self {
        // SAFETY: `hwnd` is a valid top-level Win32 window on the current UI thread.
        let (maximized, active) = unsafe {
            let zoomed = IsZoomed(hwnd).as_bool();
            let active = GetActiveWindow() == hwnd || GetForegroundWindow() == hwnd;
            (zoomed, active)
        };
        Self {
            layout: ChromeLayout::default(),
            pending_layout: None,
            visual: CaptionVisualState {
                hovered: None,
                pressed: None,
                pressed_inside: false,
                maximized,
                active,
            },
            root_overlay_active: false,
            workspace_overlay_active: false,
            tracking_nc_leave: false,
            notify_pending: Arc::new(AtomicBool::new(false)),
            notify_tx: None,
        }
    }

    const fn overlay_active(&self) -> bool {
        self.root_overlay_active || self.workspace_overlay_active
    }

    fn schedule_redraw(&self) {
        if let Some(tx) = &self.notify_tx
            && !self.notify_pending.swap(true, Ordering::AcqRel)
        {
            let _ = tx.unbounded_send(());
        }
    }

    fn hit_test_caption_button(
        &self,
        lx: f32,
        ly: f32,
        client_right: f32,
    ) -> Option<CaptionButton> {
        if let Some(rect) = self.layout.close
            && rect.contains_top_right_clamped(lx, ly, client_right)
        {
            return Some(CaptionButton::Close);
        }
        if let Some(rect) = self.layout.maximize
            && rect.contains_top_clamped(lx, ly)
        {
            return Some(CaptionButton::Maximize);
        }
        if let Some(rect) = self.layout.minimize
            && rect.contains_top_clamped(lx, ly)
        {
            return Some(CaptionButton::Minimize);
        }
        None
    }

    fn hit_test_titlebar(&self, lx: f32, ly: f32, client_right: f32) -> u32 {
        if self.overlay_active() {
            return HTCLIENT;
        }
        if let Some(btn) = self.hit_test_caption_button(lx, ly, client_right) {
            return match btn {
                CaptionButton::Minimize => HTMINBUTTON,
                CaptionButton::Maximize => HTMAXBUTTON,
                CaptionButton::Close => HTCLOSE,
            };
        }
        if self
            .layout
            .interactive_rects
            .iter()
            .any(|rect| rect.contains(lx, ly))
        {
            return HTCLIENT;
        }
        if let Some(drag) = self.layout.drag_area
            && drag.contains_top_clamped(lx, ly)
        {
            return HTCAPTION;
        }
        HTCLIENT
    }
}

thread_local! {
    static STATES: RefCell<HashMap<isize, Rc<RefCell<ChromeState>>>> = RefCell::new(HashMap::new());
}

fn hwnd_of(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(HWND(win32.hwnd.get() as *mut core::ffi::c_void))
}

fn state_for(hwnd: HWND) -> Option<Rc<RefCell<ChromeState>>> {
    STATES.with(|map| map.borrow().get(&(hwnd.0 as isize)).map(Rc::clone))
}

/// Attaches Patchwork's Win32 chrome subclass to `window`. Idempotent per HWND.
pub(crate) fn attach(window: &Window) {
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    let key = hwnd.0 as isize;
    let already_attached = STATES.with(|map| map.borrow().contains_key(&key));
    if already_attached {
        return;
    }

    let state = Rc::new(RefCell::new(ChromeState::new(hwnd)));
    STATES.with(|map| {
        map.borrow_mut().insert(key, Rc::clone(&state));
    });

    // SAFETY: `hwnd` is a valid window owned by the current UI thread, `subclass_proc` has
    // the Win32 `SUBCLASSPROC` ABI, and `WM_NCDESTROY` removes the subclass cleanly.
    let installed =
        unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0).as_bool() };
    if !installed {
        STATES.with(|map| {
            map.borrow_mut().remove(&key);
        });
        log::warn!("could not install Win32 chrome subclass");
        return;
    }

    // Trigger `WM_NCCALCSIZE` immediately so our frame calculation replaces GPUI's initial one.
    // SAFETY: `hwnd` is valid and `SWP_FRAMECHANGED` with `SWP_NOMOVE | SWP_NOSIZE` only
    // recalculates the non-client frame.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Connects Win32 visual state updates (caption hover/press, activation, maximize/restore)
/// to a coalesced GPUI notification on `target` (typically `toolbar_region`).
pub(crate) fn watch<V: 'static>(
    window: &Window,
    target: &Entity<V>,
    cx: &mut gpui::Context<crate::window::Workspace>,
) {
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    let Some(state) = state_for(hwnd) else {
        return;
    };
    let (tx, mut rx) = mpsc::unbounded();
    let pending = {
        let mut s = state.borrow_mut();
        s.notify_tx = Some(tx);
        Arc::clone(&s.notify_pending)
    };
    let weak = target.downgrade();
    cx.spawn(async move |_, cx| {
        while rx.next().await.is_some() {
            pending.store(false, Ordering::Release);
            if weak.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        }
    })
    .detach();
}

/// Current authoritative Windows caption button and activation/maximized visual state.
pub(crate) fn visual_state(window: &Window) -> CaptionVisualState {
    let Some(hwnd) = hwnd_of(window) else {
        return CaptionVisualState {
            maximized: window.is_maximized(),
            active: window.is_window_active(),
            ..CaptionVisualState::default()
        };
    };
    state_for(hwnd).map_or_else(
        || CaptionVisualState {
            maximized: window.is_maximized(),
            active: window.is_window_active(),
            ..CaptionVisualState::default()
        },
        |state| state.borrow().visual,
    )
}

/// Clears recorded title bar regions when no `TitleBar` is rendered (e.g., onboarding).
pub(crate) fn clear_layout(window: &Window) {
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    if let Some(state) = state_for(hwnd) {
        let mut s = state.borrow_mut();
        s.layout = ChromeLayout::default();
        s.pending_layout = None;
    }
}

/// Records whether a root-level overlay (Quilt dialog or GPUI prompt) is currently open.
pub(crate) fn set_root_overlay_active(window: &Window, active: bool) {
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    if let Some(state) = state_for(hwnd) {
        let should_release = {
            let mut s = state.borrow_mut();
            if s.root_overlay_active == active {
                false
            } else {
                s.root_overlay_active = active;
                active && clear_caption_interaction(&mut s)
            }
        };
        if should_release {
            release_caption_capture(hwnd);
        }
    }
}

/// Records whether a workspace-level overlay (dialogs, machine menu, context menu) is open.
pub(crate) fn set_workspace_overlay_active(window: &Window, active: bool) {
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    if let Some(state) = state_for(hwnd) {
        let should_release = {
            let mut s = state.borrow_mut();
            if s.workspace_overlay_active == active {
                false
            } else {
                s.workspace_overlay_active = active;
                active && clear_caption_interaction(&mut s)
            }
        };
        if should_release {
            release_caption_capture(hwnd);
        }
    }
}

/// Clears caption hover/press state and returns whether a caption press held mouse capture.
fn clear_caption_interaction(state: &mut ChromeState) -> bool {
    let was_pressed = state.visual.pressed.take().is_some();
    let changed = was_pressed
        || state.visual.hovered.take().is_some()
        || std::mem::take(&mut state.visual.pressed_inside);
    if changed {
        state.schedule_redraw();
    }
    was_pressed
}

/// Releases mouse capture when this HWND holds it. Must never be called while `ChromeState`
/// is borrowed because `ReleaseCapture` synchronously dispatches `WM_CAPTURECHANGED`.
fn release_caption_capture(hwnd: HWND) {
    // SAFETY: `GetCapture` and `ReleaseCapture` are safe thread-local Win32 queries/calls.
    unsafe {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }
}

/// Wraps the `TitleBar` root so each frame's `prepaint` atomically collects fresh layout
/// bounds for the drag bar, caption buttons, and interactive toolbar controls.
pub(crate) fn track_title_bar(child: impl IntoElement) -> AnyElement {
    TitleBarFrameElement {
        child: Some(child.into_any_element()),
    }
    .into_any_element()
}

/// Tags an element as the title bar's draggable area (`HTCAPTION`).
pub(crate) fn track_drag_area(child: impl IntoElement) -> AnyElement {
    TrackRegionElement {
        kind: TrackKind::DragArea,
        child: Some(child.into_any_element()),
    }
    .into_any_element()
}

/// Tags an element as one of the three native caption buttons.
pub(crate) fn track_caption_button(button: CaptionButton, child: impl IntoElement) -> AnyElement {
    TrackRegionElement {
        kind: TrackKind::Caption(button),
        child: Some(child.into_any_element()),
    }
    .into_any_element()
}

/// Tags an interactive control group inside the title bar so clicks reach GPUI (`HTCLIENT`).
pub(crate) fn track_interactive(child: impl IntoElement) -> AnyElement {
    TrackRegionElement {
        kind: TrackKind::Interactive,
        child: Some(child.into_any_element()),
    }
    .into_any_element()
}

struct TitleBarFrameElement {
    child: Option<AnyElement>,
}

impl Element for TitleBarFrameElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = if let Some(child) = &mut self.child {
            child.request_layout(window, cx)
        } else {
            window.request_layout(gpui::Style::default(), [], cx)
        };
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = hwnd_of(window).and_then(state_for);
        if let Some(state) = &state {
            state.borrow_mut().pending_layout = Some(ChromeLayout::default());
        }
        if let Some(child) = &mut self.child {
            child.prepaint(window, cx);
        }
        if let Some(state) = &state {
            let mut s = state.borrow_mut();
            if let Some(layout) = s.pending_layout.take() {
                s.layout = layout;
            }
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}

#[derive(Clone, Copy)]
enum TrackKind {
    DragArea,
    Caption(CaptionButton),
    Interactive,
}

struct TrackRegionElement {
    kind: TrackKind,
    child: Option<AnyElement>,
}

impl Element for TrackRegionElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = if let Some(child) = &mut self.child {
            child.request_layout(window, cx)
        } else {
            window.request_layout(gpui::Style::default(), [], cx)
        };
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(state) = hwnd_of(window).and_then(state_for) {
            let s = &mut *state.borrow_mut();
            let target = s.pending_layout.as_mut().unwrap_or(&mut s.layout);
            let rect = LogicalRect::from_bounds(bounds);
            match self.kind {
                TrackKind::DragArea => target.drag_area = Some(rect),
                TrackKind::Caption(CaptionButton::Minimize) => target.minimize = Some(rect),
                TrackKind::Caption(CaptionButton::Maximize) => target.maximize = Some(rect),
                TrackKind::Caption(CaptionButton::Close) => target.close = Some(rect),
                TrackKind::Interactive => target.interactive_rects.push(rect),
            }
        }
        if let Some(child) = &mut self.child {
            child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}

#[inline]
const fn loword_u16(value: isize) -> u16 {
    (value & 0xFFFF) as u16
}

#[inline]
const fn signed_loword(lparam: LPARAM) -> i16 {
    (lparam.0 & 0xFFFF) as i16
}

#[inline]
const fn signed_hiword(lparam: LPARAM) -> i16 {
    ((lparam.0 >> 16) & 0xFFFF) as i16
}

fn get_window_dpi(hwnd: HWND) -> u32 {
    // SAFETY: `hwnd` is a live window handle on the UI thread.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        USER_DEFAULT_SCREEN_DPI
    } else {
        dpi
    }
}

fn get_frame_thickness_x(dpi: u32) -> i32 {
    // SAFETY: `GetSystemMetricsForDpi` takes valid `SYSTEM_METRICS_INDEX` constants and DPI.
    unsafe {
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

fn get_frame_thickness_y(dpi: u32) -> i32 {
    // SAFETY: `GetSystemMetricsForDpi` takes valid `SYSTEM_METRICS_INDEX` constants and DPI.
    unsafe {
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

fn get_top_resize_thickness(dpi: u32) -> i32 {
    // Use `SM_CYSIZEFRAME` without `SM_CXPADDEDBORDER` (4px at 100%, 6px at 150%, 8px at 200%)
    // so top-edge resizing is comfortable without stealing clicks from caption buttons.
    // SAFETY: `GetSystemMetricsForDpi` takes a valid metric constant and DPI.
    unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi).max(4) }
}

fn is_resizable_overlapped(hwnd: HWND) -> bool {
    // GPUI strips `WS_THICKFRAME` in fullscreen mode.
    // SAFETY: `hwnd` is a live window handle.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    (style & WS_THICKFRAME.0) != 0
}

fn is_resize_hit_test(ht: u32) -> bool {
    matches!(
        ht,
        HTLEFT | HTRIGHT | HTTOP | HTTOPLEFT | HTTOPRIGHT | HTBOTTOM | HTBOTTOMLEFT | HTBOTTOMRIGHT
    )
}

fn is_nc_chrome_hit_test(ht: u32) -> bool {
    matches!(ht, HTCAPTION | HTMINBUTTON | HTMAXBUTTON | HTCLOSE) || is_resize_hit_test(ht)
}

fn inset_auto_hide_taskbar(hwnd: HWND, rect: &mut RECT) {
    let mut state_data = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    // SAFETY: `APPBARDATA` is properly sized and initialized.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut state_data) };
    if (state & usize::try_from(ABS_AUTOHIDE).unwrap_or(0)) == 0 {
        return;
    }

    // SAFETY: `hwnd` is valid; `MONITORINFO` has `cbSize` set.
    let monitor_rect = unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &raw mut info).as_bool() {
            return;
        }
        info.rcMonitor
    };

    for edge in [ABE_BOTTOM, ABE_TOP, ABE_LEFT, ABE_RIGHT] {
        let mut edge_data = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            uEdge: edge,
            rc: monitor_rect,
            ..Default::default()
        };
        // SAFETY: `APPBARDATA` is properly sized with `uEdge` and `rc` populated.
        let taskbar = unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &raw mut edge_data) };
        if taskbar != 0 {
            match edge {
                ABE_BOTTOM => rect.bottom -= AUTO_HIDE_TASKBAR_INSET,
                ABE_TOP => rect.top += AUTO_HIDE_TASKBAR_INSET,
                ABE_LEFT => rect.left += AUTO_HIDE_TASKBAR_INSET,
                ABE_RIGHT => rect.right -= AUTO_HIDE_TASKBAR_INSET,
                _ => {}
            }
        }
    }
}

fn client_logical_metrics(hwnd: HWND, client_pt: POINT) -> (f32, f32, f32) {
    let dpi = get_window_dpi(hwnd);
    let scale = dpi as f32 / USER_DEFAULT_SCREEN_DPI as f32;
    let mut client_rc = RECT::default();
    // SAFETY: `hwnd` is valid and `client_rc` is stack-allocated.
    unsafe {
        let _ = GetClientRect(hwnd, &raw mut client_rc);
    }
    let lx = client_pt.x as f32 / scale;
    let ly = client_pt.y as f32 / scale;
    let client_right = client_rc.right as f32 / scale;
    (lx, ly, client_right)
}

fn handle_nc_calc_size(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if wparam.0 == 0 || !is_resizable_overlapped(hwnd) {
        return None;
    }

    // SAFETY: When `wparam != 0`, Win32 guarantees `lparam` points to `NCCALCSIZE_PARAMS`.
    unsafe {
        let params = lparam.0 as *mut NCCALCSIZE_PARAMS;
        let saved_top = (*params).rgrc[0].top;
        let result = DefWindowProcW(hwnd, WM_NCCALCSIZE, wparam, lparam);
        (*params).rgrc[0].top = saved_top;
        if IsZoomed(hwnd).as_bool() {
            let dpi = get_window_dpi(hwnd);
            (*params).rgrc[0].top += get_frame_thickness_y(dpi);
            inset_auto_hide_taskbar(hwnd, &mut (*params).rgrc[0]);
        }
        Some(result)
    }
}

fn handle_nc_hit_test(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !is_resizable_overlapped(hwnd) {
        return None;
    }
    let state = state_for(hwnd)?;

    // If client content holds mouse capture (text selection, split drag, scrollbar), never
    // steal hit testing into non-client areas.
    let client_captured = {
        let s = state.borrow();
        // SAFETY: `GetCapture` is a thread-local query.
        let captured = unsafe { GetCapture() == hwnd };
        captured && s.visual.pressed.is_none()
    };
    if client_captured {
        return Some(LRESULT(HTCLIENT as isize));
    }

    let screen_pt = POINT {
        x: i32::from(signed_loword(lparam)),
        y: i32::from(signed_hiword(lparam)),
    };
    let mut client_pt = screen_pt;
    // SAFETY: `hwnd` is valid; `client_pt` is stack-allocated.
    let (maximized, default_hit, client_rc) = unsafe {
        let _ = ScreenToClient(hwnd, &raw mut client_pt);
        let maximized = IsZoomed(hwnd).as_bool();
        let default_hit = DefWindowProcW(hwnd, WM_NCHITTEST, wparam, lparam).0 as u32;
        let mut client_rc = RECT::default();
        let _ = GetClientRect(hwnd, &raw mut client_rc);
        (maximized, default_hit, client_rc)
    };

    let dpi = get_window_dpi(hwnd);
    if !maximized {
        // Respect DWM's native outer resize borders (left, right, bottom, bottom corners),
        // upgrading upper left/right border hits into top corners.
        if is_resize_hit_test(default_hit) {
            let corner_y = get_frame_thickness_y(dpi);
            let refined = match default_hit {
                HTLEFT if client_pt.y < corner_y => HTTOPLEFT,
                HTRIGHT if client_pt.y < corner_y => HTTOPRIGHT,
                other => other,
            };
            return Some(LRESULT(refined as isize));
        }

        // Because the custom title bar reaches `client_pt.y == 0`, provide a clean,
        // DPI-scaled top resize strip along the top edge without overlapping caption buttons.
        let top_resize = get_top_resize_thickness(dpi);
        if client_pt.y >= 0 && client_pt.y < top_resize {
            let corner_x = get_frame_thickness_x(dpi);
            let hit = if client_pt.x < corner_x {
                HTTOPLEFT
            } else if client_pt.x >= client_rc.right - corner_x {
                HTTOPRIGHT
            } else {
                HTTOP
            };
            return Some(LRESULT(hit as isize));
        }
    }

    let scale = dpi as f32 / USER_DEFAULT_SCREEN_DPI as f32;
    let lx = client_pt.x as f32 / scale;
    let ly = client_pt.y as f32 / scale;
    let client_right = client_rc.right as f32 / scale;
    let hit = state.borrow().hit_test_titlebar(lx, ly, client_right);
    Some(LRESULT(hit as isize))
}

fn ensure_nc_mouse_leave_tracked(hwnd: HWND, state: &mut ChromeState) {
    if state.tracking_nc_leave {
        return;
    }
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE | TME_NONCLIENT,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `tme` is initialized with `cbSize` and a live `hwnd`.
    if unsafe { TrackMouseEvent(&raw mut tme) }.is_ok() {
        state.tracking_nc_leave = true;
    }
}

fn has_maximize_box(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` is a live window handle.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    (style & WS_MAXIMIZEBOX.0) != 0
}

fn show_system_menu(hwnd: HWND, screen_x: i32, screen_y: i32) {
    // SAFETY: `hwnd` is a live window on the UI thread; `GetSystemMenu` returns the window's
    // system menu handle and `TrackPopupMenu` runs its modal menu loop synchronously.
    unsafe {
        let menu = GetSystemMenu(hwnd, false);
        if menu.is_invalid() {
            return;
        }
        let maximized = IsZoomed(hwnd).as_bool();
        let can_maximize = has_maximize_box(hwnd);
        let enable_if = |cond| {
            MF_BYCOMMAND
                | if cond {
                    MF_ENABLED
                } else {
                    MF_GRAYED | MF_DISABLED
                }
        };
        let _ = EnableMenuItem(menu, SC_RESTORE, enable_if(maximized));
        let _ = EnableMenuItem(menu, SC_MOVE, enable_if(!maximized));
        let _ = EnableMenuItem(menu, SC_SIZE, enable_if(!maximized));
        let _ = EnableMenuItem(menu, SC_MAXIMIZE, enable_if(!maximized && can_maximize));
        let cmd = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
            screen_x,
            screen_y,
            Some(0),
            hwnd,
            None,
        );
        if cmd.0 != 0 {
            let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(cmd.0 as usize), LPARAM(0));
        }
    }
}

fn dispatch_caption_command(hwnd: HWND, button: CaptionButton) {
    let command = match button {
        CaptionButton::Minimize => SC_MINIMIZE,
        CaptionButton::Maximize => {
            // SAFETY: `hwnd` is a live top-level window handle.
            if unsafe { IsZoomed(hwnd).as_bool() } {
                SC_RESTORE
            } else {
                SC_MAXIMIZE
            }
        }
        CaptionButton::Close => SC_CLOSE,
    };
    // SAFETY: Posting `WM_SYSCOMMAND` with a standard `SC_*` command to our own HWND is safe
    // and routes through native Windows state transitions and `WM_CLOSE` hooks.
    unsafe {
        let _ = PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM(command as usize),
            LPARAM(0),
        );
    }
}

fn refresh_hover_from_cursor(hwnd: HWND, state: &mut ChromeState) -> bool {
    if state.visual.pressed.is_some() {
        return false;
    }
    let mut screen_pt = POINT::default();
    // SAFETY: `screen_pt` is stack-allocated and `hwnd` is a live window handle.
    let new_hover = if !state.overlay_active()
        && unsafe { GetCursorPos(&raw mut screen_pt).is_ok() && WindowFromPoint(screen_pt) == hwnd }
    {
        let mut client_pt = screen_pt;
        // SAFETY: `hwnd` is valid and `client_pt` is stack-allocated.
        if unsafe { ScreenToClient(hwnd, &raw mut client_pt).as_bool() } {
            let (lx, ly, client_right) = client_logical_metrics(hwnd, client_pt);
            state.hit_test_caption_button(lx, ly, client_right)
        } else {
            None
        }
    } else {
        None
    };
    if state.visual.hovered == new_hover {
        false
    } else {
        state.visual.hovered = new_hover;
        true
    }
}

fn handle_dpi_changed_post(hwnd: HWND, wparam: WPARAM) {
    // SAFETY: `hwnd` is a live window handle.
    if !unsafe { IsZoomed(hwnd).as_bool() } || !is_resizable_overlapped(hwnd) {
        return;
    }
    let dpi_raw = u32::from(loword_u16(wparam.0 as isize));
    let new_dpi = if dpi_raw == 0 {
        get_window_dpi(hwnd)
    } else {
        dpi_raw
    };
    // GPUI's `handle_dpi_changed_msg` sizes a maximized window to `rcWork` without inflating
    // by the invisible frame thickness, so `WM_NCCALCSIZE` insets it a second time. Inflate
    // by `(frame_x, frame_y)` so the client area matches `rcWork` exactly.
    // SAFETY: `hwnd` is valid; `MONITORINFO` has `cbSize` set.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &raw mut info).as_bool() {
            return;
        }
        let frame_x = get_frame_thickness_x(new_dpi);
        let frame_y = get_frame_thickness_y(new_dpi);
        let left = info.rcWork.left - frame_x;
        let top = info.rcWork.top - frame_y;
        let width = (info.rcWork.right - info.rcWork.left) + frame_x * 2;
        let height = (info.rcWork.bottom - info.rcWork.top) + frame_y * 2;
        let _ = SetWindowPos(
            hwnd,
            None,
            left,
            top,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    _dw_ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if let Some(result) = handle_nc_calc_size(hwnd, wparam, lparam) {
                return result;
            }
        }
        WM_NCHITTEST => {
            if let Some(result) = handle_nc_hit_test(hwnd, wparam, lparam) {
                return result;
            }
        }
        WM_MOUSEACTIVATE => {
            return LRESULT(MA_ACTIVATE as isize);
        }
        WM_SETCURSOR => {
            let ht = u32::from(loword_u16(lparam.0));
            if is_nc_chrome_hit_test(ht) {
                // SAFETY: Calling `DefWindowProcW` for non-client `WM_SETCURSOR` restores the
                // native arrow and resize cursors immediately without stale GPUI cursors.
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
        WM_NCMOUSEMOVE => {
            if let Some(state) = state_for(hwnd) {
                let mut s = state.borrow_mut();
                ensure_nc_mouse_leave_tracked(hwnd, &mut s);
                if s.visual.pressed.is_none() {
                    let hovered = CaptionButton::from_hit_test(wparam.0 as u32);
                    if s.visual.hovered != hovered {
                        s.visual.hovered = hovered;
                        s.schedule_redraw();
                    }
                }
            }
        }
        WM_NCMOUSELEAVE => {
            if let Some(state) = state_for(hwnd) {
                let mut s = state.borrow_mut();
                s.tracking_nc_leave = false;
                if s.visual.pressed.is_none() && s.visual.hovered.take().is_some() {
                    s.schedule_redraw();
                }
            }
        }
        WM_MOUSELEAVE => {
            if let Some(state) = state_for(hwnd) {
                let mut s = state.borrow_mut();
                if s.visual.pressed.is_none() && s.visual.hovered.take().is_some() {
                    s.schedule_redraw();
                }
            }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let ht = wparam.0 as u32;
            if let Some(button) = CaptionButton::from_hit_test(ht) {
                if let Some(state) = state_for(hwnd) {
                    let mut s = state.borrow_mut();
                    s.visual.pressed = Some(button);
                    s.visual.pressed_inside = true;
                    s.visual.hovered = Some(button);
                    s.schedule_redraw();
                }
                // SAFETY: `hwnd` is a live window on the current thread; capture is released on
                // button up or cancelled via `WM_CAPTURECHANGED` / `WM_CANCELMODE`.
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                return LRESULT(0);
            }
            if ht == HTCAPTION || is_resize_hit_test(ht) {
                if let Some(state) = state_for(hwnd) {
                    let mut s = state.borrow_mut();
                    if s.visual.hovered.take().is_some() {
                        s.schedule_redraw();
                    }
                }
                // Without `WS_CAPTION`, `DefWindowProcW` can ignore `WM_NCLBUTTONDBLCLK` on
                // `HTCAPTION`. Dispatch the native `WM_SYSCOMMAND` maximize/restore directly.
                if msg == WM_NCLBUTTONDBLCLK && ht == HTCAPTION {
                    if has_maximize_box(hwnd) {
                        dispatch_caption_command(hwnd, CaptionButton::Maximize);
                    }
                    return LRESULT(0);
                }
                // Bypass GPUI's NC mouse-down hook so native dragging, drag-to-restore,
                // Aero Snap, and resizing run uninterrupted.
                // SAFETY: Forwarding non-client caption/border messages to `DefWindowProcW`
                // invokes native Win32 window management.
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
        WM_NCRBUTTONDOWN => {
            if wparam.0 as u32 == HTCAPTION {
                return LRESULT(0);
            }
        }
        WM_NCRBUTTONUP => {
            if wparam.0 as u32 == HTCAPTION {
                show_system_menu(
                    hwnd,
                    i32::from(signed_loword(lparam)),
                    i32::from(signed_hiword(lparam)),
                );
                return LRESULT(0);
            }
        }
        WM_MOUSEMOVE => {
            if let Some(state) = state_for(hwnd) {
                let mut s = state.borrow_mut();
                if let Some(pressed) = s.visual.pressed {
                    let client_pt = POINT {
                        x: i32::from(signed_loword(lparam)),
                        y: i32::from(signed_hiword(lparam)),
                    };
                    let (lx, ly, client_right) = client_logical_metrics(hwnd, client_pt);
                    let inside = s.hit_test_caption_button(lx, ly, client_right) == Some(pressed);
                    if s.visual.pressed_inside != inside {
                        s.visual.pressed_inside = inside;
                        s.schedule_redraw();
                    }
                    return LRESULT(0);
                }
                if s.visual.hovered.take().is_some() {
                    s.schedule_redraw();
                }
            }
        }
        WM_LBUTTONUP | WM_NCLBUTTONUP => {
            let captured_button = state_for(hwnd).and_then(|state| {
                let mut s = state.borrow_mut();
                let btn = s.visual.pressed.take()?;
                s.visual.pressed_inside = false;
                Some(btn)
            });
            if let Some(button) = captured_button {
                // Release capture after clearing `pressed` so the synchronous `WM_CAPTURECHANGED`
                // does not trigger redundant work.
                // SAFETY: `GetCapture` and `ReleaseCapture` operate on the current thread.
                unsafe {
                    if GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                }
                let mut client_pt = POINT {
                    x: i32::from(signed_loword(lparam)),
                    y: i32::from(signed_hiword(lparam)),
                };
                if msg == WM_NCLBUTTONUP {
                    // SAFETY: `hwnd` is valid; `client_pt` is stack-allocated.
                    unsafe {
                        let _ = ScreenToClient(hwnd, &raw mut client_pt);
                    }
                }
                let (lx, ly, client_right) = client_logical_metrics(hwnd, client_pt);
                let activate = state_for(hwnd).is_some_and(|state| {
                    let mut s = state.borrow_mut();
                    let hit = s.hit_test_caption_button(lx, ly, client_right);
                    let inside = hit == Some(button);
                    s.visual.hovered = if inside && button != CaptionButton::Maximize {
                        None
                    } else {
                        hit
                    };
                    s.schedule_redraw();
                    inside
                });
                if activate {
                    dispatch_caption_command(hwnd, button);
                }
                return LRESULT(0);
            }
            if msg == WM_NCLBUTTONUP {
                let ht = wparam.0 as u32;
                if CaptionButton::from_hit_test(ht).is_some() {
                    return LRESULT(0);
                }
                if ht == HTCAPTION || is_resize_hit_test(ht) {
                    // SAFETY: Forward stray caption/border mouse-up to `DefWindowProcW`.
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
            }
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if let Some(state) = state_for(hwnd)
                && let Ok(mut s) = state.try_borrow_mut()
                && s.visual.pressed.take().is_some()
            {
                s.visual.pressed_inside = false;
                s.visual.hovered = None;
                s.schedule_redraw();
            }
        }
        WM_ACTIVATE => {
            if let Some(state) = state_for(hwnd) {
                let active = u32::from(loword_u16(wparam.0 as isize)) != WA_INACTIVE;
                let release_capture = {
                    let mut s = state.borrow_mut();
                    let mut changed = s.visual.active != active;
                    s.visual.active = active;
                    let was_pressed = if !active && s.visual.pressed.take().is_some() {
                        s.visual.pressed_inside = false;
                        changed = true;
                        true
                    } else {
                        false
                    };
                    if changed {
                        s.schedule_redraw();
                    }
                    was_pressed
                };
                if release_capture {
                    release_caption_capture(hwnd);
                }
            }
        }
        WM_SIZE | WM_WINDOWPOSCHANGED => {
            if let Some(state) = state_for(hwnd) {
                // SAFETY: `hwnd` is a live top-level window handle.
                let maximized = unsafe { IsZoomed(hwnd).as_bool() };
                let mut s = state.borrow_mut();
                let mut changed = s.visual.maximized != maximized;
                s.visual.maximized = maximized;
                if msg == WM_SIZE && refresh_hover_from_cursor(hwnd, &mut s) {
                    changed = true;
                }
                if changed {
                    s.schedule_redraw();
                }
            }
        }
        WM_DPICHANGED => {
            // SAFETY: Delegates to GPUI's WndProc first so scale factor and renderer state update.
            let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            handle_dpi_changed_post(hwnd, wparam);
            return result;
        }
        WM_NCDESTROY => {
            let key = hwnd.0 as isize;
            STATES.with(|map| {
                map.borrow_mut().remove(&key);
            });
            // SAFETY: Removing the subclass before final destruction is required by Win32.
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
        }
        _ => {}
    }

    // SAFETY: Passes all unhandled or observed messages down the subclass chain to GPUI.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
