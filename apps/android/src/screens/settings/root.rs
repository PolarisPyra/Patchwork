//! Settings' list: the computer, the connection, the look, and the versions.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::Element;
use patchwork_client::{Capabilities, Pairing, Session};
use patchwork_design_theme::{Theme, fs_md, fs_sm, radius_lg, theme};
use patchwork_mobile::shared::compat::VERSION;
use patchwork_mobile::shared::prefs::{ColorMode, MobilePrefs};
use patchwork_mobile::shared::{DEV_BUILD, Haptic, haptic, install};
use patchwork_model::themes::TextSize;

use super::kit::{Segment, chevron, group, ink, item, segmented, small_button, switch};
use super::status::{
    Tone, Update, about_detail, about_tone, desktop_action, desktop_detail, explain,
    version_copy_text,
};
use super::{Page, open};
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, icon, row, text};

/// The list's sections, top to bottom.
pub(super) fn view(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    vec![
        computer(cx, t),
        group(
            "Connection",
            vec![devices_row(cx, t), protocol_row(cx, t), refresh_row(t)],
            t,
        ),
        group("Appearance", appearance(cx, t), t),
        group("App", vec![haptics_row(cx, t)], t),
        group(
            "About",
            vec![desktop_row(cx, t), version_row(cx, t), diagnostics_row(t)],
            t,
        ),
    ]
}

/// The paired computer: its Patchwork, its address, and how the connection stands.
fn computer(cx: &App, t: &Theme) -> Element {
    let session = Session::get(cx);
    let server = session.server.as_ref();
    let title = server.map_or_else(
        || "Patchwork".to_string(),
        |server| format!("Patchwork {}", server.version),
    );
    let address = match &session.connection.pairing {
        Pairing::Connected(address) => Some(address.as_str()),
        Pairing::Unpaired | Pairing::Connecting | Pairing::Failed(_) => None,
    };
    let place: Vec<&str> = address
        .into_iter()
        .chain(server.map(|server| server.platform.as_str()))
        .collect();
    let update = Update::now(cx);
    let (status, tone) = if session.connection.error.is_some() || server.is_none() {
        ("Reconnecting", Tone::Muted)
    } else if DEV_BUILD {
        ("Connected", Tone::Success)
    } else if update.is_required() {
        ("Update required", Tone::Warning)
    } else if matches!(update, Update::DesktopTooOld(_)) {
        ("Computer too old", Tone::Warning)
    } else {
        ("Connected", Tone::Success)
    };
    row()
        .pad(14.0)
        .gap(12.0)
        .align("center")
        .bg(t.bg_panel)
        .radius(radius_lg())
        .with_child(
            row()
                .w(40.0)
                .h(40.0)
                .radius(20.0)
                .bg(t.bg_hover)
                .justify("center")
                .align("center")
                .with_child(icon("desktop", 20.0, t.text)),
        )
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .with_child(text(title).size(fs_md()).bold().fg(t.text).lines(1))
                .with_children((!place.is_empty()).then(|| {
                    text(place.join(" \u{b7} "))
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                }))
                .with_child(text(status).size(fs_sm()).fg(ink(tone, t))),
        )
}

/// Opens the paired devices.
fn devices_row(cx: &App, t: &Theme) -> Element {
    let devices = &Session::get(cx).devices;
    let detail = match &devices.error {
        Some(error) => (explain(error), t.danger),
        None => (
            "Manage phones, browsers, and computers".to_string(),
            t.text_muted,
        ),
    };
    let count = devices.loaded.then(|| {
        text(devices.list.len().to_string())
            .size(fs_sm())
            .fg(t.text_muted)
    });
    let mut trailing: Vec<Element> = count.into_iter().collect();
    trailing.push(chevron(t));
    item("devices", "Paired devices", vec![detail], trailing, t)
        .press(t.bg_hover)
        .tap(|shell, cx| open(shell, Page::Devices, cx))
}

