//! The activity's window: a full-screen GPUI window drawn with wgpu onto the `ANativeWindow`.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui::{
    AnyWindowHandle, BackGestureEvent, BackGesturePhase, Bounds, Capslock, DevicePixels,
    DispatchEventResult, Edges, GpuSpecs, Modifiers, Pixels, PlatformAtlas, PlatformDisplay,
    KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput, PlatformInputHandler, PlatformWindow,
    Point, PromptButton, PromptLevel, RequestFrameOptions, Scene, Size, TextInputConfiguration,
    TextInputStateChange, TouchEvent, TouchId, TouchPhase, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowInsets, WindowVisibility,
    size,
};
use gpui_wgpu::{GpuContext, WgpuContext, WgpuRenderer, WgpuSurfaceConfig, wgpu};
use ndk::native_window::NativeWindow;
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};

use super::display::AndroidDisplay;
use super::keyboard::{self, Keyboard, Message};
use super::{CallbackSlot, app, back, input, insets};
use crate::centroid::CentroidTracker;
use crate::fling::FlingWatch;

const MAX_FINGER_SAMPLES: usize = 64;

thread_local! {
    /// Where the finger on the screen is, in logical pixels, while one is down.
    static FINGER: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    static FINGER_SAMPLES: RefCell<Vec<(Instant, Point<Pixels>)>> = const { RefCell::new(Vec::new()) };
    /// Whether the app took the pan being handled for a gesture of its own.
    static ABSORBED: Cell<bool> = const { Cell::new(false) };
    static WINDOW_SCALE: Cell<f32> = const { Cell::new(1.) };
    static LAST_EXCLUSION: Cell<Option<(i32, i32, i32, i32)>> = const { Cell::new(None) };
}

pub fn set_gesture_exclusion(rect: Option<Bounds<Pixels>>) {
    let scale = WINDOW_SCALE.get().max(f32::EPSILON);
    let next = rect.map(|bounds| {
        #[expect(clippy::cast_possible_truncation, reason = "screen pixel coordinate")]
        let px_i32 = |v: f32| (v * scale).round() as i32;
        (
            px_i32(f32::from(bounds.origin.x)),
            px_i32(f32::from(bounds.origin.y)),
            px_i32(f32::from(bounds.right())),
            px_i32(f32::from(bounds.bottom())),
        )
    });
    if LAST_EXCLUSION.replace(next) == next {
        return;
    }
    let (l, t, r, b) = next.unwrap_or((0, 0, 0, 0));
    keyboard::call(
        "setGestureExclusion",
        "(IIII)V",
        &[
            keyboard::Argument::Int(l),
            keyboard::Argument::Int(t),
            keyboard::Argument::Int(r),
            keyboard::Argument::Int(b),
        ],
    );
}

/// Tells the platform the app took the touch pan under way for a gesture of its own.
///
/// Such a pan, a swipe that draws a menu out for one, flings nothing on the screen, so the
/// platform stops its fling when the finger lets go, and the next touch taps at once.
pub fn absorb_fling() {
    ABSORBED.set(true);
}

/// A touch id no finger gets: Android's pointer ids are small.
const STOP_TOUCH: u64 = 1 << 31;

/// Two frames presented no further apart than this are the app drawing on its own, as a reply
/// streams or something animates, and not the odd frame of a still screen.
const STEADY: Duration = Duration::from_millis(100);
/// How long after the last such frame the app counts as still again.
const STILL: Duration = Duration::from_millis(300);

/// Where the finger on the screen is now, in the window's logical pixels; `None` with no finger
/// down.
///
/// GPUI tells elements of a pan only along the way it first moved; this is the finger itself, for
/// a gesture that turns, such as a sideways swipe that goes on up or down.
#[must_use]
pub fn finger() -> Option<Point<Pixels>> {
    FINGER.get()
}

#[must_use]
pub fn take_finger_samples() -> Vec<(Instant, Point<Pixels>)> {
    FINGER_SAMPLES.with_borrow_mut(std::mem::take)
}

fn push_finger_sample(at: Instant, position: Point<Pixels>) {
    FINGER_SAMPLES.with_borrow_mut(|samples| {
        if samples.len() >= MAX_FINGER_SAMPLES {
            let overflow = samples.len() + 1 - MAX_FINGER_SAMPLES;
            samples.drain(..overflow);
        }
        samples.push((at, position));
    });
}

