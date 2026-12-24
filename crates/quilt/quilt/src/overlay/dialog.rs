//! A dialog: a surface over the window with a title, a body and a footer, that comes in and
//! goes out with a short motion.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::rc::Rc;

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, Decorations, Edges, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Refineable as _, RenderOnce,
    StyleRefinement, Styled, Window, WindowControlArea, anchored, div, hsla, point,
    prelude::FluentBuilder as _, px,
};
use quilt_seam::{DIALOG_MARGIN, DialogEntrance, DialogPlacement};
use quilt_swatch::{radius_lg, theme};

use super::modal::{CloseGuard, CloseHandler, CloseRequest, Modal};
use super::parts::{DialogButtonProps, DialogHeader, DialogTitle};
use crate::ScrollableElement as _;

/// A dialog's width when none is asked for.
const DEFAULT_WIDTH: Pixels = px(448.);
/// The padding inside a dialog's surface, on each side, unless its style sets one.
const DEFAULT_PADDING: Pixels = px(16.);
/// The height of the window's title bar: presses on it reach the bar, past the backdrop.
const TITLE_BAR_HEIGHT: Pixels = px(34.);
/// The room a control's focus ring takes outside its border, kept clear of the clip.
const FOCUS_RING_WIDTH: Pixels = px(3.);
/// The window's client-drawn shadow on each untiled edge, when the platform gives none.
#[cfg(target_os = "linux")]
const CLIENT_SHADOW: Pixels = px(20.);
/// The window's client-drawn shadow on each untiled edge, when the platform gives none.
#[cfg(not(target_os = "linux"))]
const CLIENT_SHADOW: Pixels = px(0.);

/// Where a dialog is in the stack that shows it, set by the stack before it draws.
#[derive(Clone)]
pub(crate) struct StackSlot {
    /// Its place in the stack, counting closing dialogs.
    pub layer: usize,
    /// How many open dialogs are beneath it.
    pub depth: usize,
    /// How far in it is, from 0 when gone to 1 when in place.
    pub visibility: f32,
    /// Whether it is on its way out.
    pub closing: bool,
    /// Whether it paints the dimming scrim behind it.
    pub paints_scrim: bool,
    /// Asks the stack to take it away.
    pub request_close: CloseRequest,
}

/// A dialog over the window, opened with [`DialogExt::open_dialog`](super::DialogExt).
///
/// Its children are its body, which scrolls when the window is too short for it. Escape and
/// a press outside cancel it, Enter confirms it; `on_ok` and `on_cancel` can keep it open, and
/// `on_close` runs once it has closed that way. Its style applies to its surface: padding set
/// there becomes the room around the title, body and footer.
#[derive(IntoElement)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate choice the caller makes: centered, scrim, closing on a press or a key"
)]
pub struct Dialog {
    focus: FocusHandle,
    style: StyleRefinement,
    header: Option<AnyElement>,
    title: Option<AnyElement>,
    footer: Option<AnyElement>,
    children: Vec<AnyElement>,
    width: Pixels,
    max_width: Option<Pixels>,
    margin_top: Option<Pixels>,
    centered: bool,
    pub(crate) overlay: bool,
    overlay_closable: bool,
    keyboard: bool,
    pub(crate) entrance: DialogEntrance,
    alert: bool,
    button_props: DialogButtonProps,
    on_ok: CloseGuard,
    on_cancel: CloseGuard,
    on_close: CloseHandler,
    pub(crate) slot: Option<StackSlot>,
}

impl std::fmt::Debug for Dialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dialog")
            .field("width", &self.width)
            .field("centered", &self.centered)
            .field("alert", &self.alert)
            .field("entrance", &self.entrance)
            .finish_non_exhaustive()
    }
}

impl Dialog {
    /// A dialog 448 pixels wide, a tenth of the way down, that Escape and the backdrop cancel.
    pub(crate) fn new(focus: FocusHandle) -> Self {
        Self {
            focus,
            style: StyleRefinement::default(),
            header: None,
            title: None,
            footer: None,
            children: Vec::new(),
            width: DEFAULT_WIDTH,
            max_width: None,
            margin_top: None,
            centered: false,
            overlay: true,
            overlay_closable: true,
            keyboard: true,
            entrance: DialogEntrance::default(),
            alert: false,
            button_props: DialogButtonProps::default(),
            on_ok: Rc::new(|_, _, _| true),
            on_cancel: Rc::new(|_, _, _| true),
            on_close: Rc::new(|_, _, _| {}),
            slot: None,
        }
    }

    /// An alert: its title heads it, OK and Cancel buttons end it, and the backdrop keeps it.
    pub(crate) fn alert(focus: FocusHandle) -> Self {
        Self {
            alert: true,
            overlay_closable: false,
            ..Self::new(focus)
        }
    }

    /// The width; the window's width less a margin caps it.
    #[must_use]
    pub fn w(mut self, width: impl Into<Pixels>) -> Self {
        self.width = width.into();
        self
    }

