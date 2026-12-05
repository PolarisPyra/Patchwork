//! Shared compatibility and feature-bitmask gating for mobile actions and connection banners.
//!
//! Every interactive button that mutates state on the paired Patchwork checks both the peer's
//! [`Capabilities`] range and the specific [`Features`] bitmask required for that action. When
//! incompatible, it opens a centered dialog explaining why and offering an in-app update whenever
//! the desktop is on a newer release.

// Rust guideline compliant 2026-10-09

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::progress::ProgressCircle;
use gpui::component::{h_flex, v_flex};
use gpui::{
    AnyElement, App, Div, FontWeight, IntoElement, ParentElement as _, Styled as _, Window, div, px,
};
use patchwork_client::{AppRelease, Capabilities, Compatibility, Features, Session, is_newer};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm};
use patchwork_protocol::app::ServerInfo;

use crate::shared::install::{self, Progress};
use crate::shared::overlay::{self, Item, Menu};
use crate::shared::TOUCH;

/// This app's release version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Why this app cannot perform an action against the paired Patchwork: a dialog title, an
/// explanation naming what to do, and the release to install when the computer is newer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub(crate) title: String,
    pub(crate) note: String,
    pub(crate) update: Option<AppRelease>,
}

/// Checks whether `action` (requiring `feature`) can run against the session's Patchwork; returns
/// the reason to show in a dialog when blocked.
#[must_use]
pub fn check(action: &str, feature: Features, cx: &App) -> Option<Gap> {
    compat_gap(
        VERSION,
        Session::get(cx).server.as_ref(),
        Capabilities::current(),
        crate::shared::DEV_BUILD,
        action,
        feature,
    )
}

/// Checks compatibility for `action` (requiring `feature`). Returns `true` when the action may
/// proceed, or opens the compatibility dialog and returns `false` when blocked.
pub fn gate(action: &str, feature: Features, window: &mut Window, cx: &mut App) -> bool {
    if let Some(gap) = check(action, feature, cx) {
        warn(gap, window, cx);
        false
    } else {
        true
    }
}

/// Pure compatibility check for `action` requiring `feature`.
///
/// Actions proceed whenever the app's and computer's capability ranges overlap AND the computer
/// advertises `feature` (or `feature` is empty). Dev builds bypass the client UI gate.
#[must_use]
pub(crate) fn compat_gap(
    app: &str,
    server: Option<&ServerInfo>,
    local: Capabilities,
    dev: bool,
    action: &str,
    feature: Features,
) -> Option<Gap> {
    if dev {
        return None;
    }
    let Some(server) = server else {
        return Some(Gap {
            title: "Couldn't check Patchwork on your computer".into(),
            note: format!(
                "This app ({app}) couldn't check compatibility with Patchwork on your computer \
                 yet. Check the computer is on and reachable, then try again."
            ),
            update: None,
        });
    };
    let desktop = server.version.as_str();
    match local.check(server.capabilities) {
        Compatibility::LocalTooOld { .. } => {
            let can_install = is_newer(desktop, app);
            Some(Gap {
                title: "Update this app".into(),
                note: format!(
                    "Patchwork on your computer ({desktop}) requires a newer Patchwork for \
                     Android. This app is {app}. Update Patchwork for Android to {desktop} to \
                     {action}."
                ),
                update: can_install.then(|| AppRelease::of(desktop)),
            })
        }
        Compatibility::PeerTooOld { .. } => Some(Gap {
            title: "Update Patchwork on your computer".into(),
            note: format!(
                "Patchwork for Android {app} requires a newer Patchwork on your computer. Your \
                 computer has {desktop}. Update Patchwork on your computer to {action}."
            ),
            update: None,
        }),
        Compatibility::Compatible => {
            (!feature.is_empty() && !server.has_feature(feature)).then(|| {
                let missing = missing_feature_label(server.capabilities, feature);
                Gap {
                    title: "Feature not supported on computer".into(),
                    note: format!(
                        "Patchwork on your computer ({desktop}) doesn't support {missing} yet. \
                         Update Patchwork on your computer to {action}."
                    ),
                    update: None,
                }
            })
        }
    }
}

fn missing_feature_label(server: Capabilities, required: Features) -> String {
    let missing = Features::from_bits(required.bits() & !server.effective_features().bits());
    let names = missing.names();
    if names.is_empty() {
        "this feature".to_string()
    } else {
        names.join(", ").to_ascii_lowercase()
    }
}

/// Opens the compatibility dialog for `gap`. When `server.info` hasn't loaded yet, it requests it
/// again; when the computer is on a newer release, the dialog offers to install it directly.
pub fn warn(gap: Gap, window: &mut Window, cx: &mut App) {
    if Session::get(cx).server.is_none() {
        Session::load_server_info(cx);
    }
    let menu = match gap.update {
        Some(release) => {
            let label = format!("Update to {}", release.version);
            let update = Item::new(label, IconName::ArrowDown, move |_, cx| {
                install::start(&release.download_url, cx);
                overlay::toast(
                    format!(
                        "Downloading {}. Android asks to install it once it's here",
                        release.version
                    ),
                    None,
                    cx,
                );
            });
            Menu::confirm(gap.title, gap.note, update)
        }
        None => Menu::warning(gap.title, gap.note),
    };
    overlay::menu(menu, window, cx);
}

