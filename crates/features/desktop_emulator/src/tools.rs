//! What a running device can be asked beyond running the app: turning it, a place on Earth, a
//! network speed, saved states, installing an APK, and pairing a phone over Wi-Fi. A device's
//! menu starts them, and the ones that need typing are forms drawn in place of the device lists.

// Rust guideline compliant 2026-10-09

use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::spinner::Spinner;
use gpui::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Entity, WeakEntity, FontWeight, Role, SharedString, Subscription, Task,
    Window, div, prelude::*, px,
};
use patchwork_client::local::core::android::{Device, NetworkSpeed, StateAction, WifiDevice};

use super::devices::AndroidPanel;
use gpui::component::menu::PopupMenuItem;
use gpui::component::input::{Input, InputEvent, InputState};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{font_mono, fs_sm, radius, Theme};
use patchwork_design_icons::icon;

/// How often the network is asked which phones announce themselves while pairing is open.
const FIND_EVERY: Duration = Duration::from_secs(2);

/// A form drawn in place of the device lists.
pub(super) enum Sheet {
    /// Where on Earth the emulator `serial` should say it is.
    Location {
        serial: String,
        latitude: Entity<InputState>,
        longitude: Entity<InputState>,
        _enter: [Subscription; 2],
    },
    /// The states saved for the emulator `serial`. `names` is None until they are read.
    States {
        serial: String,
        names: Option<Vec<String>>,
        name: Entity<InputState>,
        _enter: Subscription,
    },
    /// Pairing a phone over Wi-Fi: the phones `found` on the network, and the address and code
    /// one shows.
    Pair {
        found: Vec<WifiDevice>,
        address: Entity<InputState>,
        code: Entity<InputState>,
        _find: Task<()>,
        _enter: [Subscription; 2],
    },
}

/// A one-line field of a form, and the subscription by which its Enter submits the form.
fn field(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<AndroidPanel>,
) -> (Entity<InputState>, Subscription) {
    let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let enter = cx.subscribe_in(&field, window, |this, _, e: &InputEvent, window, cx| {
        if matches!(e, InputEvent::PressEnter { .. }) {
            this.submit_sheet(window, cx);
        }
    });
    (field, enter)
}

fn focus(field: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx), cx);
}

