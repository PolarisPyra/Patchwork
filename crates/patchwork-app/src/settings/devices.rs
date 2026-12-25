//! Settings → Devices: the server inside the app that phones and other computers reach, how to
//! pair one, and the devices already paired.
//!
//! Every call to the server's API may touch disk, so each runs off the UI thread through
//! [`SettingsDialog::run`], and the page draws what came back.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, Bounds, BoxShadow, Corners, Div, Entity, Focusable as _, FontWeight, Hsla,
    KeyDownEvent, Pixels, Role, SharedString, Window, canvas, div, img, point, prelude::*, px,
    size,
};
use patchwork_client::local::server::{
    Device, PairCode, ServerInfo, custom_interface_id, normalize_custom_url, pair_link_for,
    qr_logo_space, qr_modules,
};
use patchwork_domain::capability::{Capabilities, Compatibility};
use patchwork_ui::editor::{Input, InputEvent, TextArea};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{
    Clipboard, Theme, Toast, font_mono, fs_sm, fs_xl, fs_xs, push_toast, radius, switch,
    tabular_figures, text_tooltip, theme,
};
use quilt::Alert;
use quilt::Disableable as _;
use quilt::Sizable as _;
use quilt::Skeleton;
use quilt::button::{ButtonVariant, ButtonVariants as _};
use quilt::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};

use crate::settings::SettingsDialog;
use crate::settings::controls::{
    RadioItem, RadioSet, Section, alert, described_token_row, empty_described, radio, token_row,
};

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
/// followed by the network it paired over and its capability/compatibility status when reported.
fn described(device: &Device) -> String {
    let mut parts = vec![
        device
            .about
            .summary()
            .unwrap_or_else(|| platform_name(&device.platform)),
    ];
    if let Some(network) = device
        .network
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        parts.push(network.to_string());
    }
    if let Some(caps) = device.capabilities {
        let status = match Capabilities::current().check(caps) {
            Compatibility::Compatible => {
                let features = caps.effective_features().count();
                if features > 0 {
                    format!("v{} · {features} features", caps.current)
                } else {
                    format!("v{}", caps.current)
                }
            }
            Compatibility::PeerTooOld { .. } => {
                format!("Outdated (v{}) · update app", caps.current)
            }
            Compatibility::LocalTooOld { .. } => {
                format!("Newer app (v{}) · update Patchwork", caps.current)
            }
        };
        parts.push(status);
    }
    parts.join(" · ")
}

/// The Phosphor icon representing a paired device's platform.
fn device_icon(platform: &str) -> IconName {
    match platform {
        "android" | "ios" => IconName::DeviceMobile,
        "web" => IconName::Globe,
        "linux" | "macos" | "darwin" | "windows" | "win32" => IconName::Laptop,
        _ => IconName::Devices,
    }
}

/// Paired devices whose recorded pairing URL matches `url`.
fn linked_devices<'a>(devices: &'a [Device], url: &str) -> Vec<&'a Device> {
    let target = url.trim().trim_end_matches('/');
    devices
        .iter()
        .filter(|device| {
            device
                .network_url
                .as_deref()
                .map(|u| u.trim().trim_end_matches('/'))
                .is_some_and(|u| u.eq_ignore_ascii_case(target))
        })
        .collect()
}

/// Compact muted line tucked beneath a network row showing the paired devices linked to it.
fn linked_devices_line(linked: &[&Device], t: &Theme) -> Option<Div> {
    if linked.is_empty() {
        return None;
    }
    let shown = linked.len().min(2);
    let extra = linked.len().saturating_sub(shown);
    let mut row = div()
        .pl(px(22.))
        .min_w_0()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(px(fs_xs()))
        .text_color(t.text_subtle);
    for (idx, device) in linked.iter().take(shown).enumerate() {
        if idx > 0 {
            row = row.child(div().flex_none().child("·"));
        }
        row = row.child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex_none()
                        .child(icon(device_icon(&device.platform), 12.)),
                )
                .child(div().min_w_0().truncate().child(device.name.clone())),
        );
    }
    if extra > 0 {
        row = row
            .child(div().flex_none().child("·"))
            .child(div().flex_none().child(format!("+{extra} more")));
    }
    Some(row)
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

