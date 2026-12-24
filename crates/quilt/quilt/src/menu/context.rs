//! A menu that opens where an element is right-clicked, or from the keyboard with Shift+F10.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, DismissEvent, Element, ElementId, Entity,
    FocusHandle, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement,
    IntoElement, LayoutId, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Position,
    Style, StyleRefinement, Styled, Subscription, Window, anchored, deferred, div, point,
    prelude::FluentBuilder as _, px,
};

use super::{MENU_PRIORITY, PopupMenu, ShowContextMenu};

/// The gap a context menu keeps from the window's edges.
const WINDOW_MARGIN: Pixels = px(8.);

type MenuBuilder = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

/// Where a trigger is, as last painted, for the keyboard to open its menu.
type KeyboardTrigger = Rc<RefCell<Option<Rc<Trigger>>>>;

/// Gives an element a menu that opens where it is right-clicked.
pub trait ContextMenuExt: InteractiveElement + ParentElement + Styled {
    /// Opens the menu `f` fills on a right click, or on Shift+F10 while focus is inside.
    ///
    /// The element gains a child laid out absolutely, so its own layout does not change.
    #[track_caller]
    fn context_menu(
        mut self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> ContextMenu<Self>
    where
        Self: Sized,
    {
        let keyboard = KeyboardTrigger::default();
        self.interactivity().on_action({
            let keyboard = Rc::clone(&keyboard);
            move |_: &ShowContextMenu, window, cx| {
                if !open_from_keyboard(&keyboard, window, cx) {
                    cx.propagate();
                }
            }
        });
        // The id must stay the same from frame to frame, or the open menu is lost.
        let caller = std::panic::Location::caller();
        // Named under the element's own id, with no string formatted for each one every frame.
        let id = self.interactivity().element_id.clone().map_or_else(
            || ElementId::CodeLocation(*caller),
            |id| ElementId::NamedChild(std::sync::Arc::new(id), "context-menu".into()),
        );
        ContextMenu {
            id,
            element: Some(self),
            menu: Rc::new(f),
            ignored_style: StyleRefinement::default(),
            anchor: Anchor::TopLeft,
            occlude: false,
            keyboard,
        }
    }
}

impl<E: InteractiveElement + ParentElement + Styled> ContextMenuExt for E {}

/// An element with a menu that opens where it is right-clicked.
pub struct ContextMenu<E: ParentElement + Styled> {
    id: ElementId,
    element: Option<E>,
    menu: Rc<MenuBuilder>,
    /// Styled once the element has been taken for layout; never drawn.
    ignored_style: StyleRefinement,
    anchor: Anchor,
    occlude: bool,
    keyboard: KeyboardTrigger,
}

impl<E: ParentElement + Styled> std::fmt::Debug for ContextMenu<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextMenu")
            .field("id", &self.id)
            .field("occlude", &self.occlude)
            .finish_non_exhaustive()
    }
}

impl<E: ParentElement + Styled> ContextMenu<E> {
    /// Whether a click outside the open menu only closes it, without reaching what is under
    /// it. Off by default.
    #[must_use]
    pub fn occlude(mut self, occlude: bool) -> Self {
        self.occlude = occlude;
        self
    }
}

impl<E: ParentElement + Styled> ParentElement for ContextMenu<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        if let Some(element) = &mut self.element {
            element.extend(elements);
        }
    }
}

impl<E: ParentElement + Styled> Styled for ContextMenu<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        match &mut self.element {
            Some(element) => element.style(),
            None => &mut self.ignored_style,
        }
    }
}

/// What every trigger drawn from one element shares: the open menu and where it opened.
#[derive(Default)]
struct SharedState {
    /// The open menu, with the subscription that marks it closed when it is dismissed.
    menu: Option<(Entity<PopupMenu>, Subscription)>,
    open: bool,
    position: Point<Pixels>,
    /// Put on this element's dispatch path every frame and never focused, so the menu can find
    /// keys bound in the trigger's key contexts on the frame it opens.
    trigger_focus_handle: Option<FocusHandle>,
}

/// A context menu's element state, kept from frame to frame.
#[derive(Default)]
struct ContextMenuState {
    shared: Rc<RefCell<SharedState>>,
}

