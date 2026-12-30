//! The `devices` and `pair_codes` tables: the phones and computers paired with this one, and the
//! codes a new one trades for its token. Only a hash of each token is kept.

use patchwork_domain::capability::Capabilities;
use patchwork_domain::device::DeviceAbout;
use patchwork_storage::devices;

use super::store::Store;
use super::err;
use crate::core::Error;

pub use patchwork_domain::device::{CodeGrant, Device, PairedDevice};

impl Store {
    /// The paired devices, newest first.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn paired_devices(&self) -> Result<Vec<PairedDevice>, Error> {
        self.reader()
            .and_then(|conn| devices::paired_devices(&conn))
            .map_err(|e| err(e).into())
    }

    /// The device whose token hashes to `token_hash`, if one does.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn device_by_token_hash(&self, token_hash: &str) -> Result<Option<PairedDevice>, Error> {
        self.reader()
            .and_then(|conn| devices::device_by_token_hash(&conn, token_hash))
            .map_err(|e| err(e).into())
    }

    /// The device with `id`, if it is still paired.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn paired_device(&self, id: &str) -> Result<Option<PairedDevice>, Error> {
        self.reader()
            .and_then(|conn| devices::paired_device(&conn, id))
            .map_err(|e| err(e).into())
    }

    /// The granted scopes of device `id`, or `None` if it is no longer paired.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn device_scopes(&self, id: &str) -> Result<Option<Vec<String>>, Error> {
        self.reader()
            .and_then(|conn| devices::device_scopes(&conn, id))
            .map_err(|e| err(e).into())
    }

    /// Saves a newly paired device with the hash of its token.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn add_device(&self, paired: &PairedDevice, token_hash: &str) -> Result<(), Error> {
        devices::add_device(&self.writer(), paired, token_hash).map_err(|e| err(e).into())
    }

    /// Forgets a device, so its token stops working. Whether it was paired.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn remove_device(&self, id: &str) -> Result<bool, Error> {
        devices::remove_device(&self.writer(), id).map_err(|e| err(e).into())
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
        if name.is_none() && scopes.is_none() {
            return self.paired_device(id);
        }
        let db = self.writer();
        devices::update_device(&db, id, name, scopes).map_err(err)?;
        devices::paired_device(&db, id).map_err(|e| err(e).into())
    }

    /// Notes that a device connected at `now_ms`, unless it was noted less than a minute ago.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn touch_device(&self, id: &str, now_ms: i64) -> Result<(), Error> {
        devices::touch_device(&self.writer(), id, now_ms).map_err(|e| err(e).into())
    }

    /// Keeps what device `id` says about itself, as it says it on connecting; a part it leaves
    /// out keeps what it said before.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn describe_device(&self, id: &str, about: &DeviceAbout) -> Result<(), Error> {
        devices::describe_device(&self.writer(), id, about).map_err(|e| err(e).into())
    }

    /// Saves the capability version range and feature bitmask that device `id` advertised.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_device_capabilities(&self, id: &str, caps: Capabilities) -> Result<(), Error> {
        devices::set_device_capabilities(&self.writer(), id, caps).map_err(|e| err(e).into())
    }

    /// Saves the network name and base URL that device `id` paired over.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_device_network(
        &self,
        id: &str,
        network: Option<&str>,
        network_url: Option<&str>,
    ) -> Result<(), Error> {
        devices::set_device_network(&self.writer(), id, network, network_url)
            .map_err(|e| err(e).into())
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
        network: Option<(&str, &str)>,
        expires_at_ms: i64,
        now_ms: i64,
    ) -> Result<(), Error> {
        devices::add_pair_code(
            &mut self.writer(),
            code,
            scopes,
            name,
            network,
            expires_at_ms,
            now_ms,
        )
        .map_err(|e| err(e).into())
    }

    /// Updates the network name and base URL recorded on an active pairing code.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_pair_code_network(
        &self,
        code: &str,
        network: Option<&str>,
        network_url: Option<&str>,
    ) -> Result<(), Error> {
        devices::set_pair_code_network(&self.writer(), code, network, network_url)
            .map_err(|e| err(e).into())
    }

    /// Uses up a pairing code: the scopes and name it was made with, when it exists and has not
    /// expired by `now_ms`. A code is gone after this either way, so it works once.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read or written.
    pub fn take_pair_code(&self, code: &str, now_ms: i64) -> Result<Option<CodeGrant>, Error> {
        devices::take_pair_code(&mut self.writer(), code, now_ms).map_err(|e| err(e).into())
    }
}