/// How long the admin token stays unblurred after clicking it to copy.
const TOKEN_REVEAL_MS: u64 = 2500;

/// What the Devices page knows of the server and its devices.
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent UI state flags for the Devices settings page"
)]
pub struct DevicesState {
    /// Whether the first read has been asked for.
    started: bool,
    /// Whether saved interface preferences have been hydrated from the first `ServerInfo`.
    prefs_loaded: bool,
    info: Option<ServerInfo>,
    /// Selected interface identifier (`NetworkAddress.id`) or [`custom_interface_id`].
    selected_id: Option<String>,
    /// Saved custom pairing base URLs (for `MagicDNS`, reverse proxies, or port forwarding).
    custom_urls: Vec<String>,
    /// Active inline editor when adding a new custom address; `None` while collapsed.
    custom_editor: Option<Entity<TextArea>>,
    /// Whether the admin token is temporarily unblurred after clicking to copy.
    token_revealed: bool,
    /// Generation counter so a newer click supersedes an earlier re-blur timer.
    token_reveal_gen: u64,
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

impl DevicesState {
    /// The pairing base URL currently selected, or `None` when no network interface or custom
    /// address is available.
    fn effective_url(&self, info: &ServerInfo) -> Option<String> {
        if let Some(id) = self.selected_id.as_deref() {
            if let Some(url) = self
                .custom_urls
                .iter()
                .find(|url| custom_interface_id(url) == id)
            {
                return Some(url.clone());
            }
            if let Some(iface) = info.interfaces.iter().find(|iface| iface.id == id) {
                return Some(iface.url.clone());
            }
        }
        info.interfaces
            .first()
            .map(|iface| iface.url.clone())
            .or_else(|| self.custom_urls.first().cloned())
    }
}

impl SettingsDialog {
    /// Hydrates saved network preferences on the first load, keeps the chosen interface valid
    /// across refreshes, and updates any active pairing code link and QR code if its base URL
    /// changed.
    fn sync_selected_interface(&mut self, info: &ServerInfo) {
        if !self.devices.prefs_loaded {
            self.devices.prefs_loaded = true;
            self.devices.custom_urls.clone_from(&info.custom_urls);
            self.devices
                .selected_id
                .clone_from(&info.preferred_interface);
        }
        let matched_custom = self.devices.selected_id.as_deref().is_some_and(|id| {
            self.devices
                .custom_urls
                .iter()
                .any(|url| custom_interface_id(url) == id)
        });
        if !matched_custom {
            let matched = self
                .devices
                .selected_id
                .as_deref()
                .is_some_and(|id| info.interfaces.iter().any(|iface| iface.id == id));
            if !matched {
                self.devices.selected_id = info
                    .interfaces
                    .first()
                    .map(|iface| iface.id.clone())
                    .or_else(|| {
                        self.devices
                            .custom_urls
                            .first()
                            .map(|url| custom_interface_id(url))
                    });
            }
        }
        self.refresh_active_code(info);
    }

    /// Rebuilds the active pairing code's link and QR code to match the selected network URL,
    /// returning `(code, base_url)` when updated so the stored fallback network can be synced.
    fn refresh_active_code(&mut self, info: &ServerInfo) -> Option<(String, String)> {
        let base = self.devices.effective_url(info)?;
        if let Some(code) = &mut self.devices.code {
            let expected = pair_link_for(&base, &code.code);
            if code.link != expected {
                code.link = expected;
                self.devices.qr = qr_modules(&code.link);
                return Some((code.code.clone(), base));
            }
        }
        None
    }