/// Opens the protocol and feature flags.
fn protocol_row(cx: &App, t: &Theme) -> Element {
    let local = Capabilities::current();
    let detail = match Session::get(cx).server.as_ref() {
        None => (
            "Checking protocol and feature flags".to_string(),
            t.text_muted,
        ),
        Some(server) => match local.check(server.capabilities) {
            patchwork_client::Compatibility::Compatible => (
                format!(
                    "Protocol v{} \u{b7} {} of {} features active",
                    local.current.0,
                    local.negotiated_features(server.capabilities).count(),
                    patchwork_client::Features::ALL_NAMED.len(),
                ),
                t.text_muted,
            ),
            patchwork_client::Compatibility::LocalTooOld { .. } => (
                "App update required for this computer".to_string(),
                t.warning,
            ),
            patchwork_client::Compatibility::PeerTooOld { .. } => {
                ("Computer needs a newer Patchwork".to_string(), t.warning)
            }
        },
    };
    item(
        "shield-check",
        "Capabilities & protocol",
        vec![detail],
        vec![chevron(t)],
        t,
    )
    .press(t.bg_hover)
    .tap(|shell, cx| open(shell, Page::Capabilities, cx))
}

/// Connects to the Patchwork again.
fn refresh_row(t: &Theme) -> Element {
    item(
        "arrows-clockwise",
        "Refresh connection",
        Vec::new(),
        Vec::new(),
        t,
    )
    .press(t.bg_hover)
    .tap(|shell, cx| {
        haptic(Haptic::VirtualKey, cx);
        Session::reload(cx);
        Session::load_devices(cx);
        shell.toast("Refreshing connection", None, cx);
    })
}

/// The color mode, true black, and text size.
fn appearance(cx: &App, t: &Theme) -> Vec<Element> {
    let prefs = MobilePrefs::get(cx);
    let modes: Vec<Segment> = [ColorMode::System, ColorMode::Light, ColorMode::Dark]
        .into_iter()
        .map(|mode| -> Segment {
            (
                mode.label().to_string(),
                prefs.color_mode == mode,
                Box::new(move |_: &mut Shell, cx: &mut Cx<'_>| {
                    set(cx, |prefs| prefs.color_mode = mode);
                }),
            )
        })
        .collect();
    let sizes: Vec<Segment> = [
        ("Small", TextSize::Small),
        ("Medium", TextSize::Medium),
        ("Large", TextSize::Large),
    ]
    .into_iter()
    .map(|(words, size)| -> Segment {
        (
            words.to_string(),
            prefs.text_size == size,
            Box::new(move |_: &mut Shell, cx: &mut Cx<'_>| {
                set(cx, |prefs| prefs.text_size = size);
            }),
        )
    })
    .collect();
    let oled = prefs.oled;
    vec![
        choice("Color mode", segmented(modes, t), t),
        item(
            "moon",
            "True black (OLED)",
            vec![("Pure black surfaces in dark mode".to_string(), t.text_muted)],
            vec![switch(oled, t)],
            t,
        )
        .press(t.bg_hover)
        .tap(move |_, cx| {
            haptic(
                if oled {
                    Haptic::ToggleOff
                } else {
                    Haptic::ToggleOn
                },
                cx,
            );
            set(cx, |prefs| prefs.oled = !oled);
        }),
        choice("Text size", segmented(sizes, t), t),
    ]
}

/// A row titled `title` over its `control`.
fn choice(title: &str, control: Element, t: &Theme) -> Element {
    col()
        .pad_h(14.0)
        .pad_v(12.0)
        .gap(10.0)
        .with_child(text(title).size(fs_md()).fg(t.text))
        .with_child(control)
}

/// Changes the preferences with `change`; the shell applies and keeps them.
fn set(cx: &mut Cx<'_>, change: impl FnOnce(&mut MobilePrefs)) {
    let mut prefs = MobilePrefs::get(cx);
    let before = prefs;
    change(&mut prefs);
    if prefs != before {
        haptic(Haptic::SegmentTick, cx);
        MobilePrefs::set(prefs, cx);
    }
}

