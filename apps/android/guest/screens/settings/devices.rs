//! Settings' paired devices: every device the Patchwork lets in, and unpairing them.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, Session};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};
use patchwork_mobile::shared::time::now_ms;
use patchwork_mobile::shared::{Haptic, haptic, install};
use patchwork_protocol::devices::Device;

use super::kit::{group, item, note, small_button, text_button};
use super::status::{device_icon, device_lines, explain, gap};
use super::{Confirm, ask};
use crate::shell::{Menu, MenuItem, Shell};
use crate::ui::{Cx, Ui as _, col, icon, row, text};

/// The page's sections, top to bottom.
pub(super) fn view(confirm: &Confirm, cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let session = Session::get(cx);
    let devices = &session.devices;
    let now = now_ms();
    let mut rows: Vec<Element> = devices
        .list
        .iter()
        .map(|device| {
            let this = session.connection.is_this_device(device);
            device_row(device, this, confirm, now, t)
        })
        .collect();
    if rows.is_empty() {
        let (words, ink) = match &devices.error {
            Some(error) => (explain(error), t.danger),
            None if devices.loaded => ("No devices are paired".to_string(), t.text_muted),
            None => ("Loading devices".to_string(), t.text_muted),
        };
        rows.push(note(words, ink));
    } else if let Some(error) = &devices.error {
        rows.push(note(explain(error), t.danger));
    }
    vec![
        group("Devices on this Patchwork", rows, t),
        group("This phone", vec![this_phone(confirm, t)], t),
    ]
}

/// A paired device, and Unpair or its confirmation.
fn device_row(device: &Device, this: bool, confirm: &Confirm, now: u64, t: &Theme) -> Element {
    let lines = device_lines(device, now)
        .into_iter()
        .map(|line| (line, t.text_muted))
        .collect();
    let trailing = if this {
        text("This phone").size(fs_sm()).fg(t.text_muted)
    } else {
        let id = device.id.clone();
        text_button("Unpair", t.danger, t).tap(move |shell, cx| unpair(shell, id.clone(), cx))
    };
    let row_ = item(
        device_icon(&device.platform),
        &device.name,
        lines,
        vec![trailing],
        t,
    );
    let mut wrap = col()
        .with_key(format!("device-{}", device.id))
        .with_child(row_);
    if *confirm == Confirm::Device(device.id.clone()) {
        let id = device.id.clone();
        wrap = wrap.with_child(confirmation(
            format!(
                "{} stops reaching this Patchwork at once. To use it again, pair it with a new code",
                device.name
            ),
            t,
            move |_, cx| {
                haptic(Haptic::Confirm, cx);
                Session::unpair_device(id.clone(), cx);
            },
        ));
    }
    wrap
}

/// Asks to unpair the device with `id`, once the Patchwork can.
fn unpair(shell: &mut Shell, id: String, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    let Some(gap) = gap("unpair other devices", Features::DEVICES, cx) else {
        ask(shell, Confirm::Device(id));
        return;
    };
    match gap.update {
        Some(release) => {
            let url = release.download_url.clone();
            shell.show_menu(Menu {
                title: Some(gap.note),
                items: vec![MenuItem::new(
                    "arrow-down",
                    format!("Update to {}", release.version),
                    move |_, cx| install::start(&url, cx),
                )],
            });
        }
        None => shell.toast(gap.note, None, cx),
    }
}

/// Unpairing this phone, and its confirmation.
fn this_phone(confirm: &Confirm, t: &Theme) -> Element {
    let button = row()
        .min_h(56.0)
        .pad_h(14.0)
        .gap(12.0)
        .align("center")
        .label("Unpair this phone")
        .with_child(icon("plugs", 20.0, t.danger))
        .with_child(text("Unpair this phone").size(fs_md()).fg(t.danger))
        .press(t.bg_hover)
        .tap(|shell, cx| {
            haptic(Haptic::VirtualKey, cx);
            ask(shell, Confirm::ThisPhone);
        });
    if *confirm != Confirm::ThisPhone {
        return button;
    }
    col().with_child(button).with_child(confirmation(
        "This phone forgets the Patchwork, and the Patchwork stops letting it in. To use it \
         again, pair with a new code"
            .to_string(),
        t,
        |_, cx| {
            haptic(Haptic::Confirm, cx);
            Session::unpair(cx);
        },
    ))
}

/// What unpairing does, in `words`, with Cancel and Unpair, which runs `act`.
fn confirmation(
    words: String,
    t: &Theme,
    act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
) -> Element {
    col()
        .pad_h(14.0)
        .pad_bottom(14.0)
        .gap(12.0)
        .with_child(text(words).size(fs_sm()).fg(t.text_muted))
        .with_child(
            row()
                .gap(8.0)
                .justify("end")
                .with_child(small_button("Cancel", false, t).tap(|shell, _| {
                    ask(shell, Confirm::Nothing);
                }))
                .with_child(text_button("Unpair", t.danger, t).tap(move |shell, cx| {
                    ask(shell, Confirm::Nothing);
                    act(shell, cx);
                })),
        )
}
