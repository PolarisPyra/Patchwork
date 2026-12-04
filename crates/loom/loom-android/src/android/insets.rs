//! The window's insets as Android reports them, read from the decor view's root window insets
//! through JNI: the system bars and display cutout, and the on-screen keyboard on its own.

// Rust guideline compliant 2026-10-09

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use jni::objects::{JClass, JObject, JValue};
use jni::sys::{jboolean, jfloat, jint};
use jni::{JNIEnv, JavaVM, NativeMethod};

use super::{app, display, frames, java, keyboard};

/// The share of a frame interval the UI thread waits for the app's frame during a keyboard move.
///
/// The rest of the interval is left for the UI thread's own frame, so a slow app frame costs the
/// keyboard at most this much before both fall back to drawing a frame apart.
const SAME_FRAME_SHARE: f64 = 0.5;

/// One set of insets in device pixels, as Android's `Insets` holds them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Sides {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

/// The insets of the activity's window, in device pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Reported {
    /// The status and navigation bars and the display cutout.
    pub(crate) bars: Sides,
    /// The on-screen keyboard; zero while it is down.
    pub(crate) keyboard: Sides,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Update {
    pub(crate) reported: Reported,
    pub(crate) sequence: u64,
    pub(crate) settled: bool,
}

struct Inbox {
    pending: Option<Update>,
    last: Option<Reported>,
}

static INBOX: Mutex<Inbox> = Mutex::new(Inbox {
    pending: None,
    last: None,
});
static SEQUENCE: AtomicU64 = AtomicU64::new(0);
static BRIDGED: AtomicBool = AtomicBool::new(false);
static ANIMATING: AtomicBool = AtomicBool::new(false);
static STALLED: AtomicBool = AtomicBool::new(false);
static HIDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn register() {
    let result = java::with_activity(4, |env, activity| {
        let class = env.get_object_class(activity)?;
        env.register_native_methods(
            &class,
            &[
                NativeMethod {
                    name: "nativeInsets".into(),
                    sig: "(IIIIIIIIFZ)V".into(),
                    fn_ptr: native_insets as *mut c_void,
                },
                NativeMethod {
                    name: "nativeImeSettled".into(),
                    sig: "(I)V".into(),
                    fn_ptr: native_ime_settled as *mut c_void,
                },
                NativeMethod {
                    name: "nativeImeHiding".into(),
                    sig: "(Z)V".into(),
                    fn_ptr: native_ime_hiding as *mut c_void,
                },
            ],
        )
    });
    match result {
        Ok(()) => BRIDGED.store(true, Ordering::Relaxed),
        Err(error) => log::warn!("insets animation callbacks unavailable: {error}"),
    }
}

pub(crate) fn is_bridged() -> bool {
    BRIDGED.load(Ordering::Relaxed)
}

pub(crate) fn is_ime_animating() -> bool {
    ANIMATING.load(Ordering::Relaxed)
}

/// Whether the on-screen keyboard is on its way down, from the start of the move that hides it.
#[must_use]
pub fn keyboard_hiding() -> bool {
    HIDING.load(Ordering::Relaxed)
}

pub(crate) fn has_pending() -> bool {
    INBOX
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pending
        .is_some()
}

pub(crate) fn take() -> Option<Update> {
    INBOX
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pending
        .take()
}

#[allow(
    clippy::too_many_arguments,
    reason = "JNI signature mirrors PatchworkActivity.nativeInsets"
)]
extern "system" fn native_insets(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    bar_left: jint,
    bar_top: jint,
    bar_right: jint,
    bar_bottom: jint,
    ime_left: jint,
    ime_top: jint,
    ime_right: jint,
    ime_bottom: jint,
    _ime_progress: jfloat,
    ime_animating: jboolean,
) {
    let animating = ime_animating != 0;
    ANIMATING.store(animating, Ordering::Relaxed);
    if !animating {
        STALLED.store(false, Ordering::Relaxed);
        HIDING.store(false, Ordering::Relaxed);
    }
    let reported = Reported {
        bars: Sides {
            left: bar_left,
            top: bar_top,
            right: bar_right,
            bottom: bar_bottom,
        },
        keyboard: Sides {
            left: ime_left,
            top: ime_top,
            right: ime_right,
            bottom: ime_bottom,
        },
    };
    let sequence = push(reported, false);
    keyboard::wake();
    if !STALLED.load(Ordering::Relaxed) {
        let budget = display::frame_interval().mul_f64(SAME_FRAME_SHARE);
        if !frames::wait_inset_presented(sequence, Instant::now() + budget) && animating {
            STALLED.store(true, Ordering::Relaxed);
        }
    }
}