/// An incompatibility banner card for top-level screens (Projects, Settings) whenever the paired
/// computer and this phone cannot talk. None when compatible, unloaded, or in a dev build.
#[must_use]
pub fn banner(t: &Theme, cx: &App) -> Option<Div> {
    if crate::shared::DEV_BUILD {
        return None;
    }
    let server = Session::get(cx).server.as_ref()?;
    let gap = compat_gap(
        VERSION,
        Some(server),
        Capabilities::current(),
        false,
        "keep using Patchwork",
        Features::EMPTY,
    )?;
    let progress = install::state(cx);
    let action: Option<AnyElement> = gap.update.map(|release| {
        if install::busy(progress.as_ref()) {
            let done = match progress {
                Some(Progress::Downloading(done)) if done >= 0. => Some(done),
                _ => None,
            };
            ProgressCircle::new("compat.banner.progress")
                .size(px(28.))
                .color(t.accent)
                .value(done.unwrap_or(0.) * 100.)
                .loading(done.is_none())
                .accessibility_label("Updating")
                .into_any_element()
        } else {
            let url = release.download_url.clone();
            let ver = release.version.clone();
            let failed = matches!(progress, Some(Progress::Failed(_)));
            Button::new("compat.banner.update")
                .primary()
                .h(px(TOUCH))
                .px_4()
                .rounded_full()
                .label(if failed {
                    "Try again".to_string()
                } else {
                    format!("Update to {ver}")
                })
                .on_click(move |_, _, cx| install::start(&url, cx))
                .into_any_element()
        }
    });
    Some(
        v_flex()
            .w_full()
            .gap_3()
            .p_4()
            .rounded(px(16.))
            .border_1()
            .border_color(t.warning)
            .bg(t.warning_soft)
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(icon(IconName::ShieldWarning, 22.).text_color(t.warning))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(fs_md()))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(gap.title),
                            )
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_muted)
                                    .child(gap.note),
                            ),
                    ),
            )
            .children(action),
    )
}

#[cfg(test)]
mod tests {
    use patchwork_client::{AppRelease, Capabilities, CapabilityVersion, Features};
    use patchwork_protocol::app::ServerInfo;

    use super::compat_gap;

    fn caps(current: u32, min: u32, features: Features) -> Capabilities {
        Capabilities {
            current: CapabilityVersion(current),
            min: CapabilityVersion(min),
            features,
        }
    }

    fn server(version: &str, capabilities: Capabilities) -> ServerInfo {
        ServerInfo {
            version: version.into(),
            platform: "linux".into(),
            home_dir: None,
            data_dir: std::path::PathBuf::new(),
            capabilities,
        }
    }

    #[test]
    fn actions_depend_on_capability_compatibility_and_required_feature_bits() {
        let local = caps(2, 2, Features::ALL_CURRENT);
        assert_eq!(
            compat_gap(
                "26.12.7",
                Some(&server("26.12.9", caps(3, 1, Features::ALL_CURRENT))),
                local,
                false,
                "send messages",
                Features::CHATS | Features::STREAMING,
            ),
            None
        );

        let unknown = compat_gap(
            "26.12.7",
            None,
            local,
            false,
            "send messages",
            Features::CHATS,
        )
        .expect("blocked");
        assert_eq!(unknown.title, "Couldn't check Patchwork on your computer");
        assert_eq!(unknown.update, None);

        let behind = compat_gap(
            "26.12.7",
            Some(&server("26.13.0", caps(4, 3, Features::ALL_CURRENT))),
            local,
            false,
            "send messages",
            Features::CHATS,
        )
        .expect("blocked");
        assert_eq!(behind.title, "Update this app");
        assert_eq!(behind.update, Some(AppRelease::of("26.13.0")));
        assert!(
            behind
                .note
                .ends_with("Update Patchwork for Android to 26.13.0 to send messages."),
            "{}",
            behind.note
        );

        let ahead = compat_gap(
            "26.12.7",
            Some(&server("26.12.6", Capabilities::LEGACY)),
            local,
            false,
            "answer approvals",
            Features::APPROVALS,
        )
        .expect("blocked");
        assert_eq!(ahead.title, "Update Patchwork on your computer");
        assert!(ahead.note.contains("answer approvals"), "{}", ahead.note);

        // Compatible version range, but computer lacks the specific feature bit.
        let missing_feature = compat_gap(
            "26.12.7",
            Some(&server("26.12.7", caps(2, 1, Features::CHATS))),
            local,
            false,
            "steer queued messages",
            Features::TURN_QUEUE,
        )
        .expect("blocked by missing feature");
        assert_eq!(missing_feature.title, "Feature not supported on computer");
        assert!(
            missing_feature.note.contains("queued turns & steering"),
            "{}",
            missing_feature.note
        );
        assert!(
            missing_feature.note.contains("steer queued messages"),
            "{}",
            missing_feature.note
        );
    }

    #[test]
    fn a_dev_build_bypasses_client_compat_gating() {
        let local = caps(2, 2, Features::ALL_CURRENT);
        assert_eq!(
            compat_gap(
                "26.12.7",
                Some(&server("26.11.1", Capabilities::LEGACY)),
                local,
                true,
                "send messages",
                Features::TURN_QUEUE,
            ),
            None
        );
        assert_eq!(
            compat_gap(
                "26.12.7",
                None,
                local,
                true,
                "send messages",
                Features::CHATS
            ),
            None
        );
    }
}