    /// The width; the window's width less a margin caps it.
    #[must_use]
    pub fn width(self, width: impl Into<Pixels>) -> Self {
        self.w(width)
    }

    /// The most width it may take, below the width asked for.
    #[must_use]
    pub fn max_w(mut self, max_width: impl Into<Pixels>) -> Self {
        self.max_width = Some(max_width.into());
        self
    }

    /// The gap above it, in place of a tenth of the window's height.
    #[must_use]
    pub fn margin_top(mut self, margin_top: impl Into<Pixels>) -> Self {
        self.margin_top = Some(margin_top.into());
        self
    }

    /// Sits in the middle of the window's height, whatever its own height.
    #[must_use]
    pub fn centered(mut self) -> Self {
        self.centered = true;
        self
    }

    /// Whether the window is dimmed and covered behind it.
    #[must_use]
    pub fn overlay(mut self, overlay: bool) -> Self {
        self.overlay = overlay;
        self
    }

    /// Whether a press on the dimmed window cancels it.
    #[must_use]
    pub fn overlay_closable(mut self, closable: bool) -> Self {
        self.overlay_closable = closable;
        self
    }

    /// Whether Escape cancels it and Enter confirms it.
    #[must_use]
    pub fn keyboard(mut self, keyboard: bool) -> Self {
        self.keyboard = keyboard;
        self
    }

    /// How it comes in and goes out.
    #[must_use]
    pub fn entrance(mut self, entrance: DialogEntrance) -> Self {
        self.entrance = entrance;
        self
    }

    /// The title, at its top.
    #[must_use]
    pub fn title(mut self, title: impl IntoElement) -> Self {
        self.title = Some(title.into_any_element());
        self
    }

    /// The footer, below the body; an alert has OK and Cancel there when none is given.
    #[must_use]
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// The words on an alert's buttons, and whether it has Cancel.
    #[must_use]
    pub fn button_props(mut self, props: DialogButtonProps) -> Self {
        self.button_props = props;
        self
    }

    /// Runs when it is confirmed; returning `false` keeps it open.
    #[must_use]
    pub fn on_ok(
        mut self,
        on_ok: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_ok = Rc::new(on_ok);
        self
    }

    /// Runs when it is cancelled; returning `false` keeps it open.
    #[must_use]
    pub fn on_cancel(
        mut self,
        on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_cancel = Rc::new(on_cancel);
        self
    }

