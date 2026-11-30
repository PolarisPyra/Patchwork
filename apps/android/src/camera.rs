//! The phone's back camera for the pairing scanner, through the NDK's camera and image reader,
//! and the camera permission, which only Java can ask for.

// Rust guideline compliant 2026-10-09

use std::ffi::{CStr, c_int, c_void};
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use jni::JNIEnv;
use jni::JavaVM;
use jni::objects::{JObject, JValue};
use ndk_sys as sys;
use patchwork_android_platform::android_activity::AndroidApp;
use patchwork_mobile::scan::{Camera, Frames, Picture};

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

/// Opens the app's page in the system settings, where its permissions are.
fn open_settings(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> jni::errors::Result<()> {
    let action = env.new_string("android.settings.APPLICATION_DETAILS_SETTINGS")?;
    let scheme = env.new_string("package")?;
    let package = env
        .call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?
        .l()?;
    let uri = env
        .call_static_method(
            "android/net/Uri",
            "fromParts",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;",
            &[
                JValue::Object(&scheme),
                JValue::Object(&package),
                JValue::Object(&JObject::null()),
            ],
        )?
        .l()?;
    let intent = env.new_object(
        "android/content/Intent",
        "(Ljava/lang/String;Landroid/net/Uri;)V",
        &[JValue::Object(&action), JValue::Object(&uri)],
    )?;
    env.call_method(
        activity,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(&intent)],
    )?;
    Ok(())
}

/// What the image reader's callback writes to.
struct Sink {
    frames: Frames,
    /// How far clockwise the sensor is turned from the phone held upright.
    orientation: i32,
}

/// An open camera sending pictures to an image reader. Dropping it closes everything.
#[derive(Debug)]
struct Running {
    manager: *mut sys::ACameraManager,
    device: *mut sys::ACameraDevice,
    reader: *mut sys::AImageReader,
    output: *mut sys::ACaptureSessionOutput,
    outputs: *mut sys::ACaptureSessionOutputContainer,
    target: *mut sys::ACameraOutputTarget,
    request: *mut sys::ACaptureRequest,
    session: *mut sys::ACameraCaptureSession,
    // The NDK keeps pointers to these, so they live as long as the camera.
    device_callbacks: Box<sys::ACameraDevice_StateCallbacks>,
    session_callbacks: Box<sys::ACameraCaptureSession_stateCallbacks>,
    listener: Box<sys::AImageReader_ImageListener>,
    sink: *mut Sink,
    /// How far the camera zooms out and in, when it can.
    zoom: Option<(f32, f32)>,
}

// SAFETY: the NDK's camera objects may be used and freed from any thread; the mutex in
// `BackCamera` keeps one thread at a time on them.
unsafe impl Send for Running {}

impl std::fmt::Debug for Sink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sink")
            .field("orientation", &self.orientation)
            .finish_non_exhaustive()
    }
}

/// An error unless `status` is the camera's OK.
fn camera_ok(status: sys::camera_status_t, what: &str) -> Result<(), String> {
    if status == sys::camera_status_t::ACAMERA_OK {
        Ok(())
    } else {
        Err(format!("The camera would not {what} ({})", status.0))
    }
}

/// An error unless `status` is the media library's OK.
fn media_ok(status: sys::media_status_t, what: &str) -> Result<(), String> {
    if status == sys::media_status_t::AMEDIA_OK {
        Ok(())
    } else {
        Err(format!(
            "The camera's pictures could not {what} ({})",
            status.0
        ))
    }
}

unsafe extern "C" fn on_device(_: *mut c_void, _: *mut sys::ACameraDevice) {}

unsafe extern "C" fn on_device_error(_: *mut c_void, _: *mut sys::ACameraDevice, error: c_int) {
    log::warn!("the camera stopped with error {error}");
}

unsafe extern "C" fn on_session(_: *mut c_void, _: *mut sys::ACameraCaptureSession) {}

