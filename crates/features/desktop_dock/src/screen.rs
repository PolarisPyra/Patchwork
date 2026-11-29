//! The Screen tab under the chat: the screen as an agent with computer use sees it.

// Rust guideline compliant 2026-11-28

use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use patchwork_design_icons::Spinner;
use gpui::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui::component::tooltip::Tooltip;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, Image, ImageFormat, ObjectFit, Pixels, Role, Size, Task, Window, canvas, div, img,
    prelude::*, px,
};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, radius_sm, theme};

use patchwork_design_icons::icon;

use crate::Dock;

/// How long Live waits after a capture finishes before taking the next. A capture itself takes
/// about four seconds on Wayland, so a fixed timer would pile them up.
const LIVE_GAP: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct ScreenState {
    shot: Option<(Arc<Image>, u32, u32)>,
    error: Option<String>,
    busy: bool,
    pub live: bool,
    pub(crate) capture: Option<Task<()>>,
    /// The room the picture has, which it shrinks to fit.
    area: Option<Size<Pixels>>,
}

impl Dock {
    /// Takes a picture of the screen, and with Live on, another a beat after it comes back.
    pub(crate) fn capture(&mut self, cx: &mut Context<Self>) {
        if self.screen.busy {
            return;
        }
        self.screen.busy = true;
        let task = cx.background_spawn(async {
            let shot = patchwork_client::local::core::computer::screenshot()?;
            let image = Arc::new(Image::from_bytes(ImageFormat::Png, shot.png));
            Ok::<_, patchwork_client::local::core::Error>((
                image,
                shot.screen_width,
                shot.screen_height,
            ))
        });
        self.screen.capture = Some(cx.spawn(async move |this, cx| {
            let shot = task.await;
            let Ok(live) = this.update(cx, |this, cx| {
                this.screen.busy = false;
                match shot {
                    Ok(shot) => {
                        this.screen.shot = Some(shot);
                        this.screen.error = None;
                    }
                    Err(e) => this.screen.error = Some(e.to_string()),
                }
                cx.notify();
                this.screen.live
            }) else {
                return;
            };
            if live {
                cx.background_executor().timer(LIVE_GAP).await;
                let _ = this.update(cx, |this, cx| {
                    if this.screen.live && this.tab == crate::DockTab::Screen && this.visible {
                        this.screen.capture = None;
                        this.capture(cx);
                    }
                });
            }
        }));
        cx.notify();
    }

    pub(crate) fn screen_view(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        if !self.computer_use {
            return div()
                .flex()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .p_3()
                .child(
                    Empty::new().header(
                        EmptyHeader::new()
                            .title(EmptyTitle::new().child("Computer use is off"))
                            .description(
                                EmptyDescription::new()
                                    .child("Turn it on under Settings → Permissions"),
                            ),
                    ),
                )
                .into_any_element();
        }
        let busy = self.screen.busy;
        let live = self.screen.live;
        let fg = t.text;
        // The picture is drawn no larger than it is, and smaller when it has to fit.
        let fit = match (&self.screen.shot, self.screen.area) {
            (Some((_, w, h)), Some(area)) => (f32::from(area.width) / *w as f32)
                .min(f32::from(area.height) / *h as f32)
                .min(1.),
            _ => 1.,
        };
        let status = match (&self.screen.error, &self.screen.shot) {
            (Some(e), _) => Some(
                div()
                    .id("screen-error")
                    .role(Role::Alert)
                    .min_w_0()
                    .truncate()
                    .text_color(t.danger)
                    .tooltip({
                        let e = gpui::SharedString::from(e.clone());
                        move |window, cx| Tooltip::new(e.clone()).build(window, cx)
                    })
                    .child(e.clone()),
            ),
            (None, Some((_, w, h))) => {
                let scale = (fit * 100.).round() as u32;
                Some(
                    div()
                        .id("screen-size")
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_muted)
                        .child(if scale == 100 {
                            format!("{w}×{h}")
                        } else {
                            format!("{w}×{h} · shown at {scale}%")
                        }),
                )
            }
            (None, None) => None,
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .h_7()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_3()
                    .text_size(px(fs_sm()))
                    .child(
                        patchwork_design_theme::button("screen-capture")
                            .small()
                            .disabled(busy)
                            .accessibility_label("Capture")
                            .child(if busy {
                                Spinner::new()
                                    .with_size(gpui::px(12.))
                                    .color(t.text_muted)
                                    .into_any_element()
                            } else {
                                icon(IconName::Camera, 12.).into_any_element()
                            })
                            .child("Capture")
                            .when(!busy, |b| {
                                b.on_click(cx.listener(|this, _, _, cx| this.capture(cx)))
                            }),
                    )
                    .child(
                        patchwork_design_theme::button("screen-live")
                            .small()
                            .accessibility_label("Live")
                            .toggled(live)
                            .when(live, |b| b.bg(t.bg_selected_muted).text_color(fg))
                            .child("Live")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.screen.live = !this.screen.live;
                                if this.screen.live && !this.screen.busy {
                                    this.capture(cx);
                                }
                                cx.notify();
                            })),
                    )
                    .children(status),
            )
            .child(
                div()
                    .flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .px_3()
                    .pb_2()
                    .child({
                        let this = cx.entity().downgrade();
                        canvas(
                            move |bounds, _, cx| {
                                let _ = this.update(cx, |this, cx| {
                                    // Less the picture's 1px border on each side.
                                    let room = bounds.size - Size::new(px(2.), px(2.));
                                    if this.screen.area != Some(room) {
                                        this.screen.area = Some(room);
                                        cx.notify();
                                    }
                                });
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_3()
                        .right_3()
                        .bottom_2()
                    })
                    .children(self.screen.shot.as_ref().map(|(image, w, h)| {
                        img(Arc::clone(image))
                            .aria_label("The screen as the agent sees it")
                            .flex_none()
                            .w(px(*w as f32 * fit + 2.))
                            .h(px(*h as f32 * fit + 2.))
                            .object_fit(ObjectFit::Contain)
                            .rounded(px(radius_sm()))
                            .border_1()
                            .border_color(t.border)
                    }))
                    // Nothing taken yet: say how to get the first picture.
                    .when(self.screen.shot.is_none() && !busy, |d| {
                        d.child(
                            Empty::new().header(
                                EmptyHeader::new()
                                    .title(EmptyTitle::new().child("No capture yet"))
                                    .description(
                                        EmptyDescription::new()
                                            .child("Press Capture to see the screen"),
                                    ),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }
}
