//! The panel's rows: a virtual device with its status and controls, and a connected device.

// Rust guideline compliant 2026-11-28

use gpui::component::radio::Radio;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use patchwork_design_icons::Spinner;
use gpui::{AnyElement, Div, ElementId, Role, SharedString, Stateful, WeakEntity, div, prelude::*, px};
use patchwork_client::local::core::android::{self as android, Avd, Boot, Device, DeviceState};

use super::devices::{AndroidPanel, Busy, Confirm, Run, device_key};
use gpui::component::ActiveTheme as _;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, radius, Theme, theme};
use patchwork_design_icons::icon;

/// A row that is one of several choices: gpui-kit's [`Radio`], drawn as a row that fills when it
/// is the one picked. Its owner adds one [`row_parts`] holding what the row shows.
pub(super) fn radio_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    t: &Theme,
) -> Radio {
    let hover = t.bg_hover;
    Radio::new(id)
        .accessibility_label(label)
        .checked(checked)
        .cursor_pointer()
        .flex_none()
        .items_center()
        .min_h_8()
        .text_color(t.text)
        .rounded(px(radius()))
        .px_2()
        .map(|row| {
            if checked {
                row.bg(t.bg_selected_muted)
            } else {
                row.hover(move |style| style.bg(hover))
            }
        })
}

/// What a [`radio_row`] shows beside its dot, set out in one line that can be cut to fit.
pub(super) fn row_parts() -> Div {
    // No width of its own, then as wide as the radio's column: the column takes the room the row
    // has left, where a line as wide as its text would push the row's end out of the list.
    div().flex().items_center().gap_2().w_0().min_w_full()
}

/// What a device is doing, beside a spinner while it changes.
fn status(
    id: ElementId,
    text: impl Into<SharedString>,
    turning: bool,
    t: &Theme,
) -> Stateful<gpui::Div> {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Status)
        .aria_label(text.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .when(turning, |d| {
            d.child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
        })
        .child(text)
}

impl AndroidPanel {
    /// The button that builds the app and runs it on the device `key`, starting the device first
    /// when it is stopped; a spinner on the device it is being run on.
    fn run_button(
        &self,
        id: (&'static str, usize),
        key: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme(cx);
        if self.run != Run::Idle && self.selected.as_deref() == Some(key) {
            return div()
                .id(id)
                .role(Role::Status)
                .aria_label(format!("Running the app on {name}"))
                .size_7()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .child(Spinner::new().with_size(gpui::px(14.)).color(t.text_muted))
                .into_any_element();
        }
        let key = key.to_string();
        patchwork_design_theme::button(id)
            .ghost()
            .small()
            .icon(IconName::Play)
            .accessibility_label(format!("Run the app on {name}"))
            .tooltip(format!("Run the app on {name}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.select(key.clone(), cx);
                this.run(cx);
            }))
            .into_any_element()
    }

