//! Settings' list: the computer, the look, the app, and the versions.

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_client::{Capabilities, Compatibility, Features, Pairing, Session};
use patchwork_ui::{Theme, fs_lg, fs_md, fs_sm, radius_lg, radius_sm, radius_xl, theme};
use crate::shared::compat::VERSION;
use crate::shared::prefs::{ColorMode, MobilePrefs};
use crate::shared::{DEV_BUILD, Haptic, channel, haptic, install};
use patchwork_domain::update_channel::UpdateChannel;
use patchwork_domain::themes::TextSize;
use patchwork_protocol::app::DesktopUpdateState;

use super::kit::{group, ink, link, plain, switch, version_item};
use super::status::{
    Tone, Update, about_detail, about_tone, desktop_action, desktop_detail, explain,
    version_copy_text,
};
use super::{Page, open};
use crate::shell::{Menu, MenuItem, Shell};
use crate::ui::{Cx, Ui as _, col, compat_banner, icon, icon_button, row, text};

/// The list's sections, top to bottom.
pub(super) fn view(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let mut rows = Vec::with_capacity(5);
    rows.push(
        row()
            .fill_w()
            .pad(18.0)
            .gap(14.0)
            .align("center")
            .bg(t.bg_panel)
            .radius(radius_xl())
            .with_child(
                row()
                    .w(48.0)
                    .h(48.0)
                    .justify("center")
                    .align("center")
                    .radius(radius_lg())
                    .bg(t.bg_accent_soft)
                    .with_child(icon("sliders-horizontal", 24.0, t.accent_text)),
            )
            .with_child(
                col()
                    .grow(1.0)
                    .gap(4.0)
                    .with_child(text("Make Patchwork yours").size(fs_lg()).bold().fg(t.text))
                    .with_child(
                        text("Your connection, appearance, and app updates")
                            .size(fs_sm())
                            .fg(t.text_muted)
                            .lines(2),
                    ),
            ),
    );
    if let Some(banner) = compat_banner(cx) {
        rows.push(banner);
    }
    rows.extend([
        group("Connection", computer(cx, t), t),
        group("Appearance and interaction", phone(cx, t), t),
        group(
            "Versions and updates",
            vec![
                version_row(cx, t),
                channel_row(cx, t),
                desktop_row(cx, t),
                diagnostics_row(t),
            ],
            t,
        ),
    ]);
    rows
}

