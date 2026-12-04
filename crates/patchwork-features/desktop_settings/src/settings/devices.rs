//! Settings → Devices: the server inside the app that phones and other computers reach, how to
//! pair one, and the devices already paired.
//!
//! Every call to the server's API may touch disk, so each runs off the UI thread through
//! [`SettingsDialog::run`], and the page draws what came back.

// Rust guideline compliant 2026-11-29

use gpui::component::button::ButtonVariant;
use patchwork_design_theme::switch;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::alert::Alert;
use gpui::component::Sizable as _;
use gpui::component::clipboard::Clipboard;
use gpui::component::skeleton::Skeleton;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, div, img, prelude::*, px};
use patchwork_client::local::server::{
    CoreServer, Device, PairCode, ServerInfo, qr_logo_space, qr_modules,
};
use patchwork_model::capability::{Capabilities, Compatibility};
use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, alert, described_token_row, empty_described, token_row};
use patchwork_design_theme::{Theme, font_mono, fs_sm, fs_xl, fs_xs, radius, tabular_figures, theme};

/// A device row while the devices are read: a bar for the name and one for the Revoke button.
fn device_skeleton(at: usize) -> AnyElement {
    div()
        .id(("device-skeleton", at))
        .role(Role::Status)
        .aria_label("Reading the devices")
        .flex()
        .items_center()
        .gap_6()
        .min_h_12()
        .px_4()
        .py_2p5()
        .child(Skeleton::new().w_40().h_4())
        .child(div().flex_1())
        .child(Skeleton::new().secondary().w_16().h_6())
        .into_any_element()
}

/// The line under a paired device's name: what it said it is, such as `Samsung SM-S926U ·
/// Android 16 · Patchwork 26.12.0`, or else the system it runs, for one that never said more,
/// followed by its persisted capability/compatibility status when reported.
fn described(device: &Device) -> String {
    let base = device
        .about
        .summary()
        .unwrap_or_else(|| platform_name(&device.platform));
    let Some(caps) = device.capabilities else {
        return base;
    };
    let status = match Capabilities::current().check(caps) {
        Compatibility::Compatible => {
            let features = caps.effective_features().count();
            if features > 0 {
                format!("v{} · {features} features", caps.current)
            } else {
                format!("v{}", caps.current)
            }
        }
        Compatibility::PeerTooOld { .. } => format!("Outdated (v{}) — update app", caps.current),
        Compatibility::LocalTooOld { .. } => {
            format!("Newer app (v{}) — update Patchwork", caps.current)
        }
    };
    format!("{base} · {status}")
}

/// `platform` as people write it, such as `Android` for `android`.
fn platform_name(platform: &str) -> String {
    match platform {
        "android" => "Android".into(),
        "ios" => "iOS".into(),
        "web" => "Browser".into(),
        "linux" => "Linux".into(),
        "macos" | "darwin" => "macOS".into(),
        "windows" | "win32" => "Windows".into(),
        "" | "unknown" => "Unknown system".into(),
        other => other.into(),
    }
}

/// The smallest one square of the QR code is drawn, which a phone camera still reads off a screen.
const QR_MODULE: f32 = 3.;

/// How wide the QR code's box is, matching the web's 200px. The squares grow to fill it.
const QR_BOX: f32 = 200.;

/// How many squares wide the blank border around a QR code is, as the standard asks.
const QR_QUIET: usize = 4;

/// Every how many seconds the devices are read again while a pairing code is shown.
const RELOAD_EVERY: u32 = 3;

/// What the Devices page knows of the server and its devices.
#[derive(Default)]
pub struct DevicesState {
    /// Whether the first read has been asked for.
    started: bool,
    info: Option<ServerInfo>,
    /// The paired devices; None until read.
    devices: Option<Vec<Device>>,
    /// The pairing code made last, while it lasts.
    code: Option<PairCode>,
    /// How many devices were paired when the code was made; one more means it was claimed.
    paired_before: usize,
    /// The QR code's squares for the code's link, read when the code is made.
    qr: Option<Vec<Vec<bool>>>,
    /// A code is being made.
    pairing: bool,
    /// The device whose Revoke was clicked once and now asks to be sure.
    confirm: Option<String>,
    error: Option<String>,
}