/// One frame's layout of a context menu's element.
pub struct ContextMenuFrame {
    element: AnyElement,
    /// Whether this trigger draws the open menu this frame.
    ///
    /// Rows drawn from one call site without ids share element state, so all see the menu as
    /// open; only the one that was pressed draws it, so it is drawn once.
    draws_menu: Rc<Cell<bool>>,
    shared: Rc<RefCell<SharedState>>,
}

impl std::fmt::Debug for ContextMenuFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextMenuFrame")
            .field("draws_menu", &self.draws_menu.get())
            .finish_non_exhaustive()
    }
}

/// The layer an open menu is drawn on, over the window.
struct DeferredMenu {
    draws: Rc<Cell<bool>>,
    menu_view: Entity<PopupMenu>,
    position: Point<Pixels>,
    anchor: Anchor,
    occlude: bool,
    menu: Option<AnyElement>,
}

impl DeferredMenu {
    fn build_menu(&self, window: &Window) -> AnyElement {
        // The blocker covers the window, so what is behind the menu does not scroll, nor take
        // the closing click when `occlude` is set.
        let blocker = div()
            .w(window.bounds().size.width)
            .h(window.bounds().size.height)
            .when(self.occlude, InteractiveElement::occlude)
            .on_scroll(|_, _, cx| cx.stop_propagation());
        let menu = anchored()
            .position(self.position)
            .snap_to_window_with_margin(WINDOW_MARGIN)
            .anchor(self.anchor)
            .child(self.menu_view.clone());
        deferred(anchored().child(blocker.child(menu)))
            .with_priority(MENU_PRIORITY)
            .into_any_element()
    }
}

impl Element for DeferredMenu {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // An empty placeholder laid out absolutely, so the trigger's own layout is unchanged.
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.draws.get() {
            return;
        }
        let mut menu = self.build_menu(window);
        menu.prepaint_as_root(bounds.origin, window.viewport_size().into(), window, cx);
        self.menu = Some(menu);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(menu) = &mut self.menu {
            menu.paint(window, cx);
        }
    }
}

impl<E: ParentElement + Styled + IntoElement + 'static> Element for ContextMenu<E> {
    type RequestLayoutState = ContextMenuFrame;
    type PrepaintState = Hitbox;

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
        let shared = window.with_optional_element_state::<ContextMenuState, _>(id, |state, _| {
            let state = state.flatten().unwrap_or_default();
            (Rc::clone(&state.shared), Some(state))
        });
        let (position, open, menu_view) = {
            let mut state = shared.borrow_mut();
            state
                .trigger_focus_handle
                .get_or_insert_with(|| cx.focus_handle());
            (
                state.position,
                state.open,
                state.menu.as_ref().map(|(menu, _)| menu.clone()),
            )
        };
        let draws_menu = Rc::new(Cell::new(false));
        let layer = menu_view
            .filter(|menu| open && !menu.read(cx).is_empty())
            .map(|menu_view| DeferredMenu {
                draws: Rc::clone(&draws_menu),
                menu_view,
                position,
                anchor: self.anchor,
                occlude: self.occlude,
                menu: None,
            });
        let mut element = match self.element.take() {
            Some(element) => element.children(layer).into_any_element(),
            // Laid out once per frame; a second layout has nothing left to draw.
            None => div().into_any_element(),
        };
        let layout_id = element.request_layout(window, cx);
        (
            layout_id,
            ContextMenuFrame {
                element,
                draws_menu,
                shared,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        let (trigger_focus, position) = {
            let state = request_layout.shared.borrow();
            (state.trigger_focus_handle.clone(), state.position)
        };
        if let Some(trigger_focus) = trigger_focus {
            window.set_focus_handle(&trigger_focus, cx);
        }
        request_layout.draws_menu.set(bounds.contains(&position));
        request_layout.element.prepaint(window, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let trigger = Rc::new(Trigger {
            shared: Rc::clone(&request_layout.shared),
            builder: Rc::clone(&self.menu),
            hitbox: prepaint.clone(),
            parent: PAINTING_TRIGGER.with(|current| current.borrow().clone()),
        });

        // Registered before the children paint, so bubbling reaches the innermost trigger
        // first, after an input inside has had the chance to take focus.
        window.on_mouse_event({
            let trigger = Rc::clone(&trigger);
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble()
                    && event.button == MouseButton::Right
                    && trigger.hitbox.is_hovered(window)
                {
                    cx.stop_propagation();
                    open_menu(&trigger, event.position, window, cx);
                }
            }
        });

        *self.keyboard.borrow_mut() = Some(Rc::clone(&trigger));

        // Triggers painted inside this one record it as their parent, so an inner trigger with
        // nothing to offer can hand the press outward.
        let parent = PAINTING_TRIGGER.with(|current| current.replace(Some(trigger)));
        request_layout.element.paint(window, cx);
        PAINTING_TRIGGER.with(|current| *current.borrow_mut() = parent);
    }
}

