//! A popover: a surface opened from a trigger, which takes focus and closes on Escape or a
//! press outside it.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::rc::{Rc, Weak};

use gpui::{
    Anchor, AnyElement, App, Context, ElementId, FocusHandle, Global, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement, Pixels, Refineable as _, RenderOnce, Role,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div,
};
use quilt_swatch::theme;

use super::{Cancel, Confirm, POPOVER_CONTENT_CONTEXT, POPOVER_CONTEXT, popup::hang};
use crate::popover_surface;

/// The default gap from the trigger, as a share of the rem size.
const DEFAULT_OFFSET_REMS: f32 = 0.25;

/// A trigger that shows whether the popover it opens is open.
pub trait PopoverTrigger {
    /// Marks the trigger open when `open`, keeping a mark it already has.
    #[must_use]
    fn popover_open(self, open: bool) -> Self;
}

/// Where focus goes when a popover closes.
enum Restore {
    /// Focus was not inside, so it stays where it is.
    Keep,
    /// Back to what was focused when the popover opened.
    Focus(FocusHandle),
    /// Nothing was focused when it opened, so nothing is now, rather than the closed
    /// popover's handle, which is no longer drawn.
    Blur,
}

type OpenChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// The popovers open now, oldest first, so one can tell whether another was opened from it.
#[derive(Default)]
struct OpenPopovers(Vec<Weak<()>>);

impl Global for OpenPopovers {}

impl OpenPopovers {
    /// Records a popover opening; it counts as open while the token lives.
    fn register(cx: &mut App) -> Rc<()> {
        let token = Rc::new(());
        let open = cx.default_global::<Self>();
        open.0.retain(|weak| weak.strong_count() > 0);
        open.0.push(Rc::downgrade(&token));
        token
    }

    /// Whether a popover opened after the one holding `token` is still open.
    fn any_after(token: &Rc<()>, cx: &App) -> bool {
        let Some(open) = cx.try_global::<Self>() else {
            return false;
        };
        let mine = Rc::downgrade(token);
        open.0
            .iter()
            .skip_while(|weak| !weak.ptr_eq(&mine))
            .skip(1)
            .any(|weak| weak.strong_count() > 0)
    }
}

/// Whether a popover is open, and where focus goes while it is and after.
struct PopoverState {
    focus_handle: FocusHandle,
    /// Focused instead of the popover's own handle when it opens.
    tracked_focus: Option<FocusHandle>,
    /// Focused when the popover opened, and given focus back when it closes.
    previous_focus: Option<FocusHandle>,
    open: bool,
    on_open_change: Option<OpenChangeHandler>,
    /// Held while open, so a popover opened from inside this one is known as nested.
    token: Option<Rc<()>>,
}

impl PopoverState {
    fn new(cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            tracked_focus: None,
            previous_focus: None,
            open: false,
            on_open_change: None,
            token: None,
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.transition_to(false, true, window, cx);
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.transition_to(!self.open, true, window, cx);
    }

    /// Whether a popover opened from inside this one is open.
    fn has_nested(&self, cx: &App) -> bool {
        self.token
            .as_ref()
            .is_some_and(|token| OpenPopovers::any_after(token, cx))
    }

    /// Moves focus in on opening, or as `restore` says on closing.
    ///
    /// Skipped if a later transition has already flipped `open`.
    fn move_focus(&self, opening: bool, restore: Restore, window: &mut Window, cx: &mut App) {
        if self.open != opening {
            return;
        }
        if opening {
            self.tracked_focus
                .as_ref()
                .unwrap_or(&self.focus_handle)
                .focus(window, cx);
            return;
        }
        match restore {
            Restore::Focus(previous) => previous.focus(window, cx),
            Restore::Blur => window.blur(cx),
            Restore::Keep => {}
        }
    }

    /// Opens or closes; `announce` is set for a change the user made, not the caller's `open`.
    fn transition_to(
        &mut self,
        opening: bool,
        announce: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open == opening {
            return;
        }
        if opening {
            self.previous_focus = window.focused(cx);
        }
        self.open = opening;
        self.token = opening.then(|| OpenPopovers::register(cx));
        // Read now, while the last frame still has the popover's content.
        let previous = self.previous_focus.take();
        let restore = if opening {
            self.previous_focus = previous;
            Restore::Keep
        } else if !self.focus_handle.contains_focused(window, cx) {
            Restore::Keep
        } else {
            previous.map_or(Restore::Blur, Restore::Focus)
        };
        if announce {
            self.move_focus(opening, restore, window, cx);
        } else {
            // A controlled popover syncs `open` while it renders, so focus moves after the frame.
            let state = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                _ = state.update(cx, |state, cx| {
                    state.move_focus(opening, restore, window, cx);
                });
            });
        }
        if announce && let Some(callback) = self.on_open_change.clone() {
            callback(&opening, window, cx);
        }
        cx.notify();
    }
}

