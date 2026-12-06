//! Settings' list: the computer, the look, the app, and the versions.

// Rust guideline compliant 2026-10-09

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_client::{Capabilities, Compatibility, Features, Pairing, Session};
use patchwork_design_theme::{Theme, fs_lg, fs_md, fs_sm, radius_lg, radius_sm, theme};
use patchwork_mobile::shared::compat::VERSION;
use patchwork_mobile::shared::prefs::{ColorMode, MobilePrefs};
use patchwork_mobile::shared::{CONTROL_RADIUS, DEV_BUILD, Haptic, TOUCH, haptic, install};
use patchwork_model::themes::TextSize;

use super::kit::{group, ink, item, small_button, switch};
use super::status::{
    Tone, Update, about_detail, about_tone, desktop_action, desktop_detail, explain,
    version_copy_text,
};
use super::{Page, open};
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, compat_banner, icon, icon_button, row, text};

/// The list's sections, top to bottom.
pub(super) fn view(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let mut rows = Vec::with_capacity(5);
    if let Some(banner) = compat_banner(cx) {
        rows.push(banner);
    }
    rows.extend([
        computer(cx, t),
        group("Appearance", appearance(cx, t), t),
        group("App", vec![haptics_row(cx, t)], t),
        group(
            "About",
            vec![version_row(cx, t), desktop_row(cx, t), diagnostics_row(t)],
            t,
        ),
    ]);
    rows
}

/// The paired computer: how the connection stands, where it is, and what both sides share.
fn computer(cx: &App, t: &Theme) -> Element {
    let session = Session::get(cx);
    let server = session.server.as_ref();
    let address = match &session.connection.pairing {
        Pairing::Connected(address) => Some(address.as_str()),
        Pairing::Unpaired | Pairing::Connecting | Pairing::Failed(_) => None,
    };
    let place: Vec<&str> = server
        .map(|server| platform(&server.platform))
        .into_iter()
        .chain(address)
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
    let heading = row()
        .gap(14.0)
        .align("center")
        .with_child(
            row()
                .w(48.0)
                .h(48.0)
                .radius(radius_lg())
                .bg(t.bg_accent_soft)
                .justify("center")
                .align("center")
                .with_child(icon("desktop", 24.0, t.accent_text)),
        )
        .with_child(
            col()
                .grow(1.0)
                .gap(4.0)
                .with_child(
                    text("Your computer")
                        .size(fs_lg())
                        .bold()
                        .fg(t.text)
                        .lines(1),
                )
                .with_child(
                    row()
                        .gap(6.0)
                        .align("center")
                        .with_child(row().w(8.0).h(8.0).radius(4.0).bg(ink(tone, t)))
                        .with_child(text(status).size(fs_sm()).fg(ink(tone, t)).lines(1))
                        .with_children((!place.is_empty()).then(|| {
                            text(format!("\u{b7} {}", place.join(" \u{b7} ")))
                                .size(fs_sm())
                                .fg(t.text_muted)
                                .lines(1)
                                .grow(1.0)
                        })),
                ),
        );
    let devices = &session.devices;
    let local = Capabilities::current();
    let shared = server.map(|server| (local.check(server.capabilities), server.capabilities));
    let protocol = match shared {
        Some((Compatibility::Compatible, _)) => (format!("v{}", local.current.0), t.text),
        Some(_) => ("Mismatch".to_string(), t.warning),
        None => ("\u{2026}".to_string(), t.text_muted),
    };
    let features = match shared {
        Some((Compatibility::Compatible, peer)) => format!(
            "{}/{}",
            local.negotiated_features(peer).count(),
            Features::ALL_NAMED.len()
        ),
        Some(_) | None => "\u{2026}".to_string(),
    };
    let device_count = if devices.loaded {
        devices.list.len().to_string()
    } else {
        "\u{2026}".to_string()
    };
    let figures = row()
        .gap(4.0)
        .with_child(stat(&device_count, t.text, "Devices", t).tap(|shell, cx| {
            open(shell, Page::Devices, cx);
        }))
        .with_child(
            stat(&protocol.0, protocol.1, "Protocol", t).tap(|shell, cx| {
                open(shell, Page::Capabilities, cx);
            }),
        )
        .with_child(stat(&features, t.text, "Features", t).tap(|shell, cx| {
            open(shell, Page::Capabilities, cx);
        }));
    let refresh = row()
        .h(TOUCH)
        .gap(8.0)
        .justify("center")
        .align("center")
        .radius(CONTROL_RADIUS)
        .bg(t.bg_hover)
        .press(t.bg_selected)
        .label("Refresh connection")
        .with_child(icon("arrows-clockwise", 18.0, t.text))
        .with_child(text("Refresh connection").size(fs_sm()).bold().fg(t.text))
        .tap(|shell, cx| {
            haptic(Haptic::VirtualKey, cx);
            Session::reload(cx);
            Session::load_devices(cx);
            shell.toast("Refreshing connection", None, cx);
        });
    col()
        .pad(16.0)
        .gap(16.0)
        .bg(t.bg_panel)
        .radius(radius_lg())
        .with_child(heading)
        .with_child(figures)
        .with_children(
            devices
                .error
                .as_ref()
                .map(|error| text(explain(error)).size(fs_sm()).fg(t.danger)),
        )
        .with_child(refresh)
}