    /// The menu of a stopped virtual device: starting it without running the app, and the
    /// other ways to start it.
    fn avd_items(this: &WeakEntity<Self>, avd: &str) -> Vec<PopupMenuItem> {
        let item =
            |label: &'static str, name: String, act: fn(&mut Self, &str, &mut Context<Self>)| {
                let this = this.clone();
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| act(this, &name, cx));
                })
            };
        let danger = |label: &'static str,
                      name: String,
                      act: fn(&mut Self, &str, &mut Context<Self>)| {
            let this = this.clone();
            PopupMenuItem::element(move |_, cx| div().text_color(cx.theme().danger).child(label))
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| act(this, &name, cx));
                })
        };
        vec![
            item("Start", avd.to_string(), |this, name, cx| {
                this.start(name, Boot::Quick, false, cx);
            })
            .icon(IconName::Play),
            item("Cold boot", avd.to_string(), |this, name, cx| {
                this.start(name, Boot::Cold, false, cx);
            })
            .icon(IconName::ArrowClockwise),
            danger("Wipe data…", avd.to_string(), |this, name, cx| {
                this.confirm = Some((name.to_string(), Confirm::Wipe));
                cx.notify();
            })
            .icon(IconName::ArrowCounterClockwise),
            PopupMenuItem::separator(),
            danger("Delete…", avd.to_string(), |this, name, cx| {
                this.confirm = Some((name.to_string(), Confirm::Delete));
                cx.notify();
            })
            .icon(IconName::Trash),
        ]
    }

    /// The button that opens the menu of what the running `device` can be asked.
    fn more_button(
        &self,
        id: (&'static str, usize),
        device: &Device,
        name: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let device = device.clone();
        patchwork_design_theme::button(id)
            .ghost()
            .small()
            .icon(IconName::DotsThree)
            .accessibility_label(format!("More for {name}"))
            .tooltip(format!("More for {name}"))
            .dropdown_menu(Self::panel_menu(cx.entity().downgrade(), move |_, this| {
                Self::device_items(this, &device)
            }))
            .into_any_element()
    }

    pub(super) fn avd_row(
        &self,
        i: usize,
        avd: &Avd,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = avd.name.clone();
        let device = self.device_of(&avd.name);
        let busy = self.busy.get(&avd.name).copied();
        let checked = self.selected.as_ref() == Some(&avd.name);
        let version = match &avd.android_version {
            Some(version) => format!("API {} · Android {version}", avd.api),
            None => format!("API {}", avd.api),
        };
        let facts = format!("{version} · {} · {}", avd.abi, avd.variant);
        let state = match (busy, device) {
            (Some(Busy::Starting), _) => "Starting",
            (Some(Busy::Stopping), _) => "Stopping",
            (Some(Busy::Deleting), _) => "Deleting",
            (None, Some(d)) if d.state != DeviceState::Online => "Starting",
            (None, Some(_)) => "Running",
            (None, None) => "Stopped",
        };
        let turning = busy.is_some() || state == "Starting";
        let label = format!("{}, {facts}, {state}", avd.display_name);

        let mut controls: Vec<AnyElement> = Vec::new();
        match (busy, device) {
            (None, Some(d)) => {
                let (name, serial) = (name.clone(), d.serial.clone());
                if d.state == DeviceState::Online {
                    controls.push(self.run_button(("avd-run", i), &name, &avd.display_name, cx));
                }
                if d.state == DeviceState::Online {
                    controls.push(self.more_button(("avd-tools", i), d, &avd.display_name, cx));
                }
                controls.push(
                    patchwork_design_theme::button(("avd-stop", i))
                        .ghost()
                        .small()
                        .size_6()
                        .p_0()
                        .child(icon(IconName::Stop, 16.))
                        .accessibility_label(format!("Stop {}", avd.display_name))
                        .tooltip(format!("Stop {}", avd.display_name))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.stop(&name, serial.clone(), cx);
                        }))
                        .into_any_element(),
                );
            }
            (None, None) => {
                let more = name.clone();
                controls.push(self.run_button(("avd-run", i), &name, &avd.display_name, cx));
                controls.push(
                    patchwork_design_theme::button(("avd-more", i))
                        .ghost()
                        .small()
                        .icon(IconName::DotsThree)
                        .accessibility_label(format!("More for {}", avd.display_name))
                        .tooltip(format!("More for {}", avd.display_name))
                        .dropdown_menu(Self::panel_menu(cx.entity().downgrade(), move |_, this| {
                            Self::avd_items(this, &more)
                        }))
                        .into_any_element(),
                );
            }
            // Nothing while it starts, stops or is deleted.
            (Some(_), _) => {}
        }
        let parts = row_parts()
            .child(icon(IconName::DeviceMobile, 16.).text_color(t.text_muted))
            .child(
                div()
                    .id(("avd-text", i))
                    .flex_1()
                    .min_w_0()
                    .py_1()
                    // The name and facts are cut to fit; hovering shows them whole.
                    .tooltip({
                        let full: SharedString = format!("{}\n{facts}", avd.display_name).into();
                        move |window, cx| {
                            gpui::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                        }
                    })
                    .child(div().truncate().child(avd.display_name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child(facts),
                    ),
            )
            .child(status(("avd-status", i).into(), state, turning, t))
            .children(controls);
        let row = radio_row(("avd", i), label, checked, t)
            .child(parts)
            .on_click(cx.listener({
                let name = name.clone();
                move |this, _, _, cx| this.select(name.clone(), cx)
            }));
        let Some(asked) = self
            .confirm
            .as_ref()
            .filter(|(of, _)| of == &avd.name)
            .map(|(_, asked)| *asked)
        else {
            return row.into_any_element();
        };
        let (question, action) = match asked {
            Confirm::Wipe => ("Erase its apps and data, then start it?", "Wipe data"),
            Confirm::Delete => ("Delete this device, with its apps and data?", "Delete"),
        };
        let wipe = name.clone();
        div()
            .flex()
            .flex_col()
            .child(row)
            .child(
                div()
                    .id(("avd-wipe", i))
                    .role(Role::Group)
                    .aria_label(format!("{action}: {}", avd.display_name))
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl_7()
                    .pr_2()
                    .pb_1p5()
                    .text_size(px(fs_sm()))
                    .child(div().flex_1().min_w_0().child(question))
                    .child(
                        patchwork_design_theme::button(("avd-wipe-cancel", i))
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        patchwork_design_theme::button(("avd-wipe-confirm", i))
                            .small()
                            .danger()
                            .accessibility_label(action)
                            .child(action)
                            .on_click(cx.listener(move |this, _, _, cx| match asked {
                                Confirm::Wipe => this.start(&wipe, Boot::Wipe, false, cx),
                                Confirm::Delete => this.delete(&wipe, cx),
                            })),
                    ),
            )
            .into_any_element()
    }

    /// A phone or tablet, or an emulator whose virtual device is not one of the user's own.
    pub(super) fn device_row(
        &self,
        i: usize,
        device: &Device,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = device_key(device);
        let checked = self.selected.as_ref() == Some(&key);
        let name = device
            .avd
            .clone()
            .or_else(|| device.model.clone())
            .unwrap_or_else(|| device.serial.clone());
        let state = match &device.state {
            DeviceState::Online => "Connected".to_string(),
            DeviceState::Offline => "Offline".to_string(),
            DeviceState::Unauthorized => "Unauthorized".to_string(),
            DeviceState::NoPermissions => "No permission".to_string(),
            DeviceState::Other(state) => state.clone(),
        };
        let stopping = self.busy.get(&key) == Some(&Busy::Stopping);
        let state = if stopping {
            "Stopping".to_string()
        } else {
            state
        };
        let label = format!("{name}, {}, {state}", device.serial);
        let problem = android::problem(device)
            .filter(|_| !stopping)
            .map(|e| e.to_string());
        let run = (device.state == DeviceState::Online && problem.is_none() && !stopping)
            .then(|| self.run_button(("device-run", i), &key, &name, cx));
        let more = (device.state == DeviceState::Online && !stopping)
            .then(|| self.more_button(("device-tools", i), device, &name, cx));
        // An emulator can be asked to close; a phone is unplugged.
        let stop = (device.emulator && !stopping).then(|| {
            let (key, serial) = (key.clone(), device.serial.clone());
            patchwork_design_theme::button(("device-stop", i))
                .ghost()
                .small()
                .size_6()
                .p_0()
                .child(icon(IconName::Stop, 16.))
                .accessibility_label(format!("Stop {name}"))
                .tooltip(format!("Stop {name}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.stop(&key, serial.clone(), cx);
                }))
        });
        let glyph = if device.emulator {
            IconName::DeviceMobile
        } else {
            IconName::Plug
        };
        let parts = row_parts()
            .child(icon(glyph, 16.).text_color(t.text_muted))
            .child(
                div()
                    .id(("device-text", i))
                    .flex_1()
                    .min_w_0()
                    .py_1()
                    .tooltip({
                        let full: SharedString = format!("{name}\n{}", device.serial).into();
                        move |window, cx| {
                            gpui::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                        }
                    })
                    .child(div().truncate().child(name))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child(device.serial.clone()),
                    ),
            )
            .child(
                status(("device-status", i).into(), state, stopping, t)
                    .when(problem.is_some(), |s| s.text_color(t.warning)),
            )
            .children(run)
            .children(more)
            .children(stop);
        let row = radio_row(("device", i), label, checked, t)
            .child(parts)
            .on_click(cx.listener(move |this, _, _, cx| this.select(key.clone(), cx)));
        match problem {
            None => row.into_any_element(),
            Some(problem) => div()
                .flex()
                .flex_col()
                .child(row)
                .child(
                    div()
                        .id(("device-problem", i))
                        .role(Role::Alert)
                        .pl_7()
                        .pr_2()
                        .pb_1p5()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(problem),
                )
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{radio_row, row_parts};
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{Bounds, Pixels, TestAppContext, Window, div, prelude::*, px};
    use patchwork_design_theme::Theme;

    /// The width of the list the row is drawn in.
    const LIST: f32 = 240.;

    /// A device's row in a list as the panel's: a name cut to fit, then a control at its end.
    struct Row(&'static str);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(LIST)).flex().flex_col().child(
                radio_row("row", self.0, true, &Theme::dark()).child(
                    row_parts()
                        .child(
                            div()
                                .id("name")
                                .test_support()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(self.0),
                        )
                        .child(div().id("end").test_support().flex_none().size_4()),
                ),
            )
        }
    }

    /// Where the name and the control at the row's end are drawn for a device called `name`.
    fn drawn(cx: &mut TestAppContext, name: &'static str) -> (Bounds<Pixels>, Bounds<Pixels>) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        let (_, cx) = cx.add_window_view(move |_, _| Row(name));
        cx.update(|window, cx| {
            window.render_frame(cx);
            (window.find("name").bounds(), window.find("end").bounds())
        })
    }

    #[gpui::test]
    fn a_long_name_is_cut_so_the_controls_stay_in_the_row(cx: &mut TestAppContext) {
        let (name, end) = drawn(
            cx,
            "Pixel 9 Pro Fold with a name far longer than the panel is wide API 36",
        );
        assert!(
            end.right() <= px(LIST),
            "the control ends at {:?}, outside the {LIST}px list",
            end.right()
        );
        assert!(name.right() <= end.left());
    }

    #[gpui::test]
    fn a_short_name_leaves_the_controls_at_the_right_edge(cx: &mut TestAppContext) {
        let (name, end) = drawn(cx, "Pixel 9");
        assert!(name.left() < end.left());
        // The row's padding is all that is between the control and the list's edge.
        assert_eq!(end.right(), px(LIST - 8.));
    }
}
