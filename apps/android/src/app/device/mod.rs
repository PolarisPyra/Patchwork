//! The phone's own parts the app reaches: what the phone is, its back camera and its microphone.

// Rust guideline compliant 2026-10-09

#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "only the Android app and the tests ask what the phone is"
    )
)]
pub(crate) mod about;
#[cfg(target_os = "android")]
pub(crate) mod camera;
#[cfg(target_os = "android")]
pub(crate) mod voice;
