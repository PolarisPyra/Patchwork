//! `android-activity`-backed implementation of the GPUI platform.

// Rust guideline compliant 2026-10-09

#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "the initializers are already const; the lint misfires on this target with some toolchains, so it cannot be expected"
    )
)]

mod back;
mod device;
mod dispatcher;
mod display;
mod frames;
mod hint;
mod input;
mod insets;
mod java;
mod keyboard;
mod links;
mod platform;
mod queue;
mod window;

use std::cell::{Cell, RefCell};

use android_activity::AndroidApp;

pub use back::set_back_enabled;
pub use crate::fling::touch_slop;
pub use device::{
    DeviceEvent, Install, Speech, install_update, on_device_event, pick_files, speech_cancel,
    speech_start, speech_stop,
};
pub use display::refresh_rate;
pub use frames::{Patchwork_onCreate, presented};
pub use insets::keyboard_hiding;
pub use platform::AndroidPlatform;
pub use window::{absorb_fling, finger, set_gesture_exclusion, take_finger_samples};

thread_local! {
    /// The activity this thread's `android_main` runs.
    ///
    /// Android can create a new activity in a process whose old activity was destroyed, and
    /// `android-activity` then calls `android_main` again on a new thread, so each thread keeps its
    /// own.
    static APP: RefCell<Option<AndroidApp>> = const { RefCell::new(None) };
}

/// Taps the phone's vibration motor with the haptic numbered `kind`, which the activity maps to
/// Android's haptic feedback constants, or to a short waveform where the phone has no such
/// constant.
pub fn haptic(kind: i32) {
    keyboard::call("haptic", "(I)V", &[keyboard::Argument::Int(kind)]);
}

/// The system's animator duration scale and transition animation scale, or `None` when the
/// activity could not be asked.
#[must_use]
pub fn animation_scales() -> Option<(f32, f32)> {
    let result = java::with_activity(4, |env, activity| {
        let value = env
            .call_method(activity, "animationScales", "()[F", &[])?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        let array = jni::objects::JFloatArray::from(value);
        if env.get_array_length(&array)? < 2 {
            return Ok(None);
        }
        let mut scales = [1f32; 2];
        env.get_float_array_region(&array, 0, &mut scales)?;
        Ok(Some((scales[0], scales[1])))
    });
    result.unwrap_or_else(|error| {
        log::warn!("animation scale query failed: {error}");
        None
    })
}

/// Hands the activity to GPUI. Call it first in `android_main`, before building the application.
pub fn init(app: AndroidApp) {
    APP.with_borrow_mut(|slot| *slot = Some(app));
    keyboard::register();
    insets::register();
    back::register();
    device::register();
}

pub(crate) fn refresh_view_config(scale: f32) {
    let result = java::with_activity(4, |env, activity| {
        let value = env
            .call_method(activity, "gestureConfig", "()[F", &[])?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        let array = jni::objects::JFloatArray::from(value);
        let len = env.get_array_length(&array)?;
        if len < 8 {
            return Ok(None);
        }
        let mut buf = [0f32; 8];
        env.get_float_array_region(&array, 0, &mut buf)?;
        Ok(Some(buf))
    });
    match result {
        Ok(Some(raw)) => {
            crate::fling::set_view_config(crate::fling::ViewConfig::from_android(&raw, scale));
        }
        Ok(None) => {}
        Err(error) => log::warn!("ViewConfiguration query failed: {error}"),
    }
}

/// Returns the activity this thread's `android_main` gave to [`init`].
///
/// # Panics
///
/// Panics if [`init`] has not been called on this thread.
pub(crate) fn app() -> AndroidApp {
    APP.with_borrow(Clone::clone).expect(
        "patchwork_android_platform::init must be called from android_main before GPUI starts",
    )
}

/// Holds one callback that may be replaced or removed while it is running.
pub(crate) struct CallbackSlot<T> {
    value: RefCell<Option<T>>,
    generation: Cell<u64>,
}

impl<T> Default for CallbackSlot<T> {
    fn default() -> Self {
        Self {
            value: RefCell::new(None),
            generation: Cell::new(0),
        }
    }
}

impl<T> CallbackSlot<T> {
    pub(crate) fn set(&self, value: T) {
        self.generation.set(self.generation.get().wrapping_add(1));
        drop(self.value.replace(Some(value)));
    }

    pub(crate) fn take(&self) -> Option<T> {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.value.borrow_mut().take()
    }

    pub(crate) fn with<R>(&self, callback: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut value = self.value.borrow_mut().take()?;
        let generation = self.generation.get();
        let result = callback(&mut value);
        // A callback that application code replaced or removed while it ran stays gone.
        if self.generation.get() == generation {
            drop(self.value.replace(Some(value)));
        }
        Some(result)
    }
}
