//! The `devices` and `pair_codes` tables: the phones and computers paired with this one, and the
//! codes a new one trades for its token. Only a hash of each token is kept.

// Rust guideline compliant 2026-10-09

use patchwork_model::capability::Capabilities;
use patchwork_model::device::DeviceAbout;
use patchwork_storage::devices;

use super::store::Store;
use super::err;
use crate::core::Error;

pub use patchwork_model::device::{CodeGrant, Device, PairedDevice};

impl Store {
    /// The paired devices, newest first.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn paired_devices(&self) -> Result<Vec<PairedDevice>, Error> {
        devices::paired_devices(&self.lock().conn).map_err(|e| err(e).into())
    }

    /// The device whose token hashes to `token_hash`, if one does.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn device_by_token_hash(&self, token_hash: &str) -> Result<Option<PairedDevice>, Error> {
        devices::device_by_token_hash(&self.lock().conn, token_hash).map_err(|e| err(e).into())
    }

    /// The device with `id`, if it is still paired.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn paired_device(&self, id: &str) -> Result<Option<PairedDevice>, Error> {
        devices::paired_device(&self.lock().conn, id).map_err(|e| err(e).into())
    }

    /// Saves a newly paired device with the hash of its token.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn add_device(&self, paired: &PairedDevice, token_hash: &str) -> Result<(), Error> {
        devices::add_device(&self.lock().conn, paired, token_hash).map_err(|e| err(e).into())
    }

    /// Forgets a device, so its token stops working. Whether it was paired.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn remove_device(&self, id: &str) -> Result<bool, Error> {
        devices::remove_device(&self.lock().conn, id).map_err(|e| err(e).into())
    }

    /// Renames a device or changes its scopes, returning it as it now is; None when no device
    /// has `id`.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn update_device(
        &self,
        id: &str,
        name: Option<&str>,
        scopes: Option<&[String]>,
    ) -> Result<Option<PairedDevice>, Error> {
        devices::update_device(&self.lock().conn, id, name, scopes).map_err(err)?;
        self.paired_device(id)
    }

    /// Notes that a device connected at `now_ms`, unless it was noted less than a minute ago.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn touch_device(&self, id: &str, now_ms: i64) -> Result<(), Error> {
        devices::touch_device(&self.lock().conn, id, now_ms).map_err(|e| err(e).into())
    }

    /// Keeps what device `id` says about itself, as it says it on connecting; a part it leaves
    /// out keeps what it said before.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn describe_device(&self, id: &str, about: &DeviceAbout) -> Result<(), Error> {
        devices::describe_device(&self.lock().conn, id, about).map_err(|e| err(e).into())
    }

    /// Saves the capability version range and feature bitmask that device `id` advertised.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_device_capabilities(&self, id: &str, caps: Capabilities) -> Result<(), Error> {
        devices::set_device_capabilities(&self.lock().conn, id, caps).map_err(|e| err(e).into())
    }

    /// Saves a pairing code, dropping the ones that have expired by `now_ms`.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn add_pair_code(
        &self,
        code: &str,
        scopes: &[String],
        name: Option<&str>,
        expires_at_ms: i64,
        now_ms: i64,
    ) -> Result<(), Error> {
        devices::add_pair_code(
            &mut self.lock().conn,
            code,
            scopes,
            name,
            expires_at_ms,
            now_ms,
        )
        .map_err(|e| err(e).into())
    }

    /// Uses up a pairing code: the scopes and name it was made with, when it exists and has not
    /// expired by `now_ms`. A code is gone after this either way, so it works once.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read or written.
    pub fn take_pair_code(&self, code: &str, now_ms: i64) -> Result<Option<CodeGrant>, Error> {
        devices::take_pair_code(&mut self.lock().conn, code, now_ms).map_err(|e| err(e).into())
    }
}

#[cfg(test)]
mod tests {
    use patchwork_model::capability::{Capabilities, CapabilityVersion, Features};
    use patchwork_model::device::DeviceAbout;

    use super::{Device, PairedDevice, Store};

    struct TestDir(std::path::PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/test-devices")
                .join(format!("{name}-{}-{nanos}", std::process::id()));
            Self(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn device_capabilities_and_feature_bitmask_round_trip_through_sqlite() {
        let dir = TestDir::new("caps");
        let store = Store::open(&dir.0).expect("open store");
        let caps = Capabilities {
            current: CapabilityVersion(3),
            min: CapabilityVersion(2),
            features: Features::from_bits(Features::ALL_CURRENT.bits() | (1u64 << 63)),
        };
        let paired = PairedDevice {
            device: Device {
                id: "dev-1".into(),
                name: "Pixel".into(),
                platform: "android".into(),
                scopes: vec!["read".into(), "write".into()],
                created_at_ms: 1000,
                last_seen_ms: None,
                about: DeviceAbout::default(),
                capabilities: Some(caps),
            },
            token_hint: "abcd".into(),
        };
        store.add_device(&paired, "hash-1").expect("add device");

        let loaded = store
            .paired_device("dev-1")
            .expect("read device")
            .expect("device exists");
        assert_eq!(loaded.device.capabilities, Some(caps));

        let updated = Capabilities::current();
        store
            .set_device_capabilities("dev-1", updated)
            .expect("update capabilities");
        let reloaded = store
            .paired_device("dev-1")
            .expect("read updated")
            .expect("device exists");
        assert_eq!(reloaded.device.capabilities, Some(updated));

        let legacy = PairedDevice {
            device: Device {
                id: "dev-legacy".into(),
                name: "Browser".into(),
                platform: "web".into(),
                scopes: vec!["read".into()],
                created_at_ms: 2000,
                last_seen_ms: None,
                about: DeviceAbout::default(),
                capabilities: None,
            },
            token_hint: "efgh".into(),
        };
        store.add_device(&legacy, "hash-2").expect("add legacy");
        let loaded_legacy = store
            .paired_device("dev-legacy")
            .expect("read legacy")
            .expect("legacy exists");
        assert_eq!(loaded_legacy.device.capabilities, None);
    }
}
