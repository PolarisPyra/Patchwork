//! A popup menu: its items, which one is highlighted, and what the keys and clicks do.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::collections::HashSet;

use gpui::{
    Action, App, AppContext as _, Bounds, ClickEvent, Context, DismissEvent, Entity, EventEmitter,
    FocusHandle, Focusable, Keystroke, MouseDownEvent, Pixels, ScrollHandle, SharedString,
    Subscription, WeakEntity, Window, prelude::FluentBuilder as _,
};
use quilt_seam::{MenuStep, step_menu};

use super::{
    Cancel, Confirm, MENU_PRIORITY, PopupMenuItem, SelectDown, SelectLeft, SelectRight, SelectUp,
    Side,
};
use crate::{Icon, Sizable, Size};

/// A menu with more items than this scrolls, whatever it was built with.
pub(crate) const SCROLLABLE_ITEM_COUNT: usize = 20;
/// Frames a scrolling menu waits, at most, for its items to be measured before it scrolls to
/// the checked one.
const SCROLL_TO_CHECKED_FRAMES: u8 = 4;

/// A list of commands that floats over the window, opened by a dropdown or a context menu.
pub struct PopupMenu {
    pub(super) focus_handle: FocusHandle,
    pub(super) menu_items: Vec<PopupMenuItem>,
    /// Where chosen actions are dispatched, and focus goes back to on close.
    pub(super) action_context: Option<FocusHandle>,
    /// The focus to restore on close, without changing where actions go.
    pub(super) previous_focus_handle: Option<FocusHandle>,
    /// A handle on the trigger's dispatch path, so key labels resolve on the frame the menu
    /// opens: GPUI looks a handle up in the frame before, which held the trigger but not the
    /// menu.
    pub(super) trigger_focus_handle: Option<FocusHandle>,
    pub(super) accessibility_label: Option<SharedString>,
    pub(super) selected_index: Option<usize>,
    pub(super) min_width: Option<Pixels>,
    pub(super) max_width: Option<Pixels>,
    pub(super) max_height: Option<Pixels>,
    /// Where the menu was last drawn.
    pub(super) bounds: Bounds<Pixels>,
    pub(super) size: Size,
    pub(super) check_side: Side,
    /// Indexes of items that are options, so an unchecked one reports its state.
    pub(super) checkable: HashSet<usize>,
    /// The menu this one opened from, when it is a submenu.
    pub(super) parent_menu: Option<WeakEntity<Self>>,
    pub(super) scrollable: bool,
    /// Frames left to scroll the checked item into view on open; zero once done, so the
    /// user's scrolling is not overridden.
    pub(super) scroll_to_checked_frames: u8,
    pub(super) scroll_handle: ScrollHandle,
    /// The side of its parent menu this submenu is on, as last drawn.
    pub(super) side: Side,
    /// The paint priority of this menu's layer. Each submenu draws one above its parent, so a
    /// deeper level always covers a shallower one.
    pub(super) priority: usize,
    _subscriptions: Vec<Subscription>,
}

impl std::fmt::Debug for PopupMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PopupMenu")
            .field("menu_items", &self.menu_items)
            .field("selected_index", &self.selected_index)
            .field("accessibility_label", &self.accessibility_label)
            .field("scrollable", &self.scrollable)
            .finish_non_exhaustive()
    }
}

