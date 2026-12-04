//! Pairing the phone with a Patchwork: its address and the code its Settings › Devices page shows,
//! read off that page's QR code with the camera or typed in.

// Rust guideline compliant 2026-10-09

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::component::Disableable as _;
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::component::{h_flex, v_flex};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, FontWeight, ImageSource,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render, RenderImage, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Task,
    TextInputAction, Window, div, img, px,
};
use patchwork_client::{Pairing, Session};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xxl, theme};

use patchwork_mobile_shared::TOUCH;
use crate::scan::{
    self, Camera, Frames, Picture, next_zoom, pairing_link, read_code, zoom_label, zoom_steps,
};

/// How often the scanner shows the camera's latest picture: about thirty times a second, so the
/// view moves smoothly. Reading a code takes longer, so pictures are read one at a time beside it.
const TICK: Duration = Duration::from_millis(33);

/// A scan of the pairing QR code. The camera runs while this lives.
struct Scan {
    camera: Arc<dyn Camera>,
    /// Where the camera puts its pictures.
    frames: Frames,
    /// The camera has started.
    started: bool,
    /// Why the camera would not start.
    failure: Option<String>,
    /// The picture shown, which the window keeps until it is dropped.
    preview: Option<Arc<RenderImage>>,
    /// A code was read that is not a pairing code.
    stray: bool,
    /// How far the camera is zoomed, as a ratio of its normal view.
    zoom: f32,
    /// Takes the pictures and reads them.
    _reader: Task<()>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.camera.stop();
    }
}

/// What the pairing screen tells the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingEvent {
    /// Connected to the Patchwork at this address.
    Paired(String),
    /// The connection ended for good, such as when the Patchwork forgot the device: pair again.
    Lost,
}

/// The pairing form, which shows how [`Session`]'s pairing stands.
pub struct PairingScreen {
    /// The Patchwork's address, typed or scanned.
    address: Entity<InputState>,
    /// The pairing code, typed or scanned.
    code: Entity<InputState>,
    /// The scan of the QR code, while the camera is open.
    scan: Option<Scan>,
    /// Whether the session was connected when it last changed, so each change of that is told
    /// once and not on every push.
    connected: bool,
    pairing: Pairing,
    error: Option<String>,
    /// Tells the app once the session connects and redraws on every change, and answers the
    /// fields' Enter and typing.
    _subscriptions: [Subscription; 3],
}

impl std::fmt::Debug for PairingScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingScreen")
            .field("connected", &self.connected)
            .finish_non_exhaustive()
    }
}