/// A borrowed `ANativeWindow` that wgpu can make a surface from.
#[derive(Clone, Debug)]
struct Surface(NativeWindow);

impl HasWindowHandle for Surface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.window_handle()
    }
}

impl HasDisplayHandle for Surface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}

/// Android's display, which wgpu's instance needs before it makes any surface.
#[derive(Debug)]
struct Display;

impl HasDisplayHandle for Display {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}

/// State shared by the GPUI-owned [`AndroidWindow`] and the platform's event loop.
pub(crate) struct WindowState {
    renderer: RefCell<WgpuRenderer>,
    gpu_context: GpuContext,
    native: RefCell<Option<NativeWindow>>,
    atlas: Arc<dyn PlatformAtlas>,
    size: Cell<Size<Pixels>>,
    scale: Cell<f32>,
    insets: RefCell<WindowInsets>,
    reported_insets: Cell<Option<insets::Reported>>,
    active: Cell<bool>,
    visibility: Cell<WindowVisibility>,
    modifiers: Cell<Modifiers>,
    last_touch: Cell<Point<Pixels>>,
    touch_base: Cell<u64>,
    touch_clock: Cell<Option<(i64, Instant)>>,
    refresh_boosted: Cell<bool>,
    /// When the last frame was presented.
    drawn: Cell<Option<Instant>>,
    /// When a frame last followed the one before it within [`STEADY`].
    steady: Cell<Option<Instant>>,
    /// Whether the panel is asked for its full rate because frames follow one another.
    drawing: Cell<bool>,
    /// The primary touch currently open in GPUI, so a dropped release or focus loss can cancel it.
    active_touch: Cell<Option<(TouchId, Point<Pixels>)>>,
    centroid: RefCell<CentroidTracker>,
    /// The touch under way and the fling it leaves, to stop a fling that holds up a tap.
    fling: RefCell<FlingWatch>,
    dirty: Cell<bool>,
    input_handler: CallbackSlot<PlatformInputHandler>,
    keyboard: Keyboard,
    request_frame: CallbackSlot<Box<dyn FnMut(RequestFrameOptions)>>,
    input: CallbackSlot<InputCallback>,
    active_status: CallbackSlot<Box<dyn FnMut(bool)>>,
    visibility_change: CallbackSlot<Box<dyn FnMut(WindowVisibility)>>,
    resize: CallbackSlot<ResizeCallback>,
    appearance_changed: CallbackSlot<Box<dyn FnMut()>>,
    insets_changed: CallbackSlot<Box<dyn FnMut(WindowInsets)>>,
    back: CallbackSlot<Box<dyn FnMut()>>,
    back_enabled: Cell<bool>,
    /// Whether the app took the system back key's press, so its release goes back.
    back_claimed: Cell<bool>,
    back_start: Cell<Option<Point<Pixels>>>,
    close: CallbackSlot<Box<dyn FnOnce()>>,
}

/// Mailbox keeps `get_current_texture` from blocking while the activity is being paused.
const PRESENT_MODE: wgpu::PresentMode = wgpu::PresentMode::Mailbox;

/// GPUI's handler for one input event.
type InputCallback = Box<dyn FnMut(PlatformInput) -> DispatchEventResult>;

/// GPUI's handler for a new logical size and scale.
type ResizeCallback = Box<dyn FnMut(Size<Pixels>, f32)>;

/// GPUI's handle on the activity's window.
pub(crate) struct AndroidWindow(Rc<WindowState>);

/// Returns the density scale: Android's `density / 160`.
fn scale_factor() -> f32 {
    app()
        .config()
        .density()
        .map_or(1.0, |density| density as f32 / 160.0)
}

fn physical_size(window: &NativeWindow) -> Size<DevicePixels> {
    size(
        DevicePixels(window.width().max(1)),
        DevicePixels(window.height().max(1)),
    )
}

/// The insets around the activity's content rectangle in a window of `physical` size; none while
/// Android has not reported the rectangle, which it shows as empty.
fn content_insets(physical: Size<DevicePixels>, scale: f32) -> Edges<Pixels> {
    let content = app().content_rect();
    if content.right <= content.left || content.bottom <= content.top {
        return Edges::default();
    }
    Edges {
        top: input::logical(content.top.max(0), scale),
        left: input::logical(content.left.max(0), scale),
        right: input::logical((physical.width.0 - content.right).max(0), scale),
        bottom: input::logical((physical.height.0 - content.bottom).max(0), scale),
    }
}

