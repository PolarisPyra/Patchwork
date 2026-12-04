//! The phone's microphone, files and installer: speech recognition, the system file picker and
//! installing an update of the app, which only Java can reach.
//!
//! `PatchworkActivity` (apps/android/java) runs Android's `SpeechRecognizer` and the picker on its
//! UI thread and sends what they give back through natives. Those land in an inbox here, and
//! the main loop hands them to the app's handler, set with [`on_device_event`], between frames.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jfloat, jint};
use jni::{JNIEnv, NativeMethod};

use super::{java, keyboard};

/// Something the microphone or the file picker gave the app.
#[derive(Debug, Clone, PartialEq)]
pub enum DeviceEvent {
    /// Speech recognition moved on.
    Speech(Speech),
    /// The person picked a file. `data` is None when it could not be read whole, as when it is
    /// larger than the picker reads.
    File {
        /// The file's name, such as `photo.jpg`.
        name: String,
        /// What it holds.
        data: Option<Vec<u8>>,
    },
    /// An update of the app, started with [`install_update`], moved on.
    Install(Install),
}

/// How an update of the app is going.
#[derive(Debug, Clone, PartialEq)]
pub enum Install {
    /// Downloading, this share done, from 0 to 1; below 0 when the size is unknown.
    Downloading(f32),
    /// Downloaded: Android is installing it, or asking the person to allow it.
    Installing,
    /// The person turned the install down.
    Cancelled,
    /// It failed, for this reason, in words for the screen.
    Failed(String),
}

/// What speech recognition reported.
#[derive(Debug, Clone, PartialEq)]
pub enum Speech {
    /// The recognizer is listening.
    Ready,
    /// The words heard so far in the phrase being spoken.
    Partial(String),
    /// The phrase as heard once the person stopped; it ends the session.
    Final(String),
    /// How loud the voice is, in decibels as Android reports them, about -2 to 10.
    Level(f32),
    /// The session ended without a phrase, with Android's error code, such as 7 for no match.
    /// -1 means the phone has no recognizer, and -2 that the microphone permission was refused.
    Error(i32),
}

/// What Java sent, waiting for the main thread.
static INBOX: Mutex<VecDeque<DeviceEvent>> = Mutex::new(VecDeque::new());

/// What the app does with each event.
type Handler = Box<dyn FnMut(DeviceEvent)>;

thread_local! {
    /// The app's handler, once it has set one.
    static HANDLER: RefCell<Option<Handler>> = RefCell::new(None);
}

/// Sets what the app does with each event from the microphone and the file picker. It runs on
/// the main thread, between frames.
pub fn on_device_event(handler: impl FnMut(DeviceEvent) + 'static) {
    HANDLER.with_borrow_mut(|slot| *slot = Some(Box::new(handler)));
}

/// Hands the events that arrived since the last call to the app's handler.
pub(crate) fn deliver() {
    let events = std::mem::take(&mut *INBOX.lock().unwrap_or_else(PoisonError::into_inner));
    if events.is_empty() {
        return;
    }
    // Taken out while it runs, so a handler that sets a new one does not find this one borrowed.
    let Some(mut handler) = HANDLER.with_borrow_mut(Option::take) else {
        return;
    };
    for event in events {
        handler(event);
    }
    HANDLER.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(handler);
        }
    });
}

/// Connects the activity's natives to this module. Call it once the activity is known.
pub(crate) fn register() {
    let result = java::with_activity(4, |env, activity| {
        let class = env.get_object_class(activity)?;
        env.register_native_methods(
            &class,
            &[
                NativeMethod {
                    name: "nativeSpeech".into(),
                    sig: "(ILjava/lang/String;F)V".into(),
                    fn_ptr: native_speech as *mut c_void,
                },
                NativeMethod {
                    name: "nativeFile".into(),
                    sig: "(Ljava/lang/String;[B)V".into(),
                    fn_ptr: native_file as *mut c_void,
                },
                NativeMethod {
                    name: "nativeInstall".into(),
                    sig: "(ILjava/lang/String;F)V".into(),
                    fn_ptr: native_install as *mut c_void,
                },
            ],
        )
    });
    if let Err(error) = result {
        log::warn!("the microphone and file picker are not connected: {error}");
    }
}

fn post(event: DeviceEvent) {
    INBOX
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(event);
    keyboard::wake();
}

/// `PatchworkActivity.nativeSpeech`, on Java's UI thread. `kind` says what `text` and `value`
/// hold: 0 ready, 1 partial words, 2 the final phrase, 3 an error code, 4 a level.
extern "system" fn native_speech(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    kind: jint,
    text: JString<'_>,
    value: jfloat,
) {
    let mut read = || -> String {
        if text.is_null() {
            return String::new();
        }
        env.get_string(&text).map(Into::into).unwrap_or_default()
    };
    let speech = match kind {
        0 => Speech::Ready,
        1 => Speech::Partial(read()),
        2 => Speech::Final(read()),
        // The code is a small whole number Java sent as a float.
        #[expect(clippy::cast_possible_truncation, reason = "a small whole number")]
        3 => Speech::Error(value as i32),
        4 => Speech::Level(value),
        _ => return,
    };
    post(DeviceEvent::Speech(speech));
}

/// `PatchworkActivity.nativeFile`, on a Java reading thread: one picked file, its bytes null
/// when they could not be read.
extern "system" fn native_file(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    name: JString<'_>,
    data: JByteArray<'_>,
) {
    let name: String = env.get_string(&name).map(Into::into).unwrap_or_default();
    let data = if data.is_null() {
        None
    } else {
        env.convert_byte_array(&data).ok()
    };
    post(DeviceEvent::File { name, data });
}

/// `PatchworkActivity.nativeInstall`, on Java's updater or UI thread. `kind` says what `text` and
/// `value` hold: 0 the share downloaded, 1 installing, 2 cancelled, 3 why it failed.
extern "system" fn native_install(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    kind: jint,
    text: JString<'_>,
    value: jfloat,
) {
    let install = match kind {
        0 => Install::Downloading(value),
        1 => Install::Installing,
        2 => Install::Cancelled,
        3 => {
            let why = if text.is_null() {
                String::new()
            } else {
                env.get_string(&text).map(Into::into).unwrap_or_default()
            };
            Install::Failed(why)
        }
        _ => return,
    };
    post(DeviceEvent::Install(install));
}

/// Downloads the APK at `url` and asks Android to install it over this app, which needs the same
/// signing key. How it goes arrives as [`DeviceEvent::Install`].
pub fn install_update(url: &str) {
    keyboard::call(
        "installUpdate",
        "(Ljava/lang/String;)V",
        &[keyboard::Argument::Text(url)],
    );
}

/// Opens the system's file picker; each file picked arrives as a [`DeviceEvent::File`].
pub fn pick_files() {
    keyboard::call("pickFiles", "()V", &[]);
}

/// Starts listening for one phrase, asking for the microphone first when the app may not use it
/// yet. What is heard arrives as [`DeviceEvent::Speech`].
pub fn speech_start() {
    keyboard::call("speechStart", "()V", &[]);
}

/// Stops listening; the phrase heard so far arrives as the final one.
pub fn speech_stop() {
    keyboard::call("speechStop", "()V", &[]);
}

/// Stops listening and drops what was heard.
pub fn speech_cancel() {
    keyboard::call("speechCancel", "()V", &[]);
}
