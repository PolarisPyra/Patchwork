//! The devices paired with the Patchwork.

// Rust guideline compliant 2026-10-09

use gpui::App;
use patchwork_protocol::NoParams;
use patchwork_protocol::devices::DeviceParams;
use patchwork_protocol::methods::{ListDevices, RevokeDevice};

use crate::session::Session;

impl Session {
    /// Loads the devices paired with the Patchwork.
    pub fn load_devices(cx: &mut App) {
        Self::call_then::<ListDevices>(NoParams {}, cx, |session, answer| match answer {
            Ok(list) => {
                session.devices.list = list;
                session.devices.loaded = true;
                session.devices.error = None;
            }
            Err(e) => session.devices.error = Some(e.to_string()),
        });
    }

    /// Unpairs the device with `id`, which is cut off at once and has to pair again.
    pub fn unpair_device(id: String, cx: &mut App) {
        let params = DeviceParams { id: id.clone() };
        Self::call_then::<RevokeDevice>(params, cx, move |session, answer| match answer {
            Ok(()) => {
                session.devices.remove(&id);
                session.devices.error = None;
            }
            Err(e) => session.devices.error = Some(e.to_string()),
        });
    }
}
