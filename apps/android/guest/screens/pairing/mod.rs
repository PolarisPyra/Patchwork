//! Pairing with a running Patchwork: its address and code, typed or scanned.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::{Element, ElementKind};
use patchwork_client::{Pairing, Session};
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xxl, radius_lg, theme};
use patchwork_mobile::scan::{self, pairing_link, read_code};
use patchwork_mobile::shared::{CONTROL_RADIUS, TOUCH};

use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, depth, icon, input, row, scroll, text};

/// How tall the camera's view stands.
const CAMERA_H: f32 = 320.0;

/// What the screen keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    address: String,
    code: String,
    /// Bumped to put `address` and `code` into their fields.
    seq: u64,
    /// The code field asks for the keyboard, as Enter on the address moves on to it.
    focus_code: bool,
    /// The scan of the QR code, while the camera is open.
    scan: Option<Scan>,
}

/// A scan of the pairing QR code; the camera runs while its view is shown.
#[derive(Debug, Default)]
struct Scan {
    /// How far the camera got.
    camera: Camera,
    /// A picture is being read for a code.
    reading: bool,
    /// A code was read that is not a pairing code.
    stray: bool,
    /// Bumped to make Java open the camera again.
    attempt: u64,
}

/// How far the camera got with opening.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Camera {
    /// Asked to open, no picture yet.
    #[default]
    Opening,
    /// It sent a picture, so it is running.
    Running,
    /// It could not be opened or was not allowed.
    Failed,
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.pairing;
    let session = Session::get(cx);
    let pairing = &session.connection.pairing;
    let connecting = matches!(pairing, Pairing::Connecting);
    let reason = match pairing {
        Pairing::Failed(reason) => Some(reason.clone()),
        Pairing::Unpaired => session.connection.error.clone(),
        Pairing::Connecting | Pairing::Connected(_) => None,
    };
    let (title, hint) = if state.scan.is_some() {
        (
            "Scan the pairing code",
            "On your computer, open Settings \u{203a} Devices, make a pairing code and hold the camera to it",
        )
    } else {
        (
            "Pair this phone",
            "On your computer, open Settings \u{203a} Devices and make a pairing code. Scan it, or type its address and code",
        )
    };
    let body = match &state.scan {
        Some(scan) => scan_view(scan, t),
        None => form(state, connecting, reason, t),
    };
    col().bg(t.bg_app).with_child(
        scroll().with_child(
            col()
                .pad_h(24.0)
                .pad_top(48.0)
                .pad_bottom(24.0)
                .with_child(text("Patchwork").size(fs_md()).fg(t.text_muted))
                .with_child(
                    col()
                        .pad_top(32.0)
                        .gap(8.0)
                        .with_child(text(title).size(fs_xxl()).bold().fg(t.text))
                        .with_child(text(hint).size(fs_sm()).fg(t.text_muted)),
                )
                .with_child(body),
        ),
    )
}

/// The typed form: Scan first, then the address, the code and Pair.
fn form(state: &State, connecting: bool, reason: Option<String>, t: &Theme) -> Element {
    let scan = button("Scan QR code", Some("qr-code"), true, t)
        .test_id("pairing_scan")
        .opacity(if connecting { 0.5 } else { 1.0 })
        .tap(|shell, cx| {
            if !matches!(Session::get(cx).connection.pairing, Pairing::Connecting) {
                start_scan(shell);
            }
        });
    let address = field(
        "Address",
        input(&state.address, state.seq)
            .test_id("pairing_address")
            .prop("placeholder", "http://192.168.1.20:7703")
            .prop("input", "uri")
            .prop("action", "next")
            .on_text(|shell, value, _| shell.screens.pairing.address = value)
            .on_submit(|shell, _| {
                shell.screens.pairing.focus_code = true;
                shell.refresh();
            }),
        t,
    );
    let code = field(
        "Pairing code",
        input(&state.code, state.seq)
            .test_id("pairing_code")
            .prop("input", "text")
            .prop("action", "go")
            .prop("focused", state.focus_code)
            .on_text(|shell, value, _| shell.screens.pairing.code = value)
            .on_focus(|shell, focused, _| {
                if !focused {
                    shell.screens.pairing.focus_code = false;
                }
            })
            .on_submit(pair),
        t,
    );
    let pair_button = button(
        if connecting { "Connecting" } else { "Pair" },
        None,
        false,
        t,
    )
    .test_id("pairing_pair")
    .tap(pair);
    col()
        .with_child(col().pad_top(32.0).with_child(scan))
        .with_child(
            col()
                .pad_top(24.0)
                .gap(16.0)
                .with_child(address)
                .with_child(code),
        )
        .with_child(
            col()
                .pad_top(24.0)
                .gap(12.0)
                .with_child(pair_button)
                .with_children(reason.map(|reason| {
                    text(reason)
                        .test_id("pairing_error")
                        .size(fs_sm())
                        .fg(t.danger)
                })),
        )
}