/// The paired computer: how the connection stands, where it is, and the pages about it.
fn computer(cx: &App, t: &Theme) -> Vec<Element> {
    let session = Session::get(cx);
    let server = session.server.as_ref();
    let address = match &session.connection.pairing {
        Pairing::Connected(address) => Some(
            address
                .split_once("://")
                .map_or(address.as_str(), |(_, rest)| rest)
                .trim_end_matches('/'),
        ),
        Pairing::Unpaired | Pairing::Connecting | Pairing::Failed(_) => None,
    };
    let place: Vec<&str> = server
        .map(|server| platform(&server.platform))
        .into_iter()
        .chain(address)
        .collect();
    let paired_network = session
        .devices
        .list
        .iter()
        .find(|device| session.connection.is_this_device(device))
        .and_then(|device| device.network.as_deref())
        .map(str::trim)
        .filter(|network| !network.is_empty());
    let network_line = paired_network.map(|network| format!("Paired over {network}"));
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
    let devices = &session.devices;
    let refresh = icon_button(
        "arrows-clockwise",
        "Refresh connection",
        t.text_muted,
        cx,
        |shell, cx| {
            haptic(Haptic::VirtualKey, cx);
            Session::reload(cx);
            Session::load_devices(cx);
            shell.toast("Refreshing connection", None, cx);
        },
    );
    let summary_label = {
        let mut parts: Vec<String> = vec![status.to_string()];
        parts.extend(place.iter().map(|p| (*p).to_string()));
        if let Some(line) = &network_line {
            parts.push(line.clone());
        }
        parts.join(", ")
    };
    let state = row()
        .min_h(56.0)
        .pad_left(14.0)
        .pad_right(4.0)
        .pad_v(10.0)
        .gap(12.0)
        .align("center")
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .label(&summary_label)
                .with_child(
                    row()
                        .gap(8.0)
                        .align("center")
                        .with_child(row().w(8.0).h(8.0).radius(4.0).bg(ink(tone, t)))
                        .with_child(text(status).size(fs_md()).fg(t.text).lines(1)),
                )
                .with_children((!place.is_empty()).then(|| {
                    text(place.join(" \u{b7} "))
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                }))
                .with_children(
                    network_line.map(|line| text(line).size(fs_sm()).fg(t.text_muted).lines(1)),
                )
                .with_children(
                    devices
                        .error
                        .as_ref()
                        .map(|error| text(explain(error)).size(fs_sm()).fg(t.danger).lines(3)),
                ),
        )
        .with_child(refresh);
    let local = Capabilities::current();
    let shared = server.map(|server| (local.check(server.capabilities), server.capabilities));
    let (capabilities, capabilities_ink) = match shared {
        Some((Compatibility::Compatible, peer)) => (
            format!(
                "v{} \u{b7} {} of {}",
                local.current.0,
                local.negotiated_features(peer).count(),
                Features::ALL_NAMED.len()
            ),
            t.text_muted,
        ),
        Some(_) => ("Mismatch".to_string(), t.warning),
        None => ("\u{2026}".to_string(), t.text_muted),
    };
    let device_count = if devices.loaded {
        devices.list.len().to_string()
    } else {
        "\u{2026}".to_string()
    };
    vec![
        state.with_key("computer-state"),
        link("Paired devices", &device_count, t.text_muted, t)
            .with_key("computer-devices")
            .tap(|shell, cx| open(shell, Page::Devices, cx)),
        link("Capabilities", &capabilities, capabilities_ink, t)
            .with_key("computer-capabilities")
            .tap(|shell, cx| open(shell, Page::Capabilities, cx)),
    ]
}

/// `platform` as people name it.
fn platform(platform: &str) -> &str {
    match platform {
        "linux" => "Linux",
        "darwin" | "macos" => "macOS",
        "win32" | "windows" => "Windows",
        other => other,
    }
}

/// The color mode, true black, text size, and haptics.
fn phone(cx: &App, t: &Theme) -> Vec<Element> {
    let prefs = MobilePrefs::get(cx);
    let light = Theme::light();
    let dark = if prefs.oled {
        Theme::oled()
    } else {
        Theme::dark()
    };
    let modes = row().gap(10.0).with_children(
        [ColorMode::System, ColorMode::Light, ColorMode::Dark]
            .into_iter()
            .map(|mode| {
                let look = match mode {
                    ColorMode::System => row()
                        .with_child(preview(&light, t.accent).grow(1.0))
                        .with_child(preview(&dark, t.accent).grow(1.0)),
                    ColorMode::Light => row().with_child(preview(&light, t.accent).grow(1.0)),
                    ColorMode::Dark => row().with_child(preview(&dark, t.accent).grow(1.0)),
                };
                mode_choice(mode, look, prefs.color_mode == mode, t)
            }),
    );
    let sizes = row()
        .h(56.0)
        .pad(4.0)
        .gap(4.0)
        .radius(radius_lg())
        .bg(t.bg_hover)
        .with_children(
            [
                ("Small", TextSize::Small, fs_sm()),
                ("Medium", TextSize::Medium, fs_md()),
                ("Large", TextSize::Large, fs_lg()),
            ]
            .into_iter()
            .map(|(words, size, scale)| {
                let chosen = prefs.text_size == size;
                let (fill, letters) = if chosen {
                    (t.accent, t.text_on_accent)
                } else {
                    (t.bg_hover, t.text)
                };
                row()
                    .grow(1.0)
                    .fill_h()
                    .justify("center")
                    .align("center")
                    .radius(radius_lg() - 2.0)
                    .bg(fill)
                    .press(t.bg_selected)
                    .label(&if chosen {
                        format!("{words}, selected")
                    } else {
                        words.to_string()
                    })
                    .with_child(text(words).size(scale).fg(letters).lines(1))
                    .tap(move |_, cx| set(cx, |prefs| prefs.text_size = size))
            }),
        );
    let oled = prefs.oled;
    let mut rows = vec![choice("Theme", modes, t).with_key("appearance-theme")];
    if prefs.color_mode != ColorMode::Light {
        rows.push(
            plain("True black", Vec::new(), vec![switch(oled, t)], t)
                .with_key("appearance-true-black")
                .label(&format!("True black, {}", if oled { "on" } else { "off" }))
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
        );
    }
    rows.push(choice("Text size", sizes, t).with_key("appearance-text-size"));
    rows.push(haptics_row(cx, t).with_key("appearance-haptics"));
    rows.push(hold_row(cx, t).with_key("appearance-hold-to-record"));
    rows
}