impl AndroidPanel {
    /// The menu of what the running `device` can be asked.
    pub(super) fn device_items(this: &WeakEntity<Self>, device: &Device) -> Vec<PopupMenuItem> {
        let this = this.clone();
        let serial = device.serial.clone();
        let mut items = Vec::new();
        if device.emulator {
            items.push(
                PopupMenuItem::new("Rotate")
                    .on_click({
                        let (this, serial) = (this.clone(), serial.clone());
                        move |_, _, cx| {
                            let serial = serial.clone();
                            let _ = this.update(cx, |this, cx| {
                                let root = this.project.root.clone();
                                this.device_action("Rotating", None, cx, move |core| {
                                    core.android().rotate(&root, &serial)
                                });
                            });
                        }
                    })
                    .icon(IconName::ArrowClockwise),
            );
            items.push(
                PopupMenuItem::new("Set location…")
                    .on_click({
                        let (this, serial) = (this.clone(), serial.clone());
                        move |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.open_location(serial.clone(), window, cx);
                            });
                        }
                    })
                    .icon(IconName::Globe),
            );
            items.push(
                PopupMenuItem::new("Saved states…")
                    .on_click({
                        let (this, serial) = (this.clone(), serial.clone());
                        move |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.open_states(serial.clone(), window, cx);
                            });
                        }
                    })
                    .icon(IconName::Camera),
            );
            for (i, speed) in NetworkSpeed::ALL.into_iter().enumerate() {
                let (this, serial) = (this.clone(), serial.clone());
                let item = PopupMenuItem::new(format!("Network: {}", speed.label())).on_click(
                    move |_, _, cx| {
                        let serial = serial.clone();
                        let _ = this.update(cx, |this, cx| {
                            let root = this.project.root.clone();
                            this.device_action(
                                "Setting the network speed",
                                Some(format!("Network: {}", speed.label())),
                                cx,
                                move |core| core.android().set_network(&root, &serial, speed),
                            );
                        });
                    },
                );
                if i == 0 {
                    items.push(PopupMenuItem::separator());
                }
                items.push(item);
            }
        }
        let key = super::devices::device_key(device);
        let install = PopupMenuItem::new("Install APK…")
            .on_click(move |_, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.select(key.clone(), cx);
                    this.choose_apk(cx);
                });
            })
            .icon(IconName::Export);
        if !items.is_empty() {
            items.push(PopupMenuItem::separator());
        }
        items.push(install);
        items
    }

    fn open_location(&mut self, serial: String, window: &mut Window, cx: &mut Context<Self>) {
        let (latitude, latitude_enter) = field("Latitude, as 48.8566", window, cx);
        let (longitude, longitude_enter) = field("Longitude, as 2.3522", window, cx);
        focus(&latitude, window, cx);
        self.sheet = Some(Sheet::Location {
            serial,
            latitude,
            longitude,
            _enter: [latitude_enter, longitude_enter],
        });
        cx.notify();
    }

    fn open_states(&mut self, serial: String, window: &mut Window, cx: &mut Context<Self>) {
        let (name, enter) = field("Name of a new state", window, cx);
        focus(&name, window, cx);
        self.sheet = Some(Sheet::States {
            serial,
            names: None,
            name,
            _enter: enter,
        });
        self.load_states(cx);
        cx.notify();
    }

    /// Reads the saved states again while their form is open.
    pub(super) fn load_states(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::States { serial, .. }) = &self.sheet else {
            return;
        };
        let (core, root) = (Arc::clone(&self.core), self.project.root.clone());
        let serial = serial.clone();
        patchwork_design_tasks::off_thread(
            cx,
            move || core.android().saved_states(&root, &serial),
            move |this, read, cx| {
                let Some(Sheet::States { names, .. }) = &mut this.sheet else {
                    return;
                };
                match read {
                    Ok(read) => *names = Some(read),
                    Err(e) => {
                        *names = Some(Vec::new());
                        this.failure = Some(e);
                    }
                }
                cx.notify();
            },
        );
    }

    fn saved_state(&mut self, action: StateAction, name: String, cx: &mut Context<Self>) {
        let Some(Sheet::States { serial, .. }) = &self.sheet else {
            return;
        };
        let (serial, root) = (serial.clone(), self.project.root.clone());
        let (doing, done) = match action {
            StateAction::Save => ("Saving the state", format!("Saved {name}")),
            StateAction::Load => ("Loading the state", format!("Loaded {name}")),
            StateAction::Delete => ("Deleting the state", format!("Deleted {name}")),
        };
        self.device_action(doing, Some(done), cx, move |core| {
            core.android().saved_state(&root, &serial, action, &name)
        });
    }

    pub(super) fn open_pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (address, address_enter) = field("Address, as 192.168.1.20:37251", window, cx);
        let (pairing, pairing_enter) = field("Six-digit code", window, cx);
        focus(&address, window, cx);
        let find = cx.spawn(async move |this, cx| {
            loop {
                let Ok((core, root)) = this.update(cx, |this, _| {
                    (Arc::clone(&this.core), this.project.root.clone())
                }) else {
                    break;
                };
                let read = cx
                    .background_spawn(async move { core.android().wifi_devices(&root) })
                    .await;
                let open = this.update(cx, |this, cx| {
                    let Some(Sheet::Pair { found, .. }) = &mut this.sheet else {
                        return false;
                    };
                    // A network that cannot be searched still pairs by a typed address.
                    if let Ok(read) = read
                        && *found != read
                    {
                        *found = read;
                        cx.notify();
                    }
                    true
                });
                if !open.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(FIND_EVERY).await;
            }
        });
        self.sheet = Some(Sheet::Pair {
            found: Vec::new(),
            address,
            code: pairing,
            _find: find,
            _enter: [address_enter, pairing_enter],
        });
        cx.notify();
    }

    /// Connects to a phone this computer is already paired with.
    fn connect(&mut self, address: String, cx: &mut Context<Self>) {
        let root = self.project.root.clone();
        self.sheet = None;
        self.device_action(
            "Connecting to the phone",
            Some(format!("Connected to {address}")),
            cx,
            move |core| core.android().connect(&root, &address),
        );
    }

    /// Does what the open form asks, with what is typed in it.
    pub(super) fn submit_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.sheet {
            Some(Sheet::Location {
                serial,
                latitude,
                longitude,
                ..
            }) => {
                let read =
                    |field: &Entity<InputState>| field.read(cx).value().trim().parse::<f64>();
                let (Ok(latitude), Ok(longitude)) = (read(latitude), read(longitude)) else {
                    self.failure = Some(
                        "Enter the latitude and the longitude as numbers, as 48.8566 and 2.3522."
                            .into(),
                    );
                    return cx.notify();
                };
                let (serial, root) = (serial.clone(), self.project.root.clone());
                self.sheet = None;
                self.device_action(
                    "Setting the location",
                    Some(format!("Location: {latitude}, {longitude}")),
                    cx,
                    move |core| {
                        core.android()
                            .set_location(&root, &serial, latitude, longitude)
                    },
                );
            }
            Some(Sheet::States { name, .. }) => {
                let field = name.clone();
                let name = field.read(cx).value().trim().to_string();
                if name.is_empty() {
                    return;
                }
                field.update(cx, |field, cx| field.set_value("", window, cx));
                self.saved_state(StateAction::Save, name, cx);
            }
            Some(Sheet::Pair { address, code, .. }) => {
                let address = address.read(cx).value().trim().to_string();
                let code = code.read(cx).value().trim().to_string();
                let root = self.project.root.clone();
                self.pair(cx, move |core| core.android().pair(&root, &address, &code));
            }
            None => {}
        }
    }

    /// Pairs off the UI thread; the form stays open when the phone refuses, to try again.
    fn pair(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(
            &patchwork_client::local::core::Core,
        ) -> Result<(), patchwork_client::local::core::Error>
        + Send
        + 'static,
    ) {
        self.working = Some("Pairing with the phone".into());
        self.failure = None;
        self.notice = None;
        let core = Arc::clone(&self.core);
        patchwork_design_tasks::off_thread(
            cx,
            move || act(&core),
            move |this, paired, cx| {
                this.working = None;
                match paired {
                    Ok(()) => {
                        this.sheet = None;
                        this.notice = Some("Paired with the phone".into());
                    }
                    Err(e) => this.failure = Some(e),
                }
                this.refresh(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The open form drawn in place of the device lists.
    pub(super) fn sheet_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet.as_ref()?;
        let input = |field: &Entity<InputState>, label: &'static str, _: &App| {
            Input::new(field).font_family(font_mono()).aria_label(label)
        };
        let (title, action, body): (&'static str, &'static str, Vec<AnyElement>) = match sheet {
            Sheet::Location {
                latitude,
                longitude,
                ..
            } => (
                "Set location",
                "Set",
                vec![
                    input(latitude, "Latitude", cx).into_any_element(),
                    input(longitude, "Longitude", cx).into_any_element(),
                ],
            ),
            Sheet::States { names, name, .. } => (
                "Saved states",
                "Save",
                vec![
                    self.states_list(names.as_deref(), t, cx),
                    input(name, "Name of a new state", cx).into_any_element(),
                ],
            ),
            Sheet::Pair {
                found,
                address,
                code,
                ..
            } => (
                "Pair over Wi-Fi",
                "Pair",
                vec![
                    self.found_list(found, t, cx),
                    input(address, "Pairing address", cx).into_any_element(),
                    input(code, "Pairing code", cx).into_any_element(),
                ],
            ),
        };
        let busy = self.working.is_some();
        Some(
            div()
                .id("android-sheet")
                .role(Role::Form)
                .aria_label(title)
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .id("android-sheet-title")
                        .role(Role::Heading)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .children(body)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("android-sheet-close")
                                .small()
                                .label("Close")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_sheet(window, cx);
                                })),
                        )
                        .child(
                            Button::new("android-sheet-submit")
                                .primary()
                                .small()
                                .disabled(busy)
                                .label(action)
                                .when(!busy, |b| {
                                    b.on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_sheet(window, cx);
                                    }))
                                }),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The saved states, each with loading and deleting it.
    fn states_list(
        &self,
        names: Option<&[String]>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(names) = names else {
            return div()
                .id("android-states-reading")
                .role(Role::Status)
                .aria_label("Reading the saved states")
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(
                    Spinner::new()
                        .icon(gpui::component::IconName::LoaderCircle)
                        .with_size(gpui::px(14.))
                        .color(t.text_muted),
                )
                .child("Reading the saved states")
                .into_any_element();
        };
        if names.is_empty() {
            return Empty::new()
                .p_4()
                .header(EmptyHeader::new().title(EmptyTitle::new().child("No saved states yet")))
                .into_any_element();
        }
        div()
            .id("android-states")
            .role(Role::List)
            .aria_label("Saved states")
            .flex()
            .flex_col()
            .gap_0p5()
            .children(names.iter().enumerate().map(|(i, name)| {
                div()
                    .id(("android-state", i))
                    .role(Role::ListItem)
                    .aria_label(name.clone())
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_h_8()
                    .px_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(name.clone())),
                    )
                    .child(
                        Button::new(("android-state-load", i))
                            .ghost()
                            .small()
                            .icon(IconName::ArrowCounterClockwise)
                            .accessibility_label(format!("Load {name}"))
                            .tooltip(format!("Load {name}"))
                            .on_click(cx.listener({
                                let name = name.clone();
                                move |this, _, _, cx| {
                                    this.saved_state(StateAction::Load, name.clone(), cx);
                                }
                            })),
                    )
                    .child(
                        Button::new(("android-state-delete", i))
                            .ghost()
                            .small()
                            .icon(IconName::Trash)
                            .accessibility_label(format!("Delete {name}"))
                            .tooltip(format!("Delete {name}"))
                            .on_click(cx.listener({
                                let name = name.clone();
                                move |this, _, _, cx| {
                                    this.saved_state(StateAction::Delete, name.clone(), cx);
                                }
                            })),
                    )
            }))
            .into_any_element()
    }

    /// The phones found on the network: one showing a code fills in its address, one already
    /// paired connects.
    fn found_list(&self, found: &[WifiDevice], t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if found.is_empty() {
            return Empty::new()
                .p_4()
                .header(
                    EmptyHeader::new()
                        .title(EmptyTitle::new().child("No phones found yet"))
                        .description(EmptyDescription::new().child(
                            "On the phone, open Developer options → Wireless debugging → \
                             Pair device with pairing code",
                        )),
                )
                .into_any_element();
        }
        div()
            .id("android-found")
            .role(Role::List)
            .aria_label("Phones found")
            .flex()
            .flex_col()
            .gap_0p5()
            .children(found.iter().enumerate().map(|(i, phone)| {
                let does = if phone.pairing { "Use" } else { "Connect" };
                let picked = phone.clone();
                Button::new(("android-found-phone", i))
                    .ghost()
                    .accessibility_label(format!("{does}: {}, {}", phone.name, phone.address))
                    .h_auto()
                    .min_h_8()
                    .rounded(px(radius()))
                    .px_2()
                    .text_color(t.text)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(IconName::PlugsConnected, 16.).text_color(t.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(phone.name.clone())),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(font_mono())
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_muted)
                                    .child(SharedString::from(phone.address.clone())),
                            )
                            .child(div().flex_none().text_color(t.accent_text).child(does)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !picked.pairing {
                            return this.connect(picked.address.clone(), cx);
                        }
                        if let Some(Sheet::Pair { address, .. }) = &this.sheet {
                            address.clone().update(cx, |field, cx| {
                                field.set_value(picked.address.clone(), window, cx);
                            });
                        }
                        cx.notify();
                    }))
            }))
            .into_any_element()
    }
}
