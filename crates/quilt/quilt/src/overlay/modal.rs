//! A modal host: a layer over the whole window that holds focus, keeps Tab inside, and closes
//! on Escape or a press on its backdrop.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, FocusHandle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement, Pixels, Refineable as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, anchored, deferred, div,
    point, prelude::FluentBuilder as _, px,
};

use super::{Cancel, Confirm, FocusNext, FocusPrev, MODAL_CONTEXT, MODAL_KEYS_CONTEXT};

/// Told of a press that would close the dialog; `false` keeps it open.
pub(crate) type CloseGuard = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) -> bool>;
/// Told that the dialog has closed.
pub(crate) type CloseHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// Asked to take the dialog away; `true` when it was confirmed, so focus goes back later.
pub(crate) type CloseRequest = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// The paint priority of the lowest dialog: above the app's own deferred layers.
const BASE_PRIORITY: usize = 10;

/// A layer over the whole window that holds focus and keeps Tab inside it.
///
/// Its `popup` is laid out in the middle of the window unless styled otherwise, over its
/// `backdrop`. Escape runs `on_cancel` and Enter `on_ok`; either closes the modal when it
/// returns `true`, by calling the close request, and then `on_close`. A modal shown by its
/// owner, with no close request, stays until its owner stops drawing it.
#[derive(IntoElement)]
pub struct Modal {
    focus: FocusHandle,
    label: Option<SharedString>,
    keyboard: bool,
    backdrop_closes: bool,
    dismiss_below_y: Pixels,
    backdrop: Option<AnyElement>,
    popup: Option<AnyElement>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
    on_ok: CloseGuard,
    on_cancel: CloseGuard,
    on_close: CloseHandler,
    request_close: Option<CloseRequest>,
    layer: usize,
}

impl std::fmt::Debug for Modal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Modal")
            .field("label", &self.label)
            .field("keyboard", &self.keyboard)
            .field("backdrop_closes", &self.backdrop_closes)
            .field("layer", &self.layer)
            .finish_non_exhaustive()
    }
}

impl Modal {
    /// A modal with its own focus handle, closed by Escape and by a press on its backdrop.
    #[must_use]
    pub fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle(),
            label: None,
            keyboard: true,
            backdrop_closes: true,
            dismiss_below_y: px(0.),
            backdrop: None,
            popup: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
            on_ok: Rc::new(|_, _, _| true),
            on_cancel: Rc::new(|_, _, _| true),
            on_close: Rc::new(|_, _, _| {}),
            request_close: None,
            layer: 0,
        }
    }

    /// The focus handle the modal holds; Tab keeps focus within it.
    #[must_use]
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = focus;
        self
    }

    /// The name assistive technology reads for the modal.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Whether Escape cancels and Enter confirms. Tab stays inside either way.
    #[must_use]
    pub fn close_on_escape(mut self, keyboard: bool) -> Self {
        self.keyboard = keyboard;
        self
    }

    /// Whether a press on the backdrop cancels.
    #[must_use]
    pub fn close_on_backdrop_press(mut self, closes: bool) -> Self {
        self.backdrop_closes = closes;
        self
    }

    /// Presses above `y`, as on the window's title bar, pass through the backdrop.
    #[must_use]
    pub fn dismiss_below_y(mut self, y: Pixels) -> Self {
        self.dismiss_below_y = y;
        self
    }

    /// What is drawn behind the popup, filling the window; a press on it cancels.
    #[must_use]
    pub fn backdrop(mut self, backdrop: impl IntoElement) -> Self {
        self.backdrop = Some(backdrop.into_any_element());
        self
    }

    /// The modal's surface.
    #[must_use]
    pub fn popup(mut self, popup: impl IntoElement) -> Self {
        self.popup = Some(popup.into_any_element());
        self
    }

    /// Runs on Enter; returning `false` keeps the modal open.
    #[must_use]
    pub fn on_ok(
        mut self,
        on_ok: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_ok = Rc::new(on_ok);
        self
    }

    /// Runs on Escape or a press on the backdrop; returning `false` keeps the modal open.
    #[must_use]
    pub fn on_cancel(
        mut self,
        on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_cancel = Rc::new(on_cancel);
        self
    }

    /// Runs once the modal has been closed by a key or a press.
    #[must_use]
    pub fn on_close(
        mut self,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Rc::new(on_close);
        self
    }

    pub(crate) fn request_close(mut self, request: CloseRequest) -> Self {
        self.request_close = Some(request);
        self
    }

    pub(crate) fn guards(
        mut self,
        on_ok: CloseGuard,
        on_cancel: CloseGuard,
        on_close: CloseHandler,
    ) -> Self {
        self.on_ok = on_ok;
        self.on_cancel = on_cancel;
        self.on_close = on_close;
        self
    }

    /// The modal's place in the stack: a later one paints over an earlier one.
    pub(crate) fn layer(mut self, layer: usize) -> Self {
        self.layer = layer;
        self
    }
}

