//! Finding the camera to open, and reading its details.

// Rust guideline compliant 2026-10-09

use std::ffi::CStr;
use std::ptr;

use ndk_sys as sys;

use super::session::camera_ok;

/// The camera the scanner opens.
pub(super) struct Found {
    pub(super) id: std::ffi::CString,
    /// How far its sensor is turned clockwise.
    pub(super) orientation: i32,
    /// How far it zooms out and in, when it can.
    pub(super) zoom: Option<(f32, f32)>,
}

/// The back camera, or the first camera when none faces back.
///
/// # Safety
///
/// `manager` must be live.
pub(super) unsafe fn back_camera(manager: *mut sys::ACameraManager) -> Result<Found, String> {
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
pub(super) unsafe fn entry(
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