/// A GPU context on Vulkan alone. Every 64-bit Android 10+ device has Vulkan, and GLES window
/// surfaces fail on the emulator, so GPUI's default of Vulkan or GL is narrowed here; the
/// renderer then reuses this context's instance for every surface.
fn vulkan_context(surface: &Surface, config: &WgpuSurfaceConfig) -> anyhow::Result<WgpuContext> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        // Without `DEBUG`: it makes wgpu embed the WGSL source in each SPIR-V module, and the
        // emulator's host-side SPIR-V reader aborts on that source language.
        flags: wgpu::InstanceFlags::default().difference(wgpu::InstanceFlags::DEBUG),
        backend_options: wgpu::BackendOptions::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: Some(Box::new(Display)),
    });
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(surface.display_handle()?.as_raw()),
        raw_window_handle: surface.window_handle()?.as_raw(),
    };
    // SAFETY: the `ANativeWindow` outlives this surface, which is dropped before returning.
    let probe = unsafe { instance.create_surface_unsafe(target) }?;
    WgpuContext::new(instance, &probe, config, None)
}

impl AndroidWindow {
    /// Creates the window on the activity's current `ANativeWindow`.
    pub(crate) fn new(_handle: AnyWindowHandle, gpu_context: GpuContext) -> anyhow::Result<Self> {
        let native = app()
            .native_window()
            .ok_or_else(|| anyhow::anyhow!("the activity has no window yet"))?;
        let physical = physical_size(&native);
        let config = WgpuSurfaceConfig {
            size: physical,
            transparent: false,
            preferred_present_mode: Some(PRESENT_MODE),
        };
        if gpu_context.borrow().is_none() {
            let context = vulkan_context(&Surface(native.clone()), &config)?;
            gpu_context.replace(Some(context));
        }
        let renderer = WgpuRenderer::new(
            Rc::clone(&gpu_context),
            &Surface(native.clone()),
            config,
            None,
        )?;
        let atlas: Arc<dyn PlatformAtlas> = Arc::clone(renderer.sprite_atlas()) as _;
        let scale = scale_factor();
        WINDOW_SCALE.set(scale);
        super::refresh_view_config(scale);
        let state = Rc::new(WindowState {
            renderer: RefCell::new(renderer),
            gpu_context,
            native: RefCell::new(Some(native)),
            atlas,
            size: Cell::new(logical_size(physical, scale)),
            scale: Cell::new(scale),
            insets: RefCell::new(WindowInsets::default()),
            reported_insets: Cell::new(None),
            active: Cell::new(true),
            visibility: Cell::new(WindowVisibility::Visible),
            modifiers: Cell::new(Modifiers::default()),
            last_touch: Cell::new(Point::default()),
            touch_base: Cell::new(0),
            touch_clock: Cell::new(None),
            refresh_boosted: Cell::new(false),
            drawn: Cell::new(None),
            steady: Cell::new(None),
            drawing: Cell::new(false),
            active_touch: Cell::new(None),
            centroid: RefCell::default(),
            fling: RefCell::default(),
            dirty: Cell::new(true),
            input_handler: CallbackSlot::default(),
            keyboard: Keyboard::default(),
            request_frame: CallbackSlot::default(),
            input: CallbackSlot::default(),
            active_status: CallbackSlot::default(),
            visibility_change: CallbackSlot::default(),
            resize: CallbackSlot::default(),
            appearance_changed: CallbackSlot::default(),
            insets_changed: CallbackSlot::default(),
            back: CallbackSlot::default(),
            back_enabled: Cell::new(false),
            back_claimed: Cell::new(false),
            back_start: Cell::new(None),
            close: CallbackSlot::default(),
        });
        state.update_insets();
        Ok(Self(state))
    }

    pub(crate) fn state(&self) -> Weak<WindowState> {
        Rc::downgrade(&self.0)
    }
}

fn logical_size(physical: Size<DevicePixels>, scale: f32) -> Size<Pixels> {
    size(
        input::logical(physical.width.0, scale),
        input::logical(physical.height.0, scale),
    )
}

