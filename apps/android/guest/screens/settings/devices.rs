use std::rc::Rc;

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, Session};
use patchwork_ui::{Theme, fs_md, fs_sm, theme};
use crate::shared::time::now_ms;
use crate::shared::{Haptic, compat, haptic, install};
use patchwork_protocol::devices::Device;

use super::kit::{group, icon_badge, item, note, text_button};
use super::status::{device_icon, device_lines, explain};
use crate::shell::{Confirm, Menu, MenuItem, Shell};
use crate::ui::{Cx, Ui as _, row, text};

pub(super) fn view(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let session = Session::get(cx);
    let devices = &session.devices;
    let now = now_ms();
    let mut rows: Vec<Element> = devices
        .list
        .iter()
        .map(|device| {
            let this = session.connection.is_this_device(device);
            device_row(device, this, now, t)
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
        group("This phone", vec![this_phone(t)], t),
    ]
}

fn device_row(device: &Device, this: bool, now: u64, t: &Theme) -> Element {
    let lines = device_lines(device, now)
        .into_iter()
        .map(|line| (line, t.text_muted))
        .collect();
    let trailing = if this {
        text("This phone").size(fs_sm()).fg(t.text_muted)
    } else {
        let id = device.id.clone();
        let name = device.name.clone();
        text_button("Unpair", t.danger, t)
            .label(&format!("Unpair {}", device.name))
            .tap(move |shell, cx| unpair(shell, id.clone(), &name, cx))
    };
    item(
        device_icon(&device.platform),
        &device.name,
        lines,
        vec![trailing],
        t,
    )
    .with_key(format!("device-{}", device.id))
}

fn unpair(shell: &mut Shell, id: String, name: &str, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    let Some(gap) = compat::check("unpair other devices", Features::DEVICES, cx) else {
        shell.show_confirm(
            Confirm {
                title: format!("Unpair {name}?"),
                message: Some(format!(
                    "{name} stops reaching this Patchwork at once. To use it again, pair it with a new code."
                )),
                action: "Unpair".to_string(),
                danger: true,
                act: Rc::new(move |_, cx| {
                    haptic(Haptic::Confirm, cx);
                    Session::unpair_device(id.clone(), cx);
                }),
            },
            cx,
        );
        return;
    };
    match gap.update {
        Some(release) => {
            let version = release.version.clone();
            shell.show_menu(
                Menu {
                    title: Some(gap.note),
                    items: vec![MenuItem::new(
                        format!("Update to {version}"),
                        move |_, cx| install::start(&release, cx),
                    )],
                },
                cx,
            );
        }
        None => shell.toast(gap.note, None, cx),
    }
}

fn this_phone(t: &Theme) -> Element {
    row()
        .min_h(60.0)
        .pad_h(16.0)
        .pad_v(12.0)
        .gap(14.0)
        .align("center")
        .label("Unpair this phone")
        .with_child(icon_badge("plugs", t.danger, t.danger_soft))
        .with_child(text("Unpair this phone").size(fs_md()).fg(t.danger))
        .press(t.bg_hover)
        .tap(|shell, cx| {
            haptic(Haptic::VirtualKey, cx);
            shell.show_confirm(
                Confirm {
                    title: "Unpair this phone?".to_string(),
                    message: Some(
                        "This phone forgets the Patchwork, and the Patchwork stops letting it in. To use it again, pair with a new code."
                            .to_string(),
                    ),
                    action: "Unpair".to_string(),
                    danger: true,
                    act: Rc::new(|_, cx| {
                        haptic(Haptic::Confirm, cx);
                        Session::unpair(cx);
                    }),
                },
                cx,
            );
        })
}