impl PairingScreen {
    /// Makes the form, which tells the app once the session connects.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let pairing = Session::get(cx).connection.pairing.clone();
        let error = Session::get(cx).connection.error.clone();
        let session = cx.observe_global::<Session>(|this, cx| {
            let connection = &Session::get(cx).connection;
            let changed = this.pairing != connection.pairing || this.error != connection.error;
            if changed {
                this.pairing.clone_from(&connection.pairing);
                this.error.clone_from(&connection.error);
            }
            let connected = match &connection.pairing {
                Pairing::Connected(address) => Some(address.clone()),
                Pairing::Unpaired | Pairing::Connecting | Pairing::Failed(_) => None,
            };
            match (this.connected, connected) {
                (false, Some(address)) => {
                    this.connected = true;
                    cx.emit(PairingEvent::Paired(address));
                }
                (true, None) => {
                    this.connected = false;
                    cx.emit(PairingEvent::Lost);
                }
                _ => {}
            }
            if changed {
                cx.notify();
            }
        });
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("http://192.168.1.20:7703")
                .input_action(TextInputAction::Next)
                .autocorrect(false)
        });
        let code = cx.new(|cx| {
            InputState::new(window, cx)
                .input_action(TextInputAction::Go)
                .autocorrect(false)
        });
        // Enter on the address moves on to the code; Enter on the code pairs.
        let to_code = cx.subscribe_in(&address, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                this.code.update(cx, |code, cx| code.focus(window, cx));
            }
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        });
        let to_pair = cx.subscribe_in(&code, window, |this, _, event, _, cx| match event {
            InputEvent::PressEnter { .. } => this.pair(cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        });
        Self {
            address,
            code,
            scan: None,
            connected: false,
            pairing,
            error,
            _subscriptions: [session, to_code, to_pair],
        }
    }

    /// Claims the code at the address.
    fn pair(&self, cx: &mut Context<'_, Self>) {
        let address = self.address.read(cx).value().trim().to_string();
        let code = self.code.read(cx).value().trim().to_string();
        if !address.is_empty() && !code.is_empty() {
            // The phone goes by its model where it said one, so two phones are told apart.
            let name = Session::get(cx)
                .about
                .model
                .clone()
                .unwrap_or_else(|| "Android phone".into());
            Session::pair(address, code, name, cx);
        }
    }

    /// Opens the scanner. The camera starts once the app may use it; until then the scanner offers
    /// to ask, so the system's prompt only comes when someone taps for it.
    fn start_scan(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(camera) = scan::camera(cx) else {
            return;
        };
        window.dismiss_virtual_keyboard();
        let reader = cx.spawn_in(window, async move |this, cx| {
            // Whether a picture is being read, and the text of the last code read.
            let reading = Arc::new(AtomicBool::new(false));
            let read = Arc::new(Mutex::new(None::<String>));
            loop {
                cx.background_executor().timer(TICK).await;
                let frame = match this.update(cx, Self::next_frame) {
                    Ok(Some(frame)) => Arc::new(frame),
                    Ok(None) => continue,
                    Err(_) => return,
                };
                if !reading.swap(true, Ordering::AcqRel) {
                    let (frame, reading, read) =
                        (Arc::clone(&frame), Arc::clone(&reading), Arc::clone(&read));
                    cx.background_executor()
                        .spawn(async move {
                            if let Some(text) = read_code(&frame)
                                && let Ok(mut slot) = read.lock()
                            {
                                *slot = Some(text);
                            }
                            reading.store(false, Ordering::Release);
                        })
                        .detach();
                }
                let image = cx
                    .background_executor()
                    .spawn(async move { Arc::new(frame.to_image()) })
                    .await;
                let text = read.lock().ok().and_then(|mut slot| slot.take());
                let shown = this.update_in(cx, |this, window, cx| {
                    this.show_frame(text.as_deref(), image, window, cx);
                });
                if shown.is_err() {
                    return;
                }
            }
        });
        self.scan = Some(Scan {
            camera,
            frames: Frames::default(),
            started: false,
            failure: None,
            preview: None,
            stray: false,
            zoom: 1.,
            _reader: reader,
        });
        cx.notify();
    }

    /// The camera's latest picture, starting the camera once the app may use it.
    fn next_frame(&mut self, cx: &mut Context<'_, Self>) -> Option<Picture> {
        let scan = self.scan.as_mut()?;
        if !scan.started {
            if scan.failure.is_none() && scan.camera.allowed() {
                match scan.camera.start(Arc::clone(&scan.frames)) {
                    Ok(()) => scan.started = true,
                    Err(reason) => scan.failure = Some(reason),
                }
                cx.notify();
            }
            return None;
        }
        scan.frames.lock().ok()?.take()
    }

    /// Shows a picture the camera took, and pairs with the code read in it, if any.
    fn show_frame(
        &mut self,
        text: Option<&str>,
        image: Arc<RenderImage>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(scan) = self.scan.as_mut() else {
            drop(window.drop_image(image));
            return;
        };
        if let Some(old) = scan.preview.replace(image) {
            drop(window.drop_image(old));
        }
        match text.map(pairing_link) {
            Some(Some((address, code))) => {
                self.address
                    .update(cx, |field, cx| field.set_value(address, window, cx));
                self.code
                    .update(cx, |field, cx| field.set_value(code, window, cx));
                self.end_scan(window, cx);
                self.pair(cx);
            }
            Some(None) => scan.stray = true,
            None => {}
        }
        cx.notify();
    }

    /// Zooms the camera one step closer when `closer`, or one step wider.
    fn zoom(&mut self, closer: bool, cx: &mut Context<'_, Self>) {
        let Some(scan) = self.scan.as_mut() else {
            return;
        };
        let Some((least, most)) = scan.camera.zoom_range() else {
            return;
        };
        if let Some(ratio) = next_zoom(&zoom_steps(least, most), scan.zoom, closer) {
            scan.camera.set_zoom(ratio);
            scan.zoom = ratio;
            cx.notify();
        }
    }

    /// The zoom buttons under the camera's view, when it can zoom: wider, the zoom, closer.
    fn zoom_row(scan: &Scan, t: &Theme, cx: &mut Context<'_, Self>) -> Option<impl IntoElement> {
        let (least, most) = scan.camera.zoom_range().filter(|_| scan.started)?;
        let steps = zoom_steps(least, most);
        let wider = next_zoom(&steps, scan.zoom, false).is_some();
        let closer = next_zoom(&steps, scan.zoom, true).is_some();
        Some(
            h_flex()
                .justify_center()
                .items_center()
                .gap_4()
                .child(
                    patchwork_mobile_shared::round_button(
                        "pairing.zoom-out",
                        IconName::Minus,
                        "Zoom out",
                        t,
                        cx,
                    )
                    .disabled(!wider)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(false, cx))),
                )
                .child(
                    div()
                        .id("pairing.zoom")
                        .role(Role::Status)
                        .aria_label(format!("Zoom {}", zoom_label(scan.zoom)))
                        .min_w(px(48.))
                        .text_center()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(zoom_label(scan.zoom)),
                )
                .child(
                    patchwork_mobile_shared::round_button(
                        "pairing.zoom-in",
                        IconName::Plus,
                        "Zoom in",
                        t,
                        cx,
                    )
                    .disabled(!closer)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(true, cx))),
                ),
        )
    }

    /// Goes back one step inside the screen, as the system back button asks: from the camera
    /// to the form. Returns whether there was a step to go back.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        if !self.scanning() {
            return false;
        }
        self.end_scan(window, cx);
        true
    }

    /// Whether the camera is open to scan a code.
    #[must_use]
    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    /// Closes the camera and goes back to the form.
    fn end_scan(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(scan) = self.scan.take()
            && let Some(preview) = scan.preview.clone()
        {
            drop(window.drop_image(preview));
        }
        cx.notify();
    }

    /// The camera's view with a frame to hold the code in, and the way back to typing.
    fn scan_view(scan: &Scan, t: &Theme, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let waiting = (!scan.started).then(|| {
            let (text, ask) = match &scan.failure {
                Some(reason) => (reason.clone(), false),
                None if scan.camera.allowed() => ("Opening the camera".to_string(), false),
                None => ("Allow camera access to scan the code".to_string(), true),
            };
            v_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .gap_3()
                .p_6()
                .child(
                    div()
                        .text_center()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(text),
                )
                .children(ask.then(|| {
                    let camera = Arc::clone(&scan.camera);
                    Button::new("pairing.allow-camera")
                        .outline()
                        .h(px(TOUCH))
                        .label("Allow camera")
                        .on_click(move |_, _, _| camera.ask())
                }))
        });
        let preview = scan.preview.clone().map(|image| {
            img(ImageSource::Render(image))
                .size_full()
                .object_fit(ObjectFit::Cover)
        });
        // Square corners on the frame show where to hold the code; the picture outside it still
        // reads.
        let finder = div()
            .absolute()
            .inset(px(40.))
            .rounded(px(12.))
            .border_2()
            .border_color(gpui::white().opacity(0.85));
        let note = scan.stray.then(|| {
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("That QR code is not a Patchwork pairing code")
        });
        v_flex()
            .pt(px(32.))
            .gap_4()
            .child(
                div()
                    .id("pairing.camera")
                    .relative()
                    .w_full()
                    .aspect_square()
                    .overflow_hidden()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg_panel)
                    .children(preview)
                    .children(scan.started.then_some(finder))
                    .children(waiting),
            )
            .children(Self::zoom_row(scan, t, cx))
            .children(note)
            .child(
                Button::new("pairing.type-instead")
                    .ghost()
                    .w_full()
                    .h(px(TOUCH))
                    .label("Type the address instead")
                    .on_click(cx.listener(|this, _, window, cx| this.end_scan(window, cx))),
            )
    }

    /// `field` under its `label`, in a box that brightens while it has the keyboard.
    fn field(
        field: &Entity<InputState>,
        label: &'static str,
        window: &Window,
        t: &Theme,
        cx: &App,
    ) -> impl IntoElement {
        let focused = field.focus_handle(cx).is_focused(window);
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(label),
            )
            .child(
                patchwork_mobile_shared::field_box(focused, t)
                    .w_full()
                    .child(
                        Input::new(field)
                            .appearance(false)
                            .w_full()
                            .px_0()
                            .text_size(px(fs_md()))
                            .text_color(t.text),
                    ),
            )
    }
}