/// A context menu's trigger as painted this frame.
struct Trigger {
    shared: Rc<RefCell<SharedState>>,
    builder: Rc<MenuBuilder>,
    hitbox: Hitbox,
    /// The trigger this one was painted inside, if any.
    parent: Option<Rc<Trigger>>,
}

thread_local! {
    /// The innermost trigger whose children are being painted.
    #[cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local, reason = "Android Clippy flags the already const initializer in thread_local expansion"))]
    static PAINTING_TRIGGER: RefCell<Option<Rc<Trigger>>> = const { RefCell::new(None) };
}

/// Opens the menu of `trigger` from the keyboard at its bottom-left corner, a pixel inside so
/// the trigger that holds the position draws it. Whether it had been painted, and so could open.
fn open_from_keyboard(trigger: &KeyboardTrigger, window: &mut Window, cx: &mut App) -> bool {
    let Some(trigger) = trigger.borrow().clone() else {
        return false;
    };
    let bounds = trigger.hitbox.bounds;
    let at = point(bounds.left(), (bounds.bottom() - px(1.)).max(bounds.top()));
    open_menu(&trigger, at, window, cx);
    true
}

/// Opens the menu of the innermost trigger with something to offer at `position`, starting
/// from `trigger`.
///
/// The innermost trigger stops the press so outer ones never see it, but its menu may be
/// empty; the press then falls through to the enclosing triggers under the pointer.
fn open_menu(trigger: &Rc<Trigger>, position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let mut candidates = vec![Rc::clone(trigger)];
    let mut parent = trigger.parent.as_ref();
    while let Some(outer) = parent {
        if outer.hitbox.is_hovered(window) {
            candidates.push(Rc::clone(outer));
        }
        parent = outer.parent.as_ref();
    }

    // The focus to give back on close; while a menu is still focused, the focus it would give
    // back.
    let previous_focus = window.focused(cx).and_then(|focused| {
        candidates
            .iter()
            .find_map(|trigger| {
                let state = trigger.shared.borrow();
                state
                    .menu
                    .as_ref()
                    .map(|(menu, _)| menu)
                    .filter(|menu| menu.read(cx).focus_handle == focused)
                    .map(|menu| menu.read(cx).previous_focus_handle.clone())
            })
            .unwrap_or(Some(focused))
    });

    for trigger in &candidates {
        let mut state = trigger.shared.borrow_mut();
        state.menu = None;
        state.open = false;
    }

    // Built after this event, once an input under the pointer has taken focus.
    window.defer(cx, move |window, cx| {
        // An empty menu is never drawn, so nothing would close it and give focus back.
        let Some((shared, menu)) = candidates.into_iter().find_map(|trigger| {
            let builder = Rc::clone(&trigger.builder);
            let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                builder(menu, window, cx)
            });
            (!menu.read(cx).is_empty()).then(|| (Rc::clone(&trigger.shared), menu))
        }) else {
            return;
        };
        let trigger_focus = {
            let mut state = shared.borrow_mut();
            state.position = position;
            state.open = true;
            state.trigger_focus_handle.clone()
        };
        menu.update(cx, |menu, cx| {
            menu.set_trigger_focus(trigger_focus, cx);
            menu.set_previous_focus(previous_focus, cx);
        });
        // Focused before the menu's first frame, which reports one focused node.
        let focus_handle = menu.read(cx).focus_handle.clone();
        focus_handle.focus(window, cx);

        // Weak: the subscription is held in the shared state, so a strong one would leak it.
        let weak = Rc::downgrade(&shared);
        let subscription = window.subscribe(&menu, cx, move |_, _: &DismissEvent, window, _| {
            if let Some(shared) = weak.upgrade() {
                shared.borrow_mut().open = false;
                window.refresh();
            }
        });
        let mut state = shared.borrow_mut();
        state.menu = Some((menu, subscription));
        window.refresh();
    });
}