/// A figure over its `label`, which opens a page when tapped.
fn stat(value: &str, value_ink: Hsla, label: &str, t: &Theme) -> Element {
    col()
        .grow(1.0)
        .pad_v(8.0)
        .pad_h(8.0)
        .gap(2.0)
        .radius(CONTROL_RADIUS)
        .press(t.bg_hover)
        .label(label)
        .with_child(text(value).size(fs_lg()).bold().fg(value_ink).lines(1))
        .with_child(text(label).size(fs_sm()).fg(t.text_muted).lines(1))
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

/// The color mode, true black, and text size.
fn appearance(cx: &App, t: &Theme) -> Vec<Element> {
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
        .radius(CONTROL_RADIUS)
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
                    .radius(CONTROL_RADIUS - 2.0)
                    .bg(fill)
                    .label(words)
                    .with_child(text("Aa").size(scale).bold().fg(letters))
                    .tap(move |_, cx| set(cx, |prefs| prefs.text_size = size))
            }),
        );
    let oled = prefs.oled;
    let mut rows = vec![choice("Theme", modes, t).with_key("appearance-theme")];
    if prefs.color_mode != ColorMode::Light {
        rows.push(
            item("moon", "True black", Vec::new(), vec![switch(oled, t)], t)
                .with_key("appearance-true-black")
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
        .label(mode.label())
        .with_child(
            look.fill_w()
                .h(72.0)
                .radius(radius_lg())
                .border(width, ring)
                .clip(),
        )
        .with_child(
            text(mode.label())
                .size(fs_sm())
                .fg(if chosen { t.text } else { t.text_muted }),
        )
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
    item(
        "sparkle",
        "Haptic feedback",
        Vec::new(),
        vec![switch(on, t)],
        t,
    )
    .press(t.bg_hover)
    .tap(move |_, cx| {
        set(cx, |prefs| prefs.haptics = !on);
        haptic(Haptic::ToggleOn, cx);
    })
}

/// The button that copies `words`.
fn copy_button(words: String, cx: &App) -> Element {
    let t = theme(cx);
    icon_button("copy", "Copy version", t.text_muted, cx, move |_, cx| {
        Shell::copy(&words, cx);
    })
}

/// Patchwork on the computer, updating it from here, and a button that copies its version.
fn desktop_row(cx: &App, t: &Theme) -> Element {
    let session = Session::get(cx);
    let version = session.server.as_ref().map(|server| server.version.clone());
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
    let mut lines = vec![(
        version.clone().unwrap_or_else(|| "\u{2026}".to_string()),
        t.text_muted,
    )];
    lines.push((detail, ink(tone, t)));
    let mut trailing: Vec<Element> = button.into_iter().collect();
    if let Some(version) = version {
        trailing.push(copy_button(format!("Patchwork for PC {version}"), cx));
    }
    item("desktop", "Patchwork for PC", lines, trailing, t)
}

/// This app's version, its update, and a button that copies its version.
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
    let shown = if DEV_BUILD {
        format!("{VERSION} \u{b7} Dev build")
    } else {
        VERSION.to_string()
    };
    let lines = vec![(shown, t.text_muted), (detail, ink(tone, t))];
    let mut trailing: Vec<Element> = release.into_iter().collect();
    trailing.push(copy_button(format!("Patchwork for Android {VERSION}"), cx));
    item("device-mobile", "Patchwork for Android", lines, trailing, t)
}

/// Copies both sides' versions, protocols and features, for a bug report.
fn diagnostics_row(t: &Theme) -> Element {
    item(
        "clipboard-text",
        "Copy diagnostics",
        Vec::new(),
        Vec::new(),
        t,
    )
    .press(t.bg_hover)
    .tap(|_, cx| {
        let words = version_copy_text(cx);
        Shell::copy(&words, cx);
    })
}
