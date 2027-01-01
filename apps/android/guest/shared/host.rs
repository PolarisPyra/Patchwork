//! What the host said it implements, read from the capability declaration it sends at startup.
//!
//! The declaration follows Phoenix's `.note.libdiscord` contract: a contract version, the host
//! build, the modules the host requires and the optional capabilities it implements. A feature
//! the host lacks is left out rather than failing.

use gpui::{App, BorrowAppContext as _, Global};
use loom_core::Capabilities;

/// The modules this guest needs from its host.
const REQUIRED: [&str; 4] = ["UIManager", "Keyboard", "Timing", "Storage"];

/// The optional capabilities the guest turns features on for.
pub(crate) mod feature {
    /// The host runs scheduled keyframe animations from a `keyframes` property.
    pub(crate) const SCHEDULED_KEYFRAMES: &str = "ScheduledKeyframes";
    /// The host draws portal elements in its portal layer.
    pub(crate) const PORTAL_SLOTS: &str = "PortalSlots";
    /// The host reports pan and pinch gesture samples.
    pub(crate) const PAN_PINCH: &str = "PanPinch";
    /// The host reports the layout and size of views declared for motion.
    pub(crate) const MOTION_DECLARE: &str = "MotionDeclare";
}

#[derive(Debug, Default)]
struct HostContract {
    capabilities: Capabilities,
}

impl Global for HostContract {}

/// Reads the host's declaration `text` and keeps it. A missing required module is logged; the
/// optional ones simply switch their features off.
pub(crate) fn set(text: &str, cx: &mut App) {
    let Some(capabilities) = Capabilities::parse(text) else {
        log::warn!("the host sent a capability declaration that does not read: {text}");
        return;
    };
    let missing = capabilities.missing(&REQUIRED);
    if !missing.is_empty() {
        log::warn!("the host lacks required modules: {}", missing.join(", "));
    }
    cx.default_global::<HostContract>();
    cx.update_global::<HostContract, _>(|host, _| host.capabilities = capabilities);
}

/// Whether the host implements the optional capability `name`.
#[must_use]
pub(crate) fn supports(name: &str, cx: &App) -> bool {
    cx.try_global::<HostContract>()
        .is_some_and(|host| host.capabilities.supports(name))
}