extern "system" fn native_ime_settled(_env: JNIEnv<'_>, _class: JClass<'_>, ime_bottom: jint) {
    ANIMATING.store(false, Ordering::Relaxed);
    STALLED.store(false, Ordering::Relaxed);
    HIDING.store(false, Ordering::Relaxed);
    let last = INBOX.lock().unwrap_or_else(PoisonError::into_inner).last;
    if let Some(mut reported) = last {
        reported.keyboard.bottom = ime_bottom;
        push(reported, true);
    }
    keyboard::wake();
}

extern "system" fn native_ime_hiding(_env: JNIEnv<'_>, _class: JClass<'_>, hiding: jboolean) {
    HIDING.store(hiding != 0, Ordering::Relaxed);
    keyboard::wake();
}

fn push(reported: Reported, settled: bool) -> u64 {
    let mut inbox = INBOX.lock().unwrap_or_else(PoisonError::into_inner);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1;
    let settled = settled || inbox.pending.is_some_and(|pending| pending.settled);
    inbox.pending = Some(Update {
        reported,
        sequence,
        settled,
    });
    inbox.last = Some(reported);
    sequence
}

/// Reads the window's insets from Android, or `None` before the window is attached or when the
/// call fails.
pub(crate) fn reported() -> Option<Reported> {
    let app = app();
    // SAFETY: android-activity sets the VM before it starts the app and keeps it for the
    // process's life.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    // SAFETY: the reference is global and lives as long as `app`, which outlives this call; the
    // wrapper does not own it, so nothing deletes it.
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let result = env.with_local_frame(16, |env| read(env, &activity));
    if env.exception_check().unwrap_or(false) {
        // Prints the Java exception and its stack to the log, then clears it.
        drop(env.exception_describe());
        drop(env.exception_clear());
    }
    match result {
        Ok(reported) => reported,
        Err(error) => {
            log::warn!("reading the window insets failed: {error}");
            None
        }
    }
}

/// Reads `activity.getWindow().getDecorView().getRootWindowInsets()`, which is null until the
/// view is attached.
fn read(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> jni::errors::Result<Option<Reported>> {
    let window = env
        .call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?
        .l()?;
    let decor = env
        .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
        .l()?;
    let insets = env
        .call_method(
            &decor,
            "getRootWindowInsets",
            "()Landroid/view/WindowInsets;",
            &[],
        )?
        .l()?;
    if insets.is_null() {
        return Ok(None);
    }
    let bars = type_mask(env, "systemBars")? | type_mask(env, "displayCutout")?;
    let keyboard = type_mask(env, "ime")?;
    Ok(Some(Reported {
        bars: sides(env, &insets, bars)?,
        keyboard: sides(env, &insets, keyboard)?,
    }))
}

/// The `WindowInsets.Type` mask that the static method `name` returns.
fn type_mask(env: &mut JNIEnv<'_>, name: &str) -> jni::errors::Result<i32> {
    env.call_static_method("android/view/WindowInsets$Type", name, "()I", &[])?
        .i()
}

/// The insets of the types in `mask`.
fn sides(env: &mut JNIEnv<'_>, insets: &JObject<'_>, mask: i32) -> jni::errors::Result<Sides> {
    let value = env
        .call_method(
            insets,
            "getInsets",
            "(I)Landroid/graphics/Insets;",
            &[JValue::Int(mask)],
        )?
        .l()?;
    Ok(Sides {
        left: env.get_field(&value, "left", "I")?.i()?,
        top: env.get_field(&value, "top", "I")?.i()?,
        right: env.get_field(&value, "right", "I")?.i()?,
        bottom: env.get_field(&value, "bottom", "I")?.i()?,
    })
}
