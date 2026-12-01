//! The devices paired with the Patchwork, as Settings lists them.

// Rust guideline compliant 2026-10-09

use patchwork_protocol::devices::Device;

/// The paired devices as last loaded, and why loading or unpairing failed.
#[derive(Debug, Clone, Default)]
pub struct DevicesStore {
    /// The paired devices, newest first.
    pub list: Vec<Device>,
    /// Whether the list arrived at least once, so an empty one means no devices.
    pub loaded: bool,
    /// Why the last load or unpairing failed, for the screen to show.
    pub error: Option<String>,
}

impl DevicesStore {
    /// Takes the device with `id` off the list, once it was unpaired.
    pub fn remove(&mut self, id: &str) {
        self.list.retain(|d| d.id != id);
    }
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::devices::Device;

    use super::DevicesStore;

    fn device(id: &str) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            platform: "android".into(),
            scopes: Vec::new(),
            created_at: 0,
            last_seen_at: None,
            token_hint: String::new(),
            about: patchwork_protocol::devices::DeviceAbout::default(),
            capabilities: None,
        }
    }

    #[test]
    fn an_unpaired_device_leaves_the_list() {
        let mut store = DevicesStore {
            list: vec![device("phone"), device("laptop")],
            loaded: true,
            error: None,
        };
        store.remove("phone");
        assert_eq!(store.list, vec![device("laptop")]);
    }
}
