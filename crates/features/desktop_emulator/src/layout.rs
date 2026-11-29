//! The Android panel drawn: its header, what is wrong, the devices, and the
//! SDK it found.

// Rust guideline compliant 2026-11-28

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::ButtonCustomVariant;
use gpui::component::input::Input;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use patchwork_design_icons::Spinner;
use gpui::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui::component::tooltip::Tooltip;
use gpui::{
    AnyElement, ExternalPaths, FontWeight, KeyDownEvent, Role, SharedString, Window, div,
    prelude::*, px, relative,
};
use patchwork_client::local::core::Error;
use patchwork_client::local::core::android::{self as android, Sdk};

use super::devices::AndroidPanel;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{font_mono, fs_lg, fs_sm, fs_xs, radius, radius_lg, Theme, theme};

use patchwork_design_icons::icon;

/// What dismissing an alert does.
pub(super) type Dismiss = fn(&mut AndroidPanel);

impl Render for AndroidPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let header = self.header(&t, cx);
        let body = self.body(&t, cx);
        let footer = self.footer(&t, cx);
        let run_bar = self.run_bar(&t, cx);
        let log = self.log_view(&t, cx);
        let screen = self
            .screen
            .clone()
            .filter(|_| self.create.is_none() && self.sheet.is_none());
        let drop_bg = t.bg_hover;
        div()
            .id("android-panel")
            .role(Role::Complementary)
            .aria_label("Android devices")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key != "escape" {
                    return;
                }
                // Escape backs out of what is open, innermost first.
                if this.confirm.take().is_some() {
                    cx.notify();
                } else if this.sheet.is_some() {
                    this.close_sheet(window, cx);
                } else if this.sdk_editing {
                    this.sdk_editing = false;
                    cx.notify();
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            // An APK dropped anywhere on the panel is installed on the device picked.
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_bg))
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| this.dropped(files, cx)))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(t.bg_editor)
            .border_l_1()
            .border_color(t.border)
            .child(header)
            .children(run_bar)
            .child(
                div()
                    .relative()
                    .min_h_0()
                    // While a screen shows under them, the devices take the room they need, up to half
                    // the panel, and scroll past that.
                    .map(|list| {
                        if screen.is_some() {
                            list.max_h(relative(0.5))
                                .border_b_1()
                                .border_color(t.border)
                        } else {
                            list.flex_1()
                        }
                    })
                    .child(
                        div()
                            .id("android-body")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .gap_3()
                            .py_4()
                            .px_5()
                            .children(body),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .children(screen)
            .children(log)
            .children(footer)
    }
}

