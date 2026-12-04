//! The machines projects can live on: this computer and the SSH hosts, each with the kind of
//! machine it is.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::scroll::ScrollableElement as _;
use patchwork_design_theme::icons::Spinner;
use gpui::{EventEmitter, FontWeight, Role, SharedString, Window, div, prelude::*, px};
use patchwork_services::platform::files::browse::{self, Machine};
use patchwork_services::platform::machine::device::{self, Kind};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{fs_md, fs_sm, radius_sm, theme};

/// The icon for a kind of machine: a desktop, a laptop, or a drive for anything else.
#[must_use]
pub(crate) fn kind_icon(kind: Kind) -> IconName {
    match kind {
        Kind::Desktop => IconName::Desktop,
        Kind::Laptop => IconName::Laptop,
        Kind::Other => IconName::HardDrives,
    }
}

/// A device was picked: the SSH host's alias, or none for this computer.
pub struct OpenDevice(pub Option<String>);

pub struct DevicesView {
    /// The machines, once read, each with its kind once it answered.
    devices: Option<Vec<(Machine, Option<Kind>)>>,
    /// Counts the loads started, so an older load's answers are dropped.
    run: usize,
}

impl EventEmitter<OpenDevice> for DevicesView {}

impl DevicesView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            devices: None,
            run: 0,
        };
        this.load(false, cx);
        this
    }

    /// Reads the machines, then asks each what it is, off the UI thread. A host that is slow to
    /// answer holds up only its own icon. `fresh` asks each host again, where it would otherwise
    /// say what the host answered before.
    fn load(&mut self, fresh: bool, cx: &mut Context<Self>) {
        self.run += 1;
        let run = self.run;
        self.devices = None;
        patchwork_design_theme::tasks::off_thread(
            cx,
            browse::machines,
            move |this, machines, cx| {
                if this.run != run {
                    return;
                }
                for (i, machine) in machines.iter().enumerate() {
                    let machine = machine.clone();
                    let task = cx.background_spawn(async move {
                        if fresh {
                            device::forget(&machine);
                        }
                        device::kind(&machine)
                    });
                    cx.spawn(async move |this, cx| {
                        let kind = task.await;
                        this.update(cx, |this, cx| {
                            if this.run != run {
                                return;
                            }
                            if let Some((_, slot)) =
                                this.devices.as_mut().and_then(|d| d.get_mut(i))
                            {
                                *slot = Some(kind);
                                cx.notify();
                            }
                        })
                    })
                    .detach();
                }
                this.devices = Some(machines.into_iter().map(|m| (m, None)).collect());
                cx.notify();
            },
        );
        cx.notify();
    }

    /// The machines, once read, each with its kind once it answered.
    pub(crate) fn machines(&self) -> Option<&[(Machine, Option<Kind>)]> {
        self.devices.as_deref()
    }
}

impl Render for DevicesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let fg = t.text;
        let heading = div()
            .h_8()
            .mt_1p5()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .pl_3()
            .pr_3()
            .text_size(px(fs_md()))
            .font_weight(FontWeight::SEMIBOLD)
            .child("Devices")
            .child(
                patchwork_design_theme::button("refresh-devices")
                    .ghost()
                    .small()
                    .icon(IconName::ArrowsClockwise)
                    .accessibility_label("Refresh devices")
                    .tooltip("Refresh devices")
                    .on_click(cx.listener(|this, _, _, cx| this.load(true, cx))),
            );
        let rows = self
            .devices
            .iter()
            .flatten()
            .enumerate()
            .map(|(i, (m, kind))| {
                let name = m.name.clone();
                let host = (!m.local).then(|| m.name.clone());
                let mark = match kind {
                    Some(kind) => icon(kind_icon(*kind), 16.).into_any_element(),
                    None => Spinner::new()
                        .with_size(gpui::px(14.))
                        .color(t.text_muted)
                        .into_any_element(),
                };
                patchwork_design_theme::button(SharedString::from(format!("device-{i}")))
                    .ghost()
                    .accessibility_label(name.clone())
                    .role(Role::ListItem)
                    .h(px(patchwork_design_theme::roomy(28.)))
                    .mx_1()
                    .px_2()
                    .rounded(px(radius_sm()))
                    .text_color(fg)
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(fs_md()))
                            .child(
                                div()
                                    .w_4()
                                    .flex_none()
                                    .flex()
                                    .justify_center()
                                    .text_color(t.text_muted)
                                    .child(mark),
                            )
                            .child(div().min_w_0().flex_1().truncate().child(name))
                            .when(m.local, |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .text_size(px(fs_sm()))
                                        .text_color(t.text_subtle)
                                        .child("This computer"),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenDevice(host.clone()))))
            });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(heading)
            .child(
                div()
                    .id("devices")
                    .role(Role::List)
                    .aria_label("Devices")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .when(self.devices.is_none(), |d| {
                        d.child(
                            div()
                                .id("devices-loading")
                                .px_3()
                                .role(Role::Status)
                                .aria_label("Loading devices")
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(fs_md()))
                                .text_color(t.text_muted)
                                .child(Spinner::new().with_size(gpui::px(14.)).color(t.text_muted))
                                .child("Looking for devices…"),
                        )
                    })
                    .children(rows)
                    // With no SSH hosts, a greyed row in the hosts' place says so, laid out like
                    // the rows above it.
                    .when(self.devices.as_ref().is_some_and(|d| d.len() == 1), |d| {
                        d.child(
                            div()
                                .id("device-none")
                                .role(Role::ListItem)
                                .aria_label("No remote devices available")
                                .h(px(patchwork_design_theme::roomy(28.)))
                                .mx_1()
                                .px_2()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(fs_md()))
                                .text_color(t.text_muted)
                                .child(
                                    div()
                                        .w_4()
                                        .flex_none()
                                        .flex()
                                        .justify_center()
                                        .child(icon(IconName::HardDrives, 16.)),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .child("No remote devices available"),
                                ),
                        )
                    })
                    .overflow_y_scrollbar(),
            )
    }
}
