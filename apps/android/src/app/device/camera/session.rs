//! An open camera session: the NDK objects that send pictures to the image reader, and the
//! callbacks they call.

// Rust guideline compliant 2026-10-09

use std::ffi::{c_int, c_void};
use std::ptr;

use ndk_sys as sys;
use patchwork_mobile_pairing::scan::Frames;

use super::lookup::{Found, back_camera};
use super::picture::picture;
use super::{HEIGHT, WIDTH};

/// What the image reader's callback writes to.
struct Sink {
    frames: Frames,
    /// How far clockwise the sensor is turned from the phone held upright.
    orientation: i32,
}

/// An open camera sending pictures to an image reader. Dropping it closes everything.
#[derive(Debug)]
pub(super) struct Running {
    manager: *mut sys::ACameraManager,
    device: *mut sys::ACameraDevice,
    reader: *mut sys::AImageReader,
    output: *mut sys::ACaptureSessionOutput,
    outputs: *mut sys::ACaptureSessionOutputContainer,
    target: *mut sys::ACameraOutputTarget,
    pub(super) request: *mut sys::ACaptureRequest,
    pub(super) session: *mut sys::ACameraCaptureSession,
    // The NDK keeps pointers to these, so they live as long as the camera.
    device_callbacks: Box<sys::ACameraDevice_StateCallbacks>,
    session_callbacks: Box<sys::ACameraCaptureSession_stateCallbacks>,
    listener: Box<sys::AImageReader_ImageListener>,
    sink: *mut Sink,
    /// How far the camera zooms out and in, when it can.
    pub(super) zoom: Option<(f32, f32)>,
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
pub(super) fn camera_ok(status: sys::camera_status_t, what: &str) -> Result<(), String> {
    if status == sys::camera_status_t::ACAMERA_OK {
        Ok(())
    } else {
        Err(format!("The camera would not {what} ({})", status.0))
    }
}

/// An error unless `status` is the media library's OK.
pub(super) fn media_ok(status: sys::media_status_t, what: &str) -> Result<(), String> {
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

impl Running {
    /// Opens the back camera and starts it sending pictures to `frames`.
    ///
    /// # Safety
    ///
    /// Calls the NDK's camera; the app must be allowed the camera.
    pub(super) unsafe fn open(frames: Frames) -> Result<Self, String> {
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