/// One color mode to pick: `look` framed, ringed in the accent when `chosen`, over its name.
fn mode_choice(mode: ColorMode, look: Element, chosen: bool, t: &Theme) -> Element {
    let (ring, width) = if chosen {
        (t.accent, 2.0)
    } else {
        (t.border, 1.0)
    };
    col()
        .grow(1.0)
        .gap(8.0)
        .align("center")
        .press(t.bg_hover)
        .label(&if chosen {
            format!("{}, selected", mode.label())
        } else {
            mode.label().to_string()
        })
        .with_child(
            col()
                .fill_w()
                .h(72.0)
                .pad(width)
                .radius(radius_lg())
                .border(width, ring)
                .with_child(
                    look.grow(1.0)
                        .fill_w()
                        .bg(t.bg_app)
                        .radius(radius_lg() - width)
                        .clip(),
                ),
        )
        .with_child(text(mode.label()).size(fs_sm()).fg(t.text))
        .tap(move |_, cx| set(cx, |prefs| prefs.color_mode = mode))
}

/// A small picture of a screen in `palette`: a title, a reply, and a message in `accent`.
fn preview(palette: &Theme, accent: Hsla) -> Element {
    col()
        .fill_h()
        .bg(palette.bg_app)
        .pad(10.0)
        .gap(6.0)
        .with_child(row().w(28.0).h(6.0).radius(3.0).bg(palette.text_subtle))
        .with_child(
            row()
                .fill_w()
                .h(12.0)
                .radius(radius_sm())
                .bg(palette.bg_hover),
        )
        .with_child(
            row()
                .w(32.0)
                .h(12.0)
                .radius(radius_sm())
                .bg(accent)
                .prop("align_self", "end"),
        )
}

/// A row titled `title` over its `control`.
fn choice(title: &str, control: Element, t: &Theme) -> Element {
    col()
        .pad_h(14.0)
        .pad_v(14.0)
        .gap(12.0)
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
    plain("Haptic feedback", Vec::new(), vec![switch(on, t)], t)
        .label(&format!(
            "Haptic feedback, {}",
            if on { "on" } else { "off" }
        ))
        .press(t.bg_hover)
        .tap(move |_, cx| {
            set(cx, |prefs| prefs.haptics = !on);
            haptic(Haptic::ToggleOn, cx);
        })
}

/// Whether a live conversation hears the person only while they hold the microphone.
fn hold_row(cx: &App, t: &Theme) -> Element {
    let on = MobilePrefs::get(cx).hold_to_record;
    plain("Hold to record", Vec::new(), vec![switch(on, t)], t)
        .label(&format!(
            "Hold to record, {}",
            if on { "on" } else { "off" }
        ))
        .press(t.bg_hover)
        .tap(move |_, cx| {
            set(cx, |prefs| prefs.hold_to_record = !on);
        })
}