/// Whether controls vibrate.
fn haptics_row(cx: &App, t: &Theme) -> Element {
    let on = MobilePrefs::get(cx).haptics;
    item(
        "sparkle",
        "Haptic feedback",
        vec![("Vibrate on send and controls".to_string(), t.text_muted)],
        vec![switch(on, t)],
        t,
    )
    .press(t.bg_hover)
    .tap(move |_, cx| {
        set(cx, |prefs| prefs.haptics = !on);
        haptic(Haptic::ToggleOn, cx);
    })
}

/// Patchwork on the computer, and updating it from here.
fn desktop_row(cx: &App, t: &Theme) -> Element {
    let session = Session::get(cx);
    let title = session.server.as_ref().map_or_else(
        || "Patchwork for PC".to_string(),
        |server| format!("Patchwork for PC {}", server.version),
    );
    let error = session.desktop_update_error.as_deref();
    let (detail, tone, action) = match &session.desktop_update {
        Some(update) => {
            let (detail, tone) = desktop_detail(&update.state, update.can_install, error);
            (
                detail,
                tone,
                desktop_action(&update.state, update.can_install),
            )
        }
        None => match error {
            Some(error) => (error.to_string(), Tone::Danger, None),
            None => ("Checking for updates".to_string(), Tone::Muted, None),
        },
    };
    let button = action.map(|words| {
        small_button(words, true, t).tap(|_, cx| {
            haptic(Haptic::Confirm, cx);
            Session::install_desktop_update(cx);
        })
    });
    item(
        "desktop",
        &title,
        vec![(detail, ink(tone, t))],
        button.into_iter().collect(),
        t,
    )
}

/// A tap that copies what helps find a problem: versions, the session, the connection log and
/// frame times.
fn diagnostics_row(t: &Theme) -> Element {
    item(
        "stethoscope",
        "Copy diagnostics",
        Vec::new(),
        vec![icon("copy", 18.0, t.text_subtle)],
        t,
    )
    .press(t.bg_hover)
    .tap(|shell, cx| {
        let crashes = crate::device::crashes::read(cx)
            .map(|log| format!("\nCrashes\n{log}"))
            .unwrap_or_default();
        let text = format!(
            "{}\n{}{}{crashes}",
            version_copy_text(cx),
            Session::get(cx).diagnostics(now_ms()),
            shell.frames.summary(),
        );
        loom_android::call("copy", &text);
        haptic(Haptic::Confirm, cx);
        shell.toast("Diagnostics copied", None, cx);
    })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// This app's version, its update, and a tap that copies both sides' versions.
fn version_row(cx: &App, t: &Theme) -> Element {
    let update = Update::now(cx);
    let progress = install::state(cx);
    let detail = about_detail(&update, progress.as_ref());
    let tone = about_tone(&update, progress.as_ref());
    let busy = install::busy(progress.as_ref());
    let release = update.release().filter(|_| !busy).map(|release| {
        let words = if matches!(progress, Some(install::Progress::Failed(_))) {
            "Try again"
        } else {
            "Update"
        };
        let url = release.download_url.clone();
        small_button(words, update.is_required(), t).tap(move |_, cx| {
            haptic(Haptic::Confirm, cx);
            install::start(&url, cx);
        })
    });
    let mut lines = vec![(detail, ink(tone, t))];
    if DEV_BUILD {
        lines.push(("Dev build".to_string(), t.text_subtle));
    }
    let mut trailing: Vec<Element> = release.into_iter().collect();
    trailing.push(icon("copy", 18.0, t.text_subtle));
    item(
        "device-mobile",
        &format!("Patchwork for Android {VERSION}"),
        lines,
        trailing,
        t,
    )
    .press(t.bg_hover)
    .tap(|shell, cx| {
        loom_android::call("copy", &version_copy_text(cx));
        haptic(Haptic::Confirm, cx);
        shell.toast("Version info copied", None, cx);
    })
}
