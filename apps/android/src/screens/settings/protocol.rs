//! Settings' capabilities: the protocol both sides speak and the features they share.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::Element;
use patchwork_client::{Capabilities, Compatibility, Features, Session};
use patchwork_design_theme::{fs_sm, theme};
use patchwork_mobile::shared::compat::VERSION;

use super::kit::{group, ink, item};
use super::status::Tone;
use crate::ui::{Ui as _, text};

/// The page's sections, top to bottom.
pub(super) fn view(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let local = Capabilities::current();
    let server = Session::get(cx).server.as_ref();
    let peer = server.map(|server| server.capabilities);
    let computer = server.map_or_else(
        || ("Not loaded".to_string(), t.text_muted),
        |server| (describe(&server.version, server.capabilities), t.text_muted),
    );
    let (verdict, tone) = match peer.map(|peer| local.check(peer)) {
        None => ("Checking", Tone::Muted),
        Some(Compatibility::Compatible) => ("Compatible", Tone::Success),
        Some(Compatibility::LocalTooOld { .. }) => ("App update required", Tone::Warning),
        Some(Compatibility::PeerTooOld { .. }) => ("Computer too old", Tone::Warning),
    };
    let negotiated = peer.map_or_else(
        || "Not loaded".to_string(),
        |peer| format!("Active mask {}", local.negotiated_features(peer)),
    );
    let protocol = vec![
        item(
            "device-mobile",
            "This phone",
            vec![(describe(VERSION, local), t.text_muted)],
            Vec::new(),
            t,
        ),
        item("desktop", "Computer", vec![computer], Vec::new(), t),
        item(
            "shield-check",
            "Negotiated",
            vec![(negotiated, t.text_muted)],
            vec![text(verdict).size(fs_sm()).fg(ink(tone, t))],
            t,
        ),
    ];
    let features = Features::ALL_NAMED
        .iter()
        .map(|&(flag, name)| {
            let (status, tone) = feature_status(
                local.effective_features(),
                peer.map(Capabilities::effective_features),
                flag,
            );
            item(
                "check",
                name,
                vec![(
                    format!("Bit {} ({flag})", flag.bits().trailing_zeros()),
                    t.text_muted,
                )],
                vec![text(status).size(fs_sm()).fg(ink(tone, t))],
                t,
            )
        })
        .collect();
    vec![
        group("Protocol", protocol, t),
        group("Features", features, t),
    ]
}

/// A build's version, protocol range and feature mask in one line.
fn describe(version: &str, caps: Capabilities) -> String {
    format!(
        "{version} \u{b7} v{} (min v{}) \u{b7} {}",
        caps.current.0,
        caps.min.0,
        caps.effective_features()
    )
}

/// Whether `flag` works, given the `phone`'s features and the `computer`'s once known.
fn feature_status(
    phone: Features,
    computer: Option<Features>,
    flag: Features,
) -> (&'static str, Tone) {
    let Some(computer) = computer else {
        return ("Unknown", Tone::Muted);
    };
    match (phone.contains(flag), computer.contains(flag)) {
        (true, true) => ("Active", Tone::Success),
        (true, false) => ("Phone only", Tone::Warning),
        (false, true) => ("Computer only", Tone::Warning),
        (false, false) => ("Unavailable", Tone::Muted),
    }
}

#[cfg(test)]
mod tests {
    use patchwork_client::Features;

    use super::{Tone, feature_status};

    #[test]
    fn a_feature_is_active_only_when_both_sides_have_it() {
        let both = Features::CHATS | Features::VOICE;
        assert_eq!(
            feature_status(both, Some(Features::CHATS), Features::CHATS),
            ("Active", Tone::Success)
        );
        assert_eq!(
            feature_status(both, Some(Features::CHATS), Features::VOICE).0,
            "Phone only"
        );
        assert_eq!(
            feature_status(Features::EMPTY, Some(Features::CHATS), Features::CHATS).0,
            "Computer only"
        );
        assert_eq!(feature_status(both, None, Features::CHATS).0, "Unknown");
    }
}
