//! The `devices` and `pair_codes` tables: the phones and computers paired with this one, and the
//! codes a new one trades for its token. Only a hash of each token is kept.

// Rust guideline compliant 2026-10-09

use patchwork_model::capability::{Capabilities, CapabilityVersion, Features};
use patchwork_model::device::DeviceAbout;
use rusqlite::{OptionalExtension, Row, params};

use super::store::Store;
use super::{err, json};
use crate::Error;

/// A device paired with this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// What the device said it runs, such as `ios`, `android` or `web`.
    pub platform: String,
    /// What its token may do: `read`, `write`, `terminal`, `admin`.
    pub scopes: Vec<String>,
    pub created_at_ms: i64,
    /// When it last connected, when it has.
    pub last_seen_ms: Option<i64>,
    /// Its model, system and Patchwork version, as it last said.
    pub about: DeviceAbout,
    /// Its last advertised wire capability version range and feature bitmask.
    pub capabilities: Option<Capabilities>,
}

/// A paired device as stored: with a short hint of its token so two devices with the same name
/// can be told apart. The token itself is never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub device: Device,
    /// The token's first few characters.
    pub token_hint: String,
}

/// What a pairing code grants: the scopes, and the name it was made with, when it was given one.
pub type CodeGrant = (Vec<String>, Option<String>);

/// The columns `device` reads, in its order.
const COLUMNS: &str = "id, name, platform, scopes, created_at, last_seen_at, token_hint, model, os, app_version, cap_current, cap_min, cap_features";

/// How long a device's last-seen time may lag behind, in milliseconds, so a device making many
/// requests writes the database about once a minute rather than on every one.
const SEEN_EVERY_MS: i64 = 60_000;

fn device(row: &Row<'_>) -> rusqlite::Result<PairedDevice> {
    let cap_current: Option<i64> = row.get(10)?;
    let cap_min: Option<i64> = row.get(11)?;
    let cap_features: Option<i64> = row.get(12)?;
    let capabilities = cap_current.and_then(|current| {
        let current = u32::try_from(current).ok()?;
        let min = cap_min.and_then(|m| u32::try_from(m).ok()).unwrap_or(0);
        let features = cap_features
            .map(i64::cast_unsigned)
            .map_or(Features::EMPTY, Features::from_bits);
        Some(Capabilities {
            current: CapabilityVersion(current),
            min: CapabilityVersion(min),
            features,
        })
    });
    Ok(PairedDevice {
        device: Device {
            id: row.get(0)?,
            name: row.get(1)?,
            platform: row.get(2)?,
            // Scopes that cannot be read grant nothing, rather than everything.
            scopes: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
            created_at_ms: row.get(4)?,
            last_seen_ms: row.get(5)?,
            about: DeviceAbout {
                model: row.get(7)?,
                os: row.get(8)?,
                app_version: row.get(9)?,
            },
            capabilities,
        },
        token_hint: row.get(6)?,
    })
}