/// Patchwork on the computer, which a tap updates when it can.
fn desktop_row(cx: &App, t: &Theme) -> Element {
    let session = Session::get(cx);
    let version = session.server.as_ref().map(|server| server.version.clone());
    let error = session.desktop_update_error.as_deref();
    let (detail, tone, action) = match &session.desktop_update {
        Some(update) => {
            let (detail, tone) = desktop_detail(&update.state, update.can_install, error);
            let action = desktop_action(&update.state, update.can_install);
            let detail = match (&update.state, action) {
                (DesktopUpdateState::Available { version }, true) => {
                    format!("Update to {version}")
                }
                _ => detail,
            };
            (detail, tone, action)
        }
        None => match error {
            Some(error) => (error.to_string(), Tone::Danger, false),
            None => ("Checking for updates".to_string(), Tone::Muted, false),
        },
    };
    let version = version.unwrap_or_else(|| "\u{2026}".to_string());
    let item = version_item(
        "Patchwork on your computer",
        &version,
        &detail,
        ink(tone, t),
        t,
    );
    if action {
        item.press(t.bg_hover).tap(|_, cx| {
            haptic(Haptic::Confirm, cx);
            Session::install_desktop_update(cx);
        })
    } else {
        item
    }
}

/// This app's version, which a tap updates when a release is offered.
fn version_row(cx: &App, t: &Theme) -> Element {
    let update = Update::now(cx);
    let progress = install::state(cx);
    let busy = install::busy(progress.as_ref());
    let failed = matches!(progress, Some(install::Progress::Failed(_)));
    let release = update.release().filter(|_| !busy);
    let chosen = channel::chosen(cx);
    let waiting = release.is_none()
        && progress.is_none()
        && chosen != channel::installed()
        && channel::offer(cx) != channel::Offer::Asking
        && !matches!(update, Update::Required { .. } | Update::DesktopTooOld(_));
    let (detail, tone) = match release {
        Some(release) if !failed => (format!("Update to {}", release.version), Tone::Accent),
        None if waiting => (
            format!("Moves to {chosen} with its next build"),
            Tone::Muted,
        ),
        _ => (
            about_detail(&update, progress.as_ref()),
            about_tone(&update, progress.as_ref()),
        ),
    };
    let shown = if DEV_BUILD {
        format!("{VERSION} \u{b7} Dev build")
    } else {
        VERSION.to_string()
    };
    let item = version_item("Patchwork for Android", &shown, &detail, ink(tone, t), t);
    match release {
        Some(release) => {
            let release = release.clone();
            item.press(t.bg_hover).tap(move |_, cx| {
                haptic(Haptic::Confirm, cx);
                install::start(&release, cx);
            })
        }
        None => item,
    }
}

/// The channel this app takes its updates from, picked from a menu.
fn channel_row(cx: &App, t: &Theme) -> Element {
    let chosen = channel::chosen(cx);
    plain(
        "Update channel",
        Vec::new(),
        vec![
            text(chosen.label()).size(fs_sm()).fg(t.text_muted).lines(1),
            icon("caret-down", 16.0, t.text_muted),
        ],
        t,
    )
    .label(&format!("Update channel, {chosen}"))
    .press(t.bg_hover)
    .tap(move |shell, cx| {
        haptic(Haptic::VirtualKey, cx);
        shell.show_menu(
            Menu {
                title: Some("Update channel".to_string()),
                items: UpdateChannel::ALL
                    .into_iter()
                    .map(|choice| {
                        MenuItem::new(choice.label(), move |_, cx| {
                            set(cx, |prefs| prefs.update_channel = Some(choice));
                            channel::check(cx);
                        })
                    })
                    .collect(),
            },
            cx,
        );
    })
}

/// Copies both sides' versions, protocols and features, for a bug report.
fn diagnostics_row(t: &Theme) -> Element {
    plain("Copy diagnostics", Vec::new(), Vec::new(), t)
        .label("Copy diagnostics")
        .press(t.bg_hover)
        .tap(|shell, cx| {
            let words = version_copy_text(cx);
            Shell::copy(&words, cx);
            shell.toast("Copied", None, cx);
        })
}