impl EventEmitter<PairingEvent> for PairingScreen {}

impl Drop for PairingScreen {
    fn drop(&mut self) {
        // Closes the camera, which dropping the scan does.
        self.scan = None;
    }
}

impl Render for PairingScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let pairing = &Session::get(cx).connection.pairing;
        let connecting = matches!(pairing, Pairing::Connecting);
        // Unpaired with an error is unpaired from the computer's side, which says so here.
        let reason = match pairing {
            Pairing::Failed(reason) => Some(reason.clone()),
            Pairing::Unpaired => Session::get(cx).connection.error.clone(),
            Pairing::Connecting | Pairing::Connected(_) => None,
        };
        let failure = reason.map(|reason| {
            div()
                .text_size(px(fs_sm()))
                .text_color(t.danger)
                .child(reason)
        });
        let can_scan = scan::camera(cx).is_some();
        let (title, hint) = if self.scan.is_some() {
            (
                "Scan the pairing code",
                "On your computer, open Settings › Devices, make a pairing code and hold the camera to it",
            )
        } else if can_scan {
            (
                "Pair this phone",
                "On your computer, open Settings › Devices and make a pairing code. Scan it, or type its address and code",
            )
        } else {
            (
                "Pair this phone",
                "On your computer, open Settings › Devices and make a pairing code",
            )
        };
        let body = match &self.scan {
            Some(scan) => Self::scan_view(scan, &t, cx).into_any_element(),
            None => self
                .form(can_scan, connecting, failure, &t, window, cx)
                .into_any_element(),
        };
        v_flex()
            .id("pairing")
            .size_full()
            .px_6()
            .pt(px(48.))
            .child(
                div()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_muted)
                    .child("Patchwork"),
            )
            .child(
                v_flex()
                    .pt(px(32.))
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(fs_xxl()))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child(hint),
                    ),
            )
            .child(body)
    }
}

