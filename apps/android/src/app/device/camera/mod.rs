//! The phone's back camera for the pairing scanner, through the NDK's camera and image reader,
//! and the camera permission, which only Java can ask for.

// Rust guideline compliant 2026-10-09
mod lookup;
mod permission;
mod picture;
mod session;

use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use jni::JNIEnv;
use jni::JavaVM;
use jni::objects::{JObject, JValue};
use ndk_sys as sys;
use patchwork_android_platform::android_activity::AndroidApp;
use patchwork_mobile_pairing::scan::{Camera, Frames};

use permission::open_settings;
use session::{Running, camera_ok};

// The NDK's camera, which ndk-sys has bindings for but does not link.
#[link(name = "camera2ndk")]
unsafe extern "C" {}

/// The permission the scanner needs.
const PERMISSION: &str = "android.permission.CAMERA";

/// The size of the pictures read: enough for a code held at arm's length, little to copy.
const WIDTH: i32 = 640;
const HEIGHT: i32 = 480;

/// The back camera, or the first there is.
#[derive(Debug)]
pub struct BackCamera {
    running: Mutex<Option<Running>>,
    /// The app, whose activity asks for the permission: the application context cannot.
    app: AndroidApp,
    /// Whether the permission was asked for since the app started.
    asked: AtomicBool,
}

impl BackCamera {
    /// The camera of the app `app`.
    #[must_use]
    pub fn new(app: AndroidApp) -> Self {
        Self {
            running: Mutex::new(None),
            app,
            asked: AtomicBool::new(false),
        }
    }

    /// Runs `call` with the activity, in a local frame so the references it makes are freed.
    fn with_activity<T>(
        &self,
        call: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>,
    ) -> Option<T> {
        // SAFETY: android-activity sets the VM before it starts the app and keeps it for the
        // process's life.
        let vm = unsafe { JavaVM::from_raw(self.app.vm_as_ptr().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        // SAFETY: the reference is global and lives as long as `self.app`, which outlives this
        // call; the wrapper does not own it, so nothing deletes it.
        let activity = unsafe { JObject::from_raw(self.app.activity_as_ptr().cast()) };
        let result = env.with_local_frame(16, |env| call(env, &activity));
        if env.exception_check().unwrap_or(false) {
            // Prints the Java exception and its stack to the log, then clears it.
            drop(env.exception_describe());
            drop(env.exception_clear());
        }
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                log::warn!("the camera permission call failed: {error}");
                None
            }
        }
    }
}

impl Camera for BackCamera {
    fn allowed(&self) -> bool {
        self.with_activity(|env, activity| {
            let permission = env.new_string(PERMISSION)?;
            env.call_method(
                activity,
                "checkSelfPermission",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&permission)],
            )?
            .i()
        }) == Some(0)
    }

    fn ask(&self) {
        let asked = self.asked.swap(true, Ordering::Relaxed);
        self.with_activity(|env, activity| {
            let permission = env.new_string(PERMISSION)?;
            // Once someone has said no twice, Android stops showing its prompt and says no by
            // itself, and only the app's settings page can grant the camera.
            let refused = asked
                && !env
                    .call_method(
                        activity,
                        "shouldShowRequestPermissionRationale",
                        "(Ljava/lang/String;)Z",
                        &[JValue::Object(&permission)],
                    )?
                    .z()?;
            if refused {
                open_settings(env, activity)
            } else {
                let list = env.new_object_array(1, "java/lang/String", &permission)?;
                env.call_method(
                    activity,
                    "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &[JValue::Object(&list), JValue::Int(1)],
                )?;
                Ok(())
            }
        });
    }

    fn start(&self, frames: Frames) -> Result<(), String> {
        let mut running = self.running.lock().map_err(|e| e.to_string())?;
        // Closes the one running first, so there is only ever one.
        *running = None;
        // SAFETY: `open` only hands the NDK pointers it made and keeps them alive in `Running`.
        *running = Some(unsafe { Running::open(frames) }?);
        Ok(())
    }

    fn stop(&self) {
        if let Ok(mut running) = self.running.lock() {
            *running = None;
        }
    }

    fn zoom_range(&self) -> Option<(f32, f32)> {
        self.running.lock().ok()?.as_ref()?.zoom
    }

    fn set_zoom(&self, ratio: f32) {
        let Ok(running) = self.running.lock() else {
            return;
        };
        let Some(running) = running.as_ref() else {
            return;
        };
        let Some((least, most)) = running.zoom else {
            return;
        };
        let ratio = ratio.clamp(least, most);
        // SAFETY: the request and session are live while `running` is, and the lock keeps
        // other threads off them; the NDK copies the ratio.
        let zoomed = unsafe {
            camera_ok(
                sys::ACaptureRequest_setEntry_float(
                    running.request,
                    sys::acamera_metadata_tag::ACAMERA_CONTROL_ZOOM_RATIO.0,
                    1,
                    &raw const ratio,
                ),
                "zoom",
            )
            .and_then(|()| {
                let mut request = running.request;
                camera_ok(
                    sys::ACameraCaptureSession_setRepeatingRequest(
                        running.session,
                        ptr::null_mut(),
                        1,
                        &raw mut request,
                        ptr::null_mut(),
                    ),
                    "zoom",
                )
            })
        };
        if let Err(error) = zoomed {
            log::warn!("{error}");
        }
    }
}
