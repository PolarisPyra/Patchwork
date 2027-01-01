//! Settings' list: the computer, the look, the app, and the versions.

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_client::{Capabilities, Compatibility, Features, Pairing, Session};
use patchwork_ui::{Theme, fs_lg, fs_md, fs_sm, radius_lg, radius_sm, radius_xl, theme};
use crate::shared::compat::VERSION;
use crate::shared::prefs::{ColorMode, MobilePrefs};
use crate::shared::{DEV_BUILD, Haptic, channel, haptic, install};
use patchwork_domain::update_channel::UpdateChannel;
use patchwork_domain::themes::{ACCENTS, Color, DENSITIES, TextSize};
use patchwork_protocol::app::DesktopUpdateState;

use super::kit::{group, icon_badge, ink, item, link, soft_fill, switch, version_item};
use super::status::{
    Tone, Update, about_detail, about_tone, desktop_action, desktop_detail, explain,
    version_copy_text,
};
use super::{Page, open};
use crate::shell::{Menu, MenuItem, Shell};
use crate::ui::{Cx, Ui as _, col, compat_banner, icon, icon_button, progress_bar, row, text};

/// The list's sections, top to bottom.
pub(super) fn view(state: &super::State, paired: bool, cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let mut rows = vec![crate::screens::chats::rows::search_field(
        &state.query,
        state.query_seq,
        "Search settings",
        false,
        cx,
        |shell, query, _| {
            shell.screens.settings.query = query;
            shell.refresh();
        },
        |shell, _| {
            let settings = &mut shell.screens.settings;
            settings.query.clear();
            settings.query_seq += 1;
            shell.refresh();
        },
    )];
    let query = state.query.trim().to_lowercase();
    if paired && query.is_empty() {
        rows.push(connection_card(cx, t));
        if let Some(banner) = compat_banner(cx) {
            rows.push(banner);
        }
    }
    if paired && matches_query(&query, "connection paired devices capabilities protocol") {
        rows.push(group("Connection", connection_links(cx, t), t));
    }
    let pages = [
        ("Data", "file-text", Page::Logs, "crash log copy"),
        (
            "App",
            "gear-six",
            Page::General,
            "new chats default agent transcript thoughts expand tool activity tokens confirm answers haptics",
        ),
        (
            "App",
            "palette",
            Page::Appearance,
            "mode light dark system oled text size reduce motion density accent color",
        ),
        (
            "App",
            "keyboard",
            Page::Shortcuts,
            "composer enter send slash commands",
        ),
        (
            "App",
            "bell",
            Page::Notifications,
            "vibrate questions finished failure updates alerts",
        ),
        (
            "App",
            "microphone",
            Page::Voice,
            "microphone hold record speech volume speed read replies aloud call sounds send after a pause offline recognition keep listening",
        ),
        (
            "Agents",
            "sparkle",
            Page::Providers,
            "default agent refresh",
        ),
        (
            "Agents",
            "cube",
            Page::Models,
            "new chats default provider agent effort",
        ),
        (
            "Agents",
            "shield-check",
            Page::Permissions,
            "android app pending approvals",
        ),
        ("Workspace", "folder-simple", Page::Projects, "sort order"),
        (
            "Data",
            "arrow-circle-up",
            Page::About,
            "version updates channel computer diagnostics",
        ),
    ];
    for section in ["App", "Agents", "Workspace", "Data"] {
        let mut links = Vec::new();
        if paired
            && section == "Data"
            && matches_query(&query, "data usage limits warning threshold")
        {
            links.push(
                link("chart-bar", "Usage", None, t.text_muted, t).tap(|shell, cx| {
                    loom_android::call("keyboard_hide", "");
                    shell.open(crate::shell::Screen::Usage, cx);
                }),
            );
        }
        for (category, glyph, page, words) in pages {
            if !paired && matches!(page, Page::Providers | Page::Models) {
                continue;
            }
            if category == section
                && (query.is_empty()
                    || matches_query(
                        &query,
                        &format!(
                            "{} {} {}",
                            section.to_lowercase(),
                            page.title().to_lowercase(),
                            words
                        ),
                    ))
            {
                links.push(page_link(glyph, page, t));
            }
        }
        if !links.is_empty() {
            rows.push(group(section, links, t));
        }
    }
    if rows.len() == 1 {
        rows.push(super::kit::note("No matching settings", t.text_muted));
    }
    rows
}