/// Copies the reader's latest picture to the sink, upright.
unsafe extern "C" fn on_image(context: *mut c_void, reader: *mut sys::AImageReader) {
    // SAFETY: the context is the `Sink` `Running` made, which outlives the reader.
    let sink = unsafe { &*context.cast::<Sink>() };
    let mut image = ptr::null_mut();
    // SAFETY: the reader is live while its callback runs.
    let status = unsafe { sys::AImageReader_acquireLatestImage(reader, &raw mut image) };
    if status != sys::media_status_t::AMEDIA_OK || image.is_null() {
        return;
    }
    // SAFETY: the image was just acquired and is deleted right after.
    let picture = unsafe { picture(image) };
    // SAFETY: as above.
    unsafe { sys::AImage_delete(image) };
    if let (Some(picture), Ok(mut frames)) = (picture, sink.frames.lock()) {
        *frames = Some(picture.turned(sink.orientation));
    }
}

/// One plane of a YUV picture: its bytes, and the steps between its rows and its pixels.
struct Plane<'a> {
    data: &'a [u8],
    row: usize,
    pixel: usize,
}

impl Plane<'_> {
    /// Plane `index` of `image`, checked to hold `rows` rows of `across` pixels.
    ///
    /// # Safety
    ///
    /// `image` must be a live image; the plane borrows from it and must not outlive it.
    unsafe fn of<'a>(
        image: *mut sys::AImage,
        index: i32,
        across: usize,
        rows: usize,
    ) -> Option<Plane<'a>> {
        let (mut row, mut pixel, mut length) = (0, 0, 0);
        let mut data = ptr::null_mut();
        // SAFETY: the caller hands a live image; each call writes only its out pointers.
        let read = unsafe {
            [
                sys::AImage_getPlaneRowStride(image, index, &raw mut row),
                sys::AImage_getPlanePixelStride(image, index, &raw mut pixel),
                sys::AImage_getPlaneData(image, index, &raw mut data, &raw mut length),
            ]
        };
        if read.iter().any(|&s| s != sys::media_status_t::AMEDIA_OK) || data.is_null() {
            return None;
        }
        let (row, pixel) = (usize::try_from(row).ok()?, usize::try_from(pixel).ok()?);
        let length = usize::try_from(length).ok()?;
        // The last byte read is the last pixel of the last row.
        let last = (rows.checked_sub(1)? * row) + (across.checked_sub(1)? * pixel);
        if pixel == 0 || last >= length {
            return None;
        }
        // SAFETY: the plane holds `length` bytes while the image lives, checked above to cover
        // every pixel read.
        let data = unsafe { std::slice::from_raw_parts(data, length) };
        Some(Plane { data, row, pixel })
    }

    /// The byte of the pixel at `x`, `y`.
    fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.row + x * self.pixel]
    }
}

/// A YUV picture's brightness, and its colors as blue, green, red and alpha.
///
/// # Safety
///
/// `image` must be a live YUV 4:2:0 image.
unsafe fn picture(image: *mut sys::AImage) -> Option<Picture> {
    let (mut width, mut height) = (0, 0);
    // SAFETY: the caller hands a live image; each call writes only its out pointer.
    let read = unsafe {
        [
            sys::AImage_getWidth(image, &raw mut width),
            sys::AImage_getHeight(image, &raw mut height),
        ]
    };
    if read.iter().any(|&s| s != sys::media_status_t::AMEDIA_OK) {
        return None;
    }
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    let (half_w, half_h) = (width.div_ceil(2), height.div_ceil(2));
    // SAFETY: the planes are read before the caller deletes the image.
    let (y, u, v) = unsafe {
        (
            Plane::of(image, 0, width, height)?,
            Plane::of(image, 1, half_w, half_h)?,
            Plane::of(image, 2, half_w, half_h)?,
        )
    };
    let mut luma = Vec::with_capacity(width * height);
    let mut color = Vec::with_capacity(width * height);
    for row in 0..height {
        for column in 0..width {
            let bright = y.at(column, row);
            luma.push(bright);
            color.push(bgra(
                bright,
                u.at(column / 2, row / 2),
                v.at(column / 2, row / 2),
            ));
        }
    }
    Some(Picture {
        width,
        height,
        luma,
        color,
    })
}