/// Now, in milliseconds since the Unix epoch, as the server's times are given.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// "4:59" for the time left until `expires_at_ms`.
fn time_left(expires_at_ms: i64) -> String {
    let secs = (expires_at_ms - now_ms()).max(0) / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

impl SettingsDialog {
    /// Reads the server's addresses and the paired devices again.
    fn load_devices(&mut self, cx: &mut Context<Self>) {
        self.devices.started = true;
        let core = Arc::clone(&self.core);
        self.run(
            move || (core.server_info(), core.devices()),
            |d, (info, devices), _| {
                d.devices.info = Some(info);
                match devices {
                    Ok(list) => {
                        // A code is good for one device, so once one more has paired it is spent.
                        if list.len() > d.devices.paired_before {
                            d.devices.code = None;
                            d.devices.qr = None;
                        }
                        d.devices.devices = Some(list);
                    }
                    Err(e) => d.devices.error = Some(e.to_string()),
                }
            },
            cx,
        );
    }

    /// Makes a pairing code, draws its link as a QR code, and counts down until it lapses.
    fn make_code(&mut self, cx: &mut Context<Self>) {
        self.devices.pairing = true;
        self.devices.error = None;
        let core = Arc::clone(&self.core);
        self.run(
            move || {
                core.pair_start(None).map(|code| {
                    let qr = qr_modules(&code.link);
                    (code, qr)
                })
            },
            |d, made, cx| {
                d.devices.pairing = false;
                match made {
                    Ok((made_code, made_qr)) => {
                        d.devices.paired_before = d.devices.devices.as_ref().map_or(0, Vec::len);
                        d.devices.code = Some(made_code);
                        d.devices.qr = made_qr;
                        d.tick_code(cx);
                    }
                    Err(e) => d.devices.error = Some(e.to_string()),
                }
            },
            cx,
        );
    }

    /// Redraws once a second while the pairing code lasts, so its countdown moves, reads the
    /// devices every few seconds so a device that pairs shows up, and drops the code once it has
    /// lapsed or been claimed.
    fn tick_code(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            for tick in 1_u32.. {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |d, cx| {
                    if tick % RELOAD_EVERY == 0 {
                        d.load_devices(cx);
                    }
                    let live = d
                        .devices
                        .code
                        .as_ref()
                        .is_some_and(|c| c.expires_at_ms > now_ms());
                    if !live {
                        d.devices.code = None;
                        d.devices.qr = None;
                    }
                    cx.notify();
                    live
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Turns network access on or off; the server listens anew after a restart.
    fn set_network(&mut self, on: bool, cx: &mut Context<Self>) {
        self.devices.error = None;
        let core = Arc::clone(&self.core);
        self.run(
            move || core.set_server_network(on).map(|()| core.server_info()),
            |d, out, _| match out {
                Ok(info) => d.devices.info = Some(info),
                Err(e) => d.devices.error = Some(e.to_string()),
            },
            cx,
        );
    }

    /// Cuts the device `id` off: its token stops working at once.
    fn revoke(&mut self, id: String, cx: &mut Context<Self>) {
        self.devices.confirm = None;
        self.devices.error = None;
        let core = Arc::clone(&self.core);
        self.run(
            move || core.revoke_device(&id).and_then(|()| core.devices()),
            |d, out, _| match out {
                Ok(list) => d.devices.devices = Some(list),
                Err(e) => d.devices.error = Some(e.to_string()),
            },
            cx,
        );
    }
}

/// A small Copy button that copies `text`, showing a check just after.
fn copy_button(id: &str, label: &str, text: String) -> Clipboard {
    Clipboard::new(SharedString::from(format!("devices-copy-{id}")))
        .small()
        .label(label.to_string())
        .accessibility_label(format!("{label} {text}"))
        .value(text)
}

/// Text in the code font, cut short with an ellipsis when it does not fit.
fn code_text(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .min_w_0()
        .max_w(px(260.))
        .truncate()
        .font_family(font_mono())
        .text_size(px(fs_xs()))
        .text_color(t.text_muted)
        .child(text.into())
}

/// How big one square of a QR code `size` squares wide is drawn: whole pixels, as large as fits
/// the box with its border.
fn qr_module(size: usize) -> f32 {
    let across = u16::try_from(size + 2 * QR_QUIET).unwrap_or(u16::MAX);
    (QR_BOX / f32::from(across)).floor().max(QR_MODULE)
}

/// The QR code's squares, ink on paper so any camera reads it in either theme, with the
/// Patchwork logo over its middle as Discord puts its own on its login code. The code corrects
/// for what the logo covers.
fn qr_code(modules: &[Vec<bool>], t: &Theme) -> Div {
    let ink = t.paper_text();
    let size = modules.len();
    let module = qr_module(size);
    let pad = module * 4.;
    let hole = qr_logo_space(size);
    let covered = |x: usize, y: usize| {
        hole.as_ref()
            .is_some_and(|h| h.contains(&x) && h.contains(&y))
    };
    let logo = hole.as_ref().map(|h| {
        let at = |n: usize| f32::from(u16::try_from(n).unwrap_or(0)) * module;
        // Half a square of paper between the logo and the nearest ink.
        div()
            .absolute()
            .left(px(pad + at(h.start) + module / 2.))
            .top(px(pad + at(h.start) + module / 2.))
            .size(px(at(h.len()) - module))
            .child(
                img(patchwork_design_theme::asset("logos/logo.svg"))
                    .size_full()
                    .flex_none(),
            )
    });
    div()
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .p(px(pad))
        .rounded(px(radius()))
        .bg(t.paper())
        .children(modules.iter().enumerate().map(|(y, row)| {
            div()
                .flex()
                .children(row.iter().enumerate().map(|(x, &on)| {
                    div()
                        .size(px(module))
                        .when(on && !covered(x, y), |d| d.bg(ink))
                }))
        }))
        .children(logo)
}

/// The box that stands in for the QR code, saying why there is none.
fn qr_placeholder(text: &'static str, t: &Theme) -> Div {
    div()
        .flex_none()
        .size(px(QR_BOX))
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .rounded(px(radius()))
        .border_1()
        .border_dashed()
        .border_color(t.border_strong)
        .child(
            // Its own block, so the words wrap inside the box rather than run past it.
            div()
                .w_full()
                .text_center()
                .text_size(px(fs_sm()))
                .text_color(t.text_subtle)
                .child(text),
        )
}

pub fn render(d: &mut SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let t = *theme(cx);
    if !d.devices.started {
        d.load_devices(cx);
    }
    let info = d.devices.info.clone().unwrap_or_default();
    let reading = d.devices.info.is_none();
    let network = info.network;

    // This computer.
    let address = if info.address.is_empty() {
        if reading { "…" } else { "Not running" }.to_string()
    } else {
        info.address.clone()
    };
    let address_row = token_row("Address", &t).child(code_text(address, &t));
    let token_row_el = token_row("Token", &t)
        .child(code_text(
            if info.token.is_empty() {
                // Once read, an empty token means the server isn't running, as the address says.
                if reading { "…" } else { "Not running" }.to_string()
            } else {
                info.token.clone()
            },
            &t,
        ))
        .when(!info.token.is_empty(), |r| {
            r.child(copy_button("token", "Copy", info.token.clone()))
        });
    let network_row = token_row("Let devices on my network connect", &t).child(
        switch(
            "devices-network",
            "Let devices on my network connect",
            network,
            &t,
        )
        .on_click(cx.listener(move |d, _, _, cx| d.set_network(!network, cx))),
    );
    let restart = info.restart_needed.then(|| {
        // A banner like the server's error under it, edge to edge in the section's box.
        Alert::warning(
            "devices-restart",
            "Restart Patchwork for the network setting to take effect.",
        )
        .banner()
        .small()
        .px_4()
        .border_0()
        .text_size(px(fs_sm()))
    });
    let server_error = info.error.clone().map(|e| {
        // A banner, so it runs edge to edge like the rows above it in the section's box.
        Alert::error(
            "devices-server-error",
            format!("The server is not running: {e}"),
        )
        .banner()
        .small()
        .px_4()
        .border_0()
        .text_size(px(fs_sm()))
    });
    let this_computer = Section::new("This computer")
        .child(address_row)
        .child(token_row_el)
        .child(network_row)
        .children(restart)
        .children(server_error);

    // Pair a device.
    let code = d.devices.code.clone();
    let qr = match (&code, &d.devices.qr) {
        _ if !network => qr_placeholder("Turn on network access to pair a device.", &t),
        // The server still listens only on this computer, so a phone could not reach the code.
        _ if info.restart_needed => qr_placeholder(
            "Restart Patchwork so devices on your network can reach it.",
            &t,
        ),
        (Some(_), Some(modules)) => qr_code(modules, &t),
        (Some(_), None) => qr_placeholder("The link is too long to draw. Copy it instead.", &t),
        (None, _) => qr_placeholder("Make a pairing code to show its QR code.", &t),
    };
    let addresses: Vec<_> = info
        .urls
        .iter()
        .enumerate()
        .map(|(i, url)| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(code_text(url.clone(), &t)))
                .child(copy_button(&format!("url-{i}"), "Copy", url.clone()))
        })
        .collect();
    let pairing = d.devices.pairing;
    let make = patchwork_design_theme::action_button("devices-make-code")
        .with_variant(if code.is_some() {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Primary
        })
        .disabled(pairing)
        .accessibility_label("Make a pairing code")
        .flex_none()
        .loading(pairing)
        .label(if code.is_some() {
            "Make a new code"
        } else {
            "Make a pairing code"
        })
        .when(!pairing, |b| {
            b.on_click(cx.listener(|d, _, _, cx| d.make_code(cx)))
        });
    let shown_code = code.as_ref().map(|c| {
        div()
            .flex()
            .items_baseline()
            .gap_2p5()
            .child(
                div()
                    .id("devices-code")
                    .role(Role::Status)
                    .aria_label(format!("Pairing code {}", c.code))
                    .rounded(px(radius()))
                    .bg(t.bg_selected_muted)
                    .px_2p5()
                    .py_1()
                    .font_family(font_mono())
                    .text_size(px(fs_xl()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(c.code.clone()),
            )
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_subtle)
                    // The countdown ticks in place.
                    .font_features(tabular_figures())
                    .child(format!("expires in {}", time_left(c.expires_at_ms))),
            )
    });
    let copy_link = code
        .as_ref()
        .map(|c| copy_button("link", "Copy link", c.link.clone()));
    let pair = Section::new("Pair a device").child(
        div().flex().gap_4().p_4().child(qr).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_3()
                .when(!addresses.is_empty(), |col| {
                    col.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_subtle)
                                    .child("Addresses"),
                            )
                            .children(addresses),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(make)
                        .children(copy_link),
                )
                .children(shown_code),
        ),
    );

    // Paired devices.
    let confirm = d.devices.confirm.clone();
    let rows: Vec<AnyElement> = match &d.devices.devices {
        // Shaped like the device rows that replace them, so the card keeps its height.
        None => (0..2).map(device_skeleton).collect(),
        Some(list) if list.is_empty() => {
            vec![empty_described("No devices yet", "Pair one above", &t).into_any_element()]
        }
        Some(list) => list
            .iter()
            .map(|device| {
                let sure = confirm.as_deref() == Some(device.id.as_str());
                let id = device.id.clone();
                described_token_row(
                    device.id.clone(),
                    device.name.clone(),
                    described(device),
                    &t,
                )
                .child(
                    patchwork_design_theme::action_button(SharedString::from(format!(
                        "devices-revoke-{}",
                        device.id
                    )))
                    .accessibility_label(format!("Revoke {}", device.name))
                    .danger()
                    .label(if sure { "Revoke?" } else { "Revoke" })
                    .on_click(cx.listener(move |d, _, _, cx| {
                        if sure {
                            d.revoke(id.clone(), cx);
                        } else {
                            d.devices.confirm = Some(id.clone());
                            cx.notify();
                        }
                    })),
                )
                .into_any_element()
            })
            .collect(),
    };
    let paired = Section::new("Paired devices").children(rows);

    div()
        .flex()
        .flex_col()
        .children(
            d.devices
                .error
                .clone()
                .map(|e| alert("devices-error", e).pt_0().pb_3()),
        )
        .child(this_computer)
        .child(pair)
        .child(paired)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use patchwork_client::local::server::Device;
    use patchwork_model::capability::{Capabilities, CapabilityVersion, Features};
    use patchwork_model::device::DeviceAbout;

    use super::described;

    fn phone(about: DeviceAbout, capabilities: Option<Capabilities>) -> Device {
        Device {
            id: "d1".into(),
            name: "Android phone".into(),
            platform: "android".into(),
            scopes: Vec::new(),
            created_at_ms: 0,
            last_seen_ms: None,
            about,
            capabilities,
        }
    }

    #[test]
    fn a_device_shows_what_it_said_it_is() {
        let about = DeviceAbout {
            model: Some("Samsung SM-S926U".into()),
            os: Some("Android 16".into()),
            app_version: Some("26.12.0".into()),
        };
        assert_eq!(
            described(&phone(about, None)),
            "Samsung SM-S926U · Android 16 · Patchwork 26.12.0"
        );
    }

    #[test]
    fn a_device_that_said_nothing_shows_its_system() {
        assert_eq!(described(&phone(DeviceAbout::default(), None)), "Android");
    }

    #[test]
    fn a_device_with_persisted_capabilities_shows_feature_count_or_incompatibility() {
        let current = described(&phone(
            DeviceAbout::default(),
            Some(Capabilities::current()),
        ));
        assert!(current.contains("v1"));
        assert!(current.contains("features"));

        let legacy = described(&phone(DeviceAbout::default(), Some(Capabilities::LEGACY)));
        assert!(legacy.contains("Outdated"));

        let future = described(&phone(
            DeviceAbout::default(),
            Some(Capabilities {
                current: CapabilityVersion(5),
                min: CapabilityVersion(4),
                features: Features::ALL_CURRENT,
            }),
        ));
        assert!(future.contains("Newer app"));
    }
}