fn matches_query(query: &str, haystack: &str) -> bool {
    query.split_whitespace().all(|term| haystack.contains(term))
}

/// Live connection status card for the paired computer, with a quick refresh action.
fn connection_card(cx: &App, t: &Theme) -> Element {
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
    row()
        .with_key("computer-state")
        .fill_w()
        .pad_left(16.0)
        .pad_right(8.0)
        .pad_v(16.0)
        .gap(14.0)
        .align("center")
        .bg(t.bg_panel)
        .radius(radius_xl())
        .with_child(
            row()
                .w(44.0)
                .h(44.0)
                .justify("center")
                .align("center")
                .radius(22.0)
                .bg(soft_fill(tone, t))
                .with_child(icon("desktop", 22.0, ink(tone, t))),
        )
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .label(&summary_label)
                .with_child(text(status).size(fs_lg()).bold().fg(t.text).lines(1))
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
        .with_child(refresh)
}

/// Sub-pages for the paired computer: devices and protocol capabilities.
fn connection_links(cx: &App, t: &Theme) -> Vec<Element> {
    let session = Session::get(cx);
    let server = session.server.as_ref();
    let devices = &session.devices;
    let local = Capabilities::current();
    let shared = server.map(|server| (local.check(server.capabilities), server.capabilities));
    let (capabilities, capabilities_ink) = match shared {
        Some((Compatibility::Compatible, peer)) => (
            Some(format!(
                "v{} \u{b7} {} of {}",
                local.current.0,
                local.negotiated_features(peer).count(),
                Features::ALL_NAMED.len()
            )),
            t.text_muted,
        ),
        Some(_) => (Some("Mismatch".to_string()), t.warning),
        None => (None, t.text_muted),
    };
    let device_count = devices.loaded.then(|| devices.list.len().to_string());
    vec![
        link(
            "devices",
            "Paired devices",
            device_count.as_deref(),
            t.text_muted,
            t,
        )
        .with_key("computer-devices")
        .tap(|shell, cx| open(shell, Page::Devices, cx)),
        link(
            "shield-check",
            "Capabilities",
            capabilities.as_deref(),
            capabilities_ink,
            t,
        )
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

/// Color mode, true black, and text size.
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
        .h(48.0)
        .gap(2.0)
        .radius(radius_xl())
        .clip()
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
                    (t.bg_accent_soft, t.accent_text)
                } else {
                    (t.bg_hover, t.text_muted)
                };
                let label = if chosen {
                    text(words).size(scale).bold().fg(letters).lines(1)
                } else {
                    text(words).size(scale).fg(letters).lines(1)
                };
                row()
                    .grow(1.0)
                    .fill_h()
                    .justify("center")
                    .align("center")
                    .radius(radius_sm())
                    .bg(fill)
                    .press(t.bg_selected)
                    .label(&if chosen {
                        format!("{words}, selected")
                    } else {
                        words.to_string()
                    })
                    .with_child(label)
                    .tap(move |_, cx| set(cx, |prefs| prefs.text_size = size))
            }),
        );
    let oled = prefs.oled;
    let mut rows = vec![choice("palette", "Theme", modes, t).with_key("appearance-theme")];
    if prefs.color_mode != ColorMode::Light {
        rows.push(
            item("moon", "True black", Vec::new(), vec![switch(oled, t)], t)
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
    rows.push(choice("text-b", "Text size", sizes, t).with_key("appearance-text-size"));
    rows
}

fn page_link(glyph: &str, page: Page, t: &Theme) -> Element {
    link(glyph, page.title(), None, t.text_muted, t)
        .with_key(page.title())
        .tap(move |shell, cx| open(shell, page, cx))
}

pub(super) fn general(cx: &App, t: &Theme) -> Vec<Element> {
    let prefs = MobilePrefs::get(cx);
    let shown = prefs.show_thoughts;
    let mut groups = Vec::new();
    if !Session::get(cx).agents.list.is_empty() {
        groups.push(group(
            "New chats",
            vec![super::providers::agent_row(cx, t)],
            t,
        ));
    }
    groups.extend([
        group(
            "Transcript",
            vec![
                preference_switch("chat-text", "Show thoughts", shown, t, move |prefs| {
                    prefs.show_thoughts = !shown;
                }),
                preference_switch(
                    "list-bullets",
                    "Expand tool activity",
                    prefs.expand_tools,
                    t,
                    move |p| p.expand_tools = !prefs.expand_tools,
                ),
                preference_switch(
                    "chart-bar",
                    "Show token usage bar",
                    prefs.show_tokens,
                    t,
                    move |p| p.show_tokens = !prefs.show_tokens,
                ),
                preference_switch(
                    "check",
                    "Confirm answers before sending",
                    prefs.confirm_answers,
                    t,
                    move |p| p.confirm_answers = !prefs.confirm_answers,
                ),
            ],
            t,
        ),
        group("Interaction", vec![haptics_row(cx, t)], t),
    ]);
    groups
}

pub(super) fn appearance_page(cx: &App, t: &Theme) -> Vec<Element> {
    let prefs = MobilePrefs::get(cx);
    let reduced = prefs.reduce_motion;
    let mut rows = appearance(cx, t);
    let accent = ACCENTS
        .iter()
        .find(|(_, rgb)| prefs.accent == Some(Color(*rgb)))
        .map_or("Default", |(name, _)| *name);
    rows.push(
        link("palette", "Accent", Some(accent), t.text_muted, t).tap(|shell, cx| {
            let mut items = vec![MenuItem::new("Default", |_, cx| {
                set(cx, |p| p.accent = None);
            })];
            for (name, rgb) in ACCENTS {
                items.push(MenuItem::new(name, move |_, cx| {
                    set(cx, |p| p.accent = Some(Color(rgb)));
                }));
            }
            shell.show_menu(
                Menu {
                    title: Some("Accent".into()),
                    items,
                },
                cx,
            );
        }),
    );
    let density = DENSITIES
        .iter()
        .find(|(d, _)| *d == prefs.density)
        .map(|(_, name)| *name);
    rows.push(
        link("list-bullets", "Density", density, t.text_muted, t).tap(|shell, cx| {
            let items = DENSITIES
                .into_iter()
                .map(|(d, name)| MenuItem::new(name, move |_, cx| set(cx, |p| p.density = d)))
                .collect();
            shell.show_menu(
                Menu {
                    title: Some("Density".into()),
                    items,
                },
                cx,
            );
        }),
    );
    rows.push(preference_switch(
        "circle",
        "Reduce motion",
        reduced,
        t,
        move |prefs| prefs.reduce_motion = !reduced,
    ));
    vec![group("Interface", rows, t)]
}

pub(super) fn projects(cx: &App, t: &Theme) -> Vec<Element> {
    let sort = MobilePrefs::get(cx).project_sort;
    vec![group(
        "Projects",
        vec![
            link(
                "folder-simple",
                "Sort projects",
                Some(sort.label()),
                t.text_muted,
                t,
            )
            .tap(|shell, cx| crate::screens::chats::actions::project_sort_menu(shell, cx)),
        ],
        t,
    )]
}

fn preference_switch(
    glyph: &str,
    title: &str,
    on: bool,
    t: &Theme,
    change: impl Fn(&mut MobilePrefs) + 'static,
) -> Element {
    item(glyph, title, Vec::new(), vec![switch(on, t)], t)
        .label(&format!("{title}, {}", if on { "on" } else { "off" }))
        .press(t.bg_hover)
        .tap(move |_, cx| set(cx, &change))
}

pub(super) fn about(cx: &App, t: &Theme) -> Vec<Element> {
    let mut updates = vec![version_row(cx, t), channel_row(cx, t)];
    if Session::get(cx).server.is_some() {
        updates.push(desktop_row(cx, t));
    }
    let on = MobilePrefs::get(cx).check_on_launch;
    updates.push(preference_switch(
        "arrow-circle-up",
        "Check at launch",
        on,
        t,
        move |p| p.check_on_launch = !on,
    ));
    vec![
        group("Updates", updates, t),
        group("Diagnostics", vec![diagnostics_row(t)], t),
    ]
}

pub(super) fn permissions(paired: bool, cx: &App, t: &Theme) -> Vec<Element> {
    let session = Session::get(cx);
    let mut rows = vec![
        link("gear-six", "Android app permissions", None, t.text_muted, t)
            .tap(|_, _| loom_android::call("camera_settings", "")),
    ];
    if paired {
        let count = session.approvals.list.len().to_string();
        rows.push(
            link(
                "shield-check",
                "Pending approvals",
                Some(&count),
                t.text_muted,
                t,
            )
            .tap(|shell, cx| shell.open(crate::shell::Screen::Approvals, cx)),
        );
    }
    vec![group("Permissions", rows, t)]
}

/// One color mode to pick: `look` framed, ringed in the accent when `chosen`, over its name.
fn mode_choice(mode: ColorMode, look: Element, chosen: bool, t: &Theme) -> Element {
    let (ring, width, ink) = if chosen {
        (t.accent, 2.0, t.text)
    } else {
        (t.border, 1.0, t.text_muted)
    };
    let name = if chosen {
        text(mode.label()).size(fs_sm()).bold().fg(ink)
    } else {
        text(mode.label()).size(fs_sm()).fg(ink)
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
        .with_child(name)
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

/// A row with a leading icon badge and `title` over its `control`.
fn choice(glyph: &str, title: &str, control: Element, t: &Theme) -> Element {
    col()
        .pad_h(16.0)
        .pad_v(14.0)
        .gap(12.0)
        .with_child(
            row()
                .gap(14.0)
                .align("center")
                .with_child(icon_badge(glyph, t.text_muted, t.bg_hover))
                .with_child(text(title).size(fs_md()).fg(t.text)),
        )
        .with_child(control)
}

/// Changes the preferences with `change`; the shell applies and keeps them.
fn set(cx: &mut Cx<'_>, change: impl FnOnce(&mut MobilePrefs)) {
    let mut prefs = MobilePrefs::get(cx);
    let before = prefs.clone();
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
        "waveform",
        "Haptic feedback",
        Vec::new(),
        vec![switch(on, t)],
        t,
    )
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
    item(
        "microphone",
        "Hold to record",
        Vec::new(),
        vec![switch(on, t)],
        t,
    )
    .label(&format!(
        "Hold to record, {}",
        if on { "on" } else { "off" }
    ))
    .press(t.bg_hover)
    .tap(move |_, cx| {
        set(cx, |prefs| prefs.hold_to_record = !on);
    })
}

/// A filled accent circle with a download icon, the tap target for an offered update.
fn download_button(t: &Theme, install: impl Fn(&mut Shell, &mut Cx<'_>) + 'static) -> Element {
    row()
        .w(40.0)
        .h(40.0)
        .justify("center")
        .align("center")
        .radius(20.0)
        .bg(t.accent)
        .label("Download update")
        .tap(move |shell, cx| {
            haptic(Haptic::Confirm, cx);
            install(shell, cx);
        })
        .with_child(icon("download-simple", 20.0, t.text_on_accent))
}

/// The progress bar under an update's line: `done` of the way through, from 0 to 1, or `None`
/// while it is unknown.
fn update_progress(done: Option<f32>, t: &Theme) -> Element {
    let words = match done {
        Some(done) => format!("Downloading, {:.0}%", done.clamp(0.0, 1.0) * 100.),
        None => "Downloading".to_string(),
    };
    row()
        .fill_w()
        .pad_top(8.0)
        .with_child(progress_bar(done, &words, t))
}

/// Patchwork on the computer, which a tap updates when it can.
fn desktop_row(cx: &App, t: &Theme) -> Element {
    let session = Session::get(cx);
    let version = session.server.as_ref().map(|server| server.version.clone());
    let error = session.desktop_update_error.as_deref();
    let mut details: Vec<(String, Hsla)> = Vec::new();
    let mut bar: Option<Element> = None;
    let action = if let Some(update) = &session.desktop_update {
        let action = desktop_action(&update.state, update.can_install);
        if action {
            if let DesktopUpdateState::Available { version } = &update.state {
                details.push((format!("Update to {version}"), ink(Tone::Accent, t)));
            }
        } else {
            let (detail, tone) = desktop_detail(&update.state, update.can_install, error);
            match &update.state {
                DesktopUpdateState::Idle
                | DesktopUpdateState::Checking
                | DesktopUpdateState::UpToDate => {}
                DesktopUpdateState::Downloading {
                    downloaded, total, ..
                } => {
                    details.push((detail, ink(tone, t)));
                    let done = total
                        .filter(|total| *total > 0)
                        .map(|total| *downloaded as f32 / total as f32);
                    bar = Some(update_progress(done, t));
                }
                _ => details.push((detail, ink(tone, t))),
            }
        }
        action
    } else if let Some(error) = error {
        details.push((error.to_string(), ink(Tone::Danger, t)));
        false
    } else {
        false
    };
    version_item(
        "desktop",
        "Patchwork on your computer",
        version.as_deref(),
        details,
        bar,
        action.then(|| download_button(t, |_, cx| Session::install_desktop_update(cx))),
        t,
    )
}

/// This app's version, with a download button when a release is offered.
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
    let offered = release.filter(|_| !failed);
    let mut details: Vec<(String, Hsla)> = Vec::new();
    if let Some(release) = &offered {
        details.push((
            format!("Update to {}", release.version),
            ink(Tone::Accent, t),
        ));
    } else if waiting {
        details.push((
            format!("Moves to {chosen} with its next build"),
            ink(Tone::Muted, t),
        ));
    } else if progress.is_some()
        || matches!(
            update,
            Update::Required { .. } | Update::DesktopTooOld(_) | Update::Unknown
        )
    {
        details.push((
            about_detail(&update, progress.as_ref()),
            ink(about_tone(&update, progress.as_ref()), t),
        ));
    }
    if DEV_BUILD {
        details.push(("Dev build".to_string(), ink(Tone::Muted, t)));
    }
    let bar = match progress.as_ref() {
        Some(install::Progress::Downloading(done)) => {
            Some(update_progress((*done >= 0.).then_some(*done), t))
        }
        Some(install::Progress::Installing) => Some(update_progress(None, t)),
        _ => None,
    };
    version_item(
        "device-mobile",
        "Patchwork for Android",
        Some(VERSION),
        details,
        bar,
        release.map(|release| {
            let release = release.clone();
            download_button(t, move |_, cx| {
                haptic(Haptic::Confirm, cx);
                install::start(&release, cx);
            })
        }),
        t,
    )
}

/// The channel this app takes its updates from, picked from a menu.
fn channel_row(cx: &App, t: &Theme) -> Element {
    let chosen = channel::chosen(cx);
    item(
        "git-branch",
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
    item("copy", "Copy diagnostics", Vec::new(), Vec::new(), t)
        .label("Copy diagnostics")
        .press(t.bg_hover)
        .tap(|shell, cx| {
            let words = version_copy_text(cx);
            Shell::copy(&words, cx);
            shell.toast("Copied", None, cx);
        })
}
pub(super) fn shortcuts(cx: &App, t: &Theme) -> Vec<Element> {
    let prefs = MobilePrefs::get(cx);
    vec![group(
        "Composer",
        vec![
            preference_switch(
                "keyboard",
                "Suggest slash commands",
                prefs.show_commands,
                t,
                move |p| p.show_commands = !prefs.show_commands,
            ),
            preference_switch(
                "keyboard",
                "Enter sends messages",
                prefs.send_enter,
                t,
                move |p| p.send_enter = !prefs.send_enter,
            ),
        ],
        t,
    )]
}
pub(super) fn notifications(cx: &App, t: &Theme) -> Vec<Element> {
    let prefs = MobilePrefs::get(cx);
    vec![
        link("bell", "Android notifications", None, t.text_muted, t)
            .tap(|_, _| loom_android::call("notification_settings", "")),
        group(
            "In-app alerts",
            vec![
                preference_switch(
                    "bell",
                    "Vibrate for questions",
                    prefs.notify_asks,
                    t,
                    move |p| p.notify_asks = !prefs.notify_asks,
                ),
                preference_switch(
                    "check",
                    "Vibrate when finished",
                    prefs.notify_finished,
                    t,
                    move |p| p.notify_finished = !prefs.notify_finished,
                ),
                preference_switch(
                    "warning",
                    "Vibrate on failure",
                    prefs.notify_failed,
                    t,
                    move |p| p.notify_failed = !prefs.notify_failed,
                ),
                preference_switch(
                    "arrow-circle-up",
                    "Show available updates",
                    prefs.notify_updates,
                    t,
                    move |p| p.notify_updates = !prefs.notify_updates,
                ),
            ],
            t,
        ),
    ]
}
pub(super) fn voice(cx: &App, t: &Theme) -> Vec<Element> {
    let prefs = MobilePrefs::get(cx);
    vec![group(
        "Conversation",
        vec![
            hold_row(cx, t),
            preference_switch(
                "microphone",
                "Keep listening after replies",
                prefs.keep_listening,
                t,
                move |p| p.keep_listening = !prefs.keep_listening,
            ),
            preference_switch(
                "microphone",
                "Only recognize speech on this phone",
                prefs.offline_recognition,
                t,
                move |p| p.offline_recognition = !prefs.offline_recognition,
            ),
            link(
                "microphone",
                "Send after a pause",
                Some(&pause_label(prefs.pause_ms)),
                t.text_muted,
                t,
            )
            .tap(|shell, cx| {
                let items = [0, 500, 1000, 1500, 2000, 3000, 5000]
                    .into_iter()
                    .map(|ms| {
                        MenuItem::new(pause_label(ms), move |_, cx| set(cx, |p| p.pause_ms = ms))
                    })
                    .collect();
                shell.show_menu(
                    Menu {
                        title: Some("Send after a pause".into()),
                        items,
                    },
                    cx,
                );
            }),
            percentage(
                "speaker-high",
                "Speed",
                prefs.speech_rate,
                &[50, 75, 100, 125, 150, 175, 200],
                |p, v| p.speech_rate = v,
                t,
            ),
            percentage(
                "speaker-high",
                "Volume",
                prefs.speech_volume,
                &[0, 25, 50, 75, 100],
                |p, v| p.speech_volume = v,
                t,
            ),
            preference_switch(
                "speaker-high",
                "Read replies aloud",
                prefs.speak_replies,
                t,
                move |p| p.speak_replies = !prefs.speak_replies,
            ),
            preference_switch(
                "bell",
                "Play call sounds",
                prefs.voice_chimes,
                t,
                move |p| p.voice_chimes = !prefs.voice_chimes,
            ),
        ],
        t,
    )]
}

fn pause_label(ms: u16) -> String {
    if ms == 0 {
        "Automatic".into()
    } else {
        format!("{} s", f32::from(ms) / 1000.)
    }
}

pub(super) fn logs(log: &str, t: &Theme) -> Vec<Element> {
    vec![
        group(
            "This phone",
            vec![
                item("copy", "Copy crash log", Vec::new(), Vec::new(), t)
                    .press(t.bg_hover)
                    .tap(|shell, cx| {
                        Shell::copy(&shell.screens.settings.log, cx);
                        shell.toast("Copied", None, cx);
                    }),
            ],
            t,
        ),
        text(log.to_string())
            .size(fs_sm())
            .fg(t.text)
            .prop("selectable", true),
    ]
}

pub(crate) fn usage_warning(cx: &App, t: &Theme) -> Element {
    col()
        .bg(t.bg_panel)
        .radius(radius_lg())
        .clip()
        .with_child(percentage(
            "chart-bar",
            "Warn at",
            MobilePrefs::get(cx).usage_warning,
            &[50, 60, 70, 75, 80, 85, 90],
            |p, value| p.usage_warning = value,
            t,
        ))
}

fn percentage(
    glyph: &str,
    title: &'static str,
    value: u8,
    choices: &'static [u8],
    update: fn(&mut MobilePrefs, u8),
    t: &Theme,
) -> Element {
    link(glyph, title, Some(&format!("{value}%")), t.text_muted, t).tap(move |shell, cx| {
        let items = choices
            .iter()
            .map(|&choice| {
                MenuItem::new(format!("{choice}%"), move |_, cx| {
                    set(cx, |p| update(p, choice));
                })
            })
            .collect();
        shell.show_menu(
            Menu {
                title: Some(title.to_string()),
                items,
            },
            cx,
        );
    })
}