impl PopupMenu {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            menu_items: Vec::new(),
            action_context: None,
            previous_focus_handle: None,
            trigger_focus_handle: None,
            accessibility_label: None,
            selected_index: None,
            min_width: None,
            max_width: None,
            max_height: None,
            bounds: Bounds::default(),
            size: Size::default(),
            check_side: Side::Left,
            checkable: HashSet::new(),
            parent_menu: None,
            scrollable: false,
            scroll_to_checked_frames: SCROLL_TO_CHECKED_FRAMES,
            scroll_handle: ScrollHandle::default(),
            side: Side::Right,
            priority: MENU_PRIORITY,
            _subscriptions: Vec::new(),
        }
    }

    /// A new menu, filled by `f`.
    pub fn build(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Entity<Self> {
        cx.new(|cx| f(Self::new(cx), window, cx))
    }

    /// Dispatches chosen actions to `handle`, and gives focus back to it on close.
    ///
    /// A submenu without its own context uses its parent's.
    #[must_use]
    pub fn action_context(mut self, handle: FocusHandle) -> Self {
        self.action_context = Some(handle);
        self
    }

    /// The name assistive technology announces for the menu, usually its trigger's label.
    ///
    /// A submenu is named after its item unless this is set.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// The narrowest the menu draws; 8rem by default.
    #[must_use]
    pub fn min_w(mut self, width: impl Into<Pixels>) -> Self {
        self.min_width = Some(width.into());
        self
    }

    /// The widest the menu draws; 31.25rem by default.
    #[must_use]
    pub fn max_w(mut self, width: impl Into<Pixels>) -> Self {
        self.max_width = Some(width.into());
        self
    }

    /// The tallest a scrolling menu draws; half the window, at most 28.125rem, by default.
    #[must_use]
    pub fn max_h(mut self, height: impl Into<Pixels>) -> Self {
        self.max_height = Some(height.into());
        self
    }

    /// Scrolls the menu, with a scrollbar, when it is taller than its height cap.
    #[must_use]
    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    /// The side checks are drawn on; the start by default.
    #[must_use]
    pub fn check_side(mut self, side: Side) -> Self {
        self.check_side = side;
        self
    }

    /// Adds a heading that cannot be chosen.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.menu_items.push(PopupMenuItem::label(label));
        self
    }

    /// Adds a line between groups; none at the start, and never two in a row.
    #[must_use]
    pub fn separator(mut self) -> Self {
        if self
            .menu_items
            .last()
            .is_some_and(|item| !item.is_separator())
        {
            self.menu_items.push(PopupMenuItem::separator());
        }
        self
    }

    /// Adds an item labeled `label` that opens the menu `f` fills.
    #[must_use]
    pub fn submenu(
        self,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(Self, &mut Window, &mut Context<Self>) -> Self + 'static,
    ) -> Self {
        self.submenu_with_icon(None, label, window, cx, f)
    }

    /// Adds an item labeled `label`, with `icon` at its start, that opens the menu `f` fills.
    #[must_use]
    pub fn submenu_with_icon(
        mut self,
        icon: Option<Icon>,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(Self, &mut Window, &mut Context<Self>) -> Self + 'static,
    ) -> Self {
        let label = label.into();
        let submenu = Self::build(window, cx, f);
        let parent = cx.entity().downgrade();
        let priority = self.priority + 1;
        submenu.update(cx, |menu, _| {
            menu.parent_menu = Some(parent);
            menu.priority = priority;
            menu.accessibility_label
                .get_or_insert_with(|| label.clone());
        });
        self.menu_items
            .push(PopupMenuItem::submenu(label, submenu).when_some(icon, PopupMenuItem::icon));
        self
    }

    /// Adds `item`.
    #[must_use]
    pub fn item(mut self, item: impl Into<PopupMenuItem>) -> Self {
        self.menu_items.push(item.into());
        self
    }

    /// Replaces every item by running `f` on this menu again, keeping its focus, parent and
    /// layer: for a menu whose items arrive after it opened.
    pub fn rebuild(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) {
        let mut menu = std::mem::replace(self, Self::new(cx));
        menu.menu_items.clear();
        menu.selected_index = None;
        menu.checkable.clear();
        // The measurements went with the old items: let the new checked one be scrolled to.
        menu.scroll_to_checked_frames = SCROLL_TO_CHECKED_FRAMES;
        *self = f(menu, window, cx);
        cx.notify();
    }

    /// Whether the menu has no items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.menu_items.is_empty()
    }

    pub(super) fn set_previous_focus(
        &mut self,
        handle: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.previous_focus_handle = handle;
        let handle = self.previous_focus_handle.clone();
        self.for_each_submenu(cx, |menu, cx| menu.set_previous_focus(handle.clone(), cx));
    }

    pub(super) fn set_trigger_focus(
        &mut self,
        handle: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.trigger_focus_handle = handle;
        let handle = self.trigger_focus_handle.clone();
        self.for_each_submenu(cx, |menu, cx| menu.set_trigger_focus(handle.clone(), cx));
    }

    fn for_each_submenu(&self, cx: &mut Context<Self>, f: impl Fn(&mut Self, &mut Context<Self>)) {
        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { menu, .. } = item {
                menu.update(cx, |menu, cx| f(menu, cx));
            }
        }
    }

    /// The submenu of the highlighted item, when it has one.
    pub(super) fn active_submenu(&self) -> Option<Entity<Self>> {
        match self.menu_items.get(self.selected_index?)? {
            PopupMenuItem::Submenu { menu, .. } => Some(menu.clone()),
            _ => None,
        }
    }

    fn first_clickable(&self) -> Option<usize> {
        self.menu_items.iter().position(PopupMenuItem::is_clickable)
    }

    pub(super) fn on_item_click(
        &mut self,
        ix: usize,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.prevent_default();
        self.selected_index = Some(ix);
        self.activate(event, window, cx);
    }

    pub(super) fn confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(&ClickEvent::default(), window, cx);
    }

    fn activate(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.selected_index.and_then(|ix| self.menu_items.get(ix)) else {
            return;
        };
        if !item.is_clickable() {
            return;
        }
        match item {
            PopupMenuItem::Item {
                handler, action, ..
            }
            | PopupMenuItem::ElementItem {
                handler, action, ..
            } => {
                if let Some(handler) = handler.clone() {
                    handler(event, window, cx);
                } else if let Some(action) = action.as_ref().map(|a| a.boxed_clone()) {
                    self.dispatch_confirm_action(action, window, cx);
                }
                self.dismiss(&Cancel, window, cx);
            }
            PopupMenuItem::Submenu { .. } => {
                self.select_submenu(window, cx);
            }
            PopupMenuItem::Separator | PopupMenuItem::Label(_) => {}
        }
    }

    fn dispatch_confirm_action(
        &self,
        action: Box<dyn Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(context) = self.resolved_action_context(cx) {
            context.focus(window, cx);
        }
        window.dispatch_action(action, cx);
    }

    /// This menu's action context, or the nearest parent's.
    pub(super) fn resolved_action_context(&self, cx: &App) -> Option<FocusHandle> {
        self.action_context.clone().or_else(|| {
            let parent = self.parent_menu.as_ref()?.upgrade()?;
            parent.read(cx).resolved_action_context(cx)
        })
    }

    fn set_selected_index(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.selected_index != Some(ix) {
            self.selected_index = Some(ix);
            self.scroll_handle.scroll_to_item(ix);
            cx.notify();
        }
    }

    /// Scrolls a scrolling menu once, as it opens, so its checked item is the first in view.
    ///
    /// The offset is the distance between the first item and the checked one, both measured
    /// in the same frame, so it does not depend on where the just-opened menu was placed.
    /// Items are measured on the first prepaint, so until then this asks for another frame.
    pub(super) fn scroll_to_checked_item(&mut self, cx: &mut Context<Self>) {
        if !self.scrollable || self.scroll_to_checked_frames == 0 {
            return;
        }
        // Only a trailing separator is not drawn, so an item's index is also its child index.
        let checked = self.menu_items.iter().position(PopupMenuItem::is_checked);
        let Some(ix) = checked.filter(|ix| *ix > 0) else {
            self.scroll_to_checked_frames = 0;
            return;
        };
        if let (Some(first), Some(checked)) = (
            self.scroll_handle.bounds_for_item(0),
            self.scroll_handle.bounds_for_item(ix),
        ) {
            self.scroll_to_checked_frames = 0;
            let mut offset = self.scroll_handle.offset();
            offset.y = first.top() - checked.top();
            self.scroll_handle.set_offset(offset);
        } else {
            self.scroll_to_checked_frames -= 1;
            cx.notify();
        }
    }

    fn step(&mut self, step: MenuStep, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let pickable: Vec<bool> = self
            .menu_items
            .iter()
            .map(PopupMenuItem::is_clickable)
            .collect();
        // Up from nothing starts at the top, as gpui-component's did, so it wraps to the last.
        let current = match step {
            MenuStep::Up => Some(self.selected_index.unwrap_or(0)),
            MenuStep::Down => self.selected_index,
        };
        if let Some(ix) = step_menu(&pickable, current, step) {
            self.set_selected_index(ix, cx);
        }
    }

    pub(super) fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(MenuStep::Up, cx);
    }

    pub(super) fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(MenuStep::Down, cx);
    }

    pub(super) fn select_left(
        &mut self,
        _: &SelectLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handled = if self.submenu_side(cx) == Side::Right {
            self.unselect_submenu(cx)
        } else {
            self.select_submenu(window, cx)
        };
        if self.parent_side() == Side::Left {
            self.focus_parent_menu(window, cx);
        }
        if !handled && self.parent_menu.is_none() {
            cx.propagate();
        }
    }

    pub(super) fn select_right(
        &mut self,
        _: &SelectRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handled = if self.submenu_side(cx) == Side::Right {
            self.select_submenu(window, cx)
        } else {
            self.unselect_submenu(cx)
        };
        if self.parent_side() == Side::Right {
            self.focus_parent_menu(window, cx);
        }
        if !handled && self.parent_menu.is_none() {
            cx.propagate();
        }
    }

    /// Moves the keyboard into the open submenu, onto its first item.
    fn select_submenu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(submenu) = self.active_submenu() else {
            return false;
        };
        submenu.update(cx, |menu, cx| {
            if let Some(ix) = menu.first_clickable() {
                menu.set_selected_index(ix, cx);
            } else {
                menu.selected_index = None;
                cx.notify();
            }
            menu.focus_handle.focus(window, cx);
        });
        cx.notify();
        true
    }

    fn unselect_submenu(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(submenu) = self.active_submenu() else {
            return false;
        };
        submenu.update(cx, |menu, cx| {
            menu.selected_index = None;
            cx.notify();
        });
        true
    }

    fn focus_parent_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.parent_menu.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        self.selected_index = None;
        parent.update(cx, |menu, cx| {
            menu.focus_handle.focus(window, cx);
            cx.notify();
        });
    }

    /// The side of this submenu its parent menu is on.
    fn parent_side(&self) -> Side {
        if self.parent_menu.is_some() && self.side == Side::Left {
            Side::Right
        } else {
            Side::Left
        }
    }

    /// The side of this menu its open submenu is on.
    fn submenu_side(&self, cx: &App) -> Side {
        self.active_submenu()
            .map_or(Side::Right, |menu| menu.read(cx).side)
    }

    /// Closes the menu and every menu it opened from, as macOS menus do.
    pub(super) fn dismiss(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_index = None;
        cx.emit(DismissEvent);

        // Give focus back, unless the chosen item already moved it, say into a dialog.
        let moved_away =
            window.focused(cx).is_some() && !self.focus_handle.contains_focused(window, cx);
        if !moved_away
            && let Some(handle) = self
                .previous_focus_handle
                .as_ref()
                .or(self.action_context.as_ref())
        {
            window.focus(handle, cx);
        }

        if let Some(parent) = self.parent_menu.clone() {
            _ = parent.update(cx, |menu, cx| menu.dismiss(&Cancel, window, cx));
        }
    }

    pub(super) fn on_mouse_down_out(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_parent = self
            .parent_menu
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .is_some_and(|parent| parent.read(cx).bounds.contains(&event.position));
        // A click may land in the open submenu: let it run the item before anything closes.
        if in_parent || self.active_submenu().is_some() {
            return;
        }
        self.dismiss(&Cancel, window, cx);
    }

    /// The first key bound to `action`, looked up where the menu's actions go.
    pub(super) fn key_for(
        &self,
        action: &dyn Action,
        window: &Window,
        cx: &App,
    ) -> Option<Keystroke> {
        // Each handle names a dispatch path GPUI can resolve in the frame before: the action
        // target, the trigger, the focus the menu interrupted, then the menu itself. A binding
        // with no context applies everywhere, so it comes last.
        let action_context = self.resolved_action_context(cx);
        let binding = [
            action_context.as_ref(),
            self.trigger_focus_handle.as_ref(),
            self.previous_focus_handle.as_ref(),
            Some(&self.focus_handle),
        ]
        .into_iter()
        .flatten()
        .find_map(|handle| window.highest_precedence_binding_for_action_in(action, handle))
        .or_else(|| {
            window.highest_precedence_binding_for_action_in_context(
                action,
                gpui::KeyContext::default(),
            )
        })?;
        binding.keystrokes().first().map(|key| Keystroke {
            modifiers: *key.modifiers(),
            key: key.key().into(),
            key_char: None,
        })
    }

    /// Records where the menu was drawn, and which side of its parent it opened on.
    pub(super) fn set_bounds(&mut self, bounds: Bounds<Pixels>, cx: &App) {
        self.bounds = bounds;
        if let Some(parent) = self.parent_menu.as_ref().and_then(WeakEntity::upgrade) {
            self.side = if quilt_seam::opens_left(bounds, parent.read(cx).bounds) {
                Side::Left
            } else {
                Side::Right
            };
        }
    }
}

impl Sizable for PopupMenu {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl EventEmitter<DismissEvent> for PopupMenu {}

impl Focusable for PopupMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