impl WindowState {
    /// Asks GPUI for a frame. GPUI redraws only when something changed unless `force` is set.
    pub(crate) fn request_frame(&self) {
        if self.native.borrow().is_none() {
            return;
        }
        let force_render = self.dirty.replace(false);
        let pwperf_start = std::time::Instant::now();
        let pwperf_before = super::frames::presented();
        self.request_frame.with(|callback| {
            callback(RequestFrameOptions {
                require_presentation: force_render,
                force_render,
                ..RequestFrameOptions::default()
            });
        });
        let presented = super::frames::presented() != pwperf_before;
        if presented {
            super::hint::report(pwperf_start.elapsed());
            log::debug!("PWPERF frame {}", pwperf_start.elapsed().as_micros());
        }
        self.follow_drawing(presented, pwperf_start);
    }

    /// Asks the panel for its full rate while frames follow one another, and lets it go once the
    /// screen is still. Android lowers the rate of a panel nobody touches, as far as 24 Hz, which
    /// would hold a streaming reply or an animation to that.
    fn follow_drawing(&self, presented: bool, now: Instant) {
        if presented {
            let last = self.drawn.replace(Some(now));
            if last.is_some_and(|last| now.saturating_duration_since(last) <= STEADY) {
                self.steady.set(Some(now));
            }
        }
        let drawing = self
            .steady
            .get()
            .is_some_and(|steady| now.saturating_duration_since(steady) < STILL);
        if self.drawing.replace(drawing) != drawing {
            keyboard::call("setDrawing", "(Z)V", &[keyboard::Argument::Bool(drawing)]);
        }
    }

    /// Points the renderer at a new `ANativeWindow` after the activity returns.
    pub(crate) fn attach(&self, native: NativeWindow) {
        let physical = physical_size(&native);
        let instance = self
            .gpu_context
            .borrow()
            .as_ref()
            .map(|context| context.instance.clone());
        let Some(instance) = instance else {
            log::error!("the GPU context is gone; cannot attach the new window");
            return;
        };
        let replaced = self.renderer.borrow_mut().replace_surface(
            &Surface(native.clone()),
            WgpuSurfaceConfig {
                size: physical,
                transparent: false,
                preferred_present_mode: Some(PRESENT_MODE),
            },
            &instance,
        );
        if let Err(error) = replaced {
            log::error!("failed to attach the renderer to the new window: {error:#}");
            return;
        }
        self.native.replace(Some(native));
        self.set_visibility(WindowVisibility::Visible);
        self.resized();
    }

    /// Releases the surface before Android destroys the `ANativeWindow` under it.
    pub(crate) fn detach(&self) {
        self.cancel_active_touch();
        self.renderer.borrow_mut().unconfigure_surface();
        self.native.replace(None);
        self.set_visibility(WindowVisibility::Hidden);
    }

    /// Re-reads the window size and density after a resize or configuration change.
    pub(crate) fn resized(&self) {
        let Some(physical) = self.native.borrow().as_ref().map(physical_size) else {
            return;
        };
        let scale = scale_factor();
        let logical = logical_size(physical, scale);
        let scale_changed = (scale - self.scale.get()).abs() > f32::EPSILON;
        let changed = logical != self.size.get() || scale_changed;
        self.renderer.borrow_mut().update_drawable_size(physical);
        self.size.set(logical);
        self.scale.set(scale);
        WINDOW_SCALE.set(scale);
        if scale_changed {
            super::refresh_view_config(scale);
        }
        self.dirty.set(true);
        if changed {
            self.resize.with(|callback| callback(logical, scale));
        }
        self.update_insets();
    }

    pub(crate) fn has_surface(&self) -> bool {
        self.native.borrow().is_some()
    }

    pub(crate) fn take_insets(&self) -> bool {
        let Some(update) = insets::take() else {
            return false;
        };
        let changed = self.apply_reported_insets(update.reported);
        super::frames::mark_inset_applied(update.sequence, changed);
        changed || update.settled
    }

    fn apply_reported_insets(&self, reported: insets::Reported) -> bool {
        self.reported_insets.set(Some(reported));
        let scale = self.scale.get();
        let edges = |sides: insets::Sides| Edges {
            top: input::logical(sides.top.max(0), scale),
            left: input::logical(sides.left.max(0), scale),
            right: input::logical(sides.right.max(0), scale),
            bottom: input::logical(sides.bottom.max(0), scale),
        };
        let mut insets = self.insets.borrow().clone();
        insets.safe_area = edges(reported.bars);
        insets.ime = edges(reported.keyboard);
        if *self.insets.borrow() == insets {
            false
        } else {
            self.insets.replace(insets.clone());
            self.dirty.set(true);
            self.insets_changed.with(|callback| callback(insets));
            true
        }
    }