/// A camera pixel's brightness and color differences as blue, green, red and alpha, by the
/// full-range BT.601 formula cameras use, in fixed point.
fn bgra(y: u8, u: u8, v: u8) -> [u8; 4] {
    let (y, u, v) = (i32::from(y), i32::from(u) - 128, i32::from(v) - 128);
    let clamp = |n: i32| u8::try_from(n.clamp(0, 255)).unwrap_or(u8::MAX);
    [
        clamp(y + ((454 * u) >> 8)),
        clamp(y - ((88 * u + 183 * v) >> 8)),
        clamp(y + ((359 * v) >> 8)),
        255,
    ]
}

impl Running {
    /// Opens the back camera and starts it sending pictures to `frames`.
    ///
    /// # Safety
    ///
    /// Calls the NDK's camera; the app must be allowed the camera.
    unsafe fn open(frames: Frames) -> Result<Self, String> {
        // SAFETY: every pointer handed to the NDK below is one it made or one this value keeps
        // alive; anything made before a failure is freed when `running` drops.
        unsafe {
            let mut running = Self {
                manager: sys::ACameraManager_create(),
                device: ptr::null_mut(),
                reader: ptr::null_mut(),
                output: ptr::null_mut(),
                outputs: ptr::null_mut(),
                target: ptr::null_mut(),
                request: ptr::null_mut(),
                session: ptr::null_mut(),
                device_callbacks: Box::new(sys::ACameraDevice_StateCallbacks {
                    context: ptr::null_mut(),
                    onDisconnected: Some(on_device),
                    onError: Some(on_device_error),
                }),
                session_callbacks: Box::new(sys::ACameraCaptureSession_stateCallbacks {
                    context: ptr::null_mut(),
                    onClosed: Some(on_session),
                    onReady: Some(on_session),
                    onActive: Some(on_session),
                }),
                listener: Box::new(sys::AImageReader_ImageListener {
                    context: ptr::null_mut(),
                    onImageAvailable: Some(on_image),
                }),
                sink: ptr::null_mut(),
                zoom: None,
            };
            if running.manager.is_null() {
                return Err("The camera is not available".into());
            }
            let Found {
                id,
                orientation,
                zoom,
            } = back_camera(running.manager)?;
            running.zoom = zoom;
            running.sink = Box::into_raw(Box::new(Sink {
                frames,
                orientation,
            }));
            running.listener.context = running.sink.cast();

            let format = i32::try_from(sys::AIMAGE_FORMATS::AIMAGE_FORMAT_YUV_420_888.0)
                .map_err(|e| e.to_string())?;
            media_ok(
                sys::AImageReader_new(WIDTH, HEIGHT, format, 2, &raw mut running.reader),
                "be made",
            )?;
            media_ok(
                sys::AImageReader_setImageListener(running.reader, &raw mut *running.listener),
                "be listened to",
            )?;
            let mut window = ptr::null_mut();
            media_ok(
                sys::AImageReader_getWindow(running.reader, &raw mut window),
                "be shown",
            )?;

            camera_ok(
                sys::ACameraManager_openCamera(
                    running.manager,
                    id.as_ptr(),
                    &raw mut *running.device_callbacks,
                    &raw mut running.device,
                ),
                "open",
            )?;
            camera_ok(
                sys::ACaptureSessionOutputContainer_create(&raw mut running.outputs),
                "start",
            )?;
            camera_ok(
                sys::ACaptureSessionOutput_create(window, &raw mut running.output),
                "start",
            )?;
            camera_ok(
                sys::ACaptureSessionOutputContainer_add(running.outputs, running.output),
                "start",
            )?;
            camera_ok(
                sys::ACameraOutputTarget_create(window, &raw mut running.target),
                "start",
            )?;
            camera_ok(
                sys::ACameraDevice_createCaptureRequest(
                    running.device,
                    sys::ACameraDevice_request_template::TEMPLATE_PREVIEW,
                    &raw mut running.request,
                ),
                "start",
            )?;
            camera_ok(
                sys::ACaptureRequest_addTarget(running.request, running.target),
                "start",
            )?;
            camera_ok(
                sys::ACameraDevice_createCaptureSession(
                    running.device,
                    running.outputs,
                    &raw const *running.session_callbacks,
                    &raw mut running.session,
                ),
                "start",
            )?;
            camera_ok(
                sys::ACameraCaptureSession_setRepeatingRequest(
                    running.session,
                    ptr::null_mut(),
                    1,
                    &raw mut running.request,
                    ptr::null_mut(),
                ),
                "start",
            )?;
            Ok(running)
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: each pointer is null or one the NDK made for this value, freed once, the
        // session before the device and the device before the reader it writes to.
        unsafe {
            if !self.session.is_null() {
                sys::ACameraCaptureSession_stopRepeating(self.session);
                sys::ACameraCaptureSession_close(self.session);
            }
            if !self.request.is_null() {
                sys::ACaptureRequest_free(self.request);
            }
            if !self.target.is_null() {
                sys::ACameraOutputTarget_free(self.target);
            }
            if !self.device.is_null() {
                sys::ACameraDevice_close(self.device);
            }
            if !self.outputs.is_null() {
                sys::ACaptureSessionOutputContainer_free(self.outputs);
            }
            if !self.output.is_null() {
                sys::ACaptureSessionOutput_free(self.output);
            }
            if !self.reader.is_null() {
                sys::AImageReader_delete(self.reader);
            }
            if !self.sink.is_null() {
                drop(Box::from_raw(self.sink));
            }
            if !self.manager.is_null() {
                sys::ACameraManager_delete(self.manager);
            }
        }
    }
}

/// The camera the scanner opens.
struct Found {
    id: std::ffi::CString,
    /// How far its sensor is turned clockwise.
    orientation: i32,
    /// How far it zooms out and in, when it can.
    zoom: Option<(f32, f32)>,
}

/// The back camera, or the first camera when none faces back.
///
/// # Safety
///
/// `manager` must be live.
unsafe fn back_camera(manager: *mut sys::ACameraManager) -> Result<Found, String> {
    // SAFETY: the list and each camera's details are freed before returning.
    unsafe {
        let mut list = ptr::null_mut();
        camera_ok(
            sys::ACameraManager_getCameraIdList(manager, &raw mut list),
            "list its cameras",
        )?;
        let ids: Vec<&CStr> = (0..usize::try_from((*list).numCameras).unwrap_or(0))
            .map(|i| CStr::from_ptr(*(*list).cameraIds.add(i)))
            .collect();
        let mut chosen = None;
        for id in &ids {
            let mut details = ptr::null_mut();
            if sys::ACameraManager_getCameraCharacteristics(manager, id.as_ptr(), &raw mut details)
                != sys::camera_status_t::ACAMERA_OK
            {
                continue;
            }
            let facing = entry(details, sys::acamera_metadata_tag::ACAMERA_LENS_FACING)
                .and_then(|e| (e.count > 0).then(|| u32::from(*e.data.u8_)));
            let orientation = entry(
                details,
                sys::acamera_metadata_tag::ACAMERA_SENSOR_ORIENTATION,
            )
            .and_then(|e| (e.count > 0).then(|| *e.data.i32_))
            .unwrap_or(90);
            let zoom = entry(
                details,
                sys::acamera_metadata_tag::ACAMERA_CONTROL_ZOOM_RATIO_RANGE,
            )
            .and_then(|e| (e.count >= 2).then(|| (*e.data.f, *e.data.f.add(1))))
            .filter(|(least, most)| least < most);
            sys::ACameraMetadata_free(details);
            let back = facing
                == Some(sys::acamera_metadata_enum_acamera_lens_facing::ACAMERA_LENS_FACING_BACK.0);
            if back || chosen.is_none() {
                chosen = Some(Found {
                    id: (*id).to_owned(),
                    orientation,
                    zoom,
                });
            }
            if back {
                break;
            }
        }
        sys::ACameraManager_deleteCameraIdList(list);
        chosen.ok_or_else(|| "This phone has no camera".to_string())
    }
}

/// One of a camera's details.
///
/// # Safety
///
/// `details` must be live; the entry points into it.
unsafe fn entry(
    details: *const sys::ACameraMetadata,
    tag: sys::acamera_metadata_tag,
) -> Option<sys::ACameraMetadata_const_entry> {
    // SAFETY: the entry is plain data the call fills in.
    unsafe {
        let mut entry = std::mem::zeroed::<sys::ACameraMetadata_const_entry>();
        (sys::ACameraMetadata_getConstEntry(details, tag.0, &raw mut entry)
            == sys::camera_status_t::ACAMERA_OK)
            .then_some(entry)
    }
}
