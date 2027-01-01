//! Calls between the guest and Java: frames and pictures out, events in.
//!
//! Java's `Loom` class owns the views. The guest sends it frames with [`frame`], pictures with
//! [`image`] and requests for system services with [`call`]. Off Android these do nothing.

#[cfg(target_os = "android")]
pub(crate) use self::android::clipboard_text;
#[cfg(not(target_os = "android"))]
pub(crate) fn clipboard_text() -> Option<String> {
    None
}

#[cfg(target_os = "android")]
pub use self::android::{Assets, call, frame, image, start, static_string};

#[cfg(not(target_os = "android"))]
/// Sends a frame to Java's views. Off Android it does nothing.
pub fn frame(_bytes: &[u8]) {}

#[cfg(not(target_os = "android"))]
/// Sends Java a picture it shows wherever an image's `src` is `data:key`. Off Android it does
/// nothing.
pub fn image(_key: &str, _bytes: &[u8]) {}

#[cfg(not(target_os = "android"))]
/// Asks Java for a system service, such as `haptic` or `open_url`. Off Android it does
/// nothing.
pub fn call(_method: &str, _arg: &str) {}

#[cfg(not(target_os = "android"))]
/// Reads a static `String` field of a Java class, such as `android/os/Build`'s `MODEL`. Off
/// Android it is None.
#[must_use]
pub fn static_string(_class: &str, _field: &str) -> Option<String> {
    None
}

#[cfg(target_os = "android")]
mod android {
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    use jni::objects::{GlobalRef, JByteArray, JClass, JFloatArray, JObject, JString, JValue};
    use jni::sys::{jboolean, jfloat, jint, jintArray, jlong};
    use jni::{JNIEnv, JavaVM, NativeMethod};
    use loom_core::{Event, MotionLayout};

    use crate::events::{self, HostEvent, Install, Picture, Speech, post};

    /// Reads a file the app ships, such as `icons/plus.svg`.
    pub type Assets = fn(&str) -> Option<Vec<u8>>;

    static VM: OnceLock<JavaVM> = OnceLock::new();
    static LOOM: OnceLock<GlobalRef> = OnceLock::new();
    static ASSETS: OnceLock<Assets> = OnceLock::new();
    static STARTED: AtomicBool = AtomicBool::new(false);

    /// Connects Java's `Loom` class and starts the guest thread.
    ///
    /// The guest runs `main` with the app's files folder. Call it from `Loom.nativeStart`. When
    /// an activity comes back after the guest started, the guest gets [`HostEvent::Attach`]
    /// instead.
    pub fn start(
        env: &mut JNIEnv<'_>,
        loom: &JClass<'_>,
        activity: &JObject<'_>,
        files: &JString<'_>,
        dark: jboolean,
        assets: Assets,
        main: impl FnOnce(PathBuf) + Send + 'static,
    ) {
        events::set_dark(dark != 0);
        // Activity.onCreate serializes startup on the main looper. Never publish a
        // running guest before registration, global references and spawning succeed.
        if STARTED.load(Ordering::Acquire) {
            post(HostEvent::Attach);
            return;
        }
        let init = (|| -> jni::errors::Result<_> {
            register(env, loom, activity)?;
            let files: String = env.get_string(files)?.into();
            Ok((env.get_java_vm()?, env.new_global_ref(loom)?, files))
        })();
        let (vm, class, files) = match init {
            Ok(parts) => parts,
            Err(error) => {
                if matches!(env.exception_check(), Ok(false)) {
                    let _ = env.throw_new("java/lang/IllegalStateException", error.to_string());
                }
                return;
            }
        };
        _ = VM.set(vm);
        _ = LOOM.set(class);
        _ = ASSETS.set(assets);
        match std::thread::Builder::new()
            .name("Guest".to_owned())
            .spawn(move || main(PathBuf::from(files)))
        {
            Ok(_) => STARTED.store(true, Ordering::Release),
            Err(error) => {
                let _ = env.throw_new("java/lang/IllegalStateException", error.to_string());
            }
        }
    }