/// The camera's view, what it is doing when it shows nothing, and the way back to typing.
fn scan_view(scan: &Scan, t: &Theme) -> Element {
    let mut camera = depth()
        .fill_w()
        .h(CAMERA_H)
        .radius(radius_lg())
        .clip()
        .bg(t.bg_panel);
    let failed = scan.camera == Camera::Failed;
    if !failed {
        camera = camera.with_child(
            Element::new(ElementKind::Media)
                .with_key(format!("camera-{}", scan.attempt))
                .prop("src", "camera")
                .fill_w()
                .fill_h(),
        );
    }
    if scan.camera == Camera::Running {
        camera = camera.with_child(
            col()
                .absolute()
                .prop("top", 40.0_f32)
                .prop("left", 40.0_f32)
                .prop("right", 40.0_f32)
                .prop("bottom", 40.0_f32)
                .radius(12.0)
                .border(2.0, t.text_on_accent),
        );
    } else {
        let words = if failed {
            "Allow camera access to scan the code"
        } else {
            "Opening the camera"
        };
        let mut waiting = col()
            .absolute()
            .prop("top", 0.0_f32)
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32)
            .align("center")
            .justify("center")
            .gap(12.0)
            .pad(24.0)
            .with_child(
                text(words)
                    .size(fs_sm())
                    .fg(t.text_muted)
                    .prop("text_align", "center"),
            );
        if failed {
            waiting = waiting
                .with_child(
                    button("Allow camera", None, false, t)
                        .pad_h(16.0)
                        .tap(|shell, _| retry_camera(shell)),
                )
                .with_child(
                    plain_button("Open Android settings", t)
                        .tap(|_, _| loom_android::call("camera_settings", "")),
                );
        }
        camera = camera.with_child(waiting);
    }
    col()
        .pad_top(32.0)
        .gap(16.0)
        .with_child(camera)
        .with_children(scan.stray.then(|| {
            text("That QR code is not a Patchwork pairing code")
                .size(fs_sm())
                .fg(t.text_muted)
        }))
        .with_child(plain_button("Type the address instead", t).tap(|shell, _| end_scan(shell)))
}

/// `field` under its `label`.
fn field(label: &str, field: Element, t: &Theme) -> Element {
    col()
        .gap(8.0)
        .with_child(text(label).size(fs_sm()).fg(t.text_muted))
        .with_child(
            field
                .fill_w()
                .h(TOUCH)
                .pad_h(12.0)
                .radius(CONTROL_RADIUS)
                .bg(t.bg_input)
                .size(fs_md())
                .fg(t.text)
                .prop("placeholder_color", crate::ui::color(t.text_subtle)),
        )
}

/// A full-width button labeled `label`, filled with the accent when `primary`.
fn button(label: &str, glyph: Option<&str>, primary: bool, t: &Theme) -> Element {
    let (fill, pressed, ink) = if primary {
        (t.accent, t.accent_hover, t.text_on_accent)
    } else {
        (t.bg_hover, t.bg_selected, t.text)
    };
    row()
        .h(TOUCH)
        .justify("center")
        .gap(8.0)
        .radius(CONTROL_RADIUS)
        .bg(fill)
        .press(pressed)
        .label(label)
        .with_children(glyph.map(|glyph| icon(glyph, 20.0, ink)))
        .with_child(text(label).size(fs_md()).bold().fg(ink))
}

/// A full-width button with no fill.
fn plain_button(label: &str, t: &Theme) -> Element {
    row()
        .h(TOUCH)
        .justify("center")
        .radius(CONTROL_RADIUS)
        .press(t.bg_hover)
        .label(label)
        .with_child(text(label).size(fs_md()).fg(t.text))
}

/// The address and code when both are filled in, trimmed.
fn filled(address: &str, code: &str) -> Option<(String, String)> {
    let (address, code) = (address.trim(), code.trim());
    (!address.is_empty() && !code.is_empty()).then(|| (address.to_string(), code.to_string()))
}