impl Store {
    /// The paired devices, newest first.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn paired_devices(&self) -> Result<Vec<PairedDevice>, Error> {
        let inner = self.lock();
        let mut stmt = inner
            .conn
            .prepare(&format!(
                "SELECT {COLUMNS} FROM devices ORDER BY created_at DESC, id"
            ))
            .map_err(err)?;
        let rows = stmt.query_map([], device).map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| err(e).into())
    }

    /// The device whose token hashes to `token_hash`, if one does.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn device_by_token_hash(&self, token_hash: &str) -> Result<Option<PairedDevice>, Error> {
        let inner = self.lock();
        inner
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM devices WHERE token_hash = ?1"),
                [token_hash],
                device,
            )
            .optional()
            .map_err(|e| err(e).into())
    }

    /// The device with `id`, if it is still paired.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn paired_device(&self, id: &str) -> Result<Option<PairedDevice>, Error> {
        let inner = self.lock();
        inner
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM devices WHERE id = ?1"),
                [id],
                device,
            )
            .optional()
            .map_err(|e| err(e).into())
    }

    /// Saves a newly paired device with the hash of its token.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn add_device(&self, paired: &PairedDevice, token_hash: &str) -> Result<(), Error> {
        let d = &paired.device;
        let cap_current = d.capabilities.map(|c| i64::from(c.current.number()));
        let cap_min = d.capabilities.map(|c| i64::from(c.min.number()));
        let cap_features = d.capabilities.map(|c| c.features.bits().cast_signed());
        self.lock()
            .conn
            .execute(
                "INSERT INTO devices
                     (id, name, platform, scopes, token_hash, token_hint, created_at, last_seen_at,
                      model, os, app_version, cap_current, cap_min, cap_features)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    d.id,
                    d.name,
                    d.platform,
                    json(&d.scopes),
                    token_hash,
                    paired.token_hint,
                    d.created_at_ms,
                    d.last_seen_ms,
                    d.about.model,
                    d.about.os,
                    d.about.app_version,
                    cap_current,
                    cap_min,
                    cap_features,
                ],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Forgets a device, so its token stops working. Whether it was paired.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn remove_device(&self, id: &str) -> Result<bool, Error> {
        let removed = self
            .lock()
            .conn
            .execute("DELETE FROM devices WHERE id = ?1", [id])
            .map_err(err)?;
        Ok(removed > 0)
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
        {
            let inner = self.lock();
            if let Some(name) = name {
                inner
                    .conn
                    .execute(
                        "UPDATE devices SET name = ?1 WHERE id = ?2",
                        params![name, id],
                    )
                    .map_err(err)?;
            }
            if let Some(scopes) = scopes {
                inner
                    .conn
                    .execute(
                        "UPDATE devices SET scopes = ?1 WHERE id = ?2",
                        params![json(&scopes), id],
                    )
                    .map_err(err)?;
            }
        }
        self.paired_device(id)
    }

    /// Notes that a device connected at `now_ms`, unless it was noted less than a minute ago.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn touch_device(&self, id: &str, now_ms: i64) -> Result<(), Error> {
        self.lock()
            .conn
            .execute(
                "UPDATE devices SET last_seen_at = ?1
                 WHERE id = ?2 AND (last_seen_at IS NULL OR last_seen_at < ?1 - ?3)",
                params![now_ms, id, SEEN_EVERY_MS],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Keeps what device `id` says about itself, as it says it on connecting; a part it leaves
    /// out keeps what it said before.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn describe_device(&self, id: &str, about: &DeviceAbout) -> Result<(), Error> {
        self.lock()
            .conn
            .execute(
                "UPDATE devices SET model = COALESCE(?2, model), os = COALESCE(?3, os),
                     app_version = COALESCE(?4, app_version)
                 WHERE id = ?1",
                params![id, about.model, about.os, about.app_version],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Saves the capability version range and feature bitmask that device `id` advertised.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_device_capabilities(&self, id: &str, caps: Capabilities) -> Result<(), Error> {
        self.lock()
            .conn
            .execute(
                "UPDATE devices SET cap_current = ?2, cap_min = ?3, cap_features = ?4
                 WHERE id = ?1",
                params![
                    id,
                    i64::from(caps.current.number()),
                    i64::from(caps.min.number()),
                    caps.features.bits().cast_signed(),
                ],
            )
            .map_err(err)?;
        Ok(())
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
        let mut inner = self.lock();
        let tx = inner.conn.transaction().map_err(err)?;
        tx.execute("DELETE FROM pair_codes WHERE expires_at <= ?1", [now_ms])
            .map_err(err)?;
        tx.execute(
            "INSERT INTO pair_codes (code, scopes, name, expires_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (code) DO UPDATE
                 SET scopes = excluded.scopes, name = excluded.name, expires_at = excluded.expires_at",
            params![code, json(&scopes), name, expires_at_ms],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(())
    }

    /// Uses up a pairing code: the scopes and name it was made with, when it exists and has not
    /// expired by `now_ms`. A code is gone after this either way, so it works once.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read or written.
    pub fn take_pair_code(&self, code: &str, now_ms: i64) -> Result<Option<CodeGrant>, Error> {
        let mut inner = self.lock();
        let tx = inner.conn.transaction().map_err(err)?;
        let found: Option<(String, Option<String>, i64)> = tx
            .query_row(
                "SELECT scopes, name, expires_at FROM pair_codes WHERE code = ?1",
                [code],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        tx.execute("DELETE FROM pair_codes WHERE code = ?1", [code])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(found
            .filter(|(_, _, expires_at)| *expires_at > now_ms)
            .map(|(scopes, name, _)| (serde_json::from_str(&scopes).unwrap_or_default(), name)))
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
