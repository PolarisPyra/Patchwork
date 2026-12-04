use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use gpui::BackGesturePhase;
use jni::objects::JClass;
use jni::sys::{jfloat, jint};
use jni::{JNIEnv, NativeMethod};

use super::java;
use super::keyboard::{self, Argument};

const PHASE_STARTED: jint = 0;
const PHASE_PROGRESSED: jint = 1;
const PHASE_COMMITTED: jint = 2;
const PHASE_CANCELLED: jint = 3;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Event {
    pub(crate) phase: BackGesturePhase,
    pub(crate) progress: f32,
    pub(crate) touch_x: f32,
    pub(crate) touch_y: f32,
}

static QUEUE: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());

thread_local! {
    static ENABLED: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(crate) fn register() {
    let result = java::with_activity(4, |env, activity| {
        let class = env.get_object_class(activity)?;
        env.register_native_methods(
            &class,
            &[NativeMethod {
                name: "nativeBack".into(),
                sig: "(IFFF)V".into(),
                fn_ptr: native_back as *mut c_void,
            }],
        )
    });
    if let Err(error) = result {
        log::warn!("predictive back callbacks unavailable: {error}");
    }
}

pub fn set_back_enabled(enabled: bool) {
    let changed = ENABLED.with(|slot| slot.replace(Some(enabled)) != Some(enabled));
    if changed {
        keyboard::call("setBackEnabled", "(Z)V", &[Argument::Bool(enabled)]);
    }
}

pub(crate) fn has_pending() -> bool {
    !QUEUE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
}

pub(crate) fn take() -> VecDeque<Event> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(PoisonError::into_inner))
}

extern "system" fn native_back(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    phase: jint,
    progress: jfloat,
    touch_x: jfloat,
    touch_y: jfloat,
) {
    let phase = match phase {
        PHASE_STARTED => BackGesturePhase::Started,
        PHASE_PROGRESSED => BackGesturePhase::Progressed,
        PHASE_COMMITTED => BackGesturePhase::Committed,
        PHASE_CANCELLED => BackGesturePhase::Cancelled,
        _ => return,
    };
    let event = Event {
        phase,
        progress,
        touch_x,
        touch_y,
    };
    let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
    if phase == BackGesturePhase::Progressed
        && let Some(last) = queue.back_mut()
        && last.phase == BackGesturePhase::Progressed
    {
        *last = event;
    } else {
        queue.push_back(event);
    }
    drop(queue);
    keyboard::wake();
}