    /// Runs once it has been confirmed or cancelled and closed; not when its opener closes it.
    #[must_use]
    pub fn on_close(
        mut self,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Rc::new(on_close);
        self
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Dialog {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The room between the window's edge and its visible frame, where its shadow is drawn.
fn window_paddings(window: &Window) -> Edges<Pixels> {
    match window.window_decorations() {
        Decorations::Server => Edges::all(px(0.)),
        Decorations::Client { tiling } => {
            let shadow = window.client_inset().unwrap_or(CLIENT_SHADOW);
            let edge = |tiled: bool| if tiled { px(0.) } else { shadow };
            Edges {
                top: edge(tiling.top),
                right: edge(tiling.right),
                bottom: edge(tiling.bottom),
                left: edge(tiling.left),
            }
        }
    }
}

/// A dialog's shadow, faded by how far in it is.
fn dialog_shadow(visibility: f32) -> Vec<BoxShadow> {
    let color = hsla(0., 0., 0., 0.1 * visibility);
    vec![
        BoxShadow {
            color,
            offset: point(px(0.), px(20.)),
            blur_radius: px(25.),
            spread_radius: px(-5.),
            inset: false,
        },
        BoxShadow {
            color,
            offset: point(px(0.), px(8.)),
            blur_radius: px(10.),
            spread_radius: px(-6.),
            inset: false,
        },
    ]
}

impl Dialog {
    /// The padding on each side: the default, or what the caller's style sets.
    fn paddings(&self, window: &Window) -> Edges<Pixels> {
        let (font, rem) = (window.text_style().font_size, window.rem_size());
        let side = |length: Option<gpui::DefiniteLength>| {
            length.map_or(DEFAULT_PADDING, |l| l.to_pixels(font, rem))
        };
        let padding = &self.style.padding;
        Edges {
            top: side(padding.top),
            right: side(padding.right),
            bottom: side(padding.bottom),
            left: side(padding.left),
        }
    }

    /// The alert's header and footer, made from its title and button words.
    fn into_alert_parts(mut self) -> Self {
        if let Some(title) = self.title.take() {
            self.header = Some(
                DialogHeader::new()
                    .child(
                        div().flex().flex_row().gap_2().items_start().child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(DialogTitle::new().child(title)),
                        ),
                    )
                    .into_any_element(),
            );
        }
        if self.footer.is_none() {
            self.footer = Some(self.button_props.footer().into_any_element());
        }
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut this = if self.alert {
            self.into_alert_parts()
        } else {
            self
        };
        let Some(slot) = this.slot.take() else {
            // Only the stack draws a dialog; one built elsewhere draws nothing.
            return div().into_any_element();
        };
        let t = *theme(cx);
        let window_paddings = window_paddings(window);
        let view = window.viewport_size()
            - gpui::size(
                window_paddings.left + window_paddings.right,
                window_paddings.top + window_paddings.bottom,
            );
        let frame = DialogPlacement {
            width: this.width,
            max_width: this.max_width,
            margin_top: this.margin_top,
            centered: this.centered,
            depth: slot.depth,
        }
        .frame(view);
        let paddings = this.paddings(window);
        let (closing, visibility) = (slot.closing, slot.visibility.clamp(0., 1.));
        let y = if this.entrance == DialogEntrance::SlideDown {
            frame.y * visibility
        } else {
            frame.y
        };
        let (on_ok, on_cancel, on_close) = (this.on_ok, this.on_cancel, this.on_close);
        let guard_ok: CloseGuard =
            Rc::new(move |event, window, cx| !closing && on_ok(event, window, cx));
        let guard_cancel: CloseGuard =
            Rc::new(move |event, window, cx| !closing && on_cancel(event, window, cx));
        let (side_l, side_r) = (paddings.left, paddings.right);
        let pad = move |el: gpui::Div| el.pl(side_l).pr(side_r);

        let mut surface = div()
            .id("surface")
            .flex()
            .flex_col()
            .bg(t.bg_app)
            // The dialog draws over the window's root, so it sets the text color its title and
            // anything else without one of its own takes.
            .text_color(t.text)
            .border_1()
            .border_color(t.border)
            .rounded(px(radius_lg()))
            .min_h_24()
            .pt(paddings.top)
            .pb(paddings.bottom)
            .gap(paddings.top.max(px(8.)))
            .shadow(dialog_shadow(visibility));
        surface.style().refine(&this.style);
        let surface = surface
            .px_0()
            .occlude()
            .w(frame.width)
            .when_some(this.max_width, Styled::max_w)
            .max_h(frame.max_height)
            .child(
                // Both this and the body clip their content. The matching padding and negative
                // margin leave room for a control's focus ring, painted outside its border.
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_hidden()
                    .py(FOCUS_RING_WIDTH)
                    .my(-FOCUS_RING_WIDTH)
                    .gap_y_2()
                    .when_some(this.header, |el, header| el.child(pad(div()).child(header)))
                    .when_some(this.title, |el, title| {
                        el.child(DialogTitle::new().pl(side_l).pr(side_r).child(title))
                    })
                    .when(!this.children.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .my(-FOCUS_RING_WIDTH)
                                .child(
                                    pad(div())
                                        .flex()
                                        .flex_col()
                                        .size_full()
                                        .py(FOCUS_RING_WIDTH)
                                        .children(this.children)
                                        .overflow_y_scrollbar(),
                                ),
                        )
                    }),
            )
            .when_some(this.footer, |el, footer| el.child(pad(div()).child(footer)))
            .when(closing, |surface| {
                // A dialog on its way out takes no input: the shield paints after the content,
                // so nothing inside can be hit.
                surface
                    .capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .capture_any_mouse_up(|_, _, cx| cx.stop_propagation())
                    .capture_key_down(|_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .capture_key_up(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                            .on_scroll(|_, _, cx| cx.stop_propagation()),
                    )
            })
            // The modal paints its popup in a deferred pass, out of reach of the opacity below.
            .opacity(visibility);

        let popup = anchored()
            .position(point(
                window_paddings.left + frame.x,
                window_paddings.top + y,
            ))
            .anchor(frame.anchor)
            .snap_to_window_with_margin(DIALOG_MARGIN)
            .child(surface);

        let modal = Modal::new(cx)
            .focus_handle(this.focus)
            .layer(slot.layer)
            // The host covers the whole viewport; keep it and its backdrop inside the frame.
            .top(window_paddings.top)
            .left(window_paddings.left)
            .w(view.width)
            .h(view.height)
            .close_on_escape(this.keyboard && !closing)
            .close_on_backdrop_press(this.overlay_closable && !closing)
            .dismiss_below_y(TITLE_BAR_HEIGHT)
            .when(this.overlay && !closing, |modal| {
                modal.backdrop(
                    div()
                        .absolute()
                        .size_full()
                        .window_control_area(WindowControlArea::Drag),
                )
            })
            .guards(guard_ok, guard_cancel, on_close)
            .request_close(slot.request_close)
            .popup(popup);

        anchored()
            .position(point(window_paddings.left, window_paddings.top))
            .snap_to_window()
            .child(
                div()
                    .id("dialog")
                    // A dialog on its way out must not swallow input meant for what is beneath.
                    .when(!closing, gpui::InteractiveElement::occlude)
                    .w(view.width)
                    .h(view.height)
                    .when(slot.paints_scrim, |el| {
                        el.child(div().absolute().inset_0().bg(t.shadow))
                    })
                    .child(modal)
                    .opacity(visibility),
            )
            .into_any_element()
    }
}
