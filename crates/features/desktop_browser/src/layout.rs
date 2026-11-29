//! The browser view drawn: back, forward, reload and the address over the page, the page's
//! picture taking the pointer and keys, and the prompt to install a browser when none is.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader};
use patchwork_design_icons::Spinner;
use gpui::component::toolbar::{Toolbar, ToolbarGroup};
use std::sync::Arc;

use gpui::{
    AnyElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Role,
    ScrollEvent, SharedString, Window, canvas, div, img, prelude::*, px,
};
use patchwork_client::local::core::browser::{BrowserCommand, INSTALL_URL, MouseAction};

use super::headless_page::BrowserView;
use gpui::component::input::Input;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_sm, theme};

impl BrowserView {
    fn toolbar(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let address = self.address_field(window, cx);
        let nav = |id: &'static str, label: &'static str, glyph: IconName, on: bool| {
            patchwork_design_theme::button(id)
                .ghost()
                .icon(glyph)
                .accessibility_label(label)
                .tooltip(label)
                .disabled(!on)
        };
        let (reload_label, reload_icon) = if self.loading && self.sender.is_some() {
            ("Stop", IconName::X)
        } else {
            ("Reload", IconName::ArrowClockwise)
        };
        Toolbar::new("browser-toolbar")
            .w_full()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(t.border)
            .child(
                ToolbarGroup::new("browser-navigation")
                    .label("Page")
                    .child(
                        nav("browser-back", "Back", IconName::ArrowLeft, self.back).on_click(
                            cx.listener(|this, _, _, _| {
                                if this.back {
                                    this.send(BrowserCommand::Back);
                                }
                            }),
                        ),
                    )
                    .child(
                        nav(
                            "browser-forward",
                            "Forward",
                            IconName::ArrowRight,
                            self.forward,
                        )
                        .on_click(cx.listener(|this, _, _, _| {
                            if this.forward {
                                this.send(BrowserCommand::Forward);
                            }
                        })),
                    )
                    .child(
                        nav("browser-reload", reload_label, reload_icon, true)
                            .on_click(cx.listener(|this, _, _, cx| this.reload_or_stop(cx))),
                    ),
            )
            .content(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&address).xsmall().aria_label("Address")),
            )
            .child(
                patchwork_design_theme::button("browser-external")
                    .ghost()
                    .icon(IconName::ArrowSquareOut)
                    .accessibility_label("Open in browser")
                    .tooltip("Open in browser")
                    .on_click(cx.listener(|this, _, _, cx| cx.open_url(&this.url))),
            )
            .into_any_element()
    }

    /// Asks for a browser, since none is installed.
    fn install(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        Empty::new()
            .flex_1()
            .header(
                EmptyHeader::new().description(
                    EmptyDescription::new()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(div().id("browser-missing").role(Role::Alert).child(
                            "Showing pages needs Google Chrome or another Chromium browser",
                        )),
                ),
            )
            .content(
                EmptyContent::new().child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            patchwork_design_theme::button("browser-install")
                                .primary()
                                .small()
                                .label("Get Google Chrome")
                                .on_click(|_, _, cx| cx.open_url(INSTALL_URL)),
                        )
                        .child(
                            patchwork_design_theme::button("browser-retry")
                                .small()
                                .label("Try again")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let url = this.url.clone();
                                    this.start(url, cx);
                                })),
                        ),
                ),
            )
            .into_any_element()
    }

    /// What is shown while there is no picture: the error, or that it is loading.
    fn waiting(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        match &self.error {
            // The toolbar's Reload can be hidden, so the error carries its own.
            Some(e) => div()
                .id("browser-error")
                .role(Role::Alert)
                .p_4()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(e.clone())
                .child(
                    patchwork_design_theme::button("browser-error-reload")
                        .label("Reload")
                        .small()
                        .outline()
                        .on_click(cx.listener(|this, _, _, cx| this.reload_or_stop(cx))),
                )
                .into_any_element(),
            None => div()
                .id("browser-waiting")
                .role(Role::Status)
                .aria_label("Loading the page")
                .child(Spinner::new().with_size(gpui::px(16.)).color(t.text_muted))
                .into_any_element(),
        }
    }

    fn page(&self, t: &Theme, scale: f32, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let name: SharedString = if self.title.is_empty() {
            self.label.clone().into()
        } else {
            format!("{}: {}", self.label, self.title).into()
        };
        div()
            .id("browser-page")
            .role(Role::Application)
            .aria_label(name)
            .tab_index(0)
            .track_focus(&self.focus)
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.paper())
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if this.fit(bounds, window, cx) {
                                cx.notify();
                            }
                        });
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .map(|page| match &self.image {
                // Drawn at its own size, so a frame from before a resize is never stretched.
                Some(image) => {
                    let size = image.size(0);
                    page.child(
                        img(Arc::clone(image))
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(px(size.width.0 as f32 / scale))
                            .h(px(size.height.0 as f32 / scale)),
                    )
                }
                None => page.bg(t.bg_editor).child(self.waiting(t, cx)),
            })
            .when(self.picking, gpui::Styled::cursor_crosshair)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if this.picking {
                        cx.stop_propagation();
                        this.pick(e.position, cx);
                        return;
                    }
                    this.mouse(
                        e.position,
                        MouseAction::Down,
                        Some(e.button),
                        e.click_count,
                        e.modifiers,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.mouse(
                        e.position,
                        MouseAction::Down,
                        Some(e.button),
                        e.click_count,
                        e.modifiers,
                    );
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, _| {
                if this.picking {
                    this.highlight(e.position);
                    return;
                }
                this.mouse(
                    e.position,
                    MouseAction::Move,
                    e.pressed_button,
                    0,
                    e.modifiers,
                );
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, _| {
                    this.mouse(
                        e.position,
                        MouseAction::Up,
                        Some(e.button),
                        e.click_count,
                        e.modifiers,
                    );
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, e: &MouseUpEvent, _, _| {
                    this.mouse(
                        e.position,
                        MouseAction::Up,
                        Some(e.button),
                        e.click_count,
                        e.modifiers,
                    );
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, _| {
                    this.mouse(
                        e.position,
                        MouseAction::Up,
                        Some(e.button),
                        e.click_count,
                        e.modifiers,
                    );
                }),
            )
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                this.wheel(e);
            }))
            // Escape goes to the page and also leaves it, so the keys are never trapped.
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if this.picking && e.keystroke.key == "escape" {
                    this.set_picking(false, cx);
                    cx.stop_propagation();
                    return;
                }
                if this.key(e, cx) && e.keystroke.key != "escape" {
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        self.theme(t.is_dark());
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .when(self.toolbar, |v| v.child(self.toolbar(&t, window, cx)))
            .map(|v| {
                if self.missing {
                    v.child(self.install(&t, cx))
                } else {
                    v.child(self.page(&t, window.scale_factor(), cx))
                }
            })
    }
}