    /// Recomputes the safe area and the keyboard's inset from what Android reports, falling back
    /// to the activity's content rectangle, which takes in the keyboard too, when it reports
    /// nothing.
    pub(crate) fn update_insets(&self) {
        if insets::is_ime_animating() {
            return;
        }
        let Some(physical) = self.native.borrow().as_ref().map(physical_size) else {
            return;
        };
        let reported = match self.reported_insets.get() {
            Some(reported) if insets::is_bridged() => Some(reported),
            _ => insets::reported(),
        };
        if let Some(reported) = reported {
            self.apply_reported_insets(reported);
            return;
        }
        let scale = self.scale.get();
        let mut insets = self.insets.borrow().clone();
        insets.safe_area = content_insets(physical, scale);
        insets.ime = Edges::default();
        if *self.insets.borrow() != insets {
            self.insets.replace(insets.clone());
            self.dirty.set(true);
            self.insets_changed.with(|callback| callback(insets));
        }
    }

    pub(crate) fn set_active(&self, active: bool) {
        if !active {
            self.cancel_active_touch();
        }
        if self.active.replace(active) != active {
            self.active_status.with(|callback| callback(active));
        }
    }

    fn set_visibility(&self, visibility: WindowVisibility) {
        if self.visibility.replace(visibility) != visibility {
            self.visibility_change.with(|callback| callback(visibility));
        }
    }

    pub(crate) fn appearance_changed(&self) {
        self.dirty.set(true);
        self.appearance_changed.with(|callback| callback());
    }

    /// Sends one input event to GPUI, typing its text into the focused field if nothing took it.
    pub(crate) fn dispatch(&self, input: &PlatformInput) -> bool {
        let result = self.input.with(|callback| callback(input.clone()));
        let propagate = result.is_none_or(|result| result.propagate);
        if !propagate {
            return true;
        }
        if let PlatformInput::KeyDown(event) = input
            && event.keystroke.modifiers.is_subset_of(&Modifiers::shift())
            && let Some(text) = &event.keystroke.key_char
        {
            return self
                .input_handler
                .with(|handler| handler.replace_text_in_range(None, text))
                .is_some();
        }
        false
    }

    /// Applies what the software keyboard sent since the last call: its edits to the focused
    /// field, and presses of its action key.
    pub(crate) fn take_keyboard_input(&self) -> bool {
        let messages = keyboard::take();
        let any = !messages.is_empty();
        for message in messages {
            match message {
                Message::Edit {
                    text,
                    start,
                    end,
                    generation,
                    number,
                } => {
                    self.input_handler.with(|handler| {
                        self.keyboard
                            .edit(handler, text, (start, end), (generation, number));
                    });
                }
                Message::Action => self.press_enter(),
            }
        }
        any
    }

    pub(crate) fn take_back_events(&self) -> bool {
        let events = back::take();
        if events.is_empty() {
            return false;
        }
        let scale = self.scale.get().max(f32::EPSILON);
        let window = self.size.get();
        let center = Point::new(window.width / 2., window.height / 2.);
        for event in events {
            let start_position = match event.phase {
                BackGesturePhase::Started => {
                    self.cancel_active_touch();
                    let pos = if event.touch_x > 0. || event.touch_y > 0. {
                        Point::new(
                            gpui::px(event.touch_x / scale),
                            gpui::px(event.touch_y / scale),
                        )
                    } else {
                        center
                    };
                    self.back_start.set(Some(pos));
                    self.back_claimed.set(true);
                    pos
                }
                BackGesturePhase::Progressed => self.back_start.get().unwrap_or(center),
                BackGesturePhase::Committed | BackGesturePhase::Cancelled => {
                    self.back_claimed.set(false);
                    self.back_start.take().unwrap_or(center)
                }
            };
            if event.phase == BackGesturePhase::Committed
                && self.back_enabled.get()
                && self.back.with(|callback| callback()).is_some()
            {
                continue;
            }
            self.dispatch(&PlatformInput::BackGesture(BackGestureEvent {
                phase: event.phase,
                start_position,
                progress: event.progress.clamp(0., 1.),
            }));
        }
        true
    }

