use loom_platform::{Capabilities, Capability};

/// The first Android release that reports display cutouts, API level 28.
const CUTOUTS: u32 = 28;
/// The first Android release with multi-window, API level 24.
const MULTI_WINDOW: u32 = 24;

/// What an Android device reports about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceFeatures {
    pub sdk_int: u32,
    pub vibrator: bool,
    pub touchscreen: bool,
    pub mouse: bool,
}

/// What Loom can count on from a device with `features`.
#[must_use]
pub fn capabilities(features: DeviceFeatures) -> Capabilities {
    let mut caps = Capabilities::of(&[
        Capability::Clipboard,
        Capability::OpenUrl,
        Capability::Keyboard,
    ]);
    for (present, capability) in [
        (features.vibrator, Capability::Haptics),
        (features.touchscreen, Capability::Touch),
        (features.mouse, Capability::Hover),
        (features.sdk_int >= CUTOUTS, Capability::SafeArea),
        (features.sdk_int >= MULTI_WINDOW, Capability::MultiWindow),
    ] {
        if present {
            caps = caps.with(capability);
        }
    }
    caps
}

#[cfg(test)]
mod tests {
    use loom_platform::{Capability, Platform};

    use super::{DeviceFeatures, capabilities};

    #[test]
    fn a_modern_phone_has_what_android_promises_and_old_ones_less() {
        let phone = capabilities(DeviceFeatures {
            sdk_int: 34,
            vibrator: true,
            touchscreen: true,
            mouse: false,
        });
        for capability in Platform::Android.default_capabilities().iter() {
            assert!(phone.contains(capability), "{capability:?}");
        }
        let old = capabilities(DeviceFeatures {
            sdk_int: 23,
            vibrator: false,
            touchscreen: true,
            mouse: true,
        });
        assert!(!old.contains(Capability::SafeArea));
        assert!(!old.contains(Capability::Haptics));
        assert!(!old.contains(Capability::MultiWindow));
        assert!(old.contains(Capability::Hover));
    }
}