/// Claims the code at the address.
fn pair(shell: &mut Shell, cx: &mut Cx<'_>) {
    let state = &shell.screens.pairing;
    let Some((address, code)) = filled(&state.address, &state.code) else {
        return;
    };
    loom_android::call("keyboard_hide", "");
    let name = Session::get(cx)
        .about
        .model
        .clone()
        .unwrap_or_else(|| "Android phone".into());
    Session::pair(address, code, name, cx);
}

/// Opens the camera to scan the code.
fn start_scan(shell: &mut Shell) {
    loom_android::call("keyboard_hide", "");
    shell.screens.pairing.focus_code = false;
    shell.screens.pairing.scan = Some(Scan::default());
    shell.refresh();
}

/// Opens the camera again after it failed.
fn retry_camera(shell: &mut Shell) {
    if let Some(scan) = shell.screens.pairing.scan.as_mut() {
        scan.camera = Camera::Opening;
        scan.attempt += 1;
    }
    shell.refresh();
}

/// Closes the camera and goes back to the form.
fn end_scan(shell: &mut Shell) {
    shell.screens.pairing.scan = None;
    shell.refresh();
}

/// Takes the back gesture for something of the screen's own. Returns whether it did.
pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if shell.screens.pairing.scan.is_none() {
        return false;
    }
    end_scan(shell);
    true
}

/// Whether the screen has something of its own the back gesture would close.
pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.pairing.scan.is_some()
}

/// The screen just came up.
pub(crate) fn shown(shell: &mut Shell, _cx: &mut Cx<'_>) {
    shell.screens.pairing.scan = None;
    shell.screens.pairing.focus_code = false;
}

/// A picture from the camera, or None when the camera cannot be used.
pub(crate) fn camera(shell: &mut Shell, picture: Option<loom_android::Picture>, cx: &mut Cx<'_>) {
    let Some(scan) = shell.screens.pairing.scan.as_mut() else {
        return;
    };
    let Some(picture) = picture else {
        scan.camera = Camera::Failed;
        shell.refresh();
        return;
    };
    if scan.camera == Camera::Failed {
        return;
    }
    let starting = scan.camera == Camera::Opening;
    scan.camera = Camera::Running;
    let reading = std::mem::replace(&mut scan.reading, true);
    let attempt = scan.attempt;
    if starting {
        shell.refresh();
    }
    if reading {
        return;
    }
    let gray = gray(picture);
    cx.spawn(async move |this, cx| {
        let read = cx
            .background_executor()
            .spawn(async move { read_code(&gray) })
            .await;
        if let Err(error) = this.update(cx, |shell, cx| scanned(shell, attempt, read, cx)) {
            log::debug!("the pairing screen closed before its scan was read: {error}");
        }
    })
    .detach();
}

/// The camera's picture as the scanner reads it.
fn gray(picture: loom_android::Picture) -> scan::Picture {
    let size = |n: u32| usize::try_from(n).unwrap_or(0);
    scan::Picture::gray(size(picture.width), size(picture.height), picture.luma)
}

/// Pairs with the code read in a picture, if it is a pairing code.
fn scanned(shell: &mut Shell, attempt: u64, read: Option<String>, cx: &mut Cx<'_>) {
    let state = &mut shell.screens.pairing;
    let Some(scan) = state.scan.as_mut().filter(|scan| scan.attempt == attempt) else {
        return;
    };
    scan.reading = false;
    let Some(read) = read else {
        return;
    };
    match pairing_link(&read) {
        Some((address, code)) => {
            state.address = address;
            state.code = code;
            state.seq += 1;
            state.scan = None;
            shell.refresh();
            pair(shell, cx);
        }
        None => {
            if !scan.stray {
                scan.stray = true;
                shell.refresh();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{filled, gray};

    #[test]
    fn pairing_needs_both_the_address_and_the_code() {
        assert_eq!(
            filled(" http://10.0.0.2:7703 ", " K7M-QX2\n"),
            Some(("http://10.0.0.2:7703".into(), "K7M-QX2".into()))
        );
        assert_eq!(filled("http://10.0.0.2:7703", "  "), None);
        assert_eq!(filled("", "K7M-QX2"), None);
    }

    #[test]
    fn a_camera_picture_reads_as_its_brightness() {
        let picture = gray(loom_android::Picture {
            luma: vec![1, 2, 3, 4, 5, 6],
            width: 3,
            height: 2,
        });
        assert_eq!((picture.width, picture.height), (3, 2));
        assert_eq!(picture.luma, vec![1, 2, 3, 4, 5, 6]);
    }
}
