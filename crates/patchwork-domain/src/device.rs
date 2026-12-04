//! What a paired device says about itself: its model, its system, and its Patchwork's version,
//! which the lists of paired devices show under its name.

// Rust guideline compliant 2026-10-09

use serde::{Deserialize, Serialize};

use crate::capability::Capabilities;

/// What a paired device reports about itself. Each part is None when the device did not say,
/// as an older app or a browser does not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceAbout {
    /// The device's maker and model, such as `Samsung SM-S926U`.
    pub model: Option<String>,
    /// Its operating system and version, such as `Android 16`.
    pub os: Option<String>,
    /// The version of Patchwork it runs, such as `26.12.0`.
    pub app_version: Option<String>,
}

impl DeviceAbout {
    /// Whether the device said nothing about itself.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.model.is_none() && self.os.is_none() && self.app_version.is_none()
    }

    /// One line for a list of devices, such as `Samsung SM-S926U · Android 16 · Patchwork
    /// 26.12.0`; None when the device said nothing.
    #[must_use]
    pub fn summary(&self) -> Option<String> {
        let version = self.app_version.as_ref().map(|v| format!("Patchwork {v}"));
        let parts: Vec<&str> = [
            self.model.as_deref(),
            self.os.as_deref(),
            version.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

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

#[cfg(test)]
mod tests {
    use super::DeviceAbout;

    #[test]
    fn a_device_that_said_nothing_has_no_summary() {
        assert_eq!(DeviceAbout::default().summary(), None);
        assert!(DeviceAbout::default().is_empty());
    }

    #[test]
    fn the_summary_joins_what_the_device_said() {
        let about = DeviceAbout {
            model: Some("Samsung SM-S926U".into()),
            os: Some("Android 16".into()),
            app_version: Some("26.12.0".into()),
        };
        assert_eq!(
            about.summary().as_deref(),
            Some("Samsung SM-S926U · Android 16 · Patchwork 26.12.0")
        );
    }

    #[test]
    fn the_summary_skips_what_the_device_left_out() {
        let about = DeviceAbout {
            os: Some("Android 16".into()),
            app_version: Some("26.12.0".into()),
            ..DeviceAbout::default()
        };
        assert_eq!(
            about.summary().as_deref(),
            Some("Android 16 · Patchwork 26.12.0")
        );
    }

    #[test]
    fn it_reads_from_camel_case_and_missing_fields() {
        let about: DeviceAbout = serde_json::from_str(r#"{"appVersion":"26.12.0"}"#).unwrap();
        assert_eq!(about.app_version.as_deref(), Some("26.12.0"));
        assert_eq!(about.model, None);
    }
}