    /// Switches the network interface (or saved custom address) used for pairing, persists the
    /// choice, and immediately updates any active pairing code's link and QR code.
    fn select_interface(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.devices.selected_id.as_deref() == Some(id) {
            return;
        }
        self.devices.selected_id = Some(id.to_string());
        let updated_code = self
            .devices
            .info
            .clone()
            .and_then(|info| self.refresh_active_code(&info));
        let core = Arc::clone(&self.core);
        let save_id = id.to_string();
        cx.background_spawn(async move {
            let _ = core.set_pair_interface(&save_id);
            if let Some((code, base_url)) = updated_code {
                let _ = core.set_pair_code_network(&code, &base_url);
            }
        })
        .detach();
        cx.notify();
    }

    /// Turns the `Custom address` row into a focused inline text field.
    fn start_custom_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(existing) = &self.devices.custom_editor {
            let focus = existing.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            return;
        }
        let field = cx.new(|cx| TextArea::input(cx).placeholder("https://my-pc.tailnet.ts.net"));
        cx.subscribe_in(
            &field,
            window,
            |d, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => d.add_custom_address(window, cx),
                InputEvent::Change => cx.notify(),
            },
        )
        .detach();
        let focus = field.read(cx).focus_handle(cx);
        let check = field.clone();
        cx.on_blur(&focus, window, move |d, _, cx| {
            // Collapse only when the draft is empty so clicking "Add address" never drops it.
            if check.read(cx).value().trim().is_empty() {
                d.devices.custom_editor = None;
                cx.notify();
            }
        })
        .detach();
        window.focus(&focus, cx);
        self.devices.custom_editor = Some(field);
        cx.notify();
    }

    /// Collapses the inline custom address field without adding anything.
    fn cancel_custom_address(&mut self, cx: &mut Context<Self>) {
        if self.devices.custom_editor.take().is_some() {
            cx.notify();
        }
    }

    /// Adds the valid URL in the inline custom address field to the saved list, selects it, and
    /// collapses the field.
    fn add_custom_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.devices.custom_editor.as_ref() else {
            return;
        };
        let Some(url) = normalize_custom_url(field.read(cx).value()) else {
            return;
        };
        let added = !self.devices.custom_urls.contains(&url);
        if added {
            self.devices.custom_urls.push(url.clone());
            let core = Arc::clone(&self.core);
            let save_urls = self.devices.custom_urls.clone();
            cx.background_spawn(async move {
                let _ = core.set_pair_custom_urls(&save_urls);
            })
            .detach();
        }
        self.devices.custom_editor = None;
        let id = custom_interface_id(&url);
        self.select_interface(&id, cx);
        if added {
            push_toast(Toast::new("Address added"), window, cx);
        }
    }

    /// Removes a saved custom pairing address, falling back to the default interface if it was
    /// selected.
    fn remove_custom_address(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.devices.custom_urls.len();
        self.devices.custom_urls.retain(|u| u != url);
        if self.devices.custom_urls.len() == before {
            return;
        }
        let core = Arc::clone(&self.core);
        let save_urls = self.devices.custom_urls.clone();
        cx.background_spawn(async move {
            let _ = core.set_pair_custom_urls(&save_urls);
        })
        .detach();
        let removed_id = custom_interface_id(url);
        if self.devices.selected_id.as_deref() == Some(removed_id.as_str()) {
            let fallback = self
                .devices
                .info
                .as_ref()
                .and_then(|info| info.interfaces.first().map(|iface| iface.id.clone()))
                .or_else(|| {
                    self.devices
                        .custom_urls
                        .first()
                        .map(|u| custom_interface_id(u))
                });
            if let Some(next_id) = fallback {
                self.select_interface(&next_id, cx);
            } else {
                self.devices.selected_id = None;
                let core = Arc::clone(&self.core);
                cx.background_spawn(async move {
                    let _ = core.set_pair_interface("");
                })
                .detach();
            }
        }
        push_toast(Toast::new("Address removed"), window, cx);
        cx.notify();
    }

    /// Copies the admin token, briefly clears its Gaussian blur, and restores the blur after
    /// [`TOKEN_REVEAL_MS`].
    fn reveal_and_copy_token(
        &mut self,
        token: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        patchwork_clipboard::write_text(token, cx);
        push_toast(Toast::new("Token copied"), window, cx);
        self.devices.token_revealed = true;
        self.devices.token_reveal_gen = self.devices.token_reveal_gen.wrapping_add(1);
        let generation = self.devices.token_reveal_gen;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(TOKEN_REVEAL_MS))
                .await;
            let _ = this.update(cx, |d, cx| {
                if d.devices.token_reveal_gen == generation {
                    d.devices.token_revealed = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reads the server's addresses and the paired devices again.
    fn load_devices(&mut self, cx: &mut Context<Self>) {
        self.devices.started = true;
        let core = Arc::clone(&self.core);
        self.run(
            move || (core.server_info(), core.devices()),
            |d, (info, devices), _| {
                d.sync_selected_interface(&info);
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
        let Some(info) = self.devices.info.as_ref() else {
            return;
        };
        let Some(selected) = self.devices.effective_url(info) else {
            return;
        };
        self.devices.pairing = true;
        self.devices.error = None;
        let core = Arc::clone(&self.core);
        self.run(
            move || {
                core.pair_start_for(None, Some(&selected)).map(|code| {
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
        if !on {
            self.devices.code = None;
            self.devices.qr = None;
        }
        let core = Arc::clone(&self.core);
        self.run(
            move || core.set_server_network(on).map(|()| core.server_info()),
            |d, out, _| match out {
                Ok(info) => {
                    d.sync_selected_interface(&info);
                    d.devices.info = Some(info);
                }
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
                img(patchwork_ui::asset("logos/logo.svg"))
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

/// Paints a GPU Gaussian-blurred silhouette matching the exact width and character rhythm of
/// `token`, so the obscured value has soft feathered edges and causes no layout shift on reveal.
fn blurred_token_overlay(token: String, ink: Hsla) -> AnyElement {
    let mut color = ink;
    color.a *= 0.65;
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            if width <= 1. || height <= 1. {
                return;
            }
            let chars: Vec<char> = token.chars().collect();
            let approx_cell = (height * 0.56).max(5.5);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "visible character columns across a positive pixel width"
            )]
            let max_cols = ((width / approx_cell).floor() as usize).max(1);
            let cols = chars.len().clamp(1, max_cols);
            #[expect(clippy::cast_precision_loss, reason = "token column count is small")]
            let col_w = width / cols as f32;
            let stroke_w = (col_w * 0.72).max(2.5);
            let inset_x = (col_w - stroke_w) / 2.;
            let origin_x = f32::from(bounds.origin.x);
            let origin_y = f32::from(bounds.origin.y);

            for i in 0..cols {
                let ch = chars.get(i).copied().unwrap_or('a');
                let (h_frac, center_frac) = if ch.is_ascii_uppercase()
                    || ch.is_ascii_digit()
                    || matches!(ch, 'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 't')
                {
                    (0.56, 0.46)
                } else if matches!(ch, 'g' | 'j' | 'p' | 'q' | 'y') {
                    (0.50, 0.56)
                } else if matches!(ch, '-' | '_' | '.') {
                    (0.24, 0.56)
                } else {
                    (0.42, 0.52)
                };
                let stroke_h = (height * h_frac).max(3.);
                #[expect(clippy::cast_precision_loss, reason = "character index is small")]
                let x = origin_x + i as f32 * col_w + inset_x;
                let y = origin_y + height * center_frac - stroke_h / 2.;
                let place = Bounds::new(point(px(x), px(y)), size(px(stroke_w), px(stroke_h)));
                let shadow = BoxShadow {
                    color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(4.0),
                    spread_radius: px(0.5),
                    inset: false,
                };
                window.paint_drop_shadows(
                    place,
                    Corners::all(place.size.height / 2.),
                    std::slice::from_ref(&shadow),
                );
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Builds a right-click context menu that copies `url` to the clipboard with a confirmation toast.
fn copy_url_menu(
    url: String,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu {
    move |menu, _, _| {
        let url = url.clone();
        menu.item(
            PopupMenuItem::new("Copy")
                .icon(IconName::Copy)
                .on_click(move |_, window, cx| {
                    patchwork_clipboard::write_text(url.clone(), cx);
                    push_toast(Toast::new("Address copied"), window, cx);
                }),
        )
    }
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    if !d.devices.started {
        d.load_devices(cx);
    }
    let info = d.devices.info.clone().unwrap_or_default();
    let reading = d.devices.info.is_none();
    let network = info.network;

    // This computer.
    let address_value = if info.address.is_empty() {
        code_text(if reading { "…" } else { "Not running" }, &t).into_any_element()
    } else {
        let addr = info.address.clone();
        div()
            .id("devices-address")
            .role(Role::Button)
            .aria_label("Copy address")
            .min_w_0()
            .max_w(px(260.))
            .cursor_pointer()
            .text_color(t.text_muted)
            .hover(move |s| s.text_color(t.text))
            .tooltip(text_tooltip("Click to copy"))
            .on_click(move |_, window, cx| {
                patchwork_clipboard::write_text(addr.clone(), cx);
                push_toast(Toast::new("Address copied"), window, cx);
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(font_mono())
                    .text_size(px(fs_xs()))
                    .child(info.address.clone()),
            )
            .into_any_element()
    };
    let address_row = token_row("Address", &t).child(address_value);

    // Token fits tightly to its own width on the right, covered by a Gaussian blur until clicked;
    // clicking copies it, briefly clears the blur, and then re-blurs automatically.
    let token_revealed = d.devices.token_revealed;
    let token_value = if info.token.is_empty() {
        code_text(if reading { "…" } else { "Not running" }, &t).into_any_element()
    } else {
        let token = info.token.clone();
        let tip = if token_revealed {
            "Click to copy"
        } else {
            "Click to reveal and copy"
        };
        let blur_overlay =
            (!token_revealed).then(|| blurred_token_overlay(token.clone(), t.text_muted));
        div()
            .id("devices-token")
            .role(Role::Button)
            .aria_label("Copy token")
            .relative()
            .min_w_0()
            .max_w(px(340.))
            .cursor_pointer()
            .text_color(t.text_muted)
            .hover(move |s| s.text_color(t.text))
            .tooltip(text_tooltip(tip))
            .on_click(cx.listener(move |d, _, window, cx| {
                d.reveal_and_copy_token(token.clone(), window, cx);
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(font_mono())
                    .text_size(px(fs_xs()))
                    .when(!token_revealed, |el| el.opacity(0.))
                    .child(info.token.clone()),
            )
            .children(blur_overlay)
            .into_any_element()
    };
    let token_row_el = token_row("Token", &t).child(token_value);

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
    let effective_url = d.devices.effective_url(&info);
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

    let selected_id = d.devices.selected_id.clone().or_else(|| {
        info.interfaces
            .first()
            .map(|iface| iface.id.clone())
            .or_else(|| {
                d.devices
                    .custom_urls
                    .first()
                    .map(|url| custom_interface_id(url))
            })
    });
    let custom_urls = d.devices.custom_urls.clone();
    let custom_editor = d.devices.custom_editor.clone();
    let custom_draft_valid = custom_editor
        .as_ref()
        .and_then(|field| normalize_custom_url(field.read(cx).value()));

    let network_picker = (network && !info.restart_needed).then(|| {
        let header = div()
            .text_size(px(fs_sm()))
            .text_color(t.text_subtle)
            .child("Network");

        let paired_list = d.devices.devices.as_deref().unwrap_or(&[]);
        let mut items: Vec<RadioItem> = info
            .interfaces
            .iter()
            .enumerate()
            .map(|(i, iface)| {
                let checked = selected_id.as_deref() == Some(iface.id.as_str());
                let pick_id = iface.id.clone();
                let copy_url = iface.url.clone();
                let name = iface.name.clone();
                let url_label = iface.url.clone();
                let linked = linked_devices(paired_list, &iface.url);
                let linked_row = linked_devices_line(&linked, &t);
                let aria = if linked.is_empty() {
                    format!("{name} {url_label}")
                } else {
                    let names: Vec<&str> = linked.iter().map(|dev| dev.name.as_str()).collect();
                    format!("{name} {url_label}, paired: {}", names.join(", "))
                };
                let choice = radio(
                    SharedString::from(format!("devices-net-{i}")),
                    aria,
                    checked,
                )
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .px_2()
                .py_1p5()
                .rounded(px(radius()))
                .when(checked, |r| r.bg(t.bg_selected_muted))
                .when(!checked, |r| r.hover(move |s| s.bg(t.bg_hover)))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(14.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(t.text)
                                .when(checked, |slot| slot.child(icon(IconName::Check, 13.))),
                        )
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(150.))
                                .truncate()
                                .text_size(px(fs_sm()))
                                .text_color(if checked { t.text } else { t.text_muted })
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_right()
                                .font_family(font_mono())
                                .text_size(px(fs_xs()))
                                .text_color(if checked { t.text_muted } else { t.text_subtle })
                                .child(url_label),
                        ),
                )
                .children(linked_row)
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.select_interface(&pick_id, cx);
                }));
                RadioItem::from(choice)
                    .wrap(move |r| r.context_menu(copy_url_menu(copy_url)).into_any_element())
            })
            .collect();

        let dialog_handle = cx.entity().downgrade();
        for (i, url) in custom_urls.iter().enumerate() {
            let pick_id = custom_interface_id(url);
            let checked = selected_id.as_deref() == Some(pick_id.as_str());
            let copy_url = url.clone();
            let remove_url = url.clone();
            let dialog = dialog_handle.clone();
            let linked = linked_devices(paired_list, url);
            let linked_row = linked_devices_line(&linked, &t);
            let aria = if linked.is_empty() {
                format!("Custom {url}")
            } else {
                let names: Vec<&str> = linked.iter().map(|dev| dev.name.as_str()).collect();
                format!("Custom {url}, paired: {}", names.join(", "))
            };
            let choice = radio(
                SharedString::from(format!("devices-custom-{i}")),
                aria,
                checked,
            )
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1p5()
            .rounded(px(radius()))
            .when(checked, |r| r.bg(t.bg_selected_muted))
            .when(!checked, |r| r.hover(move |s| s.bg(t.bg_hover)))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(14.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(t.text)
                            .when(checked, |slot| slot.child(icon(IconName::Check, 13.))),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(fs_sm()))
                            .text_color(if checked { t.text } else { t.text_muted })
                            .child("Custom"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .font_family(font_mono())
                            .text_size(px(fs_xs()))
                            .text_color(if checked { t.text_muted } else { t.text_subtle })
                            .child(url.clone()),
                    ),
            )
            .children(linked_row)
            .on_click(cx.listener(move |d, _, _, cx| {
                d.select_interface(&pick_id, cx);
            }));
            items.push(RadioItem::from(choice).wrap(move |r| {
                let copy_url = copy_url.clone();
                let remove_url = remove_url.clone();
                let dialog = dialog.clone();
                r.context_menu(move |menu, _, _| {
                    let copy_url = copy_url.clone();
                    let remove_url = remove_url.clone();
                    let dialog = dialog.clone();
                    menu.item(PopupMenuItem::new("Copy").icon(IconName::Copy).on_click(
                        move |_, window, cx| {
                            patchwork_clipboard::write_text(copy_url.clone(), cx);
                            push_toast(Toast::new("Address copied"), window, cx);
                        },
                    ))
                    .item(
                        PopupMenuItem::new("Remove").icon(IconName::Trash).on_click(
                            move |_, window, cx| {
                                let _ = dialog.update(cx, |d, cx| {
                                    d.remove_custom_address(&remove_url, window, cx);
                                });
                            },
                        ),
                    )
                })
                .into_any_element()
            }));
        }

        // Inline custom address trigger that morphs smoothly into a blended mono input on click.
        let custom_row: AnyElement = if let Some(field) = custom_editor.as_ref() {
            let focused = field.read(cx).focus_handle(cx).is_focused(window);
            let icon_color = if custom_draft_valid.is_some() {
                t.text
            } else {
                t.text_subtle
            };
            div()
                .id("devices-custom-input-row")
                .w_full()
                .min_w_0()
                .min_h_7()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_0p5()
                .rounded(px(radius()))
                .bg(t.bg_input)
                .border_1()
                .border_color(if focused { t.border_strong } else { t.border })
                .on_key_down(cx.listener(|d, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        d.cancel_custom_address(cx);
                    }
                }))
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(icon_color)
                        .child(icon(IconName::Plus, 13.)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(font_mono())
                        .text_size(px(fs_xs()))
                        .child(
                            Input::new(field)
                                .appearance(false)
                                .small()
                                .aria_label("Custom address"),
                        ),
                )
                .child(
                    patchwork_ui::button("devices-custom-cancel")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .accessibility_label("Cancel")
                        .tooltip("Cancel")
                        .on_click(cx.listener(|d, _, _, cx| d.cancel_custom_address(cx))),
                )
                .into_any_element()
        } else {
            div()
                .id("devices-net-custom")
                .role(Role::Button)
                .aria_label("Custom address")
                .cursor_pointer()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded(px(radius()))
                .text_color(t.text_muted)
                .hover(move |s| s.bg(t.bg_hover).text_color(t.text))
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(IconName::Plus, 13.)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(fs_sm()))
                        .child("Custom address"),
                )
                .on_click(cx.listener(|d, _, window, cx| {
                    d.start_custom_address(window, cx);
                }))
                .into_any_element()
        };

        let body = if reading && info.interfaces.is_empty() && custom_urls.is_empty() {
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("Checking networks…")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .when(!items.is_empty(), |col| {
                    col.child(
                        RadioSet::new("devices-networks", "Network")
                            .flex()
                            .flex_col()
                            .gap_1()
                            .items(items),
                    )
                })
                .child(custom_row)
                .into_any_element()
        };

        div().flex().flex_col().gap_1p5().child(header).child(body)
    });

    let pairing = d.devices.pairing;
    let can_pair = !pairing && network && !info.restart_needed && effective_url.is_some();
    let add_address =
        (network && !info.restart_needed && custom_draft_valid.is_some()).then(|| {
            patchwork_ui::action_button("devices-add-address")
                .with_variant(ButtonVariant::Secondary)
                .accessibility_label("Add address")
                .flex_none()
                .label("Add address")
                .on_click(cx.listener(|d, _, window, cx| d.add_custom_address(window, cx)))
        });
    let make = patchwork_ui::action_button("devices-make-code")
        .with_variant(if code.is_some() {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Primary
        })
        .disabled(!can_pair)
        .accessibility_label("Make a pairing code")
        .flex_none()
        .loading(pairing)
        .label(if code.is_some() {
            "Make a new code"
        } else {
            "Make a pairing code"
        })
        .when(can_pair, |b| {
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
    let refresh_networks = (network && !info.restart_needed).then(|| {
        patchwork_ui::icon_button(
            "devices-refresh-networks",
            IconName::ArrowClockwise,
            "Refresh networks",
            false,
            cx,
        )
        .tooltip("Refresh networks")
        .on_click(cx.listener(|d, _, _, cx| d.load_devices(cx)))
    });
    let mut pair = Section::new("Pair a device");
    if let Some(refresh) = refresh_networks {
        pair = pair.action(refresh);
    }
    let pair = pair.child(
        div().flex().gap_4().p_4().child(qr).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(network_picker)
                        .children(shown_code),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .children(copy_link)
                        .children(add_address)
                        .child(make),
                ),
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
                    patchwork_ui::action_button(SharedString::from(format!(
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
