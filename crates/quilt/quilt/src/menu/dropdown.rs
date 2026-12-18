//! A menu that drops from a trigger, such as a button, when it is clicked.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, AvailableSpace, Bounds, Context, DismissEvent, Element, ElementId,
    Entity, FocusHandle, GlobalElementId, InspectorElementId, InteractiveElement, IntoElement,
    LayoutId, MouseButton, ParentElement as _, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, anchored, canvas, deferred,
    div, px,
};
use quilt_seam::dropdown_origin;

use super::{Cancel, Confirm, DROPDOWN_CONTENT_CONTEXT, DROPDOWN_CONTEXT, MENU_PRIORITY, PopupMenu};

/// What fills a dropdown's menu each time it opens.
type MenuBuilder = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;
/// Told the new open state when a dropdown opens or closes.
type OpenChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// The gap a dropdown's menu keeps from the window's edges.
const WINDOW_MARGIN: Pixels = px(8.);
/// The gap between a trigger and its menu, in rems.
const TRIGGER_GAP_REMS: f32 = 0.25;

/// An element that opens a menu below it when clicked.
pub trait DropdownMenu: InteractiveElement + IntoElement + 'static {
    /// Draws the trigger as pressed while its menu is open, keeping its own open state too.
    #[must_use]
    fn menu_open(self, open: bool) -> Self;

    /// Opens the menu `f` fills on a click, hanging from the trigger's bottom-left corner.
    fn dropdown_menu(
        self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> DropdownMenuPopover<Self> {
        self.dropdown_menu_with_anchor(Anchor::TopLeft, f)
    }

    /// Opens the menu `f` fills on a click, with its `anchor` corner against the trigger.
    fn dropdown_menu_with_anchor(
        mut self,
        anchor: impl Into<Anchor>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> DropdownMenuPopover<Self> {
        let id = self
            .interactivity()
            .element_id
            .clone()
            .unwrap_or_else(|| 0.into());
        DropdownMenuPopover {
            id: SharedString::from(format!("dropdown-menu:{id:?}")).into(),
            anchor: anchor.into(),
            trigger: self,
            builder: Rc::new(f),
            on_open_change: None,
        }
    }
}

/// A trigger with the menu it opens.
#[derive(IntoElement)]
pub struct DropdownMenuPopover<T: DropdownMenu> {
    id: ElementId,
    anchor: Anchor,
    trigger: T,
    builder: MenuBuilder,
    on_open_change: Option<OpenChangeHandler>,
}

impl<T: DropdownMenu> std::fmt::Debug for DropdownMenuPopover<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DropdownMenuPopover")
            .field("id", &self.id)
            .field("anchor", &self.anchor)
            .finish_non_exhaustive()
    }
}

impl<T: DropdownMenu> DropdownMenuPopover<T> {
    /// The corner of the menu that is put against the trigger.
    #[must_use]
    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = anchor.into();
        self
    }

    /// Calls `callback` with the new open state when the menu opens or closes.
    #[must_use]
    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }
}

/// Whether a dropdown is open, where focus goes back to, and the menu it shows.
struct DropdownState {
    /// Held by the area around the open menu.
    focus_handle: FocusHandle,
    /// Focused when the menu opened, and given focus back when it closes.
    previous_focus: Option<FocusHandle>,
    open: bool,
    on_open_change: Option<OpenChangeHandler>,
    /// Built once each time the menu opens, so an open menu keeps its highlight.
    /// The subscription with it closes the dropdown when the menu is dismissed.
    menu: Option<(Entity<PopupMenu>, Subscription)>,
}

impl DropdownState {
    fn new(cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            previous_focus: None,
            open: false,
            on_open_change: None,
            menu: None,
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opening = !self.open;
        if opening {
            self.previous_focus = window.focused(cx);
        }
        self.open = opening;
        if opening {
            self.focus_handle.focus(window, cx);
        } else {
            self.menu = None;
            let previous = self.previous_focus.take();
            // Give focus back only if it was still in the menu: an item may have moved it on.
            if self.focus_handle.contains_focused(window, cx) {
                match previous {
                    Some(previous) => previous.focus(window, cx),
                    // Nothing had focus before, so nothing has it now, rather than the closed
                    // menu.
                    None => window.blur(cx),
                }
            }
        }
        if let Some(callback) = self.on_open_change.clone() {
            callback(&opening, window, cx);
        }
        cx.notify();
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.toggle(window, cx);
        }
    }

    fn on_cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(window, cx);
    }

    /// The menu to show, built by `builder` the first time it is asked for after opening.
    fn menu(
        &mut self,
        builder: &MenuBuilder,
        trigger_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        if let Some((menu, _)) = &self.menu {
            return menu.clone();
        }
        let builder = Rc::clone(builder);
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            builder(menu, window, cx)
        });
        menu.update(cx, |menu, cx| {
            menu.set_trigger_focus(Some(trigger_focus), cx);
        });
        let focus_handle = menu.read(cx).focus_handle.clone();
        focus_handle.focus(window, cx);
        // Weak: the subscription is held here, so a strong handle would keep this state alive.
        let state = cx.entity().downgrade();
        let dismissed = window.subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
            _ = state.update(cx, |state, cx| state.dismiss(window, cx));
        });
        self.menu = Some((menu.clone(), dismissed));
        menu
    }
}