    fn register(
        env: &mut JNIEnv<'_>,
        loom: &JClass<'_>,
        activity: &JObject<'_>,
    ) -> jni::errors::Result<()> {
        env.register_native_methods(
            loom,
            &[
                NativeMethod {
                    name: "nativeEvent".into(),
                    sig: "(JILjava/lang/String;FF)V".into(),
                    fn_ptr: native_event as *mut std::ffi::c_void,
                },
                NativeMethod {
                    name: "nativeSvg".into(),
                    sig: "(Ljava/lang/String;I)[I".into(),
                    fn_ptr: native_svg as *mut std::ffi::c_void,
                },
                NativeMethod {
                    name: "nativeCamera".into(),
                    sig: "([BII)V".into(),
                    fn_ptr: native_camera as *mut std::ffi::c_void,
                },
                NativeMethod {
                    name: "nativeSample".into(),
                    sig: "(JILjava/lang/String;[F)V".into(),
                    fn_ptr: native_sample as *mut std::ffi::c_void,
                },
                NativeMethod {
                    name: "nativeCapabilities".into(),
                    sig: "(Ljava/lang/String;)V".into(),
                    fn_ptr: native_capabilities as *mut std::ffi::c_void,
                },
            ],
        )?;
        let class = env.get_object_class(activity)?;
        env.register_native_methods(
            &class,
            &[
                NativeMethod {
                    name: "nativeSpeech".into(),
                    sig: "(JILjava/lang/String;F)V".into(),
                    fn_ptr: native_speech as *mut std::ffi::c_void,
                },
                NativeMethod {
                    name: "nativeFile".into(),
                    sig: "(JLjava/lang/String;[B)V".into(),
                    fn_ptr: native_file as *mut std::ffi::c_void,
                },
                NativeMethod {
                    name: "nativeInstall".into(),
                    sig: "(ILjava/lang/String;F)V".into(),
                    fn_ptr: native_install as *mut std::ffi::c_void,
                },
            ],
        )
    }