/// A trigger with a surface it opens, holding focus while open.
///
/// Enter and Space on the trigger toggle it; inside the surface those keys belong to the
/// focused control. Escape, or a press outside the surface, closes it and gives focus back.
/// Styling applies to the surface; [`Popover::trigger_style`] styles the trigger's box.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    style: StyleRefinement,
    trigger_style: Option<StyleRefinement>,
    anchor: Anchor,
    offset: Option<Pixels>,
    open: Option<bool>,
    tracked_focus: Option<FocusHandle>,
    trigger: Option<Box<dyn FnOnce(bool) -> AnyElement>>,
    on_open_change: Option<OpenChangeHandler>,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for Popover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Popover")
            .field("id", &self.id)
            .field("anchor", &self.anchor)
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

impl Popover {
    /// A closed popover, keyed by `id`, with no trigger yet.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            trigger_style: None,
            anchor: Anchor::TopLeft,
            offset: None,
            open: None,
            tracked_focus: None,
            trigger: None,
            on_open_change: None,
            children: Vec::new(),
        }
    }

    /// The surface's corner put against the trigger.
    #[must_use]
    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = anchor.into();
        self
    }

    /// The gap from the trigger; a quarter rem by default.
    #[must_use]
    pub fn offset(mut self, offset: Pixels) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Opens or closes it to match the caller's state.
    #[must_use]
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Calls `callback` when the user opens or closes it.
    #[must_use]
    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }

    /// Focuses `handle` when it opens, instead of the surface.
    #[must_use]
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.tracked_focus = Some(handle.clone());
        self
    }

    /// The element that opens it, marked open while it is.
    #[must_use]
    pub fn trigger<T: PopoverTrigger + IntoElement + 'static>(mut self, trigger: T) -> Self {
        self.trigger = Some(Box::new(move |open| {
            trigger.popover_open(open).into_any_element()
        }));
        self
    }

    /// Styles the box around the trigger, which takes part in the parent's layout.
    #[must_use]
    pub fn trigger_style(mut self, style: StyleRefinement) -> Self {
        self.trigger_style = Some(style);
        self
    }
}

impl ParentElement for Popover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Popover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| PopoverState::new(cx));
        state.update(cx, |state, cx| {
            state.tracked_focus = self.tracked_focus;
            state.on_open_change = self.on_open_change;
            if let Some(open) = self.open {
                state.transition_to(open, false, window, cx);
            }
        });
        let open = state.read(cx).open;
        let focus_handle = state.read(cx).focus_handle.clone();
        let Some(trigger) = self.trigger else {
            return div().id("empty").into_any_element();
        };
        let parent = window.current_view();
        let mut root = div()
            .id(self.id)
            .key_context(POPOVER_CONTEXT)
            .on_action({
                let state = state.clone();
                move |_: &Confirm, window, cx| {
                    state.update(cx, |state, cx| state.toggle(window, cx));
                    cx.notify(parent);
                }
            })
            .on_mouse_down(MouseButton::Left, {
                let state = state.clone();
                move |_, window, cx| {
                    cx.stop_propagation();
                    state.update(cx, |state, cx| {
                        // A press that has already closed it from outside the surface
                        // does not open it again.
                        if state.open == open {
                            state.toggle(window, cx);
                        }
                    });
                    cx.notify(parent);
                }
            })
            .child(trigger(open));
        if let Some(style) = &self.trigger_style {
            root.style().refine(style);
        }
        if !open {
            return root.into_any_element();
        }

        let t = *theme(cx);
        let anchor = self.anchor;
        let offset = self
            .offset
            .unwrap_or_else(|| window.rem_size() * DEFAULT_OFFSET_REMS);
        let mut surface = popover_surface(
            div()
                .id("content")
                .flex()
                .flex_col()
                .occlude()
                .tab_group()
                .p_3(),
            &t,
        )
        .children(self.children);
        surface.style().refine(&self.style);
        let content = div()
            .id("content")
            // A non-modal dialog: it takes focus and closes on Escape.
            .role(Role::Dialog)
            .occlude()
            .tab_group()
            .track_focus(&focus_handle)
            .key_context(POPOVER_CONTENT_CONTEXT)
            .on_action({
                let state = state.clone();
                move |_: &Cancel, window, cx| {
                    state.update(cx, |state, cx| state.dismiss(window, cx));
                }
            })
            .on_mouse_down_out(move |_, window, cx| {
                if !state.read(cx).has_nested(cx) {
                    state.update(cx, |state, cx| state.dismiss(window, cx));
                    cx.notify(parent);
                    return;
                }
                // A popover opened from inside is drawn outside these bounds. A press outside
                // it too closes it during this event; one inside it leaves it open, and is no
                // press outside this one.
                let state = state.clone();
                window.defer(cx, move |window, cx| {
                    if !state.read(cx).has_nested(cx) {
                        state.update(cx, |state, cx| state.dismiss(window, cx));
                        cx.notify(parent);
                    }
                });
            })
            .child(surface);
        hang(root, content.into_any_element(), anchor, offset).into_any_element()
    }
}