impl AndroidPanel {
    fn header(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_none()
            .py_4()
            .px_5()
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .size_9()
                    .rounded(px(radius_lg()))
                    .bg(t.bg_accent_soft)
                    .text_color(t.accent_text)
                    .child(icon(IconName::DeviceMobile, 18.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("android-title")
                            .role(Role::Heading)
                            .text_size(px(fs_lg()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child("Android devices"),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child(format!(
                                "{} · {}",
                                self.project.framework.label(),
                                self.folder()
                            )),
                    ),
            )
            .child(
                patchwork_design_theme::button("close-android")
                    .ghost()
                    .small()
                    .icon(IconName::X)
                    .accessibility_label("Close Android devices")
                    .tooltip("Close Android devices")
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
    }

    /// The panel's parts under the header, top to bottom.
    fn body(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts: Vec<AnyElement> = Vec::new();
        if let Some(failure) = &self.failure {
            let dismiss: Dismiss = |this| this.failure = None;
            parts.push(self.alert("failure", failure, Some(dismiss), t, cx));
        }
        parts.extend(self.progress(t, cx));
        let Some(snapshot) = &self.snapshot else {
            parts.push(
                div()
                    .id("android-loading")
                    .role(Role::Status)
                    .aria_label("Looking for the Android SDK")
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_color(t.text_muted)
                    .child(Spinner::new().with_size(gpui::px(14.)).color(t.text_muted))
                    .child("Looking for the Android SDK")
                    .into_any_element(),
            );
            return parts;
        };
        let sdk = match &snapshot.sdk {
            Ok(sdk) => sdk,
            Err(e) => {
                parts.push(self.alert("no-sdk", e, None, t, cx));
                parts.push(self.sdk_form(cx));
                return parts;
            }
        };
        for (i, missing) in android::missing_tools(sdk).iter().enumerate() {
            parts.push(self.alert(&format!("missing-{i}"), missing, None, t, cx));
        }
        if let Some(problem) = &self.acceleration {
            parts.push(self.alert("acceleration", problem, None, t, cx));
        }
        if let Err(e) = &snapshot.devices {
            parts.push(self.alert("devices-error", e, None, t, cx));
            parts.push(
                div()
                    .child(
                        patchwork_design_theme::button("android-devices-retry")
                            .label("Retry")
                            .small()
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .into_any_element(),
            );
        }
        if let Some(create) = self.create_view(t, cx) {
            parts.push(create);
            return parts;
        }
        if let Some(sheet) = self.sheet_view(t, cx) {
            parts.push(sheet);
            return parts;
        }
        let can_create = sdk.avdmanager.is_some();
        parts.push(
            section("Virtual devices", t)
                .when(can_create, |row| {
                    row.child(
                        patchwork_design_theme::button("android-new-device")
                            .small()
                            .accessibility_label("New device")
                            .child(icon(IconName::Plus, 14.))
                            .child("New device…")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_create(window, cx)),
                            ),
                    )
                })
                .into_any_element(),
        );
        if snapshot.avds.is_empty() {
            parts.push(
                Empty::new()
                    .p_4()
                    .header({
                        let header = EmptyHeader::new()
                            .title(EmptyTitle::new().child(no_avds_title(can_create)));
                        // The empty list says how to fill it.
                        if can_create {
                            header.description(
                                EmptyDescription::new().child("Choose New device… to make one."),
                            )
                        } else {
                            header
                        }
                    })
                    .into_any_element(),
            );
        } else {
            parts.push(
                list("android-avds", "Virtual devices")
                    .children(
                        snapshot
                            .avds
                            .iter()
                            .enumerate()
                            .map(|(i, avd)| self.avd_row(i, avd, t, cx)),
                    )
                    .into_any_element(),
            );
        }
        // Emulators running one of the virtual devices above show on its row.
        let connected: Vec<_> = self
            .devices()
            .iter()
            .filter(|device| {
                !device
                    .avd
                    .as_ref()
                    .is_some_and(|avd| snapshot.avds.iter().any(|known| &known.name == avd))
            })
            .collect();
        parts.push(
            section("Connected devices", t)
                .child(
                    patchwork_design_theme::button("android-pair")
                        .small()
                        .accessibility_label("Pair a phone over Wi-Fi")
                        .child(icon(IconName::PlugsConnected, 14.))
                        .child("Pair over Wi-Fi…")
                        .on_click(cx.listener(|this, _, window, cx| this.open_pair(window, cx))),
                )
                .into_any_element(),
        );
        if connected.is_empty() {
            parts.push(
                Empty::new()
                    .p_4()
                    .header(
                        EmptyHeader::new()
                            .title(EmptyTitle::new().child("No phones connected"))
                            .description(EmptyDescription::new().child(
                                "Plug in a phone with USB debugging on, or pair one over Wi-Fi.",
                            )),
                    )
                    .into_any_element(),
            );
        } else {
            parts.push(
                list("android-connected", "Connected devices")
                    .children(
                        connected
                            .into_iter()
                            .enumerate()
                            .map(|(i, device)| self.device_row(i, device, t, cx)),
                    )
                    .into_any_element(),
            );
        }
        parts
    }

    /// The SDK in use and what named it, with the way to point at another.
    fn footer(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sdk: &Sdk = self.sdk()?;
        let body = if self.sdk_editing {
            self.sdk_form(cx)
        } else {
            let path = sdk.root.to_string_lossy().into_owned();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("android-sdk-path")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .tooltip({
                            let full: SharedString = path.clone().into();
                            move |window, cx| Tooltip::new(full.clone()).build(window, cx)
                        })
                        .child(format!("SDK: {path}")),
                )
                .child(
                    patchwork_design_theme::button("android-sdk-change")
                        .custom(ButtonCustomVariant::new(cx).foreground(t.accent_text))
                        .accessibility_label("Change the Android SDK folder")
                        .h_auto()
                        .p_0()
                        .child(div().text_size(px(fs_sm())).child("Change…"))
                        .on_click(cx.listener(|this, _, window, cx| this.edit_sdk(window, cx))),
                )
                .into_any_element()
        };
        Some(
            div()
                .flex_none()
                .border_t_1()
                .border_color(t.border)
                .py_2()
                .px_5()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(body)
                .into_any_element(),
        )
    }

    /// The field that sets the SDK's folder by hand.
    fn sdk_form(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("android-sdk-form")
            .role(Role::Form)
            .aria_label("Android SDK folder")
            .flex()
            .items_center()
            .gap_2()
            .child(
                Input::new(&self.sdk_field)
                    .flex_1()
                    .font_family(font_mono())
                    .aria_label("Android SDK folder"),
            )
            .child(
                patchwork_design_theme::button("android-sdk-save")
                    .primary()
                    .small()
                    .accessibility_label("Use this SDK folder")
                    .child("Use")
                    .on_click(cx.listener(|this, _, _, cx| this.save_sdk(cx))),
            )
            .into_any_element()
    }

    /// An error: what went wrong and what to do, with what the tool printed behind a disclosure.
    pub(super) fn alert(
        &self,
        id: &str,
        error: &Error,
        dismiss: Option<Dismiss>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let detail = match error {
            Error::Tool { detail, .. } if !detail.trim().is_empty() => Some(detail.clone()),
            _ => None,
        };
        let open = self.open_details.contains(id);
        let key = id.to_string();
        div()
            .id(SharedString::from(format!("android-alert-{id}")))
            .role(Role::Alert)
            .flex()
            .flex_col()
            .gap_1p5()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.danger)
            .bg(t.danger_soft)
            .py_2()
            .px_2p5()
            .text_size(px(fs_sm()))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(icon(IconName::Warning, 14.).mt_0p5().text_color(t.danger))
                    .child(div().flex_1().min_w_0().child(error.to_string()))
                    .when_some(dismiss, |row, dismiss| {
                        row.child(
                            patchwork_design_theme::button(SharedString::from(format!(
                                "android-dismiss-{id}"
                            )))
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .accessibility_label("Dismiss")
                            .tooltip("Dismiss")
                            .size_5()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    dismiss(this);
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
            .when_some(detail, |alert, detail| {
                alert
                    .child(
                        patchwork_design_theme::button(SharedString::from(format!(
                            "android-detail-{id}"
                        )))
                        .custom(ButtonCustomVariant::new(cx).foreground(t.text_muted))
                        .small()
                        .accessibility_label("Tool output")
                        .aria_expanded(open)
                        .h_auto()
                        .p_0()
                        .child(icon(
                            if open {
                                IconName::CaretDown
                            } else {
                                IconName::CaretRight
                            },
                            12.,
                        ))
                        .child(div().text_size(px(fs_sm())).child("Tool output"))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_detail(&key, cx))),
                    )
                    .when(open, |alert| {
                        alert.child(
                            div()
                                .id(SharedString::from(format!("android-output-{id}")))
                                .role(Role::Region)
                                .aria_label("Tool output")
                                .tab_index(0)
                                .max_h(px(220.))
                                .overflow_y_scrollbar()
                                .rounded(px(radius()))
                                .bg(t.bg_app)
                                .p_2()
                                .font_family(font_mono())
                                .text_size(px(fs_xs()))
                                .text_color(t.text_muted)
                                .children(detail.lines().map(|line| {
                                    div().min_h_2().child(SharedString::from(line.to_string()))
                                })),
                        )
                    })
            })
            .into_any_element()
    }
}

/// A section's name, with room for its action at the right.
fn section(name: &'static str, t: &Theme) -> gpui::Div {
    div().flex().items_center().min_h_7().child(
        div()
            .id(name)
            .role(Role::Heading)
            .flex_1()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text)
            .child(name),
    )
}

/// The box a section's devices are listed in, one of which is picked.
fn list(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(label)
        .flex()
        .flex_col()
        .gap_0p5()
}

/// Names the empty device list: "yet" only when the user can make one here.
fn no_avds_title(can_create: bool) -> &'static str {
    if can_create {
        "No virtual devices yet"
    } else {
        "No virtual devices"
    }
}

#[cfg(test)]
mod tests {
    use super::no_avds_title;

    #[test]
    fn the_empty_device_list_says_yet_only_when_one_can_be_made() {
        assert_eq!(no_avds_title(true), "No virtual devices yet");
        assert_eq!(no_avds_title(false), "No virtual devices");
    }
}