impl ParentElement for Modal {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Modal {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// Moves focus with `advance`, round again to stay inside `container` when it holds focus.
pub(crate) fn advance_within(
    container: &FocusHandle,
    advance: fn(&mut Window, &mut App),
    window: &mut Window,
    cx: &mut App,
) {
    advance(window, cx);
    // The tab order can cycle short of the whole window, so the walk ends at the first stop it
    // has seen before, not only on a return to the one it began with.
    let mut visited = Vec::new();
    while !container.contains_focused(window, cx) {
        let focused = window.focused(cx);
        if visited.contains(&focused) {
            // Nothing inside takes Tab: the container itself keeps focus.
            container.focus(window, cx);
            break;
        }
        visited.push(focused);
        advance(window, cx);
    }
}

/// Closes the modal when `guard` lets it: asks for it to go, then says that it has.
fn close_if(
    guard: &CloseGuard,
    request: Option<&CloseRequest>,
    on_close: &CloseHandler,
    confirmed: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let event = ClickEvent::default();
    if guard(&event, window, cx) {
        if let Some(request) = request {
            request(confirmed, window, cx);
        }
        on_close(&event, window, cx);
    }
}

impl RenderOnce for Modal {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let paddings = crate::window::window_paddings(window);
        let viewport = crate::window::window_inner_size(window);
        let context = if self.keyboard {
            format!("{MODAL_CONTEXT} {MODAL_KEYS_CONTEXT}")
        } else {
            MODAL_CONTEXT.to_owned()
        };
        let request = self.request_close;
        let (on_ok, on_cancel, on_close) = (self.on_ok, self.on_cancel, self.on_close);
        let trap = self.focus.clone();
        let trap_back = self.focus.clone();
        let backdrop_closes = self.backdrop_closes;
        let dismiss_below_y = self.dismiss_below_y;
        let backdrop = self.backdrop.map(|backdrop| {
            let (on_cancel, on_close, request) =
                (Rc::clone(&on_cancel), Rc::clone(&on_close), request.clone());
            div()
                // Covers the host, so a surface laid out absolutely has a box to fill.
                .absolute()
                .inset_0()
                .on_any_mouse_down(move |event, window, cx| {
                    if event.position.y < paddings.top + dismiss_below_y {
                        return;
                    }
                    cx.stop_propagation();
                    if event.button == MouseButton::Left && backdrop_closes {
                        close_if(&on_cancel, request.as_ref(), &on_close, false, window, cx);
                    }
                })
                .child(backdrop)
        });
        let cancel = (on_cancel, Rc::clone(&on_close), request.clone());
        let confirm = (on_ok, on_close, request);

        let mut host = div()
            .id(("quilt-modal", self.layer))
            .absolute()
            .top(paddings.top)
            .left(paddings.left)
            .w(viewport.width)
            .h(viewport.height)
            // A popup in the flow lands in the middle; the caller's style can lay it out otherwise.
            .flex()
            .items_center()
            .justify_center()
            .role(Role::Dialog)
            .when_some(self.label, gpui::StatefulInteractiveElement::aria_label)
            .track_focus(&self.focus)
            .key_context(context.as_str())
            .on_action(move |_: &FocusNext, window, cx| {
                advance_within(&trap, Window::focus_next, window, cx);
            })
            .on_action(move |_: &FocusPrev, window, cx| {
                advance_within(&trap_back, Window::focus_prev, window, cx);
            })
            .on_action(move |_: &Cancel, window, cx| {
                close_if(&cancel.0, cancel.2.as_ref(), &cancel.1, false, window, cx);
            })
            .on_action(move |_: &Confirm, window, cx| {
                close_if(&confirm.0, confirm.2.as_ref(), &confirm.1, true, window, cx);
            })
            .children(backdrop)
            .children(self.popup)
            .children(self.children);
        host.style().refine(&self.style);

        deferred(anchored().position(point(px(0.), px(0.))).child(host))
            .with_priority(BASE_PRIORITY + self.layer)
    }
}