    /// Tells the software keyboard of changes to the focused field it has not seen. Call it
    /// after each frame, once GPUI has the field the frame drew.
    pub(crate) fn sync_keyboard(&self) {
        let scale = self.scale.get();
        self.input_handler
            .with(|handler| self.keyboard.sync(handler, scale));
    }

    fn show_keyboard(&self) {
        let scale = self.scale.get();
        let shown = self
            .input_handler
            .with(|handler| self.keyboard.sync_and_show(handler, scale))
            .unwrap_or(false);
        if !shown {
            keyboard::show();
        }
    }

    /// Presses and releases Enter, as the keyboard's action key does in a field.
    fn press_enter(&self) {
        let keystroke = Keystroke {
            modifiers: Modifiers::default(),
            key: "enter".into(),
            key_char: None,
        };
        self.dispatch(&PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }));
        self.dispatch(&PlatformInput::KeyUp(KeyUpEvent { keystroke }));
    }

    fn set_refresh_boost(&self, active: bool) {
        if self.refresh_boosted.replace(active) != active {
            keyboard::call(
                "setHighRefreshRate",
                "(Z)V",
                &[keyboard::Argument::Bool(active)],
            );
        }
    }

    fn event_instant(&self, time_nanos: i64, fallback: Instant) -> Instant {
        let Some((base_nanos, base_instant)) = self.touch_clock.get() else {
            return fallback;
        };
        let delta = time_nanos.saturating_sub(base_nanos);
        if delta >= 0 {
            base_instant
                .checked_add(Duration::from_nanos(delta.unsigned_abs()))
                .unwrap_or(fallback)
        } else {
            base_instant
                .checked_sub(Duration::from_nanos(delta.unsigned_abs()))
                .unwrap_or(base_instant)
        }
    }

    /// Cancels any touch still open in GPUI so an interrupted gesture or focus loss cannot leave
    /// GPUI's recognizer non-idle and ignoring subsequent touches.
    fn cancel_active_touch(&self) {
        self.touch_clock.set(None);
        self.set_refresh_boost(false);
        self.centroid.borrow_mut().clear();
        FINGER_SAMPLES.with_borrow_mut(Vec::clear);
        if let Some((id, position)) = self.active_touch.take() {
            FINGER.set(None);
            ABSORBED.set(false);
            self.fling.borrow_mut().cancel();
            self.dispatch(&PlatformInput::Touch(TouchEvent {
                id,
                phase: TouchPhase::Cancelled,
                position,
                predicted_position: None,
                force: None,
            }));
        }
    }

    /// Handles one motion event, returning whether GPUI used it.
    pub(crate) fn handle_motion(&self, event: &android_activity::input::MotionEvent<'_>) -> bool {
        use android_activity::input::MotionAction;
        let now = Instant::now();
        if matches!(event.action(), MotionAction::Down) {
            self.cancel_active_touch();
            // Android reuses pointer ids from 0 in every gesture; GPUI needs fresh ids.
            self.touch_base
                .set(self.touch_base.get().wrapping_add(1 << 32));
            self.touch_clock.set(Some((event.event_time(), now)));
            self.set_refresh_boost(true);
        }
        self.modifiers.set(input::modifiers(event.meta_state()));
        let scale = self.scale.get();
        let touch_base = self.touch_base.get();
        let touches = input::touches(event, scale, touch_base);
        let event_at = self.event_instant(event.event_time(), now);
        match event.action() {
            MotionAction::Down => {
                ABSORBED.set(false);
                FINGER_SAMPLES.with_borrow_mut(Vec::clear);
                if let Some(touch) = touches.first() {
                    let raw = input::centroid(event, scale).map_or(touch.position, |(_, pos)| pos);
                    let pos = self.centroid.borrow_mut().down(raw);
                    self.active_touch.set(Some((touch.id, touch.position)));
                    FINGER.set(Some(pos));
                    push_finger_sample(event_at, pos);
                    if self.fling.borrow_mut().down(touch.id, pos, event_at) {
                        self.stop_fling();
                    }
                }
            }
            MotionAction::PointerDown | MotionAction::PointerUp => {
                if let Some((count, raw)) = input::centroid(event, scale) {
                    let pos = self.centroid.borrow_mut().rebase(count, raw);
                    FINGER.set(Some(pos));
                }
            }
            MotionAction::Move => {
                if let Some((active_id, _)) = self.active_touch.get() {
                    if let Some(touch) = touches.iter().find(|t| t.id == active_id) {
                        self.active_touch.set(Some((active_id, touch.position)));
                    }
                    let mut centroid = self.centroid.borrow_mut();
                    let mut fling = self.fling.borrow_mut();
                    for (hist_nanos, count, hist_raw) in input::centroid_history(event, scale) {
                        let hist_at = self.event_instant(hist_nanos, event_at);
                        let pos = centroid.moved(count, hist_raw);
                        fling.moved(active_id, pos, hist_at);
                        push_finger_sample(hist_at, pos);
                    }
                    if let Some((count, raw)) = input::centroid(event, scale) {
                        let pos = centroid.moved(count, raw);
                        FINGER.set(Some(pos));
                        fling.moved(active_id, pos, event_at);
                        push_finger_sample(event_at, pos);
                    }
                }
            }
            MotionAction::Up => {
                if self.active_touch.get().is_some() {
                    let mut centroid = self.centroid.borrow_mut();
                    for (hist_nanos, count, hist_raw) in input::centroid_history(event, scale) {
                        let hist_at = self.event_instant(hist_nanos, event_at);
                        push_finger_sample(hist_at, centroid.moved(count, hist_raw));
                    }
                    if let Some((count, raw)) = input::centroid(event, scale) {
                        push_finger_sample(event_at, centroid.moved(count, raw));
                    }
                }
                FINGER.set(None);
            }
            MotionAction::Cancel => {
                FINGER.set(None);
            }
            _ => {}
        }
        let mut handled = false;
        let active_id = self.active_touch.get().map(|(id, _)| id);
        for touch in &touches {
            self.last_touch.set(touch.position);
            handled |= self.dispatch(&PlatformInput::Touch(touch.clone()));
        }
        match event.action() {
            MotionAction::Up => {
                let stop = active_id.is_some_and(|id| self.fling.borrow_mut().up(id, event_at));
                self.active_touch.set(None);
                self.centroid.borrow_mut().clear();
                FINGER.set(None);
                self.touch_clock.set(None);
                self.set_refresh_boost(false);
                let absorbed = ABSORBED.take();
                if stop || absorbed {
                    self.stop_fling();
                }
            }
            MotionAction::Cancel => {
                self.active_touch.set(None);
                self.centroid.borrow_mut().clear();
                FINGER.set(None);
                FINGER_SAMPLES.with_borrow_mut(Vec::clear);
                ABSORBED.set(false);
                self.touch_clock.set(None);
                self.set_refresh_boost(false);
                self.fling.borrow_mut().cancel();
            }
            _ => {}
        }
        handled
    }

    /// Stops the fling gpui runs: a touch that lands on it and is called off at once catches it,
    /// as a finger does, without tapping. The touch's id is no finger's and its position is off
    /// screen so it never offers a touch drag to visible controls.
    fn stop_fling(&self) {
        let id = TouchId(self.touch_base.get().wrapping_add(STOP_TOUCH));
        let off_screen = Point::new(gpui::px(-1.), gpui::px(-1.));
        for phase in [TouchPhase::Started, TouchPhase::Cancelled] {
            self.dispatch(&PlatformInput::Touch(TouchEvent {
                id,
                phase,
                position: off_screen,
                predicted_position: None,
                force: None,
            }));
        }
        self.fling.borrow_mut().stopped();
    }

    /// Answers the system back key going down: whether the app takes this press. Android goes
    /// back on its own, leaving the app, only after a press nothing took.
    ///
    /// Without a back handler, GPUI gets the press as a back gesture starting over the window's
    /// middle. An element claims it with `on_back_gesture`; the release commits it.
    pub(crate) fn press_back(&self) -> bool {
        if self.back_claimed.get() {
            return true;
        }
        let claimed =
            self.back_enabled.get() || self.dispatch(&self.back_gesture(BackGesturePhase::Started));
        self.back_claimed.set(claimed);
        claimed
    }

    /// Answers the system back key coming up: goes back when the press was taken.
    pub(crate) fn release_back(&self) -> bool {
        if !self.back_claimed.replace(false) {
            return false;
        }
        if self.back_enabled.get() && self.back.with(|callback| callback()).is_some() {
            return true;
        }
        self.dispatch(&self.back_gesture(BackGesturePhase::Committed));
        true
    }

    /// The system back key as a back gesture in `phase`, over the window's middle.
    fn back_gesture(&self, phase: BackGesturePhase) -> PlatformInput {
        let window = self.size.get();
        PlatformInput::BackGesture(BackGestureEvent {
            phase,
            start_position: Point::new(window.width / 2., window.height / 2.),
            progress: if phase == BackGesturePhase::Committed {
                1.
            } else {
                0.
            },
        })
    }

    pub(crate) fn set_modifiers(&self, modifiers: Modifiers) {
        self.modifiers.set(modifiers);
    }

    pub(crate) fn mark_dirty(&self) {
        self.dirty.set(true);
    }

    pub(crate) fn close(&self) {
        if let Some(callback) = self.close.take() {
            callback();
        }
    }
}

