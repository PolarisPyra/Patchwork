//! Calls into Java: the VM, the activity, and a local frame around each call.

// Rust guideline compliant 2026-10-09

use jni::objects::JObject;
use jni::{JNIEnv, JavaVM};

use super::app;

/// Runs `call` on the activity with this thread's JNI environment.
///
/// The thread stays attached to the VM afterwards, since the main thread calls in many times a
/// second. `call` runs in a local frame of `capacity` references, which are freed when it ends.
/// A Java exception it raises is printed to the log and cleared.
///
/// # Errors
///
/// Returns the JNI error when the VM cannot be reached or `call` fails, such as on a missing
/// method or a thrown exception.
pub(crate) fn with_activity<R>(
    capacity: i32,
    call: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<R>,
) -> jni::errors::Result<R> {
    let app = app();
    // SAFETY: android-activity sets the VM before it starts the app and keeps it for the
    // process's life.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
    let mut env = vm.attach_current_thread_permanently()?;
    // SAFETY: the reference is global and lives as long as `app`, which outlives this call; the
    // wrapper does not own it, so nothing deletes it.
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let result = env.with_local_frame(capacity, |env| call(env, &activity));
    if env.exception_check().unwrap_or(false) {
        // Prints the Java exception and its stack to the log, then clears it.
        drop(env.exception_describe());
        drop(env.exception_clear());
    }
    result
}