impl PairingScreen {
    /// The typed form: Scan first when there is a camera, then the address, the code and Pair.
    fn form(
        &self,
        can_scan: bool,
        connecting: bool,
        failure: Option<gpui::Div>,
        t: &Theme,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let scan = can_scan.then(|| {
            Button::new("pairing.scan")
                .primary()
                .w_full()
                .h(px(TOUCH))
                .icon(IconName::QrCode)
                .label("Scan QR code")
                .disabled(connecting)
                .on_click(cx.listener(|this, _, window, cx| this.start_scan(window, cx)))
        });
        let pair = Button::new("pairing.pair")
            .w_full()
            .h(px(TOUCH))
            .label(if connecting { "Connecting" } else { "Pair" })
            .loading(connecting)
            .on_click(cx.listener(|this, _, _, cx| this.pair(cx)));
        // With a camera, scanning is the way in and the typed form the fallback.
        let pair = if can_scan {
            pair.outline()
        } else {
            pair.primary()
        };
        v_flex()
            .children(scan.map(|scan| v_flex().pt(px(32.)).child(scan)))
            .child(
                v_flex()
                    .pt(px(if can_scan { 24. } else { 32. }))
                    .gap_4()
                    .child(Self::field(&self.address, "Address", window, t, cx))
                    .child(Self::field(&self.code, "Pairing code", window, t, cx)),
            )
            .child(v_flex().pt(px(24.)).gap_3().child(pair).children(failure))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, BorrowAppContext as _, WindowOptions};
    use patchwork_client::{Pairing, Session};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    #[gpui::test]
    fn pairing_observer_ignores_unrelated_updates_and_notifies_on_state_change(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_window, screen) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(patchwork_design_theme::Theme::dark());
            Session::init(cx);
            gpui::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| super::PairingScreen::new(window, cx))
            })
            .expect("a test window")
        });
        let count = Rc::new(Cell::new(0));
        let events = Rc::new(RefCell::new(Vec::new()));
        let event_subscription = cx.update(|cx| {
            let events = Rc::clone(&events);
            cx.subscribe(&screen, move |_, event: &super::PairingEvent, _| {
                events.borrow_mut().push(event.clone());
            })
        });
        let subscription = cx.update(|cx| {
            let count = Rc::clone(&count);
            cx.observe(&screen, move |_, _| {
                count.set(count.get() + 1);
            })
        });
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| session.messages.keep("chat", Vec::new()));
        });
        cx.run_until_parked();
        assert_eq!(count.get(), 0);
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| {
                session.connection.pairing = Pairing::Connecting;
            });
        });
        cx.run_until_parked();
        assert_eq!(count.get(), 1);
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| {
                session.connection.pairing = Pairing::Connected("server".into());
            });
        });
        cx.run_until_parked();
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| session.messages.keep("chat", Vec::new()));
        });
        cx.run_until_parked();
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| {
                session.connection.pairing = Pairing::Unpaired;
            });
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [
                super::PairingEvent::Paired("server".into()),
                super::PairingEvent::Lost
            ]
        );
        drop((subscription, event_subscription));
    }
}