    fn with_loom(call: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>) -> jni::errors::Result<()>) {
        let (Some(vm), Some(loom)) = (VM.get(), LOOM.get()) else {
            return;
        };
        let mut env = match vm.attach_current_thread_permanently() {
            Ok(env) => env,
            Err(error) => {
                log::error!("failed to attach to the Java VM: {error}");
                return;
            }
        };
        let result = env.with_local_frame(8, |env| {
            let class: &JClass<'_> = loom.as_obj().into();
            call(env, class)
        });
        if env.exception_check().unwrap_or(false) {
            drop(env.exception_describe());
            drop(env.exception_clear());
        }
        if let Err(error) = result {
            log::error!("a call into Java failed: {error}");
        }
    }

    /// Reads plain text from the system clipboard on a paste request.
    pub(crate) fn clipboard_text() -> Option<String> {
        let mut text = None;
        with_loom(|env, loom| {
            let value = env
                .call_static_method(loom, "clipboardText", "()Ljava/lang/String;", &[])?
                .l()?;
            if !value.is_null() {
                text = Some(env.get_string(&JString::from(value))?.into());
            }
            Ok(())
        });
        text
    }

    /// Sends a frame to Java's views.
    pub fn frame(bytes: &[u8]) {
        with_loom(|env, loom| {
            let data = env.byte_array_from_slice(bytes)?;
            env.call_static_method(loom, "frame", "([B)V", &[JValue::Object(&data)])?;
            Ok(())
        });
    }

    /// Sends Java a picture it shows wherever an image's `src` is `data:key`.
    pub fn image(key: &str, bytes: &[u8]) {
        with_loom(|env, loom| {
            let key = env.new_string(key)?;
            let data = env.byte_array_from_slice(bytes)?;
            env.call_static_method(
                loom,
                "image",
                "(Ljava/lang/String;[B)V",
                &[JValue::Object(&key), JValue::Object(&data)],
            )?;
            Ok(())
        });
    }

    /// Asks Java for a system service, such as `haptic` or `open_url`.
    pub fn call(method: &str, arg: &str) {
        with_loom(|env, loom| {
            let method = env.new_string(method)?;
            let arg = env.new_string(arg)?;
            env.call_static_method(
                loom,
                "call",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&method), JValue::Object(&arg)],
            )?;
            Ok(())
        });
    }

    /// Reads a static `String` field of a Java class, such as `android/os/Build`'s `MODEL`.
    #[must_use]
    pub fn static_string(class: &str, field: &str) -> Option<String> {
        let vm = VM.get()?;
        let mut env = vm.attach_current_thread_permanently().ok()?;
        let value = env
            .get_static_field(class, field, "Ljava/lang/String;")
            .and_then(jni::objects::JValueGen::l);
        let Ok(value) = value else {
            drop(env.exception_clear());
            return None;
        };
        if value.is_null() {
            return None;
        }
        let text = JString::from(value);
        let read = env.get_string(&text).ok().map(Into::into);
        drop(env.delete_local_ref(text));
        read
    }

    fn read(env: &mut JNIEnv<'_>, text: &JString<'_>) -> String {
        if text.is_null() {
            return String::new();
        }
        env.get_string(text).map(Into::into).unwrap_or_default()
    }

    extern "system" fn native_event(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        id: jlong,
        kind: jint,
        text: JString<'_>,
        x: jfloat,
        y: jfloat,
    ) {
        let key = |key: &str| Event::Key {
            key: key.to_owned(),
            pressed: true,
        };
        let event = match kind {
            0 => Event::Activate,
            1 => Event::Text(read(&mut env, &text)),
            2 => Event::Focus,
            3 => Event::Blur,
            4 => key("enter"),
            5 => key("long_press"),
            12 => key("dismiss"),
            6 => Event::Scroll { dx: x, dy: y },
            15 => Event::PointerDown { x, y },
            16 => Event::PointerUp { x, y },
            22 => Event::PointerMove { x, y },
            7 => return post(HostEvent::Back),
            8 => return post(HostEvent::Resume),
            9 => return post(HostEvent::Pause),
            10 => return post(HostEvent::Appearance { dark: x > 0.5 }),
            11 => return post(HostEvent::Drawer { open: x > 0.5 }),
            13 => return post(HostEvent::Swipe { going: x > 0.5 }),
            #[expect(clippy::cast_possible_truncation, reason = "a small whole number")]
            14 => {
                return post(HostEvent::Popup {
                    seq: id.cast_unsigned(),
                    choice: x as i32,
                    text: read(&mut env, &text),
                });
            }
            17 => return post(HostEvent::LowMemory),
            18 => return post(HostEvent::NetworkChanged { available: x > 0.5 }),
            19 => {
                return post(HostEvent::Background {
                    backgrounded: x > 0.5,
                });
            }
            21 => return post(HostEvent::ReducedMotion { reduced: x > 0.5 }),
            23 => return post(HostEvent::Keyboard { visible: x != 0.0 }),
            24 => return crate::guest::lifecycle(gpui::AppLifecyclePhase::Disconnected),
            25 => {
                return crate::guest::thermal_changed(match id {
                    0 => gpui::ThermalState::Nominal,
                    1 => gpui::ThermalState::Fair,
                    2 => gpui::ThermalState::Serious,
                    3 => gpui::ThermalState::Critical,
                    _ => return,
                });
            }
            _ => return,
        };
        post(HostEvent::Ui {
            id: id.cast_unsigned(),
            event,
        });
    }

    extern "system" fn native_sample(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        id: jlong,
        kind: jint,
        text: JString<'_>,
        values: JFloatArray<'_>,
    ) {
        // The JNI arrays are borrowed only during this callback. Copy the exact
        // wire record into stack storage before queuing an owned event.
        let mut storage = [0.0_f32; 12];
        let len = match kind {
            1 => 12,
            2 | 5 => 9,
            3 => 8,
            4 => 2,
            _ => return,
        };
        let sample = &mut storage[..len];
        if env
            .get_array_length(&values)
            .ok()
            .and_then(|n| usize::try_from(n).ok())
            != Some(len)
            || env.get_float_array_region(&values, 0, sample).is_err()
        {
            return;
        }
        match kind {
            1 => {
                #[expect(clippy::cast_possible_truncation, reason = "a small whole number")]
                let state = sample[0] as u8;
                let mut record = [0.0_f32; 11];
                record.copy_from_slice(&sample[1..12]);
                post(HostEvent::Ui {
                    id: id.cast_unsigned(),
                    event: Event::Pan {
                        state,
                        sample: record,
                    },
                });
            }
            2 => {
                #[expect(clippy::cast_possible_truncation, reason = "a small whole number")]
                let state = sample[0] as u8;
                let mut record = [0.0_f32; 8];
                record.copy_from_slice(&sample[1..9]);
                post(HostEvent::Ui {
                    id: id.cast_unsigned(),
                    event: Event::Pinch {
                        state,
                        sample: record,
                    },
                });
            }
            3 => {
                let mut record = [0.0_f32; 8];
                record.copy_from_slice(&sample[..8]);
                post(HostEvent::MotionLayout {
                    name: read(&mut env, &text),
                    layout: MotionLayout::from_sample(record),
                });
            }
            5 => crate::guest::display_changed(id.cast_unsigned(), sample),
            4 => {
                post(HostEvent::MotionSize {
                    name: read(&mut env, &text),
                    width: sample[0],
                    height: sample[1],
                });
            }
            _ => {}
        }
    }

    extern "system" fn native_capabilities(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        text: JString<'_>,
    ) {
        post(HostEvent::Capabilities(read(&mut env, &text)));
    }

    extern "system" fn native_svg(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        path: JString<'_>,
        px: jint,
    ) -> jintArray {
        let path = read(&mut env, &path);
        let side = u32::try_from(px).unwrap_or(0);
        let pixels = ASSETS
            .get()
            .and_then(|assets| assets(&path))
            .and_then(|svg| crate::svg::rasterize(&svg, side));
        let Some(pixels) = pixels else {
            return std::ptr::null_mut();
        };
        let pixels: Vec<i32> = pixels.into_iter().map(u32::cast_signed).collect();
        let Ok(length) = i32::try_from(pixels.len()) else {
            return std::ptr::null_mut();
        };
        match env.new_int_array(length) {
            Ok(array) => {
                if env.set_int_array_region(&array, 0, &pixels).is_err() {
                    return std::ptr::null_mut();
                }
                array.into_raw()
            }
            Err(_) => std::ptr::null_mut(),
        }
    }

    extern "system" fn native_camera(
        env: JNIEnv<'_>,
        _class: JClass<'_>,
        luma: JByteArray<'_>,
        width: jint,
        height: jint,
    ) {
        let picture = if luma.is_null() {
            None
        } else {
            env.convert_byte_array(&luma).ok().map(|luma| Picture {
                luma,
                width: u32::try_from(width).unwrap_or(0),
                height: u32::try_from(height).unwrap_or(0),
            })
        };
        post(HostEvent::Camera(picture));
    }

    extern "system" fn native_speech(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        session: jlong,
        kind: jint,
        text: JString<'_>,
        value: jfloat,
    ) {
        let session = session.cast_unsigned();
        let speech = match kind {
            0 => Speech::Ready { session },
            1 => Speech::Partial {
                session,
                text: read(&mut env, &text),
            },
            2 => Speech::Final {
                session,
                text: read(&mut env, &text),
            },
            #[expect(clippy::cast_possible_truncation, reason = "a small whole number")]
            3 => Speech::Error {
                session,
                code: value as i32,
            },
            4 => Speech::Level(value),
            5 => Speech::Spoken(value > 0.0),
            6 => Speech::Word(read(&mut env, &text)),
            7 => Speech::Hold(value > 0.5),
            8 => Speech::Speak(value > 0.5),
            9 => Speech::Silent {
                session,
                silent: value > 0.5,
            },
            10 => Speech::Interrupted,
            _ => return,
        };
        post(HostEvent::Speech(speech));
    }

    extern "system" fn native_file(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        token: jlong,
        name: JString<'_>,
        data: JByteArray<'_>,
    ) {
        let token = u64::try_from(token).unwrap_or(0);
        let name = read(&mut env, &name);
        let data = if data.is_null() {
            None
        } else {
            env.convert_byte_array(&data).ok()
        };
        post(HostEvent::File { token, name, data });
    }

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
            3 => Install::Failed(read(&mut env, &text)),
            _ => return,
        };
        post(HostEvent::Install(install));
    }
}