impl HasWindowHandle for AndroidWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let native = self.0.native.borrow();
        let raw = native
            .as_ref()
            .ok_or(HandleError::Unavailable)?
            .window_handle()?
            .as_raw();
        // SAFETY: the handle stays valid until Android terminates the window, which GPUI hears
        // about through `detach` before the pointer goes stale.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}

impl PlatformWindow for AndroidWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), self.0.size.get())
    }

    fn is_maximized(&self) -> bool {
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Fullscreen(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.0.size.get()
    }

    fn resize(&mut self, _size: Size<Pixels>) {}

    fn scale_factor(&self) -> f32 {
        self.0.scale.get()
    }

    fn appearance(&self) -> WindowAppearance {
        super::platform::appearance()
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::new(AndroidDisplay {
            size: self.0.size.get(),
        }))
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.0.last_touch.get()
    }

    fn modifiers(&self) -> Modifiers {
        self.0.modifiers.get()
    }

    fn capslock(&self) -> Capslock {
        Capslock { on: false }
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.0.input_handler.set(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.input_handler.take()
    }

    fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration) {
        self.0.keyboard.configure(&configuration);
    }

    fn text_input_state_changed(&self, change: TextInputStateChange) {
        // The app's own edits and selections are found by comparing after each frame.
        match change {
            TextInputStateChange::FocusGained => self.0.keyboard.set_active(true),
            TextInputStateChange::FocusLost => self.0.keyboard.set_active(false),
            TextInputStateChange::SelectionChanged | TextInputStateChange::ContentChanged => {}
        }
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        // GPUI draws its own prompt when the platform has none.
        None
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        self.0.active.get()
    }

    fn visibility(&self) -> WindowVisibility {
        self.0.visibility.get()
    }

    fn is_hovered(&self) -> bool {
        false
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, _title: &str) {}

    fn set_background_appearance(&self, _background_appearance: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        true
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.0.request_frame.set(callback);
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.0.input.set(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.active_status.set(callback);
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.0.visibility_change.set(callback);
    }

    fn on_hover_status_change(&self, _callback: Box<dyn FnMut(bool)>) {}

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.0.resize.set(callback);
    }

    fn on_moved(&self, _callback: Box<dyn FnMut()>) {}

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn on_should_close(&self, _callback: Box<dyn FnMut() -> bool>) {}

    fn on_hit_test_window_control(&self, _callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.0.close.set(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.appearance_changed.set(callback);
    }

    fn draw(&self, scene: &Scene) {
        if self.0.native.borrow().is_none() {
            return;
        }
        let pwperf_draw = log::log_enabled!(log::Level::Debug).then(std::time::Instant::now);
        let pwperf_ok = self.0.renderer.borrow_mut().draw(scene);
        if let Some(start) = pwperf_draw {
            log::debug!("PWPERF draw {}", start.elapsed().as_micros());
        }
        if pwperf_ok {
            super::frames::mark_presented();
        } else {
            // The frame was dropped (surface lost or outdated); draw the next one in full.
            self.0.dirty.set(true);
        }
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        Arc::clone(&self.0.atlas)
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.0.renderer.borrow().gpu_specs()
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn insets(&self) -> WindowInsets {
        self.0.insets.borrow().clone()
    }

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.0.insets_changed.set(callback);
    }

    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.0.back.set(callback);
    }

    fn set_back_enabled(&self, enabled: bool) {
        self.0.back_enabled.set(enabled);
        back::set_back_enabled(enabled);
    }

    fn show_soft_keyboard(&self) {
        self.0.show_keyboard();
    }

    fn hide_soft_keyboard(&self) {
        keyboard::hide();
    }
}

impl Drop for AndroidWindow {
    fn drop(&mut self) {
        self.0.renderer.borrow_mut().destroy();
    }
}