impl<T: DropdownMenu> RenderOnce for DropdownMenuPopover<T> {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        TriggerFocus {
            id: self.id.clone(),
            build: Some(Box::new(move |trigger_focus, window, cx| {
                self.render_with(trigger_focus, window, cx)
            })),
        }
    }
}

impl<T: DropdownMenu> DropdownMenuPopover<T> {
    fn render_with(
        self,
        trigger_focus: FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| DropdownState::new(cx));
        let builder = self.builder;
        let on_open_change = self.on_open_change;
        let menu = state.update(cx, |state, cx| {
            state.on_open_change = on_open_change;
            state
                .open
                .then(|| state.menu(&builder, trigger_focus, window, cx))
        });
        let open = menu.is_some();
        let parent_view = window.current_view();

        let root = div()
            .id(SharedString::from(format!("popover:{}", self.id)))
            .key_context(DROPDOWN_CONTEXT)
            .on_action({
                let state = state.clone();
                move |_: &Confirm, window, cx| {
                    state.update(cx, |state, cx| state.toggle(window, cx));
                    cx.notify(parent_view);
                }
            })
            .on_mouse_down(MouseButton::Left, {
                let state = state.clone();
                move |_, window, cx| {
                    cx.stop_propagation();
                    // The menu may have closed on this same press, as a press outside it.
                    state.update(cx, |state, cx| {
                        if state.open == open {
                            state.toggle(window, cx);
                        }
                    });
                    cx.notify(parent_view);
                }
            })
            .child(self.trigger.menu_open(open));
        let Some(menu) = menu else {
            return root.into_any_element();
        };

        let focus_handle = state.read(cx).focus_handle.clone();
        let content = div()
            .id("content")
            // An open menu is a non-modal dialog: it takes focus and Escape closes it.
            .role(Role::Dialog)
            .occlude()
            .tab_group()
            .track_focus(&focus_handle)
            .key_context(DROPDOWN_CONTENT_CONTEXT)
            .on_action(window.listener_for(&state, DropdownState::on_cancel))
            .flex()
            .flex_col()
            .child(menu)
            .into_any_element();
        let anchor = self.anchor;
        let gap = window.rem_size() * TRIGGER_GAP_REMS;
        root.child(
            canvas(
                move |trigger, window, cx| place_menu(content, anchor, trigger, gap, window, cx),
                |_, mut layer, window, cx| layer.paint(window, cx),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
    }
}

/// Lays `content` over the window with its `anchor` corner against `trigger`, kept inside the
/// window.
fn place_menu(
    content: AnyElement,
    anchor: Anchor,
    trigger: Bounds<Pixels>,
    gap: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut layer = deferred(
        anchored()
            .position(dropdown_origin(anchor, trigger, gap))
            .anchor(anchor)
            .snap_to_window_with_margin(WINDOW_MARGIN)
            .child(content),
    )
    .with_priority(MENU_PRIORITY)
    .into_any_element();
    layer.prepaint_as_root(trigger.origin, AvailableSpace::min_size(), window, cx);
    layer
}

type TriggerFocusBuild = Box<dyn FnOnce(FocusHandle, &mut Window, &mut App) -> AnyElement>;

/// Puts a focus handle on the trigger's dispatch path without focusing it, so the menu can find
/// the keys bound in the trigger's key contexts on the frame it opens: GPUI looks a handle up
/// in the frame before, which held the trigger but not the menu.
struct TriggerFocus {
    id: ElementId,
    build: Option<TriggerFocusBuild>,
}

/// The trigger's focus handle and content, from layout to paint.
struct TriggerFocusFrame {
    focus_handle: FocusHandle,
    child: AnyElement,
}

impl Element for TriggerFocus {
    type RequestLayoutState = TriggerFocusFrame;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let focus_handle = window.with_optional_element_state::<FocusHandle, _>(id, |state, _| {
            let handle = state.flatten().unwrap_or_else(|| cx.focus_handle());
            (handle.clone(), Some(handle))
        });
        let mut child = match self.build.take() {
            Some(build) => build(focus_handle.clone(), window, cx),
            // Laid out once per frame; a second layout has nothing left to draw.
            None => div().into_any_element(),
        };
        let layout_id = child.request_layout(window, cx);
        (
            layout_id,
            TriggerFocusFrame {
                focus_handle,
                child,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_focus_handle(&request_layout.focus_handle, cx);
        request_layout.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        request_layout.child.paint(window, cx);
    }
}
